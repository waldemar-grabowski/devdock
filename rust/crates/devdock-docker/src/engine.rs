//! M1 engine: compose projects from container labels, a watcher that resyncs on
//! every reconnect, project start/stop through the compose CLI, and log following.
use crate::{connect, discover_socket, resolve_docker_bin};
use bollard::{
    Docker,
    query_parameters::{EventsOptionsBuilder, ListContainersOptionsBuilder, LogsOptionsBuilder},
};
use futures_util::{Stream, StreamExt};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const PROJECT_LABEL: &str = "com.docker.compose.project";
const SERVICE_LABEL: &str = "com.docker.compose.service";
const WORKDIR_LABEL: &str = "com.docker.compose.project.working_dir";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub service: String,
    pub state: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub working_dir: Option<String>,
    pub containers: Vec<Container>,
}

impl Project {
    pub fn running(&self) -> usize { self.containers.iter().filter(|c| c.state == "running").count() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    Connected { socket: String, api_version: String },
    Disconnected { reason: String, retry_in_ms: u64 },
}

/// Receives watcher output. Called from a runtime thread.
pub trait WatchSink: Send + Sync + 'static {
    fn connection(&self, state: Connection);
    fn projects(&self, projects: Vec<Project>);
}

#[derive(Debug)]
pub enum EngineError {
    NoSocket,
    NoDockerBinary,
    Docker(bollard::errors::Error),
    Compose { code: Option<i32>, stderr: String },
    Io(std::io::Error),
    UnknownProject(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSocket => write!(f, "no Docker socket found (Docker Desktop, OrbStack, Colima or DOCKER_HOST)"),
            Self::NoDockerBinary => write!(f, "docker CLI not found"),
            Self::Docker(e) => write!(f, "docker: {e}"),
            Self::Compose { code, stderr } => write!(f, "docker compose failed ({code:?}): {}", stderr.trim()),
            Self::Io(e) => write!(f, "io: {e}"),
            Self::UnknownProject(p) => write!(f, "no compose project named '{p}' on this Docker runtime"),
        }
    }
}
impl std::error::Error for EngineError {}
impl From<bollard::errors::Error> for EngineError { fn from(e: bollard::errors::Error) -> Self { Self::Docker(e) } }

/// All compose projects, sorted by name; containers sorted by service then name.
pub async fn list_projects(d: &Docker) -> Result<Vec<Project>, EngineError> {
    let filters: HashMap<&str, Vec<&str>> = HashMap::from([("label", vec![PROJECT_LABEL])]);
    let opts = ListContainersOptionsBuilder::default().all(true).filters(&filters).build();
    let mut by: BTreeMap<String, Project> = BTreeMap::new();
    for c in d.list_containers(Some(opts)).await? {
        let labels = c.labels.unwrap_or_default();
        let Some(pname) = labels.get(PROJECT_LABEL) else { continue };
        let p = by.entry(pname.clone()).or_insert_with(|| Project {
            name: pname.clone(), working_dir: labels.get(WORKDIR_LABEL).cloned(), containers: vec![],
        });
        p.containers.push(Container {
            id: c.id.unwrap_or_default(),
            name: c.names.unwrap_or_default().first().map(|n| n.trim_start_matches('/').to_string()).unwrap_or_default(),
            service: labels.get(SERVICE_LABEL).cloned().unwrap_or_default(),
            state: c.state.map(|s| s.to_string()).unwrap_or_default(),
            status: c.status.unwrap_or_default(),
        });
    }
    let mut v: Vec<Project> = by.into_values().collect();
    for p in &mut v { p.containers.sort_by(|a, b| (&a.service, &a.name).cmp(&(&b.service, &b.name))); }
    Ok(v)
}

#[derive(Debug, Clone, Copy)]
pub enum ProjectAction { Start, Stop, Restart }

