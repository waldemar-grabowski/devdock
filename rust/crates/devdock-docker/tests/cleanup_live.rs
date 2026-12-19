//! Cleanup planner against a real runtime: previewing changes nothing.
//! cargo test -p devdock-docker --test cleanup_live -- --include-ignored --nocapture
use devdock_docker::{cleanup::{self, ItemKind, Options, Scope}, disk, engine};
use std::path::Path;

async fn fingerprint(d: &bollard::Docker) -> (Vec<String>, Vec<String>, Vec<String>) {
    let s = disk::snapshot(d).await.unwrap();
    let mut c: Vec<String> = s.containers.iter().map(|c| format!("{} {:?}", c.id, c.state)).collect();
    let mut i: Vec<String> = s.images.iter().map(|i| i.id.clone()).collect();
    let mut v: Vec<String> = s.volumes.iter().map(|v| v.name.clone()).collect();
    c.sort(); i.sort(); v.sort();
    (c, i, v)
}

#[tokio::test] #[ignore]
async fn preview_has_no_side_effects() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/cleanup-compose");
    assert!(devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap().status.success());
    assert!(devdock_docker::compose(&bin, &dir, &["stop"]).unwrap().status.success());
    let d = devdock_docker::connect(&engine::socket().unwrap()).await.unwrap();

    let before = fingerprint(&d).await;
    let scope = Scope::Project("devdock-cleanup-test".into());
    let opt = Options { images: true, volumes: true, build_cache: true };
    let p = cleanup::preview(&d, &scope, opt).await.unwrap();
    for i in &p.items { println!("  {:?} {} {} B ({})", i.kind, i.name, i.bytes, i.reason); }
    println!("kept: {:?}", p.kept);
    // run it several times: still nothing changes
    for _ in 0..3 { assert_eq!(cleanup::preview(&d, &scope, opt).await.unwrap().plan_id, p.plan_id); }
    assert_eq!(fingerprint(&d).await, before, "preview changed the runtime");

    assert!(p.items.iter().any(|i| i.kind == ItemKind::Container && i.name == "devdock-cleanup-test-app-1"));
    assert!(p.items.iter().any(|i| i.kind == ItemKind::Volume && i.id == "devdock-cleanup-test_data"));
    // nothing from any other project
    assert!(p.items.iter().all(|i| i.kind == ItemKind::BuildCache || i.kind == ItemKind::Image
        || i.project.as_deref() == Some("devdock-cleanup-test") || i.kind == ItemKind::Volume && i.id.starts_with("devdock-cleanup-test")));

    assert!(devdock_docker::compose(&bin, &dir, &["down", "-v"]).unwrap().status.success());
}
