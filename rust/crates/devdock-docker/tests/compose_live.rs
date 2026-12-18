//! Compose up/down from a file or folder.
//! Unit part runs everywhere; the live part needs Docker:
//! cargo test -p devdock-docker --test compose_live -- --include-ignored --nocapture
use devdock_docker::engine::{self, EngineError};
use std::{fs, path::PathBuf};

fn temp_project(name: &str, file: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("devdock-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(file), body).unwrap();
    dir
}

const SPEC: &str = "services:\n  app:\n    image: busybox:1.36\n    command: [\"sh\", \"-c\", \"trap exit TERM; while true; do echo up-$$GREETING; sleep 1; done\"]\n    environment:\n      GREETING: ${GREETING:-none}\n  side:\n    image: busybox:1.36\n    command: [\"sleep\", \"3600\"]\n    init: true\n";

#[test]
fn resolves_file_and_folder() {
    let d = temp_project("resolve", "docker-compose.yml", SPEC);
    assert_eq!(engine::resolve_compose_file(&d).unwrap(), d.join("docker-compose.yml"));
    assert_eq!(engine::resolve_compose_file(&d.join("docker-compose.yml")).unwrap(), d.join("docker-compose.yml"));
    // compose.yaml wins over docker-compose.yml, like docker compose itself
    fs::write(d.join("compose.yaml"), SPEC).unwrap();
    assert_eq!(engine::resolve_compose_file(&d).unwrap(), d.join("compose.yaml"));
    let empty = temp_project("empty", "README", "");
    assert!(matches!(engine::resolve_compose_file(&empty), Err(EngineError::NoComposeFile(_))));
}

#[test]
fn compose_errors_drop_progress_lines() {
    let raw = " Network p_default Creating \n Network p_default Created \n Container p-web-1 Creating \nError response from daemon: Conflict. The container name \"/p-web-1\" is already in use\n";
    assert_eq!(engine::compose_error_text(raw), "Error response from daemon: Conflict. The container name \"/p-web-1\" is already in use");
    assert_eq!(engine::compose_error_text("  \n"), "");
}

#[tokio::test] #[ignore]
async fn inspect_up_down() {
    let sock = engine::socket().unwrap();
    let dir = temp_project("updown", "compose.yaml", SPEC);
    fs::write(dir.join(".env"), "GREETING=from-dotenv\n").unwrap();
    let name = dir.file_name().unwrap().to_string_lossy().to_string();

    let info = engine::inspect_compose_file(&sock, &dir).await.unwrap();
    println!("inspect: {info:?}");
    assert_eq!(info.name, name);
    assert_eq!(info.services, ["app", "side"]);

    let t = std::time::Instant::now();
    engine::compose_up(&sock, &dir).await.unwrap();
    println!("up took {:?}", t.elapsed());
    let d = devdock_docker::connect(&sock).await.unwrap();
    let p = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == name).expect("project listed");
    assert_eq!(p.running(), 2);
    assert_eq!(p.working_dir.as_deref(), Some(dir.canonicalize().unwrap().to_str().unwrap()));
    // .env in the project folder was picked up (proves up runs in the file's directory)
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let app = p.containers.iter().find(|c| c.service == "app").unwrap();
    let line = futures_util::StreamExt::next(&mut Box::pin(engine::follow_logs(&d, &app.id, 1))).await.unwrap().unwrap();
    println!("log: {line:?}");
    assert!(line.contains("up-from-dotenv"), "{line}");

    let t = std::time::Instant::now();
    engine::compose_down(&sock, &name).await.unwrap();
    println!("down took {:?}", t.elapsed());
    assert!(!engine::list_projects(&d).await.unwrap().iter().any(|p| p.name == name));
    assert!(matches!(engine::compose_down(&sock, &name).await, Err(EngineError::UnknownProject(_))));

    // invalid file: compose config fails with its own message
    let bad = temp_project("bad", "compose.yaml", "services:\n  x:\n    image: [not, a, string]\n");
    match engine::inspect_compose_file(&sock, &bad).await {
        Err(EngineError::Compose { stderr, .. }) => println!("bad file -> {}", stderr.trim()),
        r => panic!("expected Compose error, got {r:?}"),
    }
    let _ = fs::remove_dir_all(&dir);
}
