//! Detector against the real compose CLI on spikes/detect-compose (include, override, profile).
//! cargo test -p devdock-docker --test detect_live -- --include-ignored --nocapture
use devdock_docker::engine;
use std::path::Path;

#[tokio::test] #[ignore]
async fn detects_include_override_and_profiles() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/detect-compose").canonicalize().unwrap();
    let sock = engine::socket().unwrap();
    let f = engine::inspect_compose_file(&sock, &dir).await.unwrap();
    println!("{f:#?}");
    assert_eq!(f.name, "devdock-detect-test");
    assert_eq!(f.files.len(), 2);
    assert!(f.files[1].ends_with("compose.override.yaml"));
    assert_eq!(f.includes, vec![dir.join("sub/db.yaml").to_string_lossy().to_string()]);
    assert_eq!(f.services, vec!["db", "web"]);
    assert_eq!(f.profiles, vec!["dev"]);
    assert_eq!(f.service_details.iter().find(|s| s.name == "debug").unwrap().profiles, vec!["dev"]);

    // up starts the default services from both files, override applied, profile service not started
    engine::compose_up(&sock, &dir).await.unwrap();
    let d = devdock_docker::connect(&sock).await.unwrap();
    let p = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == "devdock-detect-test").unwrap();
    let mut svc: Vec<&str> = p.containers.iter().map(|c| c.service.as_str()).collect();
    svc.sort();
    assert_eq!(svc, vec!["db", "web"]);
    let web = p.containers.iter().find(|c| c.service == "web").unwrap();
    let env = d.inspect_container(&web.id, None::<bollard::query_parameters::InspectContainerOptions>).await.unwrap().config.unwrap().env.unwrap();
    assert!(env.iter().any(|e| e == "FROM_OVERRIDE=1"));
    engine::compose_down(&sock, "devdock-detect-test").await.unwrap();
}
