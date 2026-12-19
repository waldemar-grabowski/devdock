//! DD-036 failure scenarios F1–F6, each with a check that the user gets a readable message.
//! Non-Docker ones run always; the rest: cargo test -p devdock-docker --test failures_live -- --include-ignored --nocapture
use devdock_docker::engine::{self, Connection, EngineError, FailureKind, LogPosition, Project, WatchSink};
use std::{path::{Path, PathBuf}, time::Duration};
use tokio::sync::mpsc;

struct S(mpsc::UnboundedSender<Connection>);
impl WatchSink for S {
    fn connection(&self, c: Connection) { let _ = self.0.send(c); }
    fn projects(&self, _p: Vec<Project>) {}
}
async fn disconnected(rx: &mut mpsc::UnboundedReceiver<Connection>) -> (String, FailureKind, u64) {
    loop {
        if let Connection::Disconnected { reason, kind, retry_in_ms } = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap() {
            return (reason, kind, retry_in_ms);
        }
    }
}
async fn connected(rx: &mut mpsc::UnboundedReceiver<Connection>) {
    loop { if matches!(tokio::time::timeout(Duration::from_secs(15), rx.recv()).await.unwrap().unwrap(), Connection::Connected { .. }) { return } }
}

/// F1: no socket. NoRuntime, readable, and the retry backs off (no tight loop, nothing spawned).
#[tokio::test]
async fn f1_no_runtime() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let w = tokio::spawn(engine::watch_with(S(tx), Duration::from_millis(150), || Err(EngineError::NoSocket)));
    let (reason, kind, r1) = disconnected(&mut rx).await;
    let (_, _, r2) = disconnected(&mut rx).await;
    println!("F1: {reason}");
    assert_eq!(kind, FailureKind::NoRuntime);
    assert!(reason.contains("Docker Desktop") && r2 > r1);
    // a socket path that does not exist is the same failure
    let e = devdock_docker::connect(Path::new("/nonexistent/docker.sock")).await.unwrap_err();
    assert_eq!(e.kind(), FailureKind::NoRuntime);
    w.abort();
}

