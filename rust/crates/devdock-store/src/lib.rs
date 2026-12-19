//! devdock-store (DD-014): the app's SQLite database. Bundled SQLite, WAL, every call on
//! `spawn_blocking`. Embedded migrations tracked in `PRAGMA user_version`; before migrating an
//! existing database it is copied with `VACUUM INTO`, keeping the newest 3 backups.
//! The audit log (DD-015) lives here too.
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{SystemTime, UNIX_EPOCH}};

/// Migrations in order; index + 1 is the schema version they produce.
pub const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_audit.sql"), include_str!("../migrations/0002_settings.sql")];
pub const BACKUPS_KEPT: usize = 3;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("database schema version {found} is newer than this DevDock understands ({known}); update DevDock")]
    TooNew { found: u32, known: u32 },
    #[error("background task failed: {0}")]
    Join(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Clone)]
pub struct Store { conn: Arc<Mutex<Connection>>, path: PathBuf }

pub fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

impl Store {
    /// Opens (creating if needed) and migrates. Blocking work runs off the async runtime.
    pub async fn open(path: impl Into<PathBuf>) -> Result<Store> {
        let path = path.into();
        let p = path.clone();
        let conn = tokio::task::spawn_blocking(move || open_blocking(&p)).await.map_err(|e| StoreError::Join(e.to_string()))??;
        Ok(Store { conn: Arc::new(Mutex::new(conn)), path })
    }

    pub fn path(&self) -> &Path { &self.path }

    /// Runs `f` with the connection on a blocking thread.
    pub async fn with<T: Send + 'static>(&self, f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static) -> Result<T> {
        let c = self.conn.clone();
        tokio::task::spawn_blocking(move || { let mut g = c.lock().unwrap_or_else(|e| e.into_inner()); f(&mut g) })
            .await.map_err(|e| StoreError::Join(e.to_string()))?
    }

    pub async fn schema_version(&self) -> Result<u32> { self.with(|c| Ok(user_version(c)?)).await }

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let k = key.to_string();
        self.with(move |c| Ok(c.query_row("SELECT value FROM settings WHERE key = ?1", [k], |r| r.get(0)).optional()?)).await
    }
    pub async fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let (k, v) = (key.to_string(), value.to_string());
        self.with(move |c| { c.execute("INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![k, v])?; Ok(()) }).await
    }
}

fn user_version(c: &Connection) -> rusqlite::Result<u32> { c.query_row("PRAGMA user_version", [], |r| r.get(0)) }

fn open_blocking(path: &Path) -> Result<Connection> {
    if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
    let mut c = Connection::open(path)?;
    c.pragma_update(None, "journal_mode", "WAL")?;
    c.pragma_update(None, "foreign_keys", true)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    migrate(&mut c, path, MIGRATIONS)?;
    Ok(c)
}

/// Applies pending migrations, each in its own transaction. Backs up first if the database already
/// had a schema (a fresh file has nothing to lose).
pub fn migrate(c: &mut Connection, path: &Path, migrations: &[&str]) -> Result<()> {
    let found = user_version(c)?;
    let known = migrations.len() as u32;
    if found > known { return Err(StoreError::TooNew { found, known }); }
    if found == known { return Ok(()); }
    if found > 0 { backup(c, path, found)?; }
    for (i, sql) in migrations.iter().enumerate().skip(found as usize) {
        let tx = c.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    Ok(())
}

/// `VACUUM INTO <db>.backup-v<version>-<ms>.sqlite`, then prune to the newest `BACKUPS_KEPT`.
pub fn backup(c: &Connection, path: &Path, version: u32) -> Result<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "devdock.sqlite".into());
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut out = dir.join(format!("{name}.backup-v{version}-{}.sqlite", now_ms()));
    let mut n = 1;
    while out.exists() { out = dir.join(format!("{name}.backup-v{version}-{}-{n}.sqlite", now_ms())); n += 1; }
    c.execute("VACUUM INTO ?1", [out.to_string_lossy()])?;
    prune_backups(path)?;
    Ok(out)
}

/// Backups of `path`, oldest first.
pub fn backups(path: &Path) -> Result<Vec<PathBuf>> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let prefix = format!("{name}.backup-v");
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut v: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)?.filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH), e.path())).collect();
    v.sort();
    Ok(v.into_iter().map(|(_, p)| p).collect())
}

fn prune_backups(path: &Path) -> Result<()> {
    let b = backups(path)?;
    for old in b.iter().take(b.len().saturating_sub(BACKUPS_KEPT)) { std::fs::remove_file(old)?; }
    Ok(())
}

pub mod audit;
