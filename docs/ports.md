# Ports and process attribution

Roadmap: port and process attribution per project, 2026-12-19.

## What it does
- The container table has a **Ports** column: each published port is a link that opens `http://localhost:<port>` (`8080→80` when host and container ports differ).
- The menu bar shows each project's published ports in its row (`:8084`).
- **Ports window** (toolbar button, menu bar "Ports", ⇧⌘P): every listening TCP port on the Mac with process, PID, address, and the compose project, service and container port that publishes it. Filter by All / Compose / Other processes, search, right-click to open in the browser or copy port/PID.
- A warning triangle marks a **conflict**: a running compose service publishes the port, but a non-runtime process holds it, or nothing listens on it.
- Refreshes every 3 s, only while the Ports window is open.

## How
- Rust `ports` module: published ports come from the container list we already fetch (IPv4/IPv6 duplicates folded). Host listeners come from `/usr/sbin/lsof -nP -iTCP -sTCP:LISTEN -F pcn` (argv, no shell, empty env). `attribute` joins them by port; when both a runtime forwarder (`com.docker.backend`, vpnkit, OrbStack Helper, limactl, ssh) and another process listen on a port, the other process is shown.
- FFI: `ContainerInfo.ports` and `list_ports(cancel)`.
- Limits: without admin rights lsof only sees the user's own processes, so a port held by a root daemon is not listed. UDP is not covered.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Rust unit: lsof parsing, attribution, conflicts, non-runtime holder wins, IPv6 dedup (5) | PASS |
| Rust live `ports_live`: test project publishes 18080, attributed to `devdock-ports-test/web :80` held by `com.docker.backend`; the test's own listener shows its own pid; gone after `down`. 22 ports in 49 ms | PASS |
| Rust workspace with `--include-ignored` | PASS |
| Swift live `portsAttribution` plus all existing live tests (10/10) | PASS |
| App by hand (Ports window, links) | NOT DONE: built `DevDock.app`, not clicked through |

The test project is `spikes/ports-compose` (busybox httpd on 18080).
