//! Live reconnect check against Colima: watch pinned to Colima's socket, then
//! `colima stop` and `colima start` while it runs. Expects Disconnected, then
//! Connected and a fresh snapshot (resync).
//! DEVDOCK_RECONNECT=1 cargo test -p devdock-docker --test reconnect_live -- --nocapture
use devdock_docker::engine::{self, Connection, Project, WatchSink};
use std::{path::PathBuf, process::Command, time::{Duration, Instant}};
use tokio::sync::mpsc;

#[derive(Debug)] enum Ev { Conn(Connection), Projects(Vec<Project>) }
struct S(mpsc::UnboundedSender<Ev>);
impl WatchSink for S {
    fn connection(&self, c: Connection) { let _ = self.0.send(Ev::Conn(c)); }
    fn projects(&self, p: Vec<Project>) { let _ = self.0.send(Ev::Projects(p)); }
}

async fn next(rx: &mut mpsc::UnboundedReceiver<Ev>) -> Ev {
    tokio::time::timeout(Duration::from_secs(180), rx.recv()).await.expect("timeout").unwrap()
}

#[tokio::test]
async fn colima_restart_reconnects_and_resyncs() {
    if std::env::var("DEVDOCK_RECONNECT").as_deref() != Ok("1") { println!("skip: set DEVDOCK_RECONNECT=1"); return; }
    let sock: PathBuf = PathBuf::from(std::env::var("HOME").unwrap()).join(".colima/default/docker.sock");
    let s2 = sock.clone();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let w = tokio::spawn(engine::watch_with(S(tx), Duration::from_millis(150), move || Ok(s2.clone())));
    loop { if let Ev::Projects(p) = next(&mut rx).await { println!("snapshot 1: {} projects", p.len()); break } }
    let t = Instant::now();
    assert!(Command::new("colima").arg("stop").status().unwrap().success());
    let mut downs = 0;
    loop { match next(&mut rx).await { Ev::Conn(Connection::Disconnected { reason, retry_in_ms, .. }) => { downs += 1; println!("{:?} disconnected: {reason} (retry {retry_in_ms} ms)", t.elapsed()); break } e => println!("{e:?}") } }
    let t2 = Instant::now();
    assert!(Command::new("colima").arg("start").status().unwrap().success());
    println!("colima start took {:?}", t2.elapsed());
    let mut connected = false;
    loop {
        match next(&mut rx).await {
            Ev::Conn(Connection::Disconnected { .. }) => downs += 1,
            Ev::Conn(Connection::Connected { api_version, .. }) => { connected = true; println!("{:?} reconnected (api {api_version})", t2.elapsed()); }
            Ev::Projects(p) if connected => { println!("{:?} resync snapshot: {} projects", t2.elapsed(), p.len()); break }
            _ => {}
        }
    }
    println!("disconnected events: {downs}");
    w.abort();
    let _ = sock;
}
