//! DevDock's desktop shell (macOS and Linux). A thin layer: every command calls the same Rust
//! engine the Swift app used (`devdock_ffi::DevDockEngine`), and pushes its listener callbacks to
//! the web view as events. No shell, no business logic here.
use devdock_ffi::{self as api, DevDockEngine};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State, ipc::Channel};

/// The latest snapshot, for a web view that subscribes after the first events went out.
#[derive(Default)]
struct Latest { connection: Option<api::ConnectionState>, projects: Vec<api::ProjectInfo> }

struct App {
    latest: Arc<Mutex<Latest>>,
    engine: Arc<DevDockEngine>,
    stats: Mutex<Option<Arc<api::Subscription>>>,
    logs: Mutex<Option<Arc<api::Subscription>>>,
}

type R<T> = Result<T, String>;
fn err(e: api::FfiError) -> String { e.to_string() }

struct Projects(AppHandle, Arc<Mutex<Latest>>);
impl api::ProjectsListener for Projects {
    fn on_connection(&self, state: api::ConnectionState) {
        self.1.lock().unwrap().connection = Some(state.clone());
        let _ = self.0.emit("connection", state);
    }
    fn on_projects(&self, projects: Vec<api::ProjectInfo>) {
        self.1.lock().unwrap().projects = projects.clone();
        let _ = self.0.emit("projects", projects);
    }
    fn on_resync(&self, source: String, changed: bool, drift: bool) {
        let _ = self.0.emit("resync", serde_json::json!({ "source": source, "changed": changed, "drift": drift }));
    }
}

