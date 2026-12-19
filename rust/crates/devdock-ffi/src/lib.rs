//! M0 spike S1 surface: one sync export, one async export, one callback
//! listener, one panicking export that must surface as `FfiError::Internal`.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("internal error: {message}")]
    Internal { message: String },
    #[error("cancelled")]
    Cancelled,
    #[error("{message}")]
    Docker { message: String },
    /// A classified failure (DD-036); `message` is ready to show.
    #[error("{message}")]
    Failure { kind: m1::FailureKindInfo, message: String },
}

impl From<devdock_docker::engine::EngineError> for FfiError {
    fn from(e: devdock_docker::engine::EngineError) -> Self {
        match e.kind() {
            devdock_docker::engine::FailureKind::Other => FfiError::Docker { message: e.to_string() },
            k => FfiError::Failure { kind: k.into(), message: e.to_string() },
        }
    }
}

#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, seq: u64);
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime"))
}

fn guard<T>(f: impl FnOnce() -> T) -> Result<T, FfiError> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|p| FfiError::Internal {
        message: p.downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into()),
    })
}

/// Cancellation handle for async exports. UniFFI's Swift side does not propagate
/// `Task` cancellation into Rust (D-001), so callers pass one of these and cancel it.
#[derive(uniffi::Object, Default)]
pub struct CancelToken {
    cancelled: std::sync::atomic::AtomicBool,
    notify: tokio::sync::Notify,
}

#[uniffi::export]
impl CancelToken {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> { Arc::new(Self::default()) }
    pub fn cancel(&self) -> Result<(), FfiError> {
        guard(|| { self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst); self.notify.notify_waiters(); })
    }
    pub fn is_cancelled(&self) -> Result<bool, FfiError> { guard(|| self.flag()) }
}

impl CancelToken {
    fn flag(&self) -> bool { self.cancelled.load(std::sync::atomic::Ordering::SeqCst) }
    pub(crate) async fn cancelled(&self) {
        let n = self.notify.notified();
        if self.flag() { return; }
        n.await
    }
}

#[derive(uniffi::Object, Default)]
pub struct DevDockEngine {
    listener: Mutex<Option<Arc<dyn EventListener>>>,
    approvals: Arc<devdock_docker::executor::Approvals>,
    store_path: Mutex<Option<std::path::PathBuf>>,
    store: tokio::sync::OnceCell<devdock_store::Store>,
    nudge: Arc<tokio::sync::Notify>,
}

impl DevDockEngine {
    /// Opens the database on first use: the path given to `set_store_path`, else
    /// `platform::data_dir()`/devdock.sqlite.
    async fn store(&self) -> Result<devdock_store::Store, FfiError> {
        let path = self.store_path.lock().unwrap().clone().unwrap_or_else(|| {
            devdock_docker::platform::data_dir().join("devdock.sqlite")
        });
        self.store.get_or_try_init(|| async move {
            runtime().spawn(devdock_store::Store::open(path)).await.map_err(|e| FfiError::Internal { message: e.to_string() })?
                .map_err(|e| FfiError::Docker { message: e.to_string() })
        }).await.cloned()
    }
}

#[uniffi::export]
impl DevDockEngine {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> { Arc::new(Self::default()) }

    pub fn version(&self) -> Result<String, FfiError> { guard(|| "0.0.0-spike".to_string()) }

    /// Async export; sleeps on the tokio runtime, then echoes.
    /// Cancelling `cancel` aborts the spawned task and returns `FfiError::Cancelled`.
    pub async fn slow_echo(&self, text: String, millis: u64, cancel: Option<Arc<CancelToken>>) -> Result<String, FfiError> {
        let mut task = runtime().spawn(async move { tokio::time::sleep(Duration::from_millis(millis)).await; text });
        let Some(c) = cancel else {
            return task.await.map_err(|e| FfiError::Internal { message: e.to_string() });
        };
        tokio::select! {
            r = &mut task => r.map_err(|e| FfiError::Internal { message: e.to_string() }),
            _ = c.cancelled() => { task.abort(); Err(FfiError::Cancelled) }
        }
    }

