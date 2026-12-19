//! cargo test -p devdock-docker --test stats_live -- --include-ignored --nocapture
use devdock_docker::stats;
use std::{fs, time::Duration};

/// A container that burns one core and holds ~64 MiB: stats must show both.
#[tokio::test] #[ignore]
async fn busy_container_shows_cpu_and_memory() {
    let dir = std::env::temp_dir().join(format!("devdock-stats-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("compose.yaml"), "services:\n  burn:\n    image: busybox:1.36\n    init: true\n    command: [\"sh\", \"-c\", \"head -c 67108864 /dev/zero | tr '\\\\0' x > /dev/shm/fill; while :; do :; done\"]\n").unwrap();
    let sock = devdock_docker::engine::socket().unwrap();
    devdock_docker::engine::compose_up(&sock, &dir).await.unwrap();
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    tokio::time::sleep(Duration::from_secs(3)).await;

    let d = devdock_docker::connect(&sock).await.unwrap();
    let t = std::time::Instant::now();
    let all = stats::sample(&d).await.unwrap();
    println!("sampled {} containers in {:?}", all.len(), t.elapsed());
    let id = devdock_docker::engine::list_projects(&d).await.unwrap().into_iter()
        .find(|p| p.name == name).unwrap().containers[0].id.clone();
    let u = all[&id];
    println!("burn: cpu {:.1}% mem {:.1} MiB / limit {:.0} MiB", u.cpu_percent, u.memory_bytes as f64 / 1048576.0, u.memory_limit_bytes as f64 / 1048576.0);
    devdock_docker::engine::compose_down(&sock, &name).await.unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(u.cpu_percent > 50.0, "cpu {}", u.cpu_percent);
    assert!(u.memory_bytes > 60 * 1024 * 1024, "mem {}", u.memory_bytes);
    assert!(u.memory_limit_bytes >= u.memory_bytes);
}
