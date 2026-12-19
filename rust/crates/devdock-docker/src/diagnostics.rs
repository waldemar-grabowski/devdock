//! DD-081 diagnostics export: a plain-text report the user can attach to a bug report.
//!
//! Rules:
//! - Built only from what DevDock already reads (runtime version, project and container states,
//!   ports, disk totals, recent errors). Never container environment, labels, command lines,
//!   compose file contents or logs.
//! - Every line passes through `redact` before it is returned, as a second line of defence.
//! - Nothing is sent anywhere: the UI shows the text for review, then the user saves or copies it.
use crate::engine;
use std::fmt::Write as _;

/// What the report covers. All of it is optional so a report still helps when the runtime is down.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub app_version: String,
    pub socket: Option<String>,
    pub connection_error: Option<String>,
    pub runtime: Option<RuntimeInfo>,
    pub compose: Result<String, String>,
    pub projects: Vec<engine::Project>,
    pub ports: Vec<crate::ports::PortEntry>,
    pub disk: Option<crate::disk::DiskReport>,
    pub recent_errors: Vec<String>,
}

impl Default for Inputs {
    fn default() -> Self {
        Inputs { app_version: String::new(), socket: None, connection_error: None, runtime: None, compose: Err("not checked".into()),
                 projects: vec![], ports: vec![], disk: None, recent_errors: vec![] }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeInfo { pub version: String, pub api: String, pub os: String, pub kernel: String, pub arch: String }

/// Reads everything the report needs from a live runtime. Failures become lines in the report.
pub async fn collect(app_version: &str, recent_errors: Vec<String>) -> Inputs {
    let mut i = Inputs { app_version: app_version.into(), recent_errors, ..Default::default() };
    i.compose = engine::compose_support().await.map_err(|e| e.to_string());
    let sock = match engine::socket() { Ok(s) => s, Err(e) => { i.connection_error = Some(e.to_string()); return i } };
    i.socket = Some(sock.display().to_string());
    let d = match crate::connect(&sock).await { Ok(d) => d, Err(e) => { i.connection_error = Some(e.to_string()); return i } };
    if let Ok(v) = d.version().await {
        i.runtime = Some(RuntimeInfo {
            version: v.version.unwrap_or_default(), api: v.api_version.unwrap_or_default(), os: v.os.unwrap_or_default(),
            kernel: v.kernel_version.unwrap_or_default(), arch: v.arch.unwrap_or_default(),
        });
    }
    if let Ok(p) = engine::list_projects(&d).await { i.projects = p; }
    if let Ok(l) = crate::ports::host_listeners().await { i.ports = crate::ports::attribute(&i.projects, &l); }
    i.disk = crate::disk::disk_report(&d).await.ok();
    i
}

/// The report text, redacted.
pub fn render(i: &Inputs) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "DevDock diagnostics");
    let _ = writeln!(s, "app {}  {}/{}", i.app_version, std::env::consts::OS, std::env::consts::ARCH);
    let _ = writeln!(s);
    let _ = writeln!(s, "## Container runtime");
    match (&i.runtime, &i.connection_error) {
        (Some(r), _) => { let _ = writeln!(s, "engine {} (API {}), {} {} {}", r.version, r.api, r.os, r.arch, r.kernel); }
        (None, Some(e)) => { let _ = writeln!(s, "not connected: {e}"); }
        (None, None) => { let _ = writeln!(s, "connected, version unknown"); }
    }
    if let Some(sock) = &i.socket { let _ = writeln!(s, "socket {sock}"); }
    match &i.compose { Ok(v) => { let _ = writeln!(s, "compose {v}"); } Err(e) => { let _ = writeln!(s, "compose unavailable: {e}"); } }
    let _ = writeln!(s);
    let _ = writeln!(s, "## Projects ({})", i.projects.len());
    for p in &i.projects {
        let _ = writeln!(s, "- {}: {} of {} running{}", p.name, p.running(), p.containers.len(),
                         p.broken.as_ref().map(|b| format!(", broken: {b}")).unwrap_or_default());
        for c in &p.containers {
            let ports: Vec<String> = c.ports.iter().map(|b| format!("{}->{}", b.host_port, b.container_port)).collect();
            let _ = writeln!(s, "  - {} {} ({}){}", c.service, c.state, c.status,
                             if ports.is_empty() { String::new() } else { format!(" ports {}", ports.join(" ")) });
        }
    }
    let conflicts: Vec<_> = i.ports.iter().filter(|p| p.conflict).collect();
    let _ = writeln!(s);
    let _ = writeln!(s, "## Port conflicts ({})", conflicts.len());
    for p in conflicts {
        let _ = writeln!(s, "- {} published by {}/{} but held by {}", p.port, p.project.as_deref().unwrap_or("?"),
                         p.service.as_deref().unwrap_or("?"), p.process.as_deref().unwrap_or("nothing"));
    }
    if let Some(d) = &i.disk {
        let _ = writeln!(s);
        let _ = writeln!(s, "## Disk");
        let _ = writeln!(s, "images {}  volumes {}  containers {}  build cache {}", mb(d.images_total_bytes), mb(d.volumes_total_bytes),
                         mb(d.containers_total_bytes), mb(d.build_cache_bytes));
    }
    if !i.recent_errors.is_empty() {
        let _ = writeln!(s);
        let _ = writeln!(s, "## Recent errors");
        for e in i.recent_errors.iter().rev().take(20) { let _ = writeln!(s, "- {e}"); }
    }
    redact(&s)
}

