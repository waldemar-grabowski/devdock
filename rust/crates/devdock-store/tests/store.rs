use devdock_store::{audit::{NewEntry, Outcome, Query}, backups, migrate, Store, StoreError, MIGRATIONS, BACKUPS_KEPT};
use rusqlite::Connection;

fn entry(action: &str, target: &str) -> NewEntry {
    NewEntry { actor: "user".into(), action: action.into(), target: target.into(), outcome: Outcome::Ok, detail: serde_json::json!({"n": 1}) }
}

/// A v1 database (only the first migration) with data in it, as an older DevDock would have left it.
fn v1_fixture(path: &std::path::Path) {
    let mut c = Connection::open(path).unwrap();
    migrate(&mut c, path, &MIGRATIONS[..1]).unwrap();
    c.execute("INSERT INTO audit(ts_ms, actor, action, target, outcome, detail) VALUES (1, 'user', 'compose.down', 'shop', 'ok', '{}')", []).unwrap();
}

#[tokio::test]
async fn fresh_db_is_current_wal_and_not_backed_up() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("devdock.sqlite");
    let s = Store::open(&p).await.unwrap();
    assert_eq!(s.schema_version().await.unwrap(), MIGRATIONS.len() as u32);
    assert_eq!(s.with(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))?)).await.unwrap(), "wal");
    assert!(backups(&p).unwrap().is_empty());
    s.set_setting("k", "v1").await.unwrap();
    s.set_setting("k", "v2").await.unwrap();
    assert_eq!(s.get_setting("k").await.unwrap().as_deref(), Some("v2"));
    assert_eq!(s.get_setting("missing").await.unwrap(), None);
}

#[tokio::test]
async fn migrates_fixture_keeping_data_and_backs_up_first() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("devdock.sqlite");
    v1_fixture(&p);
    let s = Store::open(&p).await.unwrap();
    assert_eq!(s.schema_version().await.unwrap(), 2);
    let rows = s.audit_query(Query::default()).await.unwrap();
    assert_eq!((rows.len(), rows[0].entry.target.as_str()), (1, "shop"));
    // backup holds the v1 schema and the data
    let b = backups(&p).unwrap();
    assert_eq!(b.len(), 1);
    let bc = Connection::open(&b[0]).unwrap();
    assert_eq!(bc.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), 1);
    assert_eq!(bc.query_row("SELECT count(*) FROM audit", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    // reopening a current db makes no new backup
    drop(s);
    Store::open(&p).await.unwrap();
    assert_eq!(backups(&p).unwrap().len(), 1);
}

#[tokio::test]
async fn keeps_only_newest_three_backups() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("devdock.sqlite");
    let c = Connection::open(&p).unwrap();
    let mut made = vec![];
    for v in 0..5 { made.push(devdock_store::backup(&c, &p, v).unwrap()); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let left = backups(&p).unwrap();
    assert_eq!(left.len(), BACKUPS_KEPT);
    assert_eq!(left, made[2..].to_vec());
}

#[tokio::test]
async fn refuses_newer_schema() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("devdock.sqlite");
    Connection::open(&p).unwrap().pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(Store::open(&p).await, Err(StoreError::TooNew { found: 99, .. })));
}

#[tokio::test]
async fn failed_migration_rolls_back_that_step() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("x.sqlite");
    let mut c = Connection::open(&p).unwrap();
    let bad: &[&str] = &[MIGRATIONS[0], "CREATE TABLE t(a); THIS IS NOT SQL;"];
    assert!(migrate(&mut c, &p, bad).is_err());
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), 1);
    assert!(c.query_row("SELECT 1 FROM sqlite_master WHERE name = 't'", [], |r| r.get::<_, i64>(0)).is_err());
}

#[tokio::test]
async fn audit_is_append_only_and_filterable() {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(d.path().join("a.sqlite")).await.unwrap();
    s.audit_append(entry("compose.down", "shop")).await.unwrap();
    s.audit_append(NewEntry { outcome: Outcome::Partial, ..entry("cleanup.execute", "shop") }).await.unwrap();
    s.audit_append(entry("cleanup.execute", "blog")).await.unwrap();
    let q = s.audit_query(Query { action: Some("cleanup.execute".into()), ..Default::default() }).await.unwrap();
    assert_eq!(q.iter().map(|e| e.entry.target.as_str()).collect::<Vec<_>>(), vec!["blog", "shop"]);
    assert_eq!(q[1].entry.outcome, Outcome::Partial);
    assert_eq!(q[1].entry.detail, serde_json::json!({"n": 1}));
    let shop = s.audit_query(Query { target: Some("shop".into()), limit: Some(1), ..Default::default() }).await.unwrap();
    assert_eq!(shop.len(), 1);
    assert_eq!(shop[0].entry.action, "cleanup.execute");
    let older = s.audit_query(Query { before: Some(shop[0].id), ..Default::default() }).await.unwrap();
    assert_eq!(older.len(), 1);
    assert!(s.with(|c| Ok(c.execute("UPDATE audit SET target = 'x'", [])?)).await.is_err());
    assert!(s.with(|c| Ok(c.execute("DELETE FROM audit", [])?)).await.is_err());
}
