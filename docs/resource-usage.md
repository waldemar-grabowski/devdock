# Resource usage (CPU and memory per container)

Option (b), 2026-12-19.

## What it does
- The container table has **CPU** and **Memory** columns. CPU is in `docker stats` terms: 100% = one core. Memory excludes page cache (`usage - inactive_file`), like `docker stats`. Hovering shows the limit.
- The menu bar menu shows the total for all running compose containers in its header, and CPU and memory per project in each row.
- A sample every 2 s, only while the window or the menu is open. Views count themselves in and out, so nothing is polled in the background.
- Rust: `stats::sample` fetches one stats snapshot per running compose container in parallel. `watch_stats` reuses one client and reconnects after an error. FFI: `watch_stats(interval_ms, StatsListener)` returns a cancellable `Subscription`.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Rust live: a busybox container spinning one core and holding 64 MiB in /dev/shm reads 99.9% CPU and 66.6 MiB; 3 containers sampled in 1.06 s | PASS |
| Swift live (TSan, no reports): first sample after 2.05 s, per-project and total sums, `stopStats` clears; 9/9 tests | PASS |
| App by hand: burn-demo shows CPU 100%, Memory 66.1 MB | PASS |
| Menu bar header and rows by hand | NOT DONE (I can't see the icon in the crowded menu bar; it uses the same store values) |
| Sampling stops when the window and menu are closed | NOT checked by hand |
