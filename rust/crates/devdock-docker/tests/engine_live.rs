//! M1 engine live test, needs a Docker runtime:
//! cargo test -p devdock-docker --test engine_live -- --ignored --nocapture
use devdock_docker::engine::{self, Connection, Project, ProjectAction, WatchSink};
use futures_util::StreamExt;
use std::{path::Path, sync::{Arc, Mutex}, time::Duration};
use tokio::sync::mpsc;

#[derive(Debug)]
enum Ev { Conn(Connection), Projects(Vec<Project>) }
struct S(mpsc::UnboundedSender<Ev>);
impl WatchSink for S {
    fn connection(&self, c: Connection) { let _ = self.0.send(Ev::Conn(c)); }
    fn projects(&self, p: Vec<Project>) { let _ = self.0.send(Ev::Projects(p)); }
}

async fn until_running(rx: &mut mpsc::UnboundedReceiver<Ev>, want: usize) -> Duration {
    let t = std::time::Instant::now();
    loop {
        let ev = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await.expect("watch timeout").unwrap();
        if let Ev::Projects(p) = ev {
            if p.iter().find(|p| p.name == "sample-compose").map(|p| p.running()) == Some(want) { return t.elapsed(); }
        }
    }
}

#[test]
fn backoff_caps() {
    let v: Vec<u64> = (0..7).map(|a| engine::backoff(a).as_millis() as u64).collect();
    assert_eq!(v, [500, 1000, 2000, 4000, 8000, 8000, 8000]);
}

#[tokio::test] #[ignore]
async fn watch_start_stop_logs() {
    let sock = engine::socket().unwrap();
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/sample-compose");
    assert!(devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap().status.success());

    let (tx, mut rx) = mpsc::unbounded_channel();
    let w = tokio::spawn(engine::watch(S(tx), Duration::from_millis(150)));
    match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap() { Ev::Conn(Connection::Connecting) => {}, e => panic!("{e:?}") }
    match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap() { Ev::Conn(Connection::Connected { socket, api_version }) => println!("connected {socket} api {api_version}"), e => panic!("{e:?}") }
    println!("initial snapshot in {:?}", until_running(&mut rx, 1).await);

    engine::project_action(&sock, "sample-compose", ProjectAction::Stop).await.unwrap();
    println!("stop seen by watcher in {:?}", until_running(&mut rx, 0).await);
    engine::project_action(&sock, "sample-compose", ProjectAction::Start).await.unwrap();
    println!("start seen by watcher in {:?}", until_running(&mut rx, 1).await);

    match engine::project_action(&sock, "no-such-project-devdock", ProjectAction::Stop).await {
        Err(engine::EngineError::UnknownProject(p)) => assert_eq!(p, "no-such-project-devdock"),
        r => panic!("expected UnknownProject, got {r:?}"),
    }

    let d = devdock_docker::connect(&sock).await.unwrap();
    let p = engine::list_projects(&d).await.unwrap();
    let c = &p.iter().find(|p| p.name == "sample-compose").unwrap().containers[0];
    assert_eq!(c.service, "web");
    let lines = Arc::new(Mutex::new(vec![]));
    let mut logs = Box::pin(engine::follow_logs(&d, &c.id, 2));
    for _ in 0..3 { lines.lock().unwrap().push(tokio::time::timeout(Duration::from_secs(5), logs.next()).await.unwrap().unwrap().unwrap()); }
    println!("logs: {:?}", lines.lock().unwrap());
    assert!(lines.lock().unwrap().iter().all(|l| l.contains("tick")));

    w.abort();
    let _ = devdock_docker::compose(&bin, &dir, &["down"]);
}

/// No daemon at the socket: Connecting, then Disconnected with growing backoff. No Docker needed.
#[tokio::test]
async fn watch_backs_off_without_daemon() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let w = tokio::spawn(engine::watch_with(S(tx), Duration::from_millis(150), || Ok("/nonexistent/docker.sock".into())));
    let mut retries = vec![];
    while retries.len() < 2 {
        if let Ev::Conn(Connection::Disconnected { reason, retry_in_ms, .. }) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap() {
            println!("disconnected: {reason}, retry in {retry_in_ms} ms"); retries.push(retry_in_ms);
        }
    }
    assert_eq!(retries, [500, 1000]);
    w.abort();
}
