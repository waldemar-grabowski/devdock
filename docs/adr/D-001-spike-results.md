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

---

# D-001 M0 spike results, macOS run (S1, S2, S3 on Docker Desktop)

Date: 2026-12-18. Run on Waldemar's Mac (Apple Silicon, macOS 27.2): Xcode-beta 27.0 (27A5209h, used via `DEVELOPER_DIR`, the active developer dir is still the Command Line Tools), Apple Swift 6.4.2, cargo 1.100.0, rustup target aarch64-apple-darwin installed. Docker Desktop, engine 29.9.3 (API 1.56). OrbStack and Colima are not installed.
Hours: about 0.4 h wall clock, of which 10 min is the TSan soak.

## S1 UniFFI 0.33 + Swift 6
| Criterion | Result |
|---|---|
| Generated bindings + bridge compile in Swift 6 language mode (complete strict concurrency), `-warnings-as-errors` | PASS. Verified `-swift-version 6` and `-warnings-as-errors` on every target in `swift build -v` |
| #2448 workarounds confined to DevDockFFI/DevDockBridge | PASS. The only ones are UniFFI's own in the generated `devdock_ffi.swift` (`@unchecked Sendable` on handle map and object classes, `nonisolated(unsafe)` vtable). `StreamListener` in DevDockBridge needs none (dropped the `@unchecked Sendable` the skeleton had) |
| Async result delivered on the main actor | PASS (`@MainActor` test, `MainActor.assertIsolated()` after the await) |
| Panic surfaces as `FfiError.Internal`, no abort | PASS (`message == "spike panic"`) |
| Task cancellation stops the Rust future | FAIL. Cancelling the Swift Task 50 ms into a 2,000 ms `slowEcho` has no effect: the await returns `success("x")` after 2.0 s. Cancellation has to be designed explicitly (cancel token export, or `tokio::select!` on a cancel handle) |
| 1,000 events/s callbacks to the main actor via AsyncStream | PASS: 5 s (5,000/5,000, in order), TSan 30 s (30,000/30,000, no reports) |
| 10 min TSan run at 1,000 events/s | PASS: 600,000/600,000 in 600.0 s, in order, no ThreadSanitizer reports |
| Caveat | TSan instruments the Swift side only; the Rust static lib is not built with `-Zsanitizer=thread` |

## S2 Build integration
| Criterion | Result |
|---|---|
| `cargo xtask apple`: static lib, `uniffi-bindgen` (library mode on the `.a`), xcframework, Swift into `swift/Sources/DevDockFFI` | PASS. Bindgen is a `uniffi-bindgen` bin in devdock-ffi behind feature `bindgen`. About 2 s warm, 16 s cold lib build |
| SwiftPM consumes the xcframework (`binaryTarget`), `swift build` + `swift test` | PASS |
| Universal (x86_64) slice, notarization, LLDB, OSLog, CI timing | NOT RUN |
| Note | Needs full Xcode for `xcodebuild -create-xcframework`; set `DEVELOPER_DIR=/Applications/Xcode-beta.app/Contents/Developer` or `xcode-select -s` |

## S3 on Docker Desktop
| Criterion | Result |
|---|---|
| Socket discovery `~/.docker/run/docker.sock` | PASS |
| ping, list by compose label, `/events`, logs, compose config/up/stop/start/down via argv | PASS (`cargo test -p devdock-docker -- --ignored`, 12.7 s) |
| OrbStack, Colima, reconnect/resync | NOT RUN (not installed / not built) |

## Verdict (macOS run)
S1 and S2 work on the toolchain with one real gap: Swift Task cancellation does not reach Rust. That is a design item, not a blocker. S3 passes on a second runtime. Go for M1, with cancellation, TSan on the Rust side, and OrbStack/Colima still owed.

## Follow-up (same day): cancellation fixed
| Item | Result |
|---|---|
| Task cancellation stops the Rust future | PASS with explicit token. Async exports take `cancel: Option<Arc<CancelToken>>`; Rust `select!`s on it and aborts the spawned task, returning `FfiError::Cancelled`. Swift `withRustCancellation` (DevDockBridge) cancels the token from `withTaskCancellationHandler`, inheriting caller isolation (`#isolation`) so Swift 6 accepts it. Task ends 55 ms after cancel of a 2 s call (was 2.0 s). Baseline without token still ignores cancellation, kept as a test |
| TSan 30 s re-run with the new code | PASS, no reports |
| `xtask check-throwing` | Now syn-based (parses `#[uniffi::export]` impls and fns; constructors exempt). Verified it flags a non-throwing `is_cancelled` |
| Rule for M1 | Every async export takes a `CancelToken`; Swift calls go through `withRustCancellation` |
| Still owed | Rust-side TSan (needs a nightly toolchain, not installed), OrbStack/Colima (not installed), reconnect/resync, universal slice, notarization |

## Follow-up 2: remaining gaps
| Item | Result |
|---|---|
| Rust-side TSan | PASS. `cargo +nightly test -Zbuild-std -p devdock-ffi` with `-Zsanitizer=thread`: 6/6, no reports. Also linked a TSan-built static lib into `swift test --sanitize=thread` (30 s at 1,000 events/s, cancellation): 5/5, no reports. Caveat: Rust and Swift each bring a TSan runtime; the combined run linked and ran clean, but I have not proven which runtime instrumented the Rust frames |
| S3 on Colima 0.10 (engine 29.5.2, API 1.54) | PASS via `DOCKER_HOST=unix://~/.colima/default/docker.sock`: discovery, ping, compose-label listing, events, logs, compose up/stop/start/down |
| Finding 3 | `bollard` negotiation handled a third API version (1.54) fine |
| Finding 4 | The compose CLI runs with a cleared env, so it follows the active `docker context`, not the socket the API client chose. Colima's start switches the context. M1 must pass `--host`/`DOCKER_HOST` to the CLI explicitly so API and CLI talk to the same daemon |
| Still owed | OrbStack (not installed), reconnect/resync, universal slice, notarization |
