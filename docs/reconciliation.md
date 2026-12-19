# State reconciliation (DD-080)

2026-12-19.

## What it does
- **One reconciler** (`reconcile.rs`) takes every source of truth and produces the one snapshot the UI shows: the list after a (re)connect, debounced container events, a **drift check every 30 s**, and a **nudge** (wake from sleep, or the Refresh button). Every source ends in a full relist that replaces the previous snapshot, so a container can't appear twice or linger as a ghost; ids are also de-duplicated defensively.
- **Drift**: a drift check or nudge that finds a change no event announced counts as drift (missed events, or the runtime changed while the Mac slept) and is reported.
- **Sleep/wake**: the app nudges on `NSWorkspace.didWakeNotification`. If the connection died while asleep, the relist fails (15 s timeout), and the watcher reconnects and resyncs; a nudge during backoff retries at once.
- **Stale state is visible**: while disconnected the project list stays but is dimmed, with "Showing state from HH:MM. Not connected." A reconnect always republishes, clearing it.
- Refresh button next to the connection badge.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Unit: publish rules, drift counting, duplicate and empty handling | PASS |
| Property: any sequence of lists from any source, the shown state equals the latest list, never a duplicate id | PASS |
| Live: connect, drift check (no change, no drift), nudge, stop/start events; every snapshot has unique ids | PASS |
| Swift live: first sync, Refresh relists in 0.2 s, stale flag off while connected; 14/14 | PASS |
| Sleep/wake on a real Mac, and the stale banner | NOT DONE by hand |
