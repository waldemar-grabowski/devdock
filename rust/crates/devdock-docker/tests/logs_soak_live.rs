//! DD-078 soak: 100k lines through the batched follower, in order, none lost or duplicated.
//! cargo test -p devdock-docker --test logs_soak_live -- --include-ignored --nocapture
use devdock_docker::engine;
use std::{path::Path, time::{Duration, Instant}};

#[tokio::test] #[ignore]
async fn hundred_thousand_lines_in_order() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/logs-compose");
    assert!(devdock_docker::compose(&bin, &dir, &["up", "-d", "--force-recreate"]).unwrap().status.success());
    let d = devdock_docker::connect(&engine::socket().unwrap()).await.unwrap();
    let id = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == "devdock-logs-test").unwrap().containers[0].id.clone();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (mut lines, mut batches) = (Vec::with_capacity(100_000), 0usize);
    let t = Instant::now();
    let r = tokio::time::timeout(Duration::from_secs(60), engine::follow_log_batches(&d, &id, 200_000, 1000, Duration::from_millis(50), |b| {
        batches += 1; lines.extend(b);
    }));
    // the container keeps running (sleep), so the follow never ends: stop once all lines are in
    let _ = tokio::time::timeout(Duration::from_secs(20), async { r.await }).await;
    println!("{} lines in {batches} batches, {:?}", lines.len(), t.elapsed());
    assert_eq!(lines.len(), 100_000);
    assert!(lines.iter().enumerate().all(|(i, l)| l == &(i + 1).to_string()));
    assert!(batches <= 200, "too many FFI crossings: {batches}");
    assert!(devdock_docker::compose(&bin, &dir, &["down"]).unwrap().status.success());
}
