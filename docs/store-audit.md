# Store and audit log (DD-014, DD-015)

2026-12-19. New crate `rust/crates/devdock-store`. Not wired into the app yet: the cleanup executor (DD-045) is its first user.

## Store (DD-014)
- rusqlite with bundled SQLite, `journal_mode=WAL`, foreign keys on, 5 s busy timeout. Every call runs on `spawn_blocking` (`Store::with`).
- Migrations are SQL files in `migrations/`, embedded with `include_str!`, tracked in `PRAGMA user_version`, each in its own transaction.
- Before migrating a database that already has a schema: `VACUUM INTO <db>.backup-v<old>-<ms>.sqlite`, keeping the newest 3. A fresh database is not backed up.
- A database from a newer DevDock is refused with a readable error instead of being touched.
- Migrations: 0001 audit, 0002 settings (key/value).

## Audit log (DD-015)
- Table `audit(id, ts_ms, actor, action, target, outcome, detail JSON)`. Triggers make it append-only: UPDATE and DELETE abort.
- `audit_append(NewEntry) -> id`, `audit_query(Query { action, target, before, since_ms, limit })`, newest first, paging by id.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Fresh DB: current version, WAL, no backup; settings upsert | PASS |
| Fixture v1 DB with data: migrated to v2, data kept, backup holds v1 + data, reopen makes no new backup | PASS |
| Keeps only the newest 3 backups | PASS |
| Refuses a newer schema | PASS |
| A failing migration rolls back its step and leaves the version | PASS |
| Audit filters, paging, append-only triggers | PASS |
| Property (32 cases): concurrent writers; query returns all entries, ids strictly decreasing, timestamps non-increasing, each writer's order kept | PASS |
| clippy, all targets | clean |