fn mb(b: u64) -> String { format!("{} MB", b / 1_000_000) }

/// Removes what could identify the user or leak a secret: the home folder and user name, e-mail
/// addresses, URL credentials, key=value secrets, bearer tokens and long token-like strings.
pub fn redact(text: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut l = line.to_string();
        if home.len() > 1 { l = l.replace(&home, "~"); }
        out.push_str(&redact_words(&l, &user));
    }
    out
}

fn redact_words(line: &str, user: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let mut prev_key_secret = false;
    let flush = |w: &mut String, out: &mut String, prev: &mut bool| {
        if w.is_empty() { return; }
        let r = redact_word(w, user, *prev);
        // "password: x", "secret x" and "Bearer x" put the value in the next word
        let bare = w.trim_end_matches([':', '=']);
        *prev = (is_secret_key(bare) && !bare.contains(['=', ':'])) || w.eq_ignore_ascii_case("bearer");
        out.push_str(&r);
        w.clear();
    };
    for ch in line.chars() {
        if ch.is_whitespace() || ch == ',' || ch == ';' || ch == '"' || ch == '\'' || ch == '(' || ch == ')' {
            flush(&mut word, &mut out, &mut prev_key_secret);
            out.push(ch);
        } else { word.push(ch); }
    }
    flush(&mut word, &mut out, &mut prev_key_secret);
    out
}

const SECRET_KEYS: [&str; 12] = ["password", "passwd", "pwd", "secret", "token", "apikey", "api_key", "access_key", "private_key", "auth", "credential", "session"];
fn is_secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    !k.is_empty() && SECRET_KEYS.iter().any(|s| k.ends_with(s) || k.contains(&format!("{s}_")) || k.contains(&format!("_{s}")))
}

