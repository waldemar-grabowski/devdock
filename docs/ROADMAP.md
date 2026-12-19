# Remaining roadmap (from the blueprint, 12-development-roadmap.md and 17-initial-backlog.md)

Copied here 2026-12-19 so it is available on the Mac. Order is the build order.

## Done
- M0/M1/M2-part-1: Rust core via UniFFI, engine with watch/reconnect/resync, start/stop/restart, logs, compose up/down with recents, menu bar, universal build and icon, per-container actions and shell, CPU and memory, port and process attribution, disk usage per project (DD-043).

## M3 remainder (ports, disk, safe cleanup)
1. ~~DD-043 Disk usage per project~~ (docs/disk-usage.md)

2. ~~DD-044~~ (docs/cleanup-planner.md) Cleanup planner: an OperationPreview listing exact objects and bytes; preview only, zero side effects (test asserts no mutating runtime call).
3. ~~DD-045~~ (docs/cleanup-executor.md) Cleanup executor: runs only an approved plan with a confirmation token; volume deletion requires the typed volume name; partial failure recorded; audit entries. Needs DD-015.
4. ~~DD-046~~ Cleanup UI: preview, confirm, result.

## Foundations (check the repo first)
5. ~~DD-014~~ (docs/store-audit.md) devdock-store: rusqlite (bundled, WAL, spawn_blocking), embedded migrations, VACUUM INTO backup before each migration (keep 3), fixture-DB migration tests.
6. ~~DD-015~~ (docs/store-audit.md) Audit log in the store with a query API and an ordering property test.
7. ~~DD-016~~ (docs/project-detector.md) Project detector: compose files incl. include, profiles, multi-file, via compose config.
8. ~~DD-017, DD-018~~ (docs/workspace.md) DD-017 Git status per project (`git --porcelain`, P1). DD-018 package manifest detection, read-only (P1).
9. ~~DD-080~~ (docs/reconciliation.md) DD-080 State reconciliation: one state machine over compose, runtime and events; drift detection, resync after reconnect or sleep/wake; stale state visibly marked.
10. ~~DD-036~~ (docs/failure-handling.md) DD-036 Failure handling F1–F6, each tested with a user-readable message through the bridge.
11. ~~DD-035, DD-078~~ (docs/log-viewer.md) DD-035 Log viewer: follow, search, copy, 100k-line buffer. DD-078 FFI stream hardening: backpressure, 100k-line soak.

## M4 hardening, packaging, docs
12. ✅ DD-050 Security test suite: banned-API gate (no `sh -c`, clippy disallowed-methods, Swift grep gate), injection, traversal, no-auto-run, FFI boundary.
13. ✅ (PR pending) DD-082 Property and fuzz tests: path normalisation, project names, service names, labels; corpus committed.
14. DD-081 Diagnostics export: user-initiated, redacted, preview, no network, secrets canary test.
15. DD-075/DD-012 Two-toolchain CI on macos-14 arm64, under 20 minutes.
16. DD-051 Performance baselines and nightly regression (P1).
17. ✅ (PR pending) DD-085 Dark mode, design tokens, empty and error states. DD-055 accessibility pass (P1).
18. DD-086 Onboarding first-run flow.
19. DD-056 README, user docs, screenshots, runtime setup guides. DD-062 issue templates and labels. ✅ (PR pending)
20. Later (P2): DD-070 read-only `.env` visibility.

## Blocked on Waldemar
Signing/notarization/release (DD-052, DD-079), Sparkle (DD-053), Homebrew cask (DD-054), LICENSE and policy files (DD-010), Sponsors (DD-061), launch and retrospective (DD-060, DD-083, DD-084), user validation (DD-001, DD-002).

## Rules
No destructive operation without explicit confirmation. argv only, no shell. Tests never touch the user's own projects: use `spikes/` projects only.

## Cross-platform (decided 2026-12-19)
One Tauri 2 UI for macOS and Linux, on the shared Rust core. Steps:
1. ✅ (PR pending) Portable core: `platform.rs` (runtime sockets, ports via /proc on Linux, data dir), tests passing on Linux.
2. ✅ (PR pending) Tauri app in `desktop/` with the project dashboard.
3. ✅ (PR pending) Ports, Disk, Cleanup, Activity, Settings, tray, open and drop compose files.
4. CI on macOS and Linux.
5. Remove the Swift app once Tauri covers everything.
