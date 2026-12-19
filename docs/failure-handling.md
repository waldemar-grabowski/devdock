# Failure handling F1–F6 (DD-036)

2026-12-19. Scenarios from the blueprint's testing plan (14-testing-and-quality.md §2.6). F7–F10 are out of scope here.

Errors are classified once in Rust (`EngineError::kind() -> FailureKind`), carried through the bridge (`ConnectionState.disconnected(reason, retryInMs, kind)` and `FfiError.Failure(kind, message)`), and Swift picks the state from the kind. Every message is written for the user.

| | Scenario | What the user sees | Test |
|---|---|---|---|
| F1 | Docker not installed / socket missing | Sidebar shows "No container runtime found" with what to install (Docker Desktop, OrbStack, Colima) and links; badge "No runtime". Retries with backoff (500 ms, 1 s, ... 8 s); nothing is spawned. | `failures_live::f1_no_runtime` (always runs) |
| F2 | Daemon stops mid-session | Badge "Runtime disconnected · retry in N s"; the list stays but is dimmed with "Runtime disconnected. Showing state from HH:MM; it may be out of date" (never green while disconnected); reconnects and resyncs on its own. Message: "lost the connection to the container runtime (it stopped or restarted)". | `f2_daemon_stops_and_returns`: a socket proxy to the real daemon is shut down, then replaced |
| F3 | Socket permission denied | "Can't open the Docker socket" naming the exact path and what to check. | `f3_permission_denied`: a real socket with mode 000 (always runs) |
| F4 | `docker compose` missing or older than 2.20 | Open/Up disabled, with the reason in the sidebar and the button's tooltip. | `f4_compose_missing_or_old` (always runs), `f4_real_compose_is_supported` |
| F5 | Compose file invalid or deleted while open | The project row says "broken: compose file missing"; idle recents with a missing file show "broken" (kept, so the user can restore the file); invalid files give compose's own error. Every other project is unaffected; stop/down by name still work. | `f5_broken_project_others_unaffected` |
| F6 | Log stream disconnects | Logs resume from the last timestamp: no gap, no repeated line. Docker logs are read with timestamps; the position is (timestamp, lines with that timestamp). | `f6_log_resume_no_gaps_no_duplicates` (4 drops, 1,400+ lines checked in order) and Swift `failuresThroughBridge` |

Swift `failuresThroughBridge` also checks F4 and F5 through the FFI (kind and message) and F6 with `LogTail` across a reconnect.

## Also fixed on the way
- The `compose` test helper passes a PATH, so image pulls can find Docker's credential helper.
- Two live tests that bring the same project up in parallel retry instead of failing on compose's race.
- `ports` Swift test waits for the container to run before reading its ports (the first snapshot can come mid-create).

Not checked by hand: the onboarding screen and banners in the app.