fn redact_word(w: &str, user: &str, after_secret_key: bool) -> String {
    if after_secret_key { return "[redacted]".into(); }
    // key=value or key:value where the key names a secret
    if let Some(i) = w.find(['=', ':']) {
        let (k, v) = w.split_at(i);
        if is_secret_key(k) && v.len() > 1 { return format!("{k}{}[redacted]", &v[..1]); }
    }
    // scheme://user:pass@host
    if let Some(at) = w.find('@') && let Some(sch) = w.find("://") && sch < at {
        return format!("{}[redacted]{}", &w[..sch + 3], &w[at..]);
    }
    // e-mail
    if let Some(at) = w.find('@') && at > 0 && w[at + 1..].contains('.') && !w.contains('/') { return "[email]".into(); }
    // well-known token prefixes, or long random-looking strings (keys, JWTs, hashes of secrets)
    let prefixes = ["ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "xox", "sk-", "sk_live_", "AKIA", "ASIA", "eyJ"];
    if prefixes.iter().any(|p| w.starts_with(p)) && w.len() >= 16 { return "[redacted]".into(); }
    if looks_random(w) { return "[redacted]".into(); }
    if !user.is_empty() && user.len() > 2 && w.contains(user) { return w.replace(user, "[user]"); }
    w.to_string()
}

/// 32+ characters of mixed letters and digits with no separators: a key, not a word or a name.
/// Container and image ids (64 hex) are kept: they are not secret and help debugging.
fn looks_random(w: &str) -> bool {
    let t = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if t.len() < 32 || !t.chars().all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c)) { return false; }
    if t.chars().all(|c| c.is_ascii_hexdigit()) && t.len() == 64 { return false; }
    let upper = t.chars().filter(|c| c.is_ascii_uppercase()).count();
    let lower = t.chars().filter(|c| c.is_ascii_lowercase()).count();
    let digit = t.chars().filter(|c| c.is_ascii_digit()).count();
    [upper > 0, lower > 0, digit > 0].iter().filter(|x| **x).count() >= 2
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_but_keeps_useful_text() {
        let r = redact_words("DB_PASSWORD=hunter2 token: abc API_KEY=xyz mysql://root:s3cret@db:3306/app user@example.com ok", "nobody");
        assert!(!r.contains("hunter2") && !r.contains("s3cret") && !r.contains("user@example.com") && !r.contains(" abc "), "{r}");
        assert!(r.contains("DB_PASSWORD=[redacted]") && r.contains("mysql://[redacted]@db:3306/app") && r.contains("[email]") && r.ends_with("ok"));
    }

    #[test]
    fn redacts_tokens() {
        for t in ["ghp_aBcDeFgHiJkLmNoPqRsTuVwXyZ012345", "AKIAIOSFODNN7EXAMPLE", "sk-proj-abcdefghijklmnop1234",
                  "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc", "Bearer xyz123", "aZ3kL9pQ2mN8vB7cX6zW5yT4rS1uE0oI"] {
            assert!(!redact_words(t, "nobody").contains(t.split(' ').last().unwrap()), "{t}");
        }
    }

    #[test]
    fn keeps_ids_and_normal_words() {
        let id = "a".repeat(64);
        let r = redact_words(&format!("container {id} running devdock-showcase-web-1 18090->8080"), "nobody");
        assert!(r.contains(&id) && r.contains("devdock-showcase-web-1") && r.contains("18090->8080"));
    }

    #[test]
    fn home_and_user_are_replaced() {
        let home = std::env::var("HOME").unwrap();
        let r = redact(&format!("socket {home}/.docker/run/docker.sock\n"));
        assert_eq!(r, "socket ~/.docker/run/docker.sock\n");
    }

    /// Arbitrary text, including multi-byte and odd separators, never panics and never keeps a secret value.
    #[test]
    fn redact_is_total() {
        let noise = ["", "é€😀", "a=b=c", "::", "@@", "://", "password=", "x\n\ty", "ñ@ü.é", "token:"];
        for a in noise { for b in noise {
            let r = redact(&format!("{a} {b} DB_PASSWORD=Zq81x {b}{a}\n"));
            assert!(!r.contains("Zq81x"), "{r}");
        } }
    }

    /// Secrets canary: a full report built from inputs that carry secrets everywhere a string can go.
    #[test]
    fn canary_never_appears_in_a_report() {
        const C: &str = "CANARYsecretValue9x7Q2ZpLmN4kR8tY";
        let p = engine::Project {
            name: "app".into(), working_dir: Some(format!("/srv/{C}")), config_files: vec![], broken: Some(format!("password={C}")),
            containers: vec![engine::Container { id: "x".into(), name: "c".into(), service: "web".into(), state: "running".into(),
                status: format!("Up (token: {C})"), ports: vec![] }],
        };
        let i = Inputs { app_version: "1".into(), compose: Err(format!("auth={C}")), projects: vec![p],
            recent_errors: vec![format!("pull failed: https://me:{C}@registry.example/x"), format!("Bearer {C}"), format!("secret {C}")],
            connection_error: Some(format!("API_KEY={C}")), ..Default::default() };
        let out = render(&i);
        assert!(!out.contains(C), "canary leaked:\n{out}");
        assert!(out.contains("## Projects (1)"));
    }
}
