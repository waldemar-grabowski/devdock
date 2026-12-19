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
const CONFIG_FILES_LABEL: &str = "com.docker.compose.project.config_files";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub service: String,
    pub state: String,
    pub status: String,
    /// Published host ports (unpublished container ports are left out).
    pub ports: Vec<crate::ports::PortBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub working_dir: Option<String>,
    /// Compose files the project was started with (label set by compose; includes are not listed).
    pub config_files: Vec<String>,
    /// F5: why the project's compose files can't be used (a file was deleted), None when fine.
    pub broken: Option<String>,
    pub containers: Vec<Container>,
}

impl Project {
    pub fn running(&self) -> usize { self.containers.iter().filter(|c| c.state == "running").count() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    Connected { socket: String, api_version: String },
    Disconnected { reason: String, retry_in_ms: u64, kind: FailureKind },
}

/// What kind of failure, so the UI can show the right state (DD-036).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// F1: no Docker socket anywhere (not installed or not started).
    NoRuntime,
    /// F3: the socket exists but this user may not open it.
    PermissionDenied,
    /// F2: the runtime stopped or does not answer.
    Unreachable,
    /// F4: `docker compose` missing or too old.
    ComposeUnavailable,
    /// F5: a project's compose files are missing or invalid.
    ProjectBroken,
    Other,
}

/// Receives watcher output. Called from a runtime thread.
pub trait WatchSink: Send + Sync + 'static {
    fn connection(&self, state: Connection);
    fn projects(&self, projects: Vec<Project>);
    /// After every relist, whether or not it changed anything.
    fn resynced(&self, _r: crate::reconcile::Resync) {}
}

#[derive(Debug)]
pub enum EngineError {
    NoSocket,
    NoDockerBinary,
    Docker(bollard::errors::Error),
    Compose { code: Option<i32>, stderr: String },
    Io(std::io::Error),
    UnknownProject(String),
    NoComposeFile(String),
    UnknownContainer(String),
    PermissionDenied(String),
    Unreachable(String),
    ComposeUnavailable(String),
}

impl EngineError {
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::NoSocket => FailureKind::NoRuntime,
            Self::PermissionDenied(_) => FailureKind::PermissionDenied,
            Self::Unreachable(_) | Self::Docker(_) => FailureKind::Unreachable,
            Self::NoDockerBinary | Self::ComposeUnavailable(_) => FailureKind::ComposeUnavailable,
            Self::NoComposeFile(_) => FailureKind::ProjectBroken,
            Self::Compose { stderr, .. } if is_invalid_project(stderr) => FailureKind::ProjectBroken,
            _ => FailureKind::Other,
        }
    }
}

