//! Disk usage against a real runtime (read-only). Brings the ports test project up for a known volume-less
//! project with an image, then down. cargo test -p devdock-docker --test disk_live -- --include-ignored --nocapture
use devdock_docker::{disk, engine};
use std::path::Path;

#[tokio::test] #[ignore]
async fn report_includes_test_project() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/ports-compose");
    assert!(devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap().status.success());
    let d = devdock_docker::connect(&engine::socket().unwrap()).await.unwrap();
    let t = std::time::Instant::now();
    let r = disk::disk_report(&d).await.unwrap();
    println!("df in {:?}: {} projects, images {} B, volumes {} B, build cache {} B", t.elapsed(), r.projects.len(),
        r.images_total_bytes, r.volumes_total_bytes, r.build_cache_bytes);
    for p in &r.projects { println!("  {} total {} (rw {}, images {} excl, volumes {})", p.project, p.total_bytes(), p.containers_bytes, p.images_exclusive_bytes, p.volumes_bytes); }
    let p = r.projects.iter().find(|p| p.project == "devdock-ports-test").expect("test project listed");
    assert!(p.images.iter().any(|i| i.tag == "busybox:1.36" && i.bytes > 0));
    assert!(r.images_total_bytes > 0);
    assert!(devdock_docker::compose(&bin, &dir, &["down"]).unwrap().status.success());
}
