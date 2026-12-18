# Compose up/down from a folder

Chosen in the project thread ("go compose", 2026-12-18).

## What it does
- **Open**: toolbar `+` (file or folder), drag a folder or `compose.yaml` onto the window, Finder "Open With → DevDock", or `open -a DevDock <folder|file>`. A folder is searched for `compose.yaml`, `compose.yml`, `docker-compose.yaml`, `docker-compose.yml` (compose's own order).
- **Up**: `compose config` first (validates, resolves `.env` and the project name), then `compose -f <file> up -d --remove-orphans` in the file's folder.
- **Down…**: asks first, then `compose -p <name> down` (containers and networks; volumes kept). Unknown projects are rejected.
- **Recent**: the last 10 opened compose files (UserDefaults `recentComposeFiles`). Those with no containers appear under "Recent · not running" with **Up**, Show in Finder, and Remove from Recent. Selection follows a project between "Projects" and "Recent" on up/down.

## Engine notes
- All compose calls go through one helper: `docker --host unix://<same socket> compose …`, argv only, env cleared except `HOME` and a fixed `PATH` so credential helpers (`docker-credential-desktop`, `-osxkeychain`) are found when `up` pulls images.
- Compose errors drop the progress lines (" Network x Creating", " Container y Created") and keep the actual error.
- FFI: `inspectComposeFile(path:)`, `composeUp(path:)`, `composeDown(name:)`, all async with `CancelToken`.

## Tests (2026-12-18)
| Check | Result |
|---|---|
| Rust unit: file/folder resolution, preference order, missing file; error-text cleanup | PASS |
| Rust live: inspect (name, services), up (261 ms; `.env` applied, so it ran in the file's folder), working_dir label, down (314 ms), down of unknown project rejected, invalid file → compose's validation message | PASS |
| Swift live (TSan, no reports): up from a folder, recents, down, idle recents, persistence across store instances, bad path error, forget | PASS |
| Hand test in DevDock.app on the sample project (your projects only viewed) | PASS after fixes: `open -a DevDock spikes/sample-compose` brings it up and selects it; Down… confirm removes containers and moves it to Recent with the selection; Up from Recent; Recent survives relaunch |

## Bugs found in the hand test and fixed
1. Opening a folder from outside made SwiftUI create a second window, and both windows ran `up`; the second failed with a container-name conflict. Now there is a single `Window` scene, and the store ignores an `up` for a project that is already busy.
2. Errors were shown as a Swift enum dump with compose's progress lines. Now they are plain text (`ProjectsStore.describe`) without the progress noise.
3. After Down the selection was lost; it now follows the project into Recent.

## Not covered
- The open panel itself was not driven by hand: background UI control could not navigate it past one folder level. The same code path (`up(path:)`) runs for Open With and `open -a`, which were tested.
- Drag and drop onto the window was not tested by hand.
