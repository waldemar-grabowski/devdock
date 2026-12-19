//! Per-container actions and the shell command. Needs Docker and the sample project:
//! cargo test -p devdock-docker --test container_live -- --include-ignored --nocapture
use devdock_docker::engine::{self, EngineError, ProjectAction};
use std::{path::Path, time::Duration};

fn sample_up() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/sample-compose");
    // tests in this file run in parallel and both bring the project up: one may lose the race
    for _ in 0..3 {
        if devdock_docker::compose(&bin, &dir, &["up", "-d"]).unwrap().status.success() { return; }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    panic!("sample project did not come up");
}

async fn state(d: &bollard::Docker, id: &str) -> String {
    engine::list_projects(d).await.unwrap().into_iter().flat_map(|p| p.containers).find(|c| c.id == id).unwrap().state
}

#[tokio::test] #[ignore]
async fn start_stop_restart_one_container() {
    sample_up();
    let sock = engine::socket().unwrap();
    let d = devdock_docker::connect(&sock).await.unwrap();
    let p = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == "sample-compose").unwrap();
    let id = p.containers[0].id.clone();

    let t = std::time::Instant::now();
    engine::container_action(&d, &id, ProjectAction::Stop).await.unwrap();
    println!("stop {:?} -> {}", t.elapsed(), state(&d, &id).await);
    assert_eq!(state(&d, &id).await, "exited");
    engine::container_action(&d, &id, ProjectAction::Start).await.unwrap();
    assert_eq!(state(&d, &id).await, "running");
    let t = std::time::Instant::now();
    engine::container_action(&d, &id, ProjectAction::Restart).await.unwrap();
    println!("restart {:?} -> {}", t.elapsed(), state(&d, &id).await);
    assert_eq!(state(&d, &id).await, "running");

    assert!(matches!(engine::container_action(&d, "deadbeef", ProjectAction::Stop).await, Err(EngineError::UnknownContainer(_))));
}

/// Runs the generated shell command under `script` (gives it a TTY) and types into the shell.
#[tokio::test] #[ignore]
async fn shell_command_opens_a_shell() {
    sample_up();
    let sock = engine::socket().unwrap();
    let d = devdock_docker::connect(&sock).await.unwrap();
    let id = engine::list_projects(&d).await.unwrap().into_iter().find(|p| p.name == "sample-compose").unwrap().containers[0].id.clone();
    let cmd = engine::shell_command(&sock, &id).unwrap();
    println!("cmd: {cmd}");
    let mut child = std::process::Command::new("/usr/bin/script").args(["-q", "/dev/null", "/bin/sh", "-c", &cmd])
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    use std::io::Write;
    let mut stdin = child.stdin.take().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    stdin.write_all(b"echo DEVDOCK-$((40+2)) $0\nexit\n").unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    println!("shell said: {:?}", text.lines().filter(|l| l.contains("DEVDOCK-42")).collect::<Vec<_>>());
    assert!(text.contains("DEVDOCK-42 sh"), "{text}");  // busybox has no bash, so it fell back to sh
}
