//! The command runner (DD-050): the only place in DevDock's Rust code that starts a process.
//! `clippy.toml` bans `Command::new` everywhere else, so every external command goes through here
//! and gets the same rules:
//! - argv only, never a shell: a shell or `env` as the program is refused;
//! - an absolute program path (no PATH lookup);
//! - an empty environment plus only the variables the caller names;
//! - killed when dropped, with an optional timeout.
use std::{ffi::OsString, path::{Path, PathBuf}, process::Output, time::Duration};

/// Programs that would interpret their arguments as code.
pub const REFUSED_PROGRAMS: [&str; 10] = ["sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh", "env", "osascript"];

#[derive(Debug, Clone)]
pub struct Cmd {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub timeout: Option<Duration>,
}

impl Cmd {
    pub fn new(program: impl Into<PathBuf>) -> Cmd { Cmd { program: program.into(), args: vec![], cwd: None, env: vec![], timeout: None } }
    pub fn arg(mut self, a: impl Into<OsString>) -> Cmd { self.args.push(a.into()); self }
    pub fn args<I: IntoIterator<Item = S>, S: Into<OsString>>(mut self, a: I) -> Cmd { self.args.extend(a.into_iter().map(Into::into)); self }
    pub fn cwd(mut self, d: impl AsRef<Path>) -> Cmd { self.cwd = Some(d.as_ref().to_path_buf()); self }
    pub fn env(mut self, k: &str, v: impl Into<String>) -> Cmd { self.env.push((k.into(), v.into())); self }
    /// HOME from the current environment (docker and git read their config from it).
    pub fn home(self) -> Cmd { let h = std::env::var("HOME").unwrap_or_default(); self.env("HOME", h) }
    pub fn timeout(mut self, t: Duration) -> Cmd { self.timeout = Some(t); self }

    /// Refuses shells and relative program paths.
    pub fn check(&self) -> std::io::Result<()> {
        if !self.program.is_absolute() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("refusing relative program path {}", self.program.display())));
        }
        let name = self.program.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if REFUSED_PROGRAMS.contains(&name) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("refusing to run {name}: DevDock never runs a shell")));
        }
        Ok(())
    }

    fn std_command(&self) -> std::process::Command {
        #[allow(clippy::disallowed_methods)] // security-allow: the runner is the one place that builds a Command
        let mut c = std::process::Command::new(&self.program);
        c.args(&self.args).env_clear();
        for (k, v) in &self.env { c.env(k, v); }
        if let Some(d) = &self.cwd { c.current_dir(d); }
        c
    }

    pub async fn output(&self) -> std::io::Result<Output> {
        self.check()?;
        let mut c = tokio::process::Command::from(self.std_command());
        c.kill_on_drop(true);
        match self.timeout {
            Some(t) => tokio::time::timeout(t, c.output()).await
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, format!("{} timed out", self.program.display())))?,
            None => c.output().await,
        }
    }

    /// Blocking variant (tests and the CLI helpers).
    pub fn output_blocking(&self) -> std::io::Result<Output> {
        self.check()?;
        self.std_command().output()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refuses_shells_and_relative_paths() {
        for p in ["/bin/sh", "/bin/bash", "/bin/zsh", "/usr/bin/env", "/usr/bin/osascript"] {
            let e = Cmd::new(p).args(["-c", "echo pwned"]).output().await.unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{p}");
        }
        assert_eq!(Cmd::new("docker").output().await.unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
    }

    #[tokio::test]
    async fn empty_environment_and_argv_passthrough() {
        // SAFETY: test-only, single-threaded use of the variable
        unsafe { std::env::set_var("DEVDOCK_SECRET_CANARY", "leak") };
        let o = Cmd::new("/usr/bin/printenv").output().await.unwrap();
        assert!(!String::from_utf8_lossy(&o.stdout).contains("DEVDOCK_SECRET_CANARY"));
        let o = Cmd::new("/usr/bin/printenv").env("ONLY", "this").output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "ONLY=this");
        // metacharacters reach the program as one literal argument
        let evil = "x; touch /tmp/devdock-pwned $(id) `id` | cat";
        let o = Cmd::new("/bin/echo").arg(evil).output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), evil);
        assert!(!Path::new("/tmp/devdock-pwned").exists());
    }

    #[tokio::test]
    async fn timeout_kills() {
        let t = std::time::Instant::now();
        let e = Cmd::new("/bin/sleep").arg("5").timeout(Duration::from_millis(200)).output().await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