struct Stats(AppHandle);
impl api::StatsListener for Stats {
    fn on_stats(&self, usage: Vec<api::ContainerUsage>) { let _ = self.0.emit("stats", usage); }
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum LogEvent { Lines { lines: Vec<String> }, Position { ts: String, count: u32 }, End { error: Option<String> } }

struct Logs(Channel<LogEvent>);
impl api::LogListener for Logs {
    fn on_lines(&self, lines: Vec<String>) { let _ = self.0.send(LogEvent::Lines { lines }); }
    fn on_position(&self, ts: String, same_ts_count: u32) { let _ = self.0.send(LogEvent::Position { ts, count: same_ts_count }); }
    fn on_end(&self, error: Option<String>) { let _ = self.0.send(LogEvent::End { error }); }
}

/// Stats run only while a window shows them (the UI calls this on show and hide).
#[tauri::command]
fn set_stats(app: AppHandle, s: State<'_, App>, on: bool) -> R<()> {
    let mut cur = s.stats.lock().unwrap();
    if let Some(old) = cur.take() { let _ = old.cancel(); }
    if on { *cur = Some(s.engine.watch_stats(2000, Arc::new(Stats(app))).map_err(err)?); }
    Ok(())
}

/// Follows one container's logs; replaces any earlier follow. `None` stops following.
#[tauri::command]
fn follow_logs(s: State<'_, App>, container: Option<String>, tail: u32, resume_ts: Option<String>, resume_count: u32,
               on_event: Channel<LogEvent>) -> R<()> {
    let mut cur = s.logs.lock().unwrap();
    if let Some(old) = cur.take() { let _ = old.cancel(); }
    if let Some(id) = container {
        *cur = Some(s.engine.follow_logs(id, tail, resume_ts, resume_count, Arc::new(Logs(on_event))).map_err(err)?);
    }
    Ok(())
}

/// Current connection and projects, plus `DEVDOCK_SELECT` (project[/service]) for screenshots.
#[tauri::command]
fn snapshot(s: State<'_, App>) -> serde_json::Value {
    let l = s.latest.lock().unwrap();
    serde_json::json!({ "connection": l.connection, "projects": l.projects,
        "select": std::env::var("DEVDOCK_SELECT").ok(), "theme": std::env::var("DEVDOCK_THEME").ok(), "home": std::env::var("HOME").ok() })
}

#[tauri::command]
fn resync_now(s: State<'_, App>) -> R<()> { s.engine.resync_now().map_err(err) }

#[tauri::command]
async fn compose_support(s: State<'_, App>) -> R<String> { s.engine.compose_support().await.map_err(err) }

#[tauri::command]
async fn inspect_workspace(s: State<'_, App>, dir: String) -> R<api::WorkspaceInfo> {
    s.engine.inspect_workspace(dir, None).await.map_err(err)
}

/// start | stop | restart for a whole project.
#[tauri::command]
async fn project_action(s: State<'_, App>, name: String, action: String) -> R<()> {
    let e = &s.engine;
    match action.as_str() {
        "start" => e.start_project(name, None).await,
        "stop" => e.stop_project(name, None).await,
        "restart" => e.restart_project(name, None).await,
        _ => return Err(format!("unknown action {action}")),
    }.map_err(err)
}

/// start | stop | restart for one container.
#[tauri::command]
async fn container_action(s: State<'_, App>, id: String, action: String) -> R<()> {
    let e = &s.engine;
    match action.as_str() {
        "start" => e.start_container(id, None).await,
        "stop" => e.stop_container(id, None).await,
        "restart" => e.restart_container(id, None).await,
        _ => return Err(format!("unknown action {action}")),
    }.map_err(err)
}

#[tauri::command]
async fn compose_up(s: State<'_, App>, path: String) -> R<api::ComposeFileInfo> { s.engine.compose_up(path, None).await.map_err(err) }

#[tauri::command]
async fn compose_down(s: State<'_, App>, name: String) -> R<()> { s.engine.compose_down(name, None).await.map_err(err) }

#[tauri::command]
async fn list_ports(s: State<'_, App>) -> R<Vec<api::PortEntryInfo>> { s.engine.list_ports(None).await.map_err(err) }

#[tauri::command]
async fn disk_usage(s: State<'_, App>) -> R<api::DiskReportInfo> { s.engine.disk_usage(None).await.map_err(err) }

#[derive(serde::Deserialize)]
struct CleanupScope { project: Option<String>, images: bool, volumes: bool, build_cache: bool }

/// Read-only preview. Nothing is removed until `execute_cleanup` with an approval token.
#[tauri::command]
async fn preview_cleanup(s: State<'_, App>, scope: CleanupScope) -> R<api::CleanupPreviewInfo> {
    s.engine.preview_cleanup(scope.project, scope.images, scope.volumes, scope.build_cache, None).await.map_err(err)
}

/// The user pressed the confirm button for this exact preview: a one-time token, 5 minutes.
#[tauri::command]
fn approve_cleanup(s: State<'_, App>, plan_id: String) -> R<String> { s.engine.approve_cleanup(plan_id).map_err(err) }

/// Re-plans and refuses if anything changed since the preview; volumes need their names typed.
#[tauri::command]
async fn execute_cleanup(s: State<'_, App>, scope: CleanupScope, plan_id: String, token: String, typed_volume_names: Vec<String>)
    -> R<api::CleanupReportInfo> {
    s.engine.execute_cleanup(scope.project, scope.images, scope.volumes, scope.build_cache, plan_id, token, typed_volume_names)
        .await.map_err(err)
}

#[tauri::command]
async fn audit_log(s: State<'_, App>, limit: u32) -> R<Vec<api::AuditEntryInfo>> { s.engine.audit_log(None, limit).await.map_err(err) }

/// The `docker exec` command for a shell in this container, for the user to paste in a terminal.
#[tauri::command]
fn shell_command(s: State<'_, App>, id: String) -> R<String> { s.engine.shell_command(id).map_err(err) }

/// DD-081: the redacted diagnostics report, for the user to read before saving or copying it.
/// Nothing is sent anywhere.
#[tauri::command]
async fn diagnostics(app: tauri::AppHandle, recent_errors: Vec<String>) -> R<String> {
    let i = devdock_docker::diagnostics::collect(&app.package_info().version.to_string(), recent_errors).await;
    Ok(devdock_docker::diagnostics::render(&i))
}

/// Writes the report the user reviewed to the file they picked in the save dialog.
#[tauri::command]
fn save_text(path: String, text: String) -> R<()> { std::fs::write(path, text).map_err(|e| e.to_string()) }

/// Menu bar (macOS) / tray (Linux) icon: running count in the tooltip, Show and Quit.
fn tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;
    let show = MenuItem::with_id(app, "show", "Show DevDock", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit DevDock", true, Some("CmdOrCtrl+Q"))?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().cloned().ok_or_else(|| tauri::Error::AssetNotFound("icon".into()))?)
        .tooltip("DevDock")
        .menu(&menu)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "show" => if let Some(w) = app.get_webview_window("main") { let _ = w.show(); let _ = w.set_focus(); },
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            tray(app)?;
            let engine = DevDockEngine::new();
            let latest = Arc::new(Mutex::new(Latest::default()));
            // Lives as long as the app: the watcher reconnects on its own.
            let watch = engine.watch_projects(Arc::new(Projects(app.handle().clone(), latest.clone())))?;
            std::mem::forget(watch);
            // DEVDOCK_THEME=dark|light pins the window's appearance (screenshots; Settings later).
            if let (Ok(t), Some(w)) = (std::env::var("DEVDOCK_THEME"), app.get_webview_window("main")) {
                let _ = w.set_theme(Some(if t == "light" { tauri::Theme::Light } else { tauri::Theme::Dark }));
            }
            app.manage(App { latest, engine, stats: Mutex::new(None), logs: Mutex::new(None) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot, set_stats, follow_logs, resync_now, compose_support, inspect_workspace,
            project_action, container_action, compose_up, compose_down,
            list_ports, disk_usage, preview_cleanup, approve_cleanup, execute_cleanup, audit_log, shell_command, diagnostics, save_text
        ])
        .on_window_event(|w, e| if let tauri::WindowEvent::CloseRequested { api, .. } = e {
            // Closing the window keeps DevDock running in the menu bar / tray.
            api.prevent_close();
            let _ = w.hide();
        })
        .run(tauri::generate_context!())
        .expect("DevDock failed to start");
}
