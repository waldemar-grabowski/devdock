//! Reconciliation sources against a real runtime: drift checks tick, a nudge relists at once,
//! events still update, and every snapshot has unique container ids.
//! cargo test -p devdock-docker --test reconcile_live -- --include-ignored --nocapture
use devdock_docker::{engine::{self, Connection, Project, WatchOptions, WatchSink}, reconcile::{Resync, Source}};
use std::{collections::HashSet, path::Path, sync::Arc, time::Duration};
use tokio::sync::mpsc;

#[derive(Debug)] enum Ev { Conn(Connection), Projects(Vec<Project>), Resync(Resync) }
struct S(mpsc::UnboundedSender<Ev>);
impl WatchSink for S {
    fn connection(&self, c: Connection) { let _ = self.0.send(Ev::Conn(c)); }
    fn projects(&self, p: Vec<Project>) { let _ = self.0.send(Ev::Projects(p)); }
    fn resynced(&self, r: Resync) { let _ = self.0.send(Ev::Resync(r)); }
}
async fn until(rx: &mut mpsc::UnboundedReceiver<Ev>, what: &str, f: impl Fn(&Ev) -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async { loop {
        let e = rx.recv().await.unwrap();
        if let Ev::Projects(p) = &e {
            let ids: Vec<&String> = p.iter().flat_map(|p| p.containers.iter().map(|c| &c.id)).collect();
            assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len(), "duplicate container");
        }
        if f(&e) { return; }
    } }).await.unwrap_or_else(|_| panic!("timeout waiting for {what}"));
}

#[tokio::test] #[ignore]
async fn drift_nudge_and_events() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/sample-compose");
    assert!(devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap().status.success());
    let nudge = Arc::new(tokio::sync::Notify::new());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let opts = WatchOptions { drift_interval: Duration::from_millis(800), nudge: nudge.clone(), ..Default::default() };
    let w = tokio::spawn(engine::watch_full(S(tx), opts, engine::socket));
    until(&mut rx, "connected", |e| matches!(e, Ev::Conn(Connection::Connected { .. }))).await;
    until(&mut rx, "connect resync", |e| matches!(e, Ev::Resync(Resync { source: Source::Connect, .. }))).await;
    until(&mut rx, "drift check", |e| matches!(e, Ev::Resync(Resync { source: Source::DriftCheck, changed: false, drift: false }))).await;
    nudge.notify_one();
    until(&mut rx, "nudge", |e| matches!(e, Ev::Resync(Resync { source: Source::Nudge, .. }))).await;
    assert!(devdock_docker::compose(&bin, &dir, &["stop"]).unwrap().status.success());
    until(&mut rx, "stopped", |e| matches!(e, Ev::Projects(p) if p.iter().any(|p| p.name == "sample-compose" && p.running() == 0))).await;
    assert!(devdock_docker::compose(&bin, &dir, &["start"]).unwrap().status.success());
    until(&mut rx, "running", |e| matches!(e, Ev::Projects(p) if p.iter().any(|p| p.name == "sample-compose" && p.running() == 1))).await;
    w.abort();
}
