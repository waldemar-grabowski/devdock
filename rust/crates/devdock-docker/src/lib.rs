//! M0 spike S3: socket discovery, ping, compose-label listing, compose CLI via argv.
use bollard::{Docker, query_parameters::ListContainersOptionsBuilder};
use std::{collections::HashMap, path::PathBuf, process::Command};

/// Candidate sockets: DOCKER_HOST, Docker Desktop, OrbStack, Colima, default.
pub fn candidate_sockets() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(h) = std::env::var("DOCKER_HOST") { if let Some(p) = h.strip_prefix("unix://") { v.push(p.into()); } }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        v.push(home.join(".docker/run/docker.sock"));
        v.push(home.join(".orbstack/run/docker.sock"));
        v.push(home.join(".colima/default/docker.sock"));
    }
    v.push("/var/run/docker.sock".into());
    v
}

pub fn discover_socket() -> Option<PathBuf> { candidate_sockets().into_iter().find(|p| p.exists()) }

/// Connect and negotiate the API version (bollard's default can be newer than the daemon's).
/// Probes the socket first so a missing socket (F1) and a permission problem (F3) get their own
/// errors naming the path, instead of a generic transport error.
pub async fn connect(sock: &std::path::Path) -> Result<Docker, engine::EngineError> {
    use engine::EngineError;
    let path = sock.to_path_buf();
    let probe = tokio::task::spawn_blocking(move || std::os::unix::net::UnixStream::connect(&path)).await
        .map_err(|e| EngineError::Io(std::io::Error::other(e.to_string())))?;
    match probe {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Err(EngineError::PermissionDenied(sock.display().to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(EngineError::NoSocket),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Err(EngineError::Unreachable(format!("{} refused the connection (is the runtime running?)", sock.display()))),
        Err(e) => return Err(EngineError::Unreachable(format!("{}: {e}", sock.display()))),
    }
    let d = Docker::connect_with_unix(sock.to_str().unwrap_or_default(), 10, bollard::API_DEFAULT_VERSION)?;
    Ok(d.negotiate_version().await?)
}

/// Container names grouped by `com.docker.compose.project` label.
pub async fn containers_by_project(d: &Docker) -> Result<HashMap<String, Vec<String>>, bollard::errors::Error> {
    let opts = ListContainersOptionsBuilder::default().all(true).build();
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    for c in d.list_containers(Some(opts)).await? {
        if let Some(p) = c.labels.as_ref().and_then(|l| l.get("com.docker.compose.project")) {
            m.entry(p.clone()).or_default().push(c.names.unwrap_or_default().join(","));
        }
    }
    Ok(m)
}

/// Resolve the docker binary without relying on the shell PATH.
pub fn resolve_docker_bin() -> Option<PathBuf> {
    ["/usr/local/bin/docker", "/opt/homebrew/bin/docker", "/Applications/Docker.app/Contents/Resources/bin/docker", "/usr/bin/docker"]
        .iter().map(PathBuf::from).find(|p| p.exists())
}

/// Run `docker compose <args>` via argv (no shell, minimal env).
pub fn compose(bin: &std::path::Path, dir: &std::path::Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new(bin).arg("compose").args(args).current_dir(dir).env_clear()
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        // credential helpers (docker-credential-desktop) must be findable for pulls
        .env("PATH", "/usr/local/bin:/opt/homebrew/bin:/Applications/Docker.app/Contents/Resources/bin:/usr/bin:/bin").output()
}

pub mod engine;
pub mod stats;
pub mod ports;
pub mod disk;
pub mod cleanup;
pub mod executor;
pub mod detect;
pub mod workspace;
pub mod reconcile;
