# Cleanup planner (DD-044)

2026-12-19. Preview only: nothing is removed. Running a plan is DD-045, the UI is DD-046.

## What it does
`cleanup::plan(snapshot, scope, options)` returns an `OperationPreview`: the exact objects (ids the executor will pass to the runtime), bytes each frees, why each qualifies, a total, and what was kept and why.

- **Project scope**: the project's stopped containers (running, restarting and paused are kept); images used only by those containers, or built for the project and unused; with `volumes`, the project's volumes and anonymous volumes no remaining container mounts. Never anything another project or a plain container still uses.
- **Runtime scope**: dangling images only, plus unused build cache when asked. Removes no containers or volumes.
- Defaults: images on, volumes **off** (they hold data), build cache off and runtime scope only.
- `plan_id`: a stable FNV-1a digest of scope and items. The executor will refuse a plan whose id no longer matches a fresh preview.

## No side effects
- `plan` is a pure function of a disk-usage snapshot and takes no runtime handle.
- `tests/cleanup_is_pure.rs` fails the build if `cleanup.rs` contains a mutating call (`.remove_`, `.prune_`, `.delete_`, `.kill_`, `.stop_container`, `.create_`, `Command::new`, `Docker::connect`).
- `tests/cleanup_live.rs` fingerprints every container (with state), image and volume, previews 4 times, and checks nothing changed.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Unit: exact objects for a project, opt-in images/volumes, never touches other projects, runtime scope, stable plan id, empty/unknown (6) | PASS |
| Static purity gate | PASS |
| Live on `spikes/cleanup-compose` (stopped): plan = its container and volume, busybox kept because other containers use it; runtime unchanged after 4 previews | PASS |
| FFI `preview_cleanup` builds; Swift package builds | PASS |
