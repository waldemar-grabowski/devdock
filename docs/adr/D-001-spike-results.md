# D-001 M0 spike results (partial, Linux only)

Date: 2026-12-18. Run on a Linux cloud container (no macOS, no Xcode, no Swift). Model: Sonnet 5.5 (routing: Tier 2 for scaffolding; Tier 3 review of FFI still owed to the founder).
Hours: not measured.

## S1 UniFFI 0.33 + Swift 6: NOT VERIFIED (Rust half only)
| Criterion | Result |
|---|---|
| Surface: sync, async, callback listener, panicking export | Built in `rust/crates/devdock-ffi`; 4 Rust tests pass |
| Panic surfaces as `FfiError::Internal`, no abort | PASS in Rust (`catch_unwind` guard); Swift side untested |
| `xtask` rejects non-throwing exports | PASS (`cargo xtask check-throwing`; crude line scan, replace with a syn-based check) |
| 1,000 events/s callback | PASS for 1,000 events in Rust; 10 min TSan run NOT RUN (needs Swift) |
| Swift 6 strict concurrency, warnings-as-errors, #2448 workarounds, main-actor delivery, Task cancellation stops Rust future | NOT RUN. `swift/` is an uncompiled skeleton |
| Note | The async export awaits a spawned task; dropping the future does not abort it. Cancellation needs explicit work (a likely leak, to be bounded) |

## S2 Build integration: NOT VERIFIED
`cargo xtask apple` only builds the aarch64-apple-darwin static lib (not even run here). Bindgen, xcframework, SwiftPM, notarization, LLDB, OSLog, CI timing: all need macOS.

## S3 Docker socket + compose: PARTIAL (one runtime, Linux Docker Engine 29.9.3)
| Criterion | Result |
|---|---|
| Socket discovery | PASS on `/var/run/docker.sock`; Docker Desktop, OrbStack, Colima paths are guesses, untested |
| ping, list by compose label, `/events`, logs stream | PASS (bollard 0.22.0) |
| `docker` binary without PATH, `compose config --format json`, `stop`, `start` via argv | PASS (env cleared) |
| Finding 1 | bollard's default API version (1.57) was rejected by this daemon (max 1.56); `negotiate_version()` is required |
| Finding 2 | `events()` stream is lazy and connects on first poll; actions before that are missed, which matters for the reconnect/resync design |
| Reconnect and resync, three runtimes, label parity | NOT RUN |

## Verdict
No go/no-go can be made. S3 is encouraging on one runtime. S1 and S2 are the risky parts and have to be run on Waldemar's Mac: install Xcode, add the bindgen and xcframework steps to `xtask apple`, compile `swift/` under Swift 6 strict concurrency, run TSan.
