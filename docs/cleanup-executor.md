# Cleanup executor (DD-045)

2026-12-19. Runs only a cleanup the user approved. UI is DD-046.

## Flow
1. `preview_cleanup` (DD-044) shows the plan and its `plan_id`.
2. The user confirms: `approve_cleanup(plan_id)` issues a **one-time token** for that plan, valid 5 minutes, kept in memory only.
3. `execute_cleanup(scope, options, plan_id, token, typed_volume_names)`:
   - consumes the token (refused if missing, used, expired or for another plan);
   - re-plans from a fresh snapshot and **refuses if the plan id changed** (something started, stopped or appeared);
   - **refuses unless every volume in the plan was typed by name**;
   - removes containers, then images, then volumes, then build cache, never with force (a container that started meanwhile fails instead of being killed);
   - keeps going after a failure, returns each item's result, and sets the outcome to ok, partial or failed.
4. Every run, refusals included, is written to the audit log (`cleanup.execute`, target = project or `runtime`) with each item and error.

Not cancellable once removal starts. The database is `~/Library/Application Support/DevDock/devdock.sqlite` (overridable with `set_store_path`).

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Unit with a fake runtime: order, freed bytes, audit detail, single-use token | PASS |
| Unit: partial and total failure continue and are recorded | PASS |
| Unit: bad, foreign and stale tokens, changed plan, untyped or mistyped volume all remove nothing and are audited | PASS |
| Live on `spikes/cleanup-compose`: running project plans nothing; a plan approved then invalidated by `start` is refused; untyped volume refused; confirmed run removes the container and volume, the project disappears, **nothing outside the test project changed**, audit = ok, refused, refused | PASS |
| FFI builds, bindings regenerated, Swift builds | PASS |