    pub fn subscribe(&self, listener: Arc<dyn EventListener>) -> Result<(), FfiError> {
        guard(|| *self.listener.lock().unwrap() = Some(listener))
    }

    /// Emits `count` events at `per_second` on a runtime task.
    pub fn start_events(&self, count: u64, per_second: u64) -> Result<(), FfiError> {
        let l = self.listener.lock().unwrap().clone().ok_or(FfiError::Internal { message: "no listener".into() })?;
        runtime().spawn(async move {
            let mut t = tokio::time::interval(Duration::from_micros(1_000_000 / per_second.max(1)));
            for i in 0..count { t.tick().await; l.on_event(i); }
        });
        Ok(())
    }

    pub fn panic_now(&self) -> Result<(), FfiError> { guard(|| panic!("spike panic")) }
}

// ---------------------------------------------------------------- M1 surface

pub use m1::*;
pub mod m1 {
use super::*;
use devdock_docker::engine::{self as eng, Connection, ProjectAction};


#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ContainerInfo { pub id: String, pub name: String, pub service: String, pub state: String, pub status: String, pub ports: Vec<PortBindingInfo> }

/// A published port: `host_port` on the Mac forwards to `container_port`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct PortBindingInfo { pub host_ip: String, pub host_port: u16, pub container_port: u16, pub protocol: String }

/// A listening TCP port on the Mac, who holds it, and which compose service publishes it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct PortEntryInfo {
    pub port: u16,
    pub pid: Option<u32>,
    pub process: Option<String>,
    pub addresses: Vec<String>,
    pub project: Option<String>,
    pub service: Option<String>,
    pub container_id: Option<String>,
    pub container_port: Option<u16>,
    /// Held by the container runtime's port forwarder.
    pub held_by_runtime: bool,
    /// A compose service publishes the port but another process holds it, or nothing listens.
    pub conflict: bool,
}