/// compose's wording for a file that does not parse or validate.
fn is_invalid_project(stderr: &str) -> bool {
    ["yaml:", "validating", "invalid", "no such file", "not found", "additional properties", "is not allowed", "unsupported"]
        .iter().any(|w| stderr.to_lowercase().contains(w))
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSocket => write!(f, "no Docker socket found (Docker Desktop, OrbStack, Colima or DOCKER_HOST)"),
            Self::NoDockerBinary => write!(f, "docker CLI not found"),
            Self::Docker(e) => {
                let t = e.to_string();
                if t.contains("hyper") || t.contains("SendRequest") || t.contains("connection") || t.contains("broken pipe") {
                    write!(f, "lost the connection to the container runtime (it stopped or restarted)")
                } else { write!(f, "docker: {t}") }
            }
            Self::Compose { code, stderr } => {
                let msg = compose_error_text(stderr);
                match code { Some(c) => write!(f, "docker compose failed (exit {c}): {msg}"), None => write!(f, "docker compose failed: {msg}") }
            }
            Self::Io(e) => write!(f, "io: {e}"),
            Self::UnknownContainer(c) => write!(f, "no compose container with id {c}"),
            Self::NoComposeFile(p) => write!(f, "no compose file at {p} (looked for {})", COMPOSE_FILE_NAMES.join(", ")),
            Self::UnknownProject(p) => write!(f, "no compose project named '{p}' on this Docker runtime"),
            Self::PermissionDenied(p) => write!(f, "permission denied opening the Docker socket at {p}. Check that your user may use it (for /var/run/docker.sock, enable it in Docker Desktop > Settings > Advanced)"),
            Self::Unreachable(m) => write!(f, "the container runtime is not reachable: {m}"),
            Self::ComposeUnavailable(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for EngineError {}

/// Drops compose's progress lines (" Network x Creating", " Container y Started") from stderr,
/// keeping the actual error. Falls back to the whole text if nothing else is left.
pub fn compose_error_text(stderr: &str) -> String {
    const PROGRESS: [&str; 4] = ["Network ", "Container ", "Volume ", "Image "];
    let kept: Vec<&str> = stderr.lines().map(str::trim)
        .filter(|l| !l.is_empty() && !PROGRESS.iter().any(|p| l.starts_with(p)))
        .collect();
    if kept.is_empty() { stderr.trim().to_string() } else { kept.join("\n") }
}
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
            name: pname.clone(), working_dir: labels.get(WORKDIR_LABEL).cloned(),
            config_files: labels.get(CONFIG_FILES_LABEL).map(|f| f.split(',').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default(),
            containers: vec![], broken: None,
        });
        p.containers.push(Container {
            id: c.id.unwrap_or_default(),
            name: c.names.unwrap_or_default().first().map(|n| n.trim_start_matches('/').to_string()).unwrap_or_default(),
            service: labels.get(SERVICE_LABEL).cloned().unwrap_or_default(),
            state: c.state.map(|s| s.to_string()).unwrap_or_default(),
            status: c.status.unwrap_or_default(),
            ports: crate::ports::bindings(c.ports.as_deref().unwrap_or_default()),
        });
    }
    let mut v: Vec<Project> = by.into_values().collect();
    for p in &mut v { p.broken = broken_reason(&p.config_files); }
    for p in &mut v { p.containers.sort_by(|a, b| (&a.service, &a.name).cmp(&(&b.service, &b.name))); }
    Ok(v)
}

#[derive(Debug, Clone, Copy)]
pub enum ProjectAction { Start, Stop, Restart }

/// Directories searched for the docker CLI and its credential helpers
/// (`docker-credential-desktop`, `-osxkeychain`), which `compose up` needs to pull images.
const CLI_PATH: &str = "/usr/local/bin:/opt/homebrew/bin:/Applications/Docker.app/Contents/Resources/bin:/usr/bin:/bin";

