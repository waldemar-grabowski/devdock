//! Audit log (DD-015): append-only record of operations DevDock performed (cleanup, down, ...).
//! Triggers in the schema refuse UPDATE and DELETE.
use crate::{Result, Store, now_ms};
use rusqlite::params;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome { Ok, Failed, Partial, Refused }
impl Outcome {
    pub fn as_str(self) -> &'static str { match self { Self::Ok => "ok", Self::Failed => "failed", Self::Partial => "partial", Self::Refused => "refused" } }
    pub fn parse(s: &str) -> Self { match s { "ok" => Self::Ok, "partial" => Self::Partial, "refused" => Self::Refused, _ => Self::Failed } }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// "user" for something the user confirmed; "devdock" for automatic work.
    pub actor: String,
    /// Dotted verb, e.g. "cleanup.execute", "compose.down".
    pub action: String,
    /// What it acted on, e.g. a project name.
    pub target: String,
    pub outcome: Outcome,
    /// JSON object with details (objects removed, errors).
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry { pub id: i64, pub ts_ms: i64, pub entry: NewEntry }

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub action: Option<String>,
    pub target: Option<String>,
    /// Only entries with id < before (paging, newest first).
    pub before: Option<i64>,
    pub since_ms: Option<i64>,
    /// Default 100, at most 1000.
    pub limit: Option<u32>,
}

impl Store {
    /// Appends one entry; returns its id. Ids increase strictly in append order.
    pub async fn audit_append(&self, e: NewEntry) -> Result<i64> {
        self.with(move |c| {
            c.execute("INSERT INTO audit(ts_ms, actor, action, target, outcome, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![now_ms(), e.actor, e.action, e.target, e.outcome.as_str(), e.detail.to_string()])?;
            Ok(c.last_insert_rowid())
        }).await
    }

    /// Newest first.
    pub async fn audit_query(&self, q: Query) -> Result<Vec<Entry>> {
        self.with(move |c| {
            let mut st = c.prepare(
                "SELECT id, ts_ms, actor, action, target, outcome, detail FROM audit
                 WHERE (?1 IS NULL OR action = ?1) AND (?2 IS NULL OR target = ?2)
                   AND (?3 IS NULL OR id < ?3) AND (?4 IS NULL OR ts_ms >= ?4)
                 ORDER BY id DESC LIMIT ?5")?;
            let rows = st.query_map(params![q.action, q.target, q.before, q.since_ms, q.limit.unwrap_or(100).min(1000)], |r| {
                let detail: String = r.get(6)?;
                let outcome: String = r.get(5)?;
                Ok(Entry { id: r.get(0)?, ts_ms: r.get(1)?, entry: NewEntry {
                    actor: r.get(2)?, action: r.get(3)?, target: r.get(4)?, outcome: Outcome::parse(&outcome),
                    detail: serde_json::from_str(&detail).unwrap_or(serde_json::Value::Null) } })
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        }).await
    }
}