/// `docker --host unix://<sock> compose -p <name> <action>`. The host is passed explicitly
/// so the CLI talks to the same daemon as the API client, whatever `docker context` is active (D-001 finding 4).
/// Fails with `UnknownProject` if no container carries the project label, because
/// `docker compose -p <unknown> stop` exits 0 and would hide the mistake.
pub async fn project_action(sock: &Path, project: &str, action: ProjectAction) -> Result<(), EngineError> {
    let d = connect(sock).await?;
    if !list_projects(&d).await?.iter().any(|p| p.name == project) {
        return Err(EngineError::UnknownProject(project.to_string()));
    }
    let bin = resolve_docker_bin().ok_or(EngineError::NoDockerBinary)?;
    let verb = match action { ProjectAction::Start => "start", ProjectAction::Stop => "stop", ProjectAction::Restart => "restart" };
    let out = tokio::process::Command::new(bin)
        .arg("--host").arg(format!("unix://{}", sock.display()))
        .args(["compose", "-p", project, verb])
        .env_clear().env("HOME", std::env::var("HOME").unwrap_or_default())
        .kill_on_drop(true)
        .output().await.map_err(EngineError::Io)?;
    if out.status.success() { Ok(()) } else {
        Err(EngineError::Compose { code: out.status.code(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() })
    }
}

/// Log lines (stdout and stderr) of one container, following.
pub fn follow_logs(d: &Docker, container: &str, tail: u32) -> impl Stream<Item = Result<String, EngineError>> + use<> {
    let opts = LogsOptionsBuilder::default().stdout(true).stderr(true).follow(true).tail(&tail.to_string()).build();
    d.logs(container, Some(opts)).map(|r| r.map(|l| l.to_string()).map_err(EngineError::from))
}

pub fn socket() -> Result<PathBuf, EngineError> { discover_socket().ok_or(EngineError::NoSocket) }

pub fn backoff(attempt: u32) -> Duration { Duration::from_millis((500u64 << attempt.min(4)).min(8_000)) }

/// Runs until the future is dropped. Every (re)connect: negotiate, take `since`, full list, then
/// events from `since` (so nothing between list and the lazy event subscription is lost, D-001 finding 2).
/// Container events are coalesced for `debounce` and trigger a full relist.
pub async fn watch(sink: impl WatchSink, debounce: Duration) { watch_with(sink, debounce, socket).await }

/// `watch` with a custom socket locator (tests, or a user-pinned runtime).
pub async fn watch_with(sink: impl WatchSink, debounce: Duration, locate: impl Fn() -> Result<PathBuf, EngineError>) {
    let mut attempt = 0u32;
    loop {
        sink.connection(Connection::Connecting);
        let reason = match watch_once(&sink, debounce, &mut attempt, &locate).await { Ok(()) => "event stream ended".to_string(), Err(e) => e.to_string() };
        let wait = backoff(attempt);
        attempt = attempt.saturating_add(1);
        sink.connection(Connection::Disconnected { reason, retry_in_ms: wait.as_millis() as u64 });
        tokio::time::sleep(wait).await;
    }
}

async fn watch_once(sink: &impl WatchSink, debounce: Duration, attempt: &mut u32, locate: &impl Fn() -> Result<PathBuf, EngineError>) -> Result<(), EngineError> {
    let sock = locate()?;
    let d = connect(&sock).await?;
    let api = d.client_version().to_string();
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().saturating_sub(1);
    let filters: HashMap<&str, Vec<&str>> = HashMap::from([("type", vec!["container"]), ("label", vec![PROJECT_LABEL])]);
    let mut events = d.events(Some(EventsOptionsBuilder::default().since(&since.to_string()).filters(&filters).build()));
    let mut last = list_projects(&d).await?;
    sink.connection(Connection::Connected { socket: sock.display().to_string(), api_version: api });
    *attempt = 0;
    sink.projects(last.clone());
    loop {
        match events.next().await {
            None => return Ok(()),
            Some(Err(e)) => return Err(e.into()),
            Some(Ok(_)) => {
                // coalesce bursts (compose up/down emits many events)
                let deadline = tokio::time::sleep(debounce);
                tokio::pin!(deadline);
                loop {
                    tokio::select! {
                        _ = &mut deadline => break,
                        e = events.next() => match e { None => return Ok(()), Some(Err(e)) => return Err(e.into()), Some(Ok(_)) => {} },
                    }
                }
                let now = list_projects(&d).await?;
                if now != last { last = now.clone(); sink.projects(now); }
            }
        }
    }
}
