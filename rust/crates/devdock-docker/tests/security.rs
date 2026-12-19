//! DD-050 security suite. The source gates and offline checks run with every `cargo test`;
//! the ones that need Docker: cargo test -p devdock-docker --test security -- --include-ignored
use devdock_docker::{detect, engine, runner::Cmd, workspace};
use std::{fs, path::{Path, PathBuf}};

fn repo() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap() }

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { files(&p, ext, out) } else if p.extension().is_some_and(|x| x == ext) { out.push(p) }
    }
}

/// Lines matching any pattern, outside comments and without a `security-allow` tag on that line
/// or the line above.
fn violations(paths: &[PathBuf], patterns: &[&str]) -> Vec<String> {
    let mut v = vec![];
    for p in paths {
        let text = fs::read_to_string(p).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        if p.ends_with("runner.rs") { continue; } // the refusal list itself names the shells
        for (i, l) in lines.iter().enumerate() {
            let l = &l.replace(".system(", ".sysfont("); // SwiftUI Font.system, not libc
            let t = l.trim_start();
            if t.starts_with("//") { continue; }
            let allowed = l.contains("security-allow") || (i > 0 && lines[i - 1].contains("security-allow"));
            for pat in patterns {
                if l.contains(pat) && !allowed { v.push(format!("{}:{}: `{pat}` in: {}", p.display(), i + 1, t)); }
            }
        }
    }
    v
}

/// Banned-API gate, Rust: no shell invocations and no process creation outside the runner
/// (clippy's disallowed-methods enforces the second too; this also covers macro-built code).
#[test]
fn rust_banned_apis() {
    let mut src = vec![];
    for c in ["devdock-docker", "devdock-ffi", "devdock-store"] { files(&repo().join("rust/crates").join(c).join("src"), "rs", &mut src); }
    assert!(src.len() > 10);
    let v = violations(&src, &["\"sh\", \"-c\"", "\"bash\", \"-c\"", "\"/bin/sh\"", "\"/bin/bash\"", "sh -c", "Command::new(", "libc::system", "osascript"]);
    assert!(v.is_empty(), "banned APIs:\n{}", v.join("\n"));
    assert!(fs::read_to_string(repo().join("rust/clippy.toml")).unwrap().contains("std::process::Command::new"), "clippy gate missing");
}

/// Banned-API gate, Swift: the app starts no processes and runs no scripts itself.
#[test]
fn swift_banned_apis() {
    let mut src = vec![];
    files(&repo().join("swift/Sources/DevDockApp"), "swift", &mut src);
    files(&repo().join("swift/Sources/DevDockBridge"), "swift", &mut src);
    assert!(src.len() > 3);
    let v = violations(&src, &["Process(", "NSTask", "NSAppleScript", "OSAScript", "\"/bin/sh\"", "\"/bin/bash\"", "system(", "popen(", "dlopen("]);
    assert!(v.is_empty(), "banned APIs:\n{}", v.join("\n"));
}

/// The terminal command for Open Shell quotes every part, whatever the container id holds.
#[test]
fn shell_quote_is_one_literal_word() {
    for s in ["plain", "it's", "a b", "$(echo injected)", "`echo injected`", "x; echo injected", "'\"\\", "", "\n"] {
        let q = engine::shell_quote(s);
        #[allow(clippy::disallowed_methods)] // security-allow: the test uses printf under sh to prove the quoting
        let out = std::process::Command::new("/bin/sh").arg("-c").arg(format!("printf %s {q}")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), s, "quoting broke for {s:?}");
    }
    let Ok(cmd) = engine::shell_command(Path::new("/var/run/docker.sock"), "abc'; echo injected; '") else { return };  // no docker CLI here
    assert!(cmd.contains("'abc'\\''; echo injected; '\\'''"));
}

/// The runner refuses shells (in depth behind the gates above).
#[tokio::test]
async fn runner_refuses_shells() {
    assert!(Cmd::new("/bin/sh").args(["-c", "true"]).output().await.is_err());
    assert!(Cmd::new("/usr/bin/env").arg("true").output().await.is_err());
}

/// Traversal: an include pointing outside the project is listed but never opened unless it is a
/// compose file; compose file paths are canonicalised before use.
#[test]
fn include_traversal_is_not_read() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().canonicalize().unwrap();
    fs::write(p.join("compose.yaml"), "include:\n  - ../../../../../../etc/passwd\n  - sub/../../outside.yaml\nservices: {}\n").unwrap();
    let inc = detect::includes(&[p.join("compose.yaml")]);
    assert!(inc.iter().any(|i| i.ends_with("etc/passwd")));
    assert!(inc.iter().all(|i| !i.contains("root:")), "file content leaked");
    fs::create_dir(p.join("sub")).unwrap();
    let f = detect::files_for(&p.join("sub/../compose.yaml")).unwrap();
    assert!(f.iter().all(|x| !x.to_string_lossy().contains("..")));
}

/// No auto-run: inspecting a project folder runs none of its tooling.
#[tokio::test]
async fn workspace_inspection_runs_nothing() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let marker = p.join("ran");
    fs::write(p.join("package.json"), format!(r#"{{"scripts":{{"preinstall":"touch {0}","postinstall":"touch {0}"}}}}"#, marker.display())).unwrap();
    fs::write(p.join("Makefile"), format!("all:\n\ttouch {}\n", marker.display())).unwrap();
    let w = workspace::inspect(p).await;
    assert_eq!(w.manifests.len(), 1);
    assert!(!marker.exists());
}

/// Injection through a project name: compose gets it as one argv item, nothing runs.
#[tokio::test] #[ignore]
async fn project_name_injection() {
    let sock = engine::socket().unwrap();
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("ran");
    for name in [format!("x; touch {}", marker.display()), format!("$(touch {})", marker.display()), "-p".into(), "--help".into()] {
        let e = engine::project_action(&sock, &name, engine::ProjectAction::Stop).await.unwrap_err();
        assert!(matches!(e, engine::EngineError::UnknownProject(_)), "{name}: {e}");
        assert!(engine::compose_down(&sock, &name).await.is_err());
    }
    assert!(!marker.exists());
}

/// Injection through a folder name; and inspecting a compose file starts nothing (no auto-run).
#[tokio::test] #[ignore]
async fn hostile_folder_name_and_inspect_does_not_start() {
    let sock = engine::socket().unwrap();
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("ran");
    let dir = d.path().join("$(touch ran) `touch ran`; x");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("compose.yaml"), "name: devdock-inject-test\nservices:\n  a:\n    image: busybox:1.36\n    command: [\"sleep\", \"1\"]\n").unwrap();
    let f = engine::inspect_compose_file(&sock, &dir.join("compose.yaml")).await.unwrap();
    assert_eq!(f.name, "devdock-inject-test");
    assert!(!marker.exists() && !dir.join("ran").exists());
    let c = devdock_docker::connect(&sock).await.unwrap();
    assert!(engine::list_projects(&c).await.unwrap().iter().all(|p| p.name != "devdock-inject-test"), "inspect started the project");
}
