# Per-container actions and shell

Option (a) from the project thread ("Ok go", 2026-12-18).

## What it does
- **Start / Stop / Restart one container**: buttons in a row under the container table when a container is selected, and the same actions in the table's right-click menu. Uses the Docker API (not compose), with a 10 s stop grace like compose.
- **Open Shell**: opens Terminal with `docker --host <same socket> exec -it <id> sh -c 'command -v bash … && exec bash || exec sh'` (bash if present, else sh). DevDock writes a one-off `.command` file under `$TMPDIR/DevDockShells/` and opens it, so it needs no Automation permission.

## Bug found and fixed
- **Stop timed out** for a container that ignores SIGTERM. Docker waits the 10 s grace period, which equals the client's 10 s HTTP timeout. Stop and restart now use a client with grace + 30 s.

## Tests (2026-12-18)
| Check | Result |
|---|---|
| Rust live: stop (10.7 s, waits out SIGTERM), start, restart (10.3 s), unknown id rejected | PASS |
| Rust live: generated shell command run under `script` (TTY); typed `echo DEVDOCK-$((40+2)) $0` and got `DEVDOCK-42 sh` (busybox has no bash, so it fell back) | PASS |
| Swift live (TSan, no reports): container stop/start through the store reflected in 84/184 ms; unknown id error; `openShell` writes an executable `.command` with the right `exec -it` (Terminal stubbed) | PASS, 8/8 |
| App: selecting a container shows the row with Stop / Restart / Open Shell | PASS (seen in a fresh process) |
| App by hand (after unlock): container Stop → exited, row offers only Start; Start → running, logs resume; Open Shell → Terminal runs `docker exec` on the same socket, `sh` appears in `docker top` | PASS |
| App: Restart button and right-click menu by hand | NOT DONE (Restart covered by Rust live test; menu uses the same view) |

## Notes
- On the first hand-test attempt the button row didn't appear. A fresh launch of the same build showed it, so the first window most likely belonged to an older DevDock process. Not reproduced.