impl From<devdock_docker::ports::PortEntry> for PortEntryInfo {
    fn from(e: devdock_docker::ports::PortEntry) -> Self {
        PortEntryInfo { port: e.port, pid: e.pid, process: e.process, addresses: e.addresses, project: e.project, service: e.service,
            container_id: e.container_id, container_port: e.container_port, held_by_runtime: e.held_by_runtime, conflict: e.conflict }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ProjectInfo { pub name: String, pub working_dir: Option<String>, pub config_files: Vec<String>, pub broken: Option<String>, pub containers: Vec<ContainerInfo>, pub running: u32 }

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
pub enum ConnectionState {
    Connecting,
    Connected { socket: String, api_version: String },
    Disconnected { reason: String, retry_in_ms: u64, kind: FailureKindInfo },
}

/// DD-036 failure kinds, so Swift can pick the right state (onboarding, banner, disabled feature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
pub enum FailureKindInfo { NoRuntime, PermissionDenied, Unreachable, ComposeUnavailable, ProjectBroken, Other }
impl From<eng::FailureKind> for FailureKindInfo {
    fn from(k: eng::FailureKind) -> Self {
        use eng::FailureKind as K;
        match k { K::NoRuntime => Self::NoRuntime, K::PermissionDenied => Self::PermissionDenied, K::Unreachable => Self::Unreachable,
            K::ComposeUnavailable => Self::ComposeUnavailable, K::ProjectBroken => Self::ProjectBroken, K::Other => Self::Other }
    }
}

impl From<eng::Project> for ProjectInfo {
    fn from(p: eng::Project) -> Self {
        let running = p.running() as u32;
        ProjectInfo { name: p.name, working_dir: p.working_dir, config_files: p.config_files, broken: p.broken, running, containers: p.containers.into_iter().map(|c| ContainerInfo {
            id: c.id, name: c.name, service: c.service, state: c.state, status: c.status,
            ports: c.ports.into_iter().map(|b| PortBindingInfo { host_ip: b.host_ip, host_port: b.host_port, container_port: b.container_port, protocol: b.protocol }).collect() }).collect() }
    }
}
impl From<Connection> for ConnectionState {
    fn from(c: Connection) -> Self { match c {
        Connection::Connecting => Self::Connecting,
        Connection::Connected { socket, api_version } => Self::Connected { socket, api_version },
        Connection::Disconnected { reason, retry_in_ms, kind } => Self::Disconnected { reason, retry_in_ms, kind: kind.into() },
    } }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ComposeFileInfo {
    pub path: String, pub name: String, pub services: Vec<String>,
    /// Main file, then the override if any.
    pub files: Vec<String>, pub includes: Vec<String>, pub profiles: Vec<String>, pub service_details: Vec<ServiceInfo>,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ServiceInfo { pub name: String, pub profiles: Vec<String>, pub image: Option<String>, pub builds: bool }

impl From<eng::ComposeFile> for ComposeFileInfo {
    fn from(c: eng::ComposeFile) -> Self {
        ComposeFileInfo { path: c.path, name: c.name, services: c.services, files: c.files, includes: c.includes, profiles: c.profiles,
            service_details: c.service_details.into_iter().map(|s| ServiceInfo { name: s.name, profiles: s.profiles, image: s.image, builds: s.builds }).collect() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ImageUseInfo { pub id: String, pub tag: String, pub bytes: u64, pub shared: bool }
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct VolumeUseInfo { pub name: String, pub bytes: Option<u64>, pub in_use: bool }
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ProjectDiskInfo {
    pub project: String, pub containers_bytes: u64, pub images: Vec<ImageUseInfo>, pub images_exclusive_bytes: u64,
    pub volumes: Vec<VolumeUseInfo>, pub volumes_bytes: u64, pub total_bytes: u64,
}
/// Disk usage grouped by compose project, plus runtime totals. Build cache is runtime-wide.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct DiskReportInfo {
    pub projects: Vec<ProjectDiskInfo>, pub images_total_bytes: u64, pub volumes_total_bytes: u64,
    pub containers_total_bytes: u64, pub build_cache_bytes: u64, pub build_cache_reclaimable_bytes: u64,
}
impl From<devdock_docker::disk::DiskReport> for DiskReportInfo {
    fn from(r: devdock_docker::disk::DiskReport) -> Self {
        DiskReportInfo {
            projects: r.projects.into_iter().map(|p| ProjectDiskInfo {
                total_bytes: p.total_bytes(), project: p.project, containers_bytes: p.containers_bytes,
                images: p.images.into_iter().map(|i| ImageUseInfo { id: i.id, tag: i.tag, bytes: i.bytes, shared: i.shared }).collect(),
                images_exclusive_bytes: p.images_exclusive_bytes,
                volumes: p.volumes.into_iter().map(|v| VolumeUseInfo { name: v.name, bytes: v.bytes, in_use: v.in_use }).collect(),
                volumes_bytes: p.volumes_bytes,
            }).collect(),
            images_total_bytes: r.images_total_bytes, volumes_total_bytes: r.volumes_total_bytes,
            containers_total_bytes: r.containers_total_bytes, build_cache_bytes: r.build_cache_bytes,
            build_cache_reclaimable_bytes: r.build_cache_reclaimable_bytes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
pub enum CleanupItemKind { Container, Image, Volume, BuildCache }
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct CleanupItemInfo { pub kind: CleanupItemKind, pub id: String, pub name: String, pub bytes: u64, pub project: Option<String>, pub reason: String }
/// What a cleanup would remove. Nothing has been removed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct CleanupPreviewInfo { pub plan_id: String, pub project: Option<String>, pub items: Vec<CleanupItemInfo>, pub total_bytes: u64, pub kept: Vec<String> }
impl From<devdock_docker::cleanup::OperationPreview> for CleanupPreviewInfo {
    fn from(p: devdock_docker::cleanup::OperationPreview) -> Self {
        use devdock_docker::cleanup::{ItemKind, Scope};
        CleanupPreviewInfo {
            plan_id: p.plan_id, total_bytes: p.total_bytes, kept: p.kept,
            project: match p.scope { Scope::Project(n) => Some(n), Scope::Runtime => None },
            items: p.items.into_iter().map(|i| CleanupItemInfo {
                kind: match i.kind { ItemKind::Container => CleanupItemKind::Container, ItemKind::Image => CleanupItemKind::Image,
                    ItemKind::Volume => CleanupItemKind::Volume, ItemKind::BuildCache => CleanupItemKind::BuildCache },
                id: i.id, name: i.name, bytes: i.bytes, project: i.project, reason: i.reason }).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct CleanupItemResult { pub item: CleanupItemInfo, pub error: Option<String> }
/// Result of `execute_cleanup`. `refused` set means nothing was removed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct CleanupReportInfo { pub outcome: String, pub results: Vec<CleanupItemResult>, pub freed_bytes: u64, pub refused: Option<String> }
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct AuditEntryInfo { pub id: i64, pub ts_ms: i64, pub actor: String, pub action: String, pub target: String, pub outcome: String, pub detail_json: String }

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct GitStatusInfo { pub branch: Option<String>, pub upstream: Option<String>, pub ahead: u32, pub behind: u32, pub changed: u32, pub untracked: u32, pub conflicts: u32 }
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ManifestInfo { pub file: String, pub kind: String }
/// Git status (None if not a repository) and package manifests of a project folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct WorkspaceInfo { pub git: Option<GitStatusInfo>, pub manifests: Vec<ManifestInfo> }

#[uniffi::export(with_foreign)]
pub trait ProjectsListener: Send + Sync {
    fn on_connection(&self, state: ConnectionState);
    fn on_projects(&self, projects: Vec<ProjectInfo>);
    /// After every relist. `source`: connect, events, drift_check or nudge. `drift`: the state
    /// changed without an event announcing it.
    fn on_resync(&self, source: String, changed: bool, drift: bool);
}

/// CPU and memory of one running container.
#[derive(uniffi::Record, Clone, serde::Serialize)]
pub struct ContainerUsage {
    pub id: String,
    /// Percent of one CPU (200 = two cores), like `docker stats`.
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    pub memory_limit_bytes: u64,
}

#[uniffi::export(with_foreign)]
pub trait StatsListener: Send + Sync {
    /// Every running compose container's usage; containers not listed are not running.
    fn on_stats(&self, usage: Vec<ContainerUsage>);
}

struct StatsSinkImpl(Arc<dyn StatsListener>);
impl devdock_docker::stats::StatsSink for StatsSinkImpl {
    fn stats(&self, usage: std::collections::HashMap<String, devdock_docker::stats::Usage>) {
        let v = usage.into_iter().map(|(id, u)| ContainerUsage {
            id, cpu_percent: u.cpu_percent, memory_bytes: u.memory_bytes, memory_limit_bytes: u.memory_limit_bytes,
        }).collect();
        let l = self.0.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.on_stats(v)));
    }
}

#[uniffi::export(with_foreign)]
pub trait LogListener: Send + Sync {
    /// A batch of lines, in order (at most 1000, at least every 50 ms while lines arrive).
    fn on_lines(&self, lines: Vec<String>);
    /// Position after the last batch; pass it back to `follow_logs` as `resume_ts`/`resume_count` to continue without gaps or repeats (F6).
    fn on_position(&self, ts: String, same_ts_count: u32);
    /// Called once when the stream ends; `error` is None on a clean end.
    fn on_end(&self, error: Option<String>);
}

/// A running watcher or log follower. Dropping it does not stop it; call `cancel`.
#[derive(uniffi::Object)]
pub struct Subscription { handle: tokio::task::AbortHandle }

#[uniffi::export]
impl Subscription {
    pub fn cancel(&self) -> Result<(), FfiError> { guard(|| self.handle.abort()) }
    pub fn is_finished(&self) -> Result<bool, FfiError> { guard(|| self.handle.is_finished()) }
}

struct Sink(Arc<dyn ProjectsListener>);
impl eng::WatchSink for Sink {
    fn connection(&self, s: Connection) { self.0.on_connection(s.into()) }
    fn projects(&self, p: Vec<eng::Project>) { self.0.on_projects(p.into_iter().map(Into::into).collect()) }
    fn resynced(&self, r: devdock_docker::reconcile::Resync) {
        use devdock_docker::reconcile::Source;
        let s = match r.source { Source::Connect => "connect", Source::Events => "events", Source::DriftCheck => "drift_check", Source::Nudge => "nudge" };
        self.0.on_resync(s.into(), r.changed, r.drift)
    }
}

async fn cancellable<T>(cancel: Option<Arc<CancelToken>>, f: impl std::future::Future<Output = Result<T, FfiError>> + Send + 'static) -> Result<T, FfiError>
where T: Send + 'static {
    let mut task = runtime().spawn(f);
    let r = match cancel {
        None => (&mut task).await,
        Some(c) => tokio::select! { r = &mut task => r, _ = c.cancelled() => { task.abort(); return Err(FfiError::Cancelled) } },
    };
    r.map_err(|e| FfiError::Internal { message: e.to_string() })?
}

async fn container(id: String, action: ProjectAction, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
    cancellable(cancel, async move {
        let d = devdock_docker::connect(&eng::socket()?).await?;
        Ok(eng::container_action(&d, &id, action).await?)
    }).await
}

#[uniffi::export]
impl DevDockEngine {
    /// Starts watching Docker: connection changes and full project snapshots go to `listener`.
    /// Reconnects with backoff and resyncs after every reconnect.
    pub fn watch_projects(&self, listener: Arc<dyn ProjectsListener>) -> Result<Arc<Subscription>, FfiError> {
        guard(|| {
            let opts = eng::WatchOptions { nudge: self.nudge.clone(), ..Default::default() };
            let t = runtime().spawn(eng::watch_full(Sink(listener), opts, eng::socket));
            Arc::new(Subscription { handle: t.abort_handle() })
        })
    }

    /// F4: the docker compose version, or an error (kind ComposeUnavailable) saying why compose features are off.
    pub async fn compose_support(&self) -> Result<String, FfiError> {
        cancellable(None, async { Ok(eng::compose_support().await?) }).await
    }

    /// Relist now (call after the Mac wakes). If the connection died while asleep, this reconnects
    /// without waiting out the backoff.
    pub fn resync_now(&self) -> Result<(), FfiError> { guard(|| self.nudge.notify_one()) }

    /// Samples CPU and memory of every running compose container every `interval_ms`
    /// (at least 500) until the subscription is cancelled.
    pub fn watch_stats(&self, interval_ms: u32, listener: Arc<dyn StatsListener>) -> Result<Arc<Subscription>, FfiError> {
        guard(|| {
            let iv = Duration::from_millis(interval_ms.max(500) as u64);
            let t = runtime().spawn(devdock_docker::stats::watch_stats(StatsSinkImpl(listener), iv));
            Arc::new(Subscription { handle: t.abort_handle() })
        })
    }

    /// Listening TCP ports on the Mac with the owning process and, where a running compose
    /// container publishes the port, its project and service. Only the user's own processes are visible.
    pub async fn list_ports(&self, cancel: Option<Arc<CancelToken>>) -> Result<Vec<PortEntryInfo>, FfiError> {
        cancellable(cancel, async {
            let d = devdock_docker::connect(&eng::socket()?).await?;
            Ok(devdock_docker::ports::port_map(&d).await?.into_iter().map(Into::into).collect())
        }).await
    }

    /// Disk usage per compose project (read-only; measuring volumes can take a while, so pass a token).
    pub async fn disk_usage(&self, cancel: Option<Arc<CancelToken>>) -> Result<DiskReportInfo, FfiError> {
        cancellable(cancel, async {
            let d = devdock_docker::connect(&eng::socket()?).await?;
            Ok(devdock_docker::disk::disk_report(&d).await?.into())
        }).await
    }

    /// Cleanup preview for one project (or the whole runtime when `project` is None). Read-only.
    pub async fn preview_cleanup(&self, project: Option<String>, images: bool, volumes: bool, build_cache: bool,
                                 cancel: Option<Arc<CancelToken>>) -> Result<CleanupPreviewInfo, FfiError> {
        use devdock_docker::cleanup::{Options, Scope};
        cancellable(cancel, async move {
            let d = devdock_docker::connect(&eng::socket()?).await?;
            let scope = project.map_or(Scope::Runtime, Scope::Project);
            Ok(devdock_docker::cleanup::preview(&d, &scope, Options { images, volumes, build_cache }).await?.into())
        }).await
    }

    /// Where the database lives (call before the first cleanup or audit call; tests use a temp dir).
    pub fn set_store_path(&self, path: String) -> Result<(), FfiError> {
        guard(|| *self.store_path.lock().unwrap() = Some(path.into()))
    }

    /// The user confirmed this preview: returns a one-time token for `execute_cleanup`, valid 5 minutes.
    pub fn approve_cleanup(&self, plan_id: String) -> Result<String, FfiError> { guard(|| self.approvals.approve_id(&plan_id)) }

    /// Runs an approved cleanup. Re-plans first and refuses if anything changed, if the token is
    /// wrong or used, or if a volume's name is missing from `typed_volume_names`. Not cancellable:
    /// once removal starts it runs to the end, and every outcome goes to the audit log.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_cleanup(&self, project: Option<String>, images: bool, volumes: bool, build_cache: bool,
                                 plan_id: String, token: String, typed_volume_names: Vec<String>) -> Result<CleanupReportInfo, FfiError> {
        use devdock_docker::{cleanup::{Options, Scope}, executor};
        let store = self.store().await?;
        let scope = project.map_or(Scope::Runtime, Scope::Project);
        let opt = Options { images, volumes, build_cache };
        let approvals = self.approvals.clone();
        let sc = scope.clone();
        let r = runtime().spawn(async move {
            let d = devdock_docker::connect(&eng::socket()?).await?;
            let fresh = devdock_docker::cleanup::preview(&d, &sc, opt).await?;
            executor::run(&d, &store, &approvals, &fresh, &plan_id, &token, &typed_volume_names).await
                .map_err(|e| FfiError::Docker { message: e.to_string() })
        }).await.map_err(|e| FfiError::Internal { message: e.to_string() })??;
        let p: CleanupPreviewInfo = devdock_docker::cleanup::OperationPreview { plan_id: String::new(), scope, total_bytes: 0, kept: vec![],
            items: r.results.iter().map(|x| x.item.clone()).collect() }.into();
        Ok(CleanupReportInfo {
            outcome: r.outcome.as_str().into(), freed_bytes: r.freed_bytes, refused: r.refused.map(|x| x.to_string()),
            results: p.items.into_iter().zip(r.results).map(|(item, x)| CleanupItemResult { item, error: x.error }).collect(),
        })
    }

    /// Audit log, newest first (`action` filter optional, `limit` at most 1000).
    pub async fn audit_log(&self, action: Option<String>, limit: u32) -> Result<Vec<AuditEntryInfo>, FfiError> {
        let store = self.store().await?;
        let q = devdock_store::audit::Query { action, limit: Some(limit), ..Default::default() };
        let v = runtime().spawn(async move { store.audit_query(q).await }).await
            .map_err(|e| FfiError::Internal { message: e.to_string() })?.map_err(|e| FfiError::Docker { message: e.to_string() })?;
        Ok(v.into_iter().map(|e| AuditEntryInfo { id: e.id, ts_ms: e.ts_ms, actor: e.entry.actor, action: e.entry.action, target: e.entry.target,
            outcome: e.entry.outcome.as_str().into(), detail_json: e.entry.detail.to_string() }).collect())
    }

    /// Git status and manifests of a project's folder (read-only; repository hooks and fsmonitor are disabled).
    pub async fn inspect_workspace(&self, dir: String, cancel: Option<Arc<CancelToken>>) -> Result<WorkspaceInfo, FfiError> {
        cancellable(cancel, async move {
            let w = devdock_docker::workspace::inspect(std::path::Path::new(&dir)).await;
            Ok(WorkspaceInfo {
                git: w.git.map(|g| GitStatusInfo { branch: g.branch, upstream: g.upstream, ahead: g.ahead, behind: g.behind, changed: g.changed, untracked: g.untracked, conflicts: g.conflicts }),
                manifests: w.manifests.into_iter().map(|m| ManifestInfo { file: m.file, kind: m.kind }).collect(),
            })
        }).await
    }

    /// One-shot snapshot.
    pub async fn list_projects(&self, cancel: Option<Arc<CancelToken>>) -> Result<Vec<ProjectInfo>, FfiError> {
        cancellable(cancel, async {
            let d = devdock_docker::connect(&eng::socket()?).await?;
            Ok(eng::list_projects(&d).await?.into_iter().map(Into::into).collect())
        }).await
    }

    pub async fn start_project(&self, name: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        cancellable(cancel, async move { Ok(eng::project_action(&eng::socket()?, &name, ProjectAction::Start).await?) }).await
    }
    pub async fn stop_project(&self, name: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        cancellable(cancel, async move { Ok(eng::project_action(&eng::socket()?, &name, ProjectAction::Stop).await?) }).await
    }
    pub async fn restart_project(&self, name: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        cancellable(cancel, async move { Ok(eng::project_action(&eng::socket()?, &name, ProjectAction::Restart).await?) }).await
    }

    /// Validates a compose file (or a folder containing one) and returns its project name and services.
    pub async fn inspect_compose_file(&self, path: String, cancel: Option<Arc<CancelToken>>) -> Result<ComposeFileInfo, FfiError> {
        cancellable(cancel, async move { Ok(eng::inspect_compose_file(&eng::socket()?, std::path::Path::new(&path)).await?.into()) }).await
    }

    /// `compose up -d` for a compose file or folder; returns what was started.
    pub async fn compose_up(&self, path: String, cancel: Option<Arc<CancelToken>>) -> Result<ComposeFileInfo, FfiError> {
        cancellable(cancel, async move { Ok(eng::compose_up(&eng::socket()?, std::path::Path::new(&path)).await?.into()) }).await
    }

    /// `compose down` for a running or stopped project (containers and networks; volumes are kept).
    pub async fn compose_down(&self, name: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        cancellable(cancel, async move { Ok(eng::compose_down(&eng::socket()?, &name).await?) }).await
    }

    pub async fn start_container(&self, id: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        container(id, ProjectAction::Start, cancel).await
    }
    pub async fn stop_container(&self, id: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        container(id, ProjectAction::Stop, cancel).await
    }
    pub async fn restart_container(&self, id: String, cancel: Option<Arc<CancelToken>>) -> Result<(), FfiError> {
        container(id, ProjectAction::Restart, cancel).await
    }

    /// Command line for a terminal that opens a shell in the container (bash if present, else sh).
    pub fn shell_command(&self, container_id: String) -> Result<String, FfiError> {
        guard(|| eng::socket().and_then(|s| eng::shell_command(&s, &container_id)))?.map_err(Into::into)
    }

    /// Follows a container's logs (last `tail` lines first) until cancelled or the container stops.
    pub fn follow_logs(&self, container_id: String, tail: u32, resume_ts: Option<String>, resume_count: u32, listener: Arc<dyn LogListener>) -> Result<Arc<Subscription>, FfiError> {
        guard(|| {
            let t = runtime().spawn(async move {
                let d = match eng::socket() {
                    Ok(s) => match devdock_docker::connect(&s).await { Ok(d) => d, Err(e) => return listener.on_end(Some(e.to_string())) },
                    Err(e) => return listener.on_end(Some(e.to_string())),
                };
                let l2 = listener.clone();
                let resume = resume_ts.map(|ts| eng::LogPosition { ts, same_ts: resume_count });
                let r = eng::follow_log_from(&d, &container_id, tail, resume, 1000, Duration::from_millis(50), |b, p| {
                    l2.on_lines(b); l2.on_position(p.ts.clone(), p.same_ts);
                }).await;
                if let Err(e) = r { return listener.on_end(Some(e.to_string())) }
                listener.on_end(None)
            });
            Arc::new(Subscription { handle: t.abort_handle() })
        })
    }
}
}
