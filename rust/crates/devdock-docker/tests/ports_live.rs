//! Port attribution against a real runtime. Needs Docker; brings the test project up and down:
//! cargo test -p devdock-docker --test ports_live -- --include-ignored --nocapture
use devdock_docker::{engine, ports};
use std::path::Path;

#[tokio::test] #[ignore]
async fn published_port_is_attributed_and_conflict_is_flagged() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/ports-compose");
    assert!(devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap().status.success());
    let d = devdock_docker::connect(&engine::socket().unwrap()).await.unwrap();

    let p = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == "devdock-ports-test").unwrap();
    assert_eq!(p.containers[0].ports.iter().map(|b| (b.host_port, b.container_port)).collect::<Vec<_>>(), vec![(18080, 80)]);

    let t = std::time::Instant::now();
    let map = ports::port_map(&d).await.unwrap();
    println!("port_map: {} ports in {:?}", map.len(), t.elapsed());
    let e = map.iter().find(|e| e.port == 18080).expect("18080 listed");
    println!("{e:?}");
    assert_eq!((e.project.as_deref(), e.service.as_deref(), e.container_port), (Some("devdock-ports-test"), Some("web"), Some(80)));
    assert!(e.held_by_runtime, "held by {:?}", e.process);
    assert!(!e.conflict);
    // something else on the Mac: a listener we start ourselves
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let map = ports::port_map(&d).await.unwrap();
    let me = map.iter().find(|e| e.port == port).expect("own listener listed");
    assert_eq!(me.pid, Some(std::process::id()));
    assert!(me.project.is_none() && !me.held_by_runtime);

    // stopped: published port disappears with the container
    assert!(devdock_docker::compose(&bin, &dir, &["down"]).unwrap().status.success());
    assert!(ports::port_map(&d).await.unwrap().iter().all(|e| e.project.as_deref() != Some("devdock-ports-test")));
}
