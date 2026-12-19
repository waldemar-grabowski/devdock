-- Small key/value settings owned by the core (UI preferences stay in UserDefaults).
CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
