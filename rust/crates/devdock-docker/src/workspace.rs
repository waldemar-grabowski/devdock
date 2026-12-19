//! Per-project workspace facts (DD-017, DD-018): git status and package manifests in the
//! project's working directory. Read-only. Git runs by argv with an empty environment, no
//! optional locks, and the repository's fsmonitor and hooks disabled so a cloned repo's
//! config cannot make DevDock run its code.
use std::{path::{Path, PathBuf}, time::Duration};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitStatus {
    /// Branch name; None when detached.
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Tracked files with staged or unstaged changes.
    pub changed: u32,
    pub untracked: u32,
    pub conflicts: u32,
}

/// Parses `git status --porcelain=v2 --branch`.
pub fn parse_status(out: &str) -> GitStatus {
    let mut g = GitStatus::default();
    for l in out.lines() {
        if let Some(h) = l.strip_prefix("# branch.head ") { g.branch = (h != "(detached)").then(|| h.to_string()); }
        else if let Some(u) = l.strip_prefix("# branch.upstream ") { g.upstream = Some(u.to_string()); }
        else if let Some(ab) = l.strip_prefix("# branch.ab ") {
            for p in ab.split_whitespace() {
                if let Some(n) = p.strip_prefix('+') { g.ahead = n.parse().unwrap_or(0); }
                if let Some(n) = p.strip_prefix('-') { g.behind = n.parse().unwrap_or(0); }
            }
        }
        else if l.starts_with("1 ") || l.starts_with("2 ") { g.changed += 1; }
        else if l.starts_with("u ") { g.conflicts += 1; }
        else if l.starts_with("? ") { g.untracked += 1; }
    }
    g
}

pub fn resolve_git_bin() -> Option<PathBuf> {
    ["/opt/homebrew/bin/git", "/usr/local/bin/git", "/usr/bin/git"].iter().map(PathBuf::from).find(|p| p.exists())
}

/// None when `dir` is not in a git work tree or git is missing.
pub async fn git_status(dir: &Path) -> Option<GitStatus> {
    let bin = resolve_git_bin()?;
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "core.untrackedCache=false",
              "status", "--porcelain=v2", "--branch", "--untracked-files=normal"])
        .current_dir(dir).env_clear()
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        .env("PATH", "/usr/bin:/bin").env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await.ok()?.ok()?;
    out.status.success().then(|| parse_status(&String::from_utf8_lossy(&out.stdout)))
}

/// Manifest files that say what kind of project it is, in display order.
pub const MANIFESTS: [(&str, &str); 14] = [
    ("package.json", "Node"), ("Cargo.toml", "Rust"), ("go.mod", "Go"), ("pyproject.toml", "Python"),
    ("requirements.txt", "Python"), ("Pipfile", "Python"), ("composer.json", "PHP"), ("Gemfile", "Ruby"),
    ("pom.xml", "Java"), ("build.gradle", "Java"), ("build.gradle.kts", "Kotlin"), ("mix.exs", "Elixir"),
    ("Package.swift", "Swift"), ("deno.json", "Deno"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest { pub file: String, pub kind: String }

/// Manifests directly in `dir` (not recursive; nothing is read but the names).
pub fn manifests(dir: &Path) -> Vec<Manifest> {
    MANIFESTS.iter().filter(|(f, _)| dir.join(f).is_file()).map(|(f, k)| Manifest { file: f.to_string(), kind: k.to_string() }).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Workspace { pub git: Option<GitStatus>, pub manifests: Vec<Manifest> }

pub async fn inspect(dir: &Path) -> Workspace {
    let d = dir.to_path_buf();
    let m = tokio::task::spawn_blocking(move || manifests(&d)).await.unwrap_or_default();
    Workspace { git: git_status(dir).await, manifests: m }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2() {
        let out = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 a b x.rs\n2 R. N... 100644 100644 100644 a b R100 new\told\nu UU N... 1 2 3 4 a b c conflict\n? new.txt\n? other\n! ignored\n";
        assert_eq!(parse_status(out), GitStatus { branch: Some("main".into()), upstream: Some("origin/main".into()), ahead: 2, behind: 1, changed: 2, untracked: 2, conflicts: 1 });
        let d = parse_status("# branch.oid abc\n# branch.head (detached)\n");
        assert_eq!((d.branch, d.upstream, d.ahead), (None, None, 0));
    }

    fn git(dir: &Path, args: &[&str]) {
        assert!(std::process::Command::new(resolve_git_bin().unwrap()).args(args).current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t")
            .status().unwrap().success());
    }

    #[tokio::test]
    async fn real_repo_and_no_auto_run() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert_eq!(git_status(p).await, None);
        git(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join("a.txt"), "1").unwrap();
        git(p, &["add", "a.txt"]);
        git(p, &["commit", "-qm", "x"]);
        std::fs::write(p.join("a.txt"), "2").unwrap();
        std::fs::write(p.join("b.txt"), "new").unwrap();
        // a hostile repo config: fsmonitor would run this script on `git status`
        let marker = p.join("ran");
        std::fs::write(p.join("evil.sh"), format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(p.join("evil.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        git(p, &["config", "core.fsmonitor", p.join("evil.sh").to_str().unwrap()]);
        let g = git_status(p).await.unwrap();
        assert_eq!((g.branch.as_deref(), g.changed, g.untracked), (Some("main"), 1, 2)); // b.txt and evil.sh
        assert!(!marker.exists(), "repository config ran code");
        std::fs::write(p.join("package.json"), "{}").unwrap();
        std::fs::write(p.join("Cargo.toml"), "").unwrap();
        let w = inspect(p).await;
        assert_eq!(w.manifests.iter().map(|m| m.kind.as_str()).collect::<Vec<_>>(), vec!["Node", "Rust"]);
    }
}
