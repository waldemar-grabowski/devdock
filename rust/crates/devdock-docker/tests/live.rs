//! Live test, needs a Docker runtime: cargo test -p devdock-docker -- --ignored --nocapture
use bollard::query_parameters::{EventsOptions, LogsOptionsBuilder};
use futures_util::StreamExt;
use std::path::Path;

#[tokio::test] #[ignore]
async fn live() {
    let sock = devdock_docker::discover_socket().expect("socket");
    println!("socket: {sock:?}");
    let d = devdock_docker::connect(&sock).await.unwrap();
    println!("ping: {:?}", d.ping().await.unwrap());
    let bin = devdock_docker::resolve_docker_bin().expect("docker bin");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/sample-compose");
    let out = devdock_docker::compose(&bin, &dir, &["config", "--format", "json"]).unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let up = devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap();
    assert!(up.status.success(), "{}", String::from_utf8_lossy(&up.stderr));
    let m = devdock_docker::containers_by_project(&d).await.unwrap();
    println!("projects: {m:?}");
    assert!(m.contains_key("sample-compose"));
    let mut ev = d.events(None::<EventsOptions>);
    // the event stream is lazy: it connects on first poll, so stop must run concurrently
    let (b2, d2) = (bin.clone(), dir.clone());
    let stopper = tokio::task::spawn_blocking(move || { std::thread::sleep(std::time::Duration::from_secs(1)); devdock_docker::compose(&b2, &d2, &["stop"]).unwrap() });
    let first = tokio::time::timeout(std::time::Duration::from_secs(15), ev.next()).await.expect("event").unwrap().unwrap();
    assert!(stopper.await.unwrap().status.success());
    println!("event: {:?} {:?}", first.typ, first.action);
    let s = devdock_docker::compose(&bin, &dir, &["start"]).unwrap(); assert!(s.status.success());
    let name = m["sample-compose"][0].trim_start_matches('/').split(',').next().unwrap().to_string();
    let mut logs = d.logs(&name, Some(LogsOptionsBuilder::default().stdout(true).stderr(true).tail("5").build()));
    let l = logs.next().await.expect("log line").unwrap();
    println!("log: {l}");
    let _ = devdock_docker::compose(&bin, &dir, &["down"]);
}