/// F3: a socket the user may not open: PermissionDenied, and the message names the path.
#[tokio::test]
async fn f3_permission_denied() {
    let d = tempfile::tempdir().unwrap();
    let sock = d.path().join("docker.sock");
    let _l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    std::fs::set_permissions(&sock, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    // root (CI containers) ignores file modes, so there is nothing to deny
    if std::os::unix::net::UnixStream::connect(&sock).is_ok() { eprintln!("F3 skipped: running as root"); return; }
    let e = devdock_docker::connect(&sock).await.unwrap_err();
    println!("F3: {e}");
    assert_eq!(e.kind(), FailureKind::PermissionDenied);
    assert!(e.to_string().contains(&sock.display().to_string()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let s2 = sock.clone();
    let w = tokio::spawn(engine::watch_with(S(tx), Duration::from_millis(150), move || Ok(s2.clone())));
    assert_eq!(disconnected(&mut rx).await.1, FailureKind::PermissionDenied);
    w.abort();
}

/// F4: compose missing or old disables compose features with a reason.
#[tokio::test]
async fn f4_compose_missing_or_old() {
    let e = engine::compose_support_with(None).await.unwrap_err();
    assert_eq!(e.kind(), FailureKind::ComposeUnavailable);
    println!("F4: {e}");
    assert!(engine::check_compose_version("2.17.3").unwrap_err().to_string().contains("too old"));
    assert!(engine::check_compose_version("").unwrap_err().to_string().contains("not installed"));
    assert_eq!(engine::check_compose_version("v5.7.1\n").unwrap(), "5.7.1");
    assert_eq!(engine::check_compose_version("2.20.0-desktop.1").unwrap(), "2.20.0-desktop.1");
    // a binary that is not docker: no version output
    let e = engine::compose_support_with(Some("/usr/bin/false".into())).await.unwrap_err();
    assert_eq!(e.kind(), FailureKind::ComposeUnavailable);
}

#[tokio::test] #[ignore]
async fn f4_real_compose_is_supported() {
    println!("compose {}", engine::compose_support().await.unwrap());
}

/// F5: invalid or deleted compose file: the project is broken, others are unaffected.
#[tokio::test] #[ignore]
async fn f5_broken_project_others_unaffected() {
    let sock = engine::socket().unwrap();
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().canonicalize().unwrap();
    let file = dir.join("compose.yaml");
    std::fs::write(&file, "name: devdock-broken-test\nservices:\n  a:\n    image: busybox:1.36\n    command: [\"sleep\", \"3600\"]\n    init: true\n").unwrap();
    engine::compose_up(&sock, &dir).await.unwrap();
    // invalid file
    std::fs::write(&file, "services:\n  a: [not, a, service\n").unwrap();
    let e = engine::inspect_compose_file(&sock, &dir).await.unwrap_err();
    println!("F5 invalid: {e}");
    assert_eq!(e.kind(), FailureKind::ProjectBroken);
    // deleted file (moved away inside the temp dir): the running project is marked broken
    std::fs::rename(&file, dir.join("moved.txt")).unwrap();
    assert_eq!(engine::inspect_compose_file(&sock, &dir).await.unwrap_err().kind(), FailureKind::ProjectBroken);
    let c = devdock_docker::connect(&sock).await.unwrap();
    let ps = engine::list_projects(&c).await.unwrap();
    let b = ps.iter().find(|p| p.name == "devdock-broken-test").unwrap();
    println!("F5 deleted: {:?}", b.broken);
    assert!(b.broken.as_deref().unwrap().contains("compose file missing"));
    // every other project whose files exist is unaffected
    for p in ps.iter().filter(|p| p.name != "devdock-broken-test" && p.config_files.iter().all(|f| Path::new(f).exists())) {
        assert!(p.broken.is_none(), "{}", p.name);
    }
    // down by project name still works without the file
    engine::compose_down(&sock, "devdock-broken-test").await.unwrap();
}

/// A unix-socket proxy to the real daemon that can be shut down (stands in for the daemon stopping).
struct Proxy { tasks: tokio::task::JoinSet<()> }
impl Proxy {
    fn start(path: &Path, target: PathBuf) -> Proxy {
        let l = tokio::net::UnixListener::bind(path).unwrap();
        let mut tasks = tokio::task::JoinSet::new();
        tasks.spawn(async move {
            let mut conns = tokio::task::JoinSet::new();
            loop {
                let (mut a, _) = l.accept().await.unwrap();
                let t = target.clone();
                conns.spawn(async move {
                    if let Ok(mut b) = tokio::net::UnixStream::connect(&t).await { let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await; }
                });
            }
        });
        Proxy { tasks }
    }
    /// Stops accepting and drops every forwarded connection.
    async fn shutdown(mut self) { self.tasks.shutdown().await; }
}

/// F2: the daemon stops mid-session: Disconnected with backoff, then a reconnect resyncs.
#[tokio::test] #[ignore]
async fn f2_daemon_stops_and_returns() {
    let real = engine::socket().unwrap();
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("proxy.sock");
    let proxy = Proxy::start(&path, real.clone());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p2 = path.clone();
    let w = tokio::spawn(engine::watch_with(S(tx), Duration::from_millis(150), move || Ok(p2.clone())));
    connected(&mut rx).await;
    proxy.shutdown().await;
    let (reason, kind, retry) = disconnected(&mut rx).await;
    println!("F2: {reason} ({kind:?}), retry in {retry} ms");
    assert_eq!(kind, FailureKind::Unreachable);
    // the listener is gone but its socket file stays: a new proxy needs a fresh path, so point the watcher there
    let path2 = d.path().join("proxy2.sock");
    std::fs::rename(&path, d.path().join("stale.sock")).unwrap();
    let _p = Proxy::start(&path2, real);
    std::os::unix::fs::symlink(&path2, &path).unwrap();
    connected(&mut rx).await;
    w.abort();
}

/// F6: the log stream drops; resuming from the last position neither loses nor repeats a line.
#[tokio::test] #[ignore]
async fn f6_log_resume_no_gaps_no_duplicates() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/logs-compose");
    // retry once: compose can race on the project network when tests run back to back
    let up = || devdock_docker::compose(&bin, &dir, &["up", "-d", "--force-recreate", "counter"]).unwrap();
    let o = up();
    if !o.status.success() { eprintln!("retrying up: {}", String::from_utf8_lossy(&o.stderr)); std::thread::sleep(Duration::from_secs(2)); assert!(up().status.success()); }
    let d = devdock_docker::connect(&engine::socket().unwrap()).await.unwrap();
    let id = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == "devdock-logs-test").unwrap()
        .containers.into_iter().find(|c| c.service == "counter").unwrap().id;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut all: Vec<String> = vec![];
    let mut pos: Option<LogPosition> = None;
    for round in 0..4 {
        let mut got = vec![];
        let mut last = pos.clone();
        // follow ~1.5 s, then drop the stream (a disconnect)
        let _ = tokio::time::timeout(Duration::from_millis(1500), engine::follow_log_from(&d, &id, 100_000, pos.clone(), 500, Duration::from_millis(20), |b, p| {
            got.extend(b); last = Some(p.clone());
        })).await;
        println!("round {round}: {} lines, at {:?}", got.len(), last);
        all.extend(got);
        pos = last;
        tokio::time::sleep(Duration::from_millis(700)).await; // lines keep coming while disconnected
    }
    // expected: 1, 1-b, 2, 2-b, ... with no gap and no repeat
    let expect: Vec<String> = (1..).flat_map(|i: u64| [i.to_string(), format!("{i}-b")]).take(all.len()).collect();
    assert!(all.len() > 200);
    assert_eq!(all, expect);
    assert!(devdock_docker::compose(&bin, &dir, &["down"]).unwrap().status.success());
}
