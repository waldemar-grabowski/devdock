-- Audit log: one row per user-visible operation (DD-015). Append-only.
CREATE TABLE audit (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms     INTEGER NOT NULL,
  actor     TEXT    NOT NULL,
  action    TEXT    NOT NULL,
  target    TEXT    NOT NULL,
  outcome   TEXT    NOT NULL CHECK (outcome IN ('ok', 'failed', 'partial', 'refused')),
  detail    TEXT    NOT NULL DEFAULT '{}'
);
CREATE INDEX audit_action ON audit(action, id);
CREATE INDEX audit_target ON audit(target, id);
CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit BEGIN SELECT RAISE(ABORT, 'audit is append-only'); END;
CREATE TRIGGER audit_no_delete BEFORE DELETE ON audit BEGIN SELECT RAISE(ABORT, 'audit is append-only'); END;