/// `docker --host unix://<sock> compose <args>`: argv only, minimal env. The host is passed explicitly
/// so the CLI talks to the same daemon as the API client, whatever `docker context` is active (D-001 finding 4).
pub(crate) async fn compose_cli(sock: &Path, dir: Option<&Path>, args: &[&str]) -> Result<std::process::Output, EngineError> {
    let bin = resolve_docker_bin().ok_or(EngineError::NoDockerBinary)?;
    let mut cmd = crate::runner::Cmd::new(bin).arg("--host").arg(format!("unix://{}", sock.display())).arg("compose").args(args)
        .home().env("PATH", CLI_PATH);
    if let Some(d) = dir { cmd = cmd.cwd(d); }
    let out = cmd.output().await.map_err(EngineError::Io)?;
    if out.status.success() { Ok(out) } else {
        Err(EngineError::Compose { code: out.status.code(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() })
    }
}

async fn require_project(sock: &Path, project: &str) -> Result<(), EngineError> {
    let d = connect(sock).await?;
    if list_projects(&d).await?.iter().any(|p| p.name == project) { Ok(()) } else { Err(EngineError::UnknownProject(project.to_string())) }
}

/// `compose -p <name> start|stop|restart`. Fails with `UnknownProject` if no container carries the
/// project label, because `docker compose -p <unknown> stop` exits 0 and would hide the mistake.
pub async fn project_action(sock: &Path, project: &str, action: ProjectAction) -> Result<(), EngineError> {
    require_project(sock, project).await?;
    let verb = match action { ProjectAction::Start => "start", ProjectAction::Stop => "stop", ProjectAction::Restart => "restart" };
    compose_cli(sock, None, &["-p", project, verb]).await.map(|_| ())
}

/// F5: a project whose compose files are gone can't be started, recreated or brought down by file.
pub fn broken_reason(config_files: &[String]) -> Option<String> {
    let missing: Vec<&str> = config_files.iter().map(String::as_str).filter(|f| !Path::new(f).exists()).collect();
    (!missing.is_empty()).then(|| format!("compose file missing: {}", missing.join(", ")))
}

/// Oldest `docker compose` DevDock supports (`include`, `config --format json`, `--profile '*'`).
pub const MIN_COMPOSE: (u32, u32, u32) = (2, 20, 0);

/// F4: checks `docker compose version --short` output ("2.40.3", "v5.7.1", "2.20.0-desktop.1").
pub fn check_compose_version(out: &str) -> Result<String, EngineError> {
    let v = out.trim().trim_start_matches('v');
    let nums: Vec<u32> = v.split(|c: char| !c.is_ascii_digit()).take(3).map(|n| n.parse().unwrap_or(0)).collect();
    let got = (nums.first().copied().unwrap_or(0), nums.get(1).copied().unwrap_or(0), nums.get(2).copied().unwrap_or(0));
    if v.is_empty() || got.0 == 0 {
        return Err(EngineError::ComposeUnavailable("docker compose is not installed (the Compose v2 plugin is needed); compose features are disabled".into()));
    }
    if got < MIN_COMPOSE {
        return Err(EngineError::ComposeUnavailable(format!("docker compose {v} is too old; DevDock needs {}.{}.{} or newer. Compose features are disabled until it is updated",
            MIN_COMPOSE.0, MIN_COMPOSE.1, MIN_COMPOSE.2)));
    }
    Ok(v.to_string())
}

/// F4: is a usable `docker compose` there? Ok(version) or the reason compose features are off.
pub async fn compose_support() -> Result<String, EngineError> { compose_support_with(resolve_docker_bin()).await }

pub async fn compose_support_with(bin: Option<PathBuf>) -> Result<String, EngineError> {
    let bin = bin.ok_or_else(|| EngineError::ComposeUnavailable("the docker command line tool was not found; compose features are disabled".into()))?;
    let out = crate::runner::Cmd::new(bin).args(["compose", "version", "--short"]).home().env("PATH", CLI_PATH)
        .timeout(Duration::from_secs(10)).output().await.map_err(EngineError::Io)?;
    check_compose_version(if out.status.success() { std::str::from_utf8(&out.stdout).unwrap_or("") } else { "" })
}

/// File names `docker compose` looks for, in its own order of preference.
pub const COMPOSE_FILE_NAMES: [&str; 4] = ["compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml"];

/// A compose file path, or a directory containing one.
pub fn resolve_compose_file(path: &Path) -> Result<PathBuf, EngineError> {
    if path.is_file() { return Ok(path.to_path_buf()); }
    if path.is_dir() {
        if let Some(f) = COMPOSE_FILE_NAMES.iter().map(|n| path.join(n)).find(|p| p.is_file()) { return Ok(f); }
    }
    Err(EngineError::NoComposeFile(path.display().to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeFile {
    /// Absolute path of the main compose file.
    pub path: String,
    /// Project name as compose resolves it (`name:` or the directory name).
    pub name: String,
    /// Services `up` starts (no profile), sorted.
    pub services: Vec<String>,
    /// Every file passed to compose, in order: the main file, then the override if there is one.
    pub files: Vec<String>,
    /// Files pulled in with `include:` (best effort, from the files' own text), absolute.
    pub includes: Vec<String>,
    /// All profiles any service declares, sorted.
    pub profiles: Vec<String>,
    /// Every service, including those only in a profile.
    pub service_details: Vec<crate::detect::Service>,
}

/// Validates the project with `compose config` (interpolation, `.env`, include, overrides, all profiles)
/// and reads its name, services and profiles. A folder or a default-named file also loads the override.
pub async fn inspect_compose_file(sock: &Path, path: &Path) -> Result<ComposeFile, EngineError> {
    let files = crate::detect::files_for(path)?;
    crate::detect::inspect(sock, &files).await
}

/// `compose -f <file> [-f <override>] up -d` in the main file's directory (so `.env` and relative
/// paths resolve). Starts the default services (no profiles). Returns the project.
pub async fn compose_up(sock: &Path, path: &Path) -> Result<ComposeFile, EngineError> {
    let info = inspect_compose_file(sock, path).await?;
    let dir = Path::new(&info.path).parent().unwrap_or(Path::new("/")).to_path_buf();
    let mut args: Vec<&str> = info.files.iter().flat_map(|f| ["-f", f.as_str()]).collect();
    args.extend(["up", "-d", "--remove-orphans"]);
    compose_cli(sock, Some(&dir), &args).await?;
    Ok(info)
}

/// `compose -p <name> down`: removes the project's containers and networks (volumes are kept).
pub async fn compose_down(sock: &Path, project: &str) -> Result<(), EngineError> {
    require_project(sock, project).await?;
    compose_cli(sock, None, &["-p", project, "down"]).await.map(|_| ())
}

/// Seconds a stopping container gets after SIGTERM before SIGKILL (compose's default).
pub const STOP_GRACE_SECS: i32 = 10;

/// Start, stop (10 s grace, like compose) or restart one container through the API.
/// Fails with `UnknownContainer` for an id that no compose container has.
pub async fn container_action(d: &Docker, id: &str, action: ProjectAction) -> Result<(), EngineError> {
    use bollard::query_parameters::{RestartContainerOptionsBuilder, StopContainerOptionsBuilder};
    if !list_projects(d).await?.iter().flat_map(|p| &p.containers).any(|c| c.id == id) {
        return Err(EngineError::UnknownContainer(id.to_string()));
    }
    // The client's default timeout (10 s) is shorter than a stop that waits out the 10 s grace
    // period for a container that ignores SIGTERM, so give stop/restart room.
    let d = &d.clone().with_timeout(Duration::from_secs(STOP_GRACE_SECS as u64 + 30));
    match action {
        ProjectAction::Start => d.start_container(id, None::<bollard::query_parameters::StartContainerOptions>).await.map(|_| ())?,
        ProjectAction::Stop => d.stop_container(id, Some(StopContainerOptionsBuilder::default().t(STOP_GRACE_SECS).build())).await.map(|_| ())?,
        ProjectAction::Restart => d.restart_container(id, Some(RestartContainerOptionsBuilder::default().t(STOP_GRACE_SECS).build())).await.map(|_| ())?,
    }
    Ok(())
}

/// Single-quotes `s` for a POSIX shell: the result is always exactly one literal word.
pub fn shell_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }

/// Shell command line that opens an interactive shell in a container, for a terminal to run.
/// Uses the same socket as the engine and prefers bash, falling back to sh.
pub fn shell_command(sock: &Path, container_id: &str) -> Result<String, EngineError> {
    let bin = resolve_docker_bin().ok_or(EngineError::NoDockerBinary)?;
    let q = shell_quote;
    // security-allow: `sh -c` runs inside the container, as docker exec argv, in a Terminal the user opened
    Ok(format!("{} --host {} exec -it {} sh -c {}",
        q(&bin.display().to_string()), q(&format!("unix://{}", sock.display())), q(container_id),
        q("command -v bash >/dev/null 2>&1 && exec bash || exec sh")))
}

/// Log lines (stdout and stderr) of one container, following.
pub fn follow_logs(d: &Docker, container: &str, tail: u32) -> impl Stream<Item = Result<String, EngineError>> + use<> {
    let opts = LogsOptionsBuilder::default().stdout(true).stderr(true).follow(true).tail(&tail.to_string()).build();
    d.logs(container, Some(opts)).map(|r| r.map(|l| l.to_string()).map_err(EngineError::from))
}

/// Splits log chunks into lines. A chunk can hold several lines or end mid-line; `pending`
/// carries the unfinished tail to the next chunk.
pub fn split_lines(pending: &mut String, chunk: &str, out: &mut Vec<String>) {
    pending.push_str(chunk);
    while let Some(i) = pending.find('\n') {
        let mut line: String = pending.drain(..=i).collect();
        line.pop();
        if line.ends_with('\r') { line.pop(); }
        out.push(line);
    }
}

/// Where a log stream got to: the last line's timestamp (docker's fixed-width RFC 3339 with
/// nanoseconds, so string order is time order) and how many lines carried exactly that timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogPosition { pub ts: String, pub same_ts: u32 }

/// Unix seconds (with fraction) of "2026-12-19T00:46:59.123456789Z", for the API's `since`.
pub fn rfc3339_to_unix(ts: &str) -> Option<f64> {
    let (date, time) = ts.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let (hms, frac) = time.split_once('.').unwrap_or((time, "0"));
    let mut t = hms.split(':').map(|x| x.parse::<i64>());
    let (h, mi, se) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    // Out-of-range fields would overflow the arithmetic below (found by DD-082 fuzzing).
    if !(0..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&day)
        || !(0..=23).contains(&h) || !(0..=59).contains(&mi) || !(0..=60).contains(&se) { return None; }
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let f: f64 = format!("0.{frac}").parse().ok()?;
    Some((days * 86400 + h * 3600 + mi * 60 + se) as f64 + f)
}

/// Splits "TIMESTAMP line" as docker sends it with `timestamps=true`.
pub fn split_timestamp(line: &str) -> (&str, &str) {
    match line.split_once(' ') { Some((ts, rest)) if ts.len() >= 20 && ts.as_bytes()[4] == b'-' => (ts, rest), _ => ("", line) }
}

/// Follows logs and hands them over in batches (DD-078): one callback per `max_lines` lines or
/// per `max_delay`, whichever comes first, instead of one per line. Returns when the stream ends.
pub async fn follow_log_batches(d: &Docker, container: &str, tail: u32, max_lines: usize, max_delay: Duration,
                                mut emit: impl FnMut(Vec<String>)) -> Result<(), EngineError> {
    follow_log_from(d, container, tail, None, max_lines, max_delay, |b, _| emit(b)).await
}

/// `follow_log_batches` that can resume (F6): with `resume` it asks docker for lines since that
/// timestamp and drops everything up to and including the position, so a reconnect neither loses
/// nor repeats lines. `emit` also gets the position after each batch.
pub async fn follow_log_from(d: &Docker, container: &str, tail: u32, resume: Option<LogPosition>, max_lines: usize, max_delay: Duration,
                             mut emit: impl FnMut(Vec<String>, &LogPosition)) -> Result<(), EngineError> {
    let mut b = LogsOptionsBuilder::default().stdout(true).stderr(true).follow(true).timestamps(true);
    b = match resume.as_ref().and_then(|p| rfc3339_to_unix(&p.ts)) {
        // `since` has one-second granularity in practice: start a second early and filter by position
        Some(t) => b.since((t.floor() as i32).saturating_sub(1)).tail("all"),
        None => b.tail(&tail.to_string()),
    };
    let mut st = Box::pin(d.logs(container, Some(b.build())).map(|r| r.map(|l| l.to_string()).map_err(EngineError::from)));
    let mut pos = resume.clone().unwrap_or_default();
    let mut skip = resume; // lines at or before this position were already delivered
    let mut skipped_same = 0u32;
    let (mut pending, mut raw, mut batch) = (String::new(), Vec::new(), Vec::with_capacity(max_lines));
    let mut flush_at: Option<tokio::time::Instant> = None;
    let mut take = |raw: &mut Vec<String>, batch: &mut Vec<String>, pos: &mut LogPosition| {
        for l in raw.drain(..) {
            let (ts, text) = split_timestamp(&l);
            if let Some(sk) = &skip {
                if !ts.is_empty() && ts < sk.ts.as_str() { continue; }
                if ts == sk.ts && skipped_same < sk.same_ts { skipped_same += 1; continue; }
                if ts > sk.ts.as_str() { skip = None; }
            }
            if ts == pos.ts { pos.same_ts += 1 } else if !ts.is_empty() { pos.ts = ts.to_string(); pos.same_ts = 1; }
            batch.push(text.to_string());
        }
    };
    loop {
        let item = match flush_at {
            Some(at) => tokio::select! { i = st.next() => i, _ = tokio::time::sleep_until(at) => { emit(std::mem::take(&mut batch), &pos); flush_at = None; continue } },
            None => st.next().await,
        };
        match item {
            Some(Ok(chunk)) => {
                split_lines(&mut pending, &chunk, &mut raw);
                take(&mut raw, &mut batch, &mut pos);
                if batch.len() >= max_lines { emit(std::mem::take(&mut batch), &pos); flush_at = None; }
                else if !batch.is_empty() && flush_at.is_none() { flush_at = Some(tokio::time::Instant::now() + max_delay); }
            }
            Some(Err(e)) => { if !batch.is_empty() { emit(batch, &pos); } return Err(e); }
            None => {
                if !pending.is_empty() { raw.push(std::mem::take(&mut pending)); take(&mut raw, &mut batch, &mut pos); }
                if !batch.is_empty() { emit(batch, &pos); }
                return Ok(());
            }
        }
    }
}

pub fn socket() -> Result<PathBuf, EngineError> { discover_socket().ok_or(EngineError::NoSocket) }

pub fn backoff(attempt: u32) -> Duration { Duration::from_millis((500u64 << attempt.min(4)).min(8_000)) }

/// Runs until the future is dropped. Every (re)connect: negotiate, take `since`, full list, then
/// events from `since` (so nothing between list and the lazy event subscription is lost, D-001 finding 2).
/// Container events are coalesced for `debounce` and trigger a full relist. Every list goes through
/// one `Reconciler` (DD-080).
pub async fn watch(sink: impl WatchSink, debounce: Duration) { watch_with(sink, debounce, socket).await }

/// `watch` with a custom socket locator (tests, or a user-pinned runtime).
pub async fn watch_with(sink: impl WatchSink, debounce: Duration, locate: impl Fn() -> Result<PathBuf, EngineError>) {
    watch_full(sink, WatchOptions { debounce, ..Default::default() }, locate).await
}

pub struct WatchOptions {
    pub debounce: Duration,
    /// Relist this often even without events, to catch anything the event stream missed.
    pub drift_interval: Duration,
    /// Notify to relist now (wake from sleep). A relist that fails reconnects.
    pub nudge: std::sync::Arc<tokio::sync::Notify>,
}
impl Default for WatchOptions {
    fn default() -> Self { WatchOptions { debounce: Duration::from_millis(150), drift_interval: Duration::from_secs(30), nudge: Default::default() } }
}

pub async fn watch_full(sink: impl WatchSink, opts: WatchOptions, locate: impl Fn() -> Result<PathBuf, EngineError>) {
    let mut attempt = 0u32;
    let mut rec = crate::reconcile::Reconciler::default();
    loop {
        sink.connection(Connection::Connecting);
        let (reason, kind) = match watch_once(&sink, &opts, &mut rec, &mut attempt, &locate).await {
            Ok(()) => ("event stream ended".to_string(), FailureKind::Unreachable),
            Err(e) => (e.to_string(), e.kind()),
        };
        let wait = backoff(attempt);
        attempt = attempt.saturating_add(1);
        sink.connection(Connection::Disconnected { reason, retry_in_ms: wait.as_millis() as u64, kind });
        // a nudge (wake) retries right away instead of waiting out the backoff
        tokio::select! { _ = tokio::time::sleep(wait) => {}, _ = opts.nudge.notified() => {} }
    }
}

async fn watch_once(sink: &impl WatchSink, opts: &WatchOptions, rec: &mut crate::reconcile::Reconciler, attempt: &mut u32,
                    locate: &impl Fn() -> Result<PathBuf, EngineError>) -> Result<(), EngineError> {
    use crate::reconcile::Source;
    let sock = locate()?;
    let d = connect(&sock).await?;
    let api = d.client_version().to_string();
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().saturating_sub(1);
    let filters: HashMap<&str, Vec<&str>> = HashMap::from([("type", vec!["container"]), ("label", vec![PROJECT_LABEL])]);
    let mut events = d.events(Some(EventsOptionsBuilder::default().since(&since.to_string()).filters(&filters).build()));
    let first = list_projects(&d).await?;
    sink.connection(Connection::Connected { socket: sock.display().to_string(), api_version: api });
    *attempt = 0;
    let publish = |rec: &mut crate::reconcile::Reconciler, src: Source, list: Vec<Project>| {
        let (out, r) = rec.apply(src, list);
        if let Some(p) = out { sink.projects(p); }
        sink.resynced(r);
    };
    publish(rec, Source::Connect, first);
    let mut drift = tokio::time::interval_at(tokio::time::Instant::now() + opts.drift_interval, opts.drift_interval);
    drift.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let src = tokio::select! {
            e = events.next() => match e {
                None => return Ok(()),
                Some(Err(e)) => return Err(e.into()),
                Some(Ok(_)) => {
                    // coalesce bursts (compose up/down emits many events)
                    let deadline = tokio::time::sleep(opts.debounce);
                    tokio::pin!(deadline);
                    loop {
                        tokio::select! {
                            _ = &mut deadline => break,
                            e = events.next() => match e { None => return Ok(()), Some(Err(e)) => return Err(e.into()), Some(Ok(_)) => {} },
                        }
                    }
                    Source::Events
                }
            },
            _ = drift.tick() => Source::DriftCheck,
            _ = opts.nudge.notified() => Source::Nudge,
        };
        // the connection may be dead after sleep: a failed list reconnects (and resyncs)
        let list = tokio::time::timeout(Duration::from_secs(15), list_projects(&d)).await
            .map_err(|_| EngineError::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "listing containers timed out")))??;
        publish(rec, src, list);
        if src != Source::Events { drift.reset(); }
    }
}

#[cfg(test)]
mod line_tests {
    use super::split_lines;
    #[test]
    fn splits_across_chunks() {
        let (mut p, mut out) = (String::new(), vec![]);
        split_lines(&mut p, "a\nb", &mut out);
        split_lines(&mut p, "c\r\nd\n\n", &mut out);
        assert_eq!(out, vec!["a", "bc", "d", ""]);
        assert!(p.is_empty());
        split_lines(&mut p, "tail", &mut out);
        assert_eq!(p, "tail");
    }
}

#[cfg(test)]
mod ts_tests {
    use super::*;
    #[test]
    fn unix_time() {
        assert_eq!(rfc3339_to_unix("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(rfc3339_to_unix("2026-12-19T00:46:59.500000000Z"), Some(1797641219.5));
        assert_eq!(rfc3339_to_unix("2000-02-29T12:00:00Z"), Some(951825600.0));
        assert_eq!(rfc3339_to_unix("garbage"), None);
    }
    #[test]
    fn splits_timestamps() {
        assert_eq!(split_timestamp("2026-12-19T00:46:59.123456789Z hello world"), ("2026-12-19T00:46:59.123456789Z", "hello world"));
        assert_eq!(split_timestamp("plain line"), ("", "plain line"));
    }
}
