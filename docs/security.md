# Security model (DD-050)

DevDock runs other programs (docker compose, lsof, git) on behalf of the user. These rules keep that safe, and tests enforce them.

## Process execution
- Every child process goes through `devdock_docker::runner::Cmd`:
  - absolute program paths only;
  - shells and interpreters (`sh`, `bash`, `zsh`, `env`, `osascript`, …) are refused;
  - arguments go as argv, never through a shell, so metacharacters stay literal;
  - the environment is cleared and only named variables are passed;
  - every call has a timeout, and the child is killed when its handle drops.
- `rust/clippy.toml` bans `std::process::Command::new`, `tokio::process::Command::new` and `libc::system`. Gate: `cargo clippy --workspace --lib --bins -- -D clippy::disallowed_methods`. Test fixtures may spawn processes directly.
- The single exception is the text of the "Open shell" terminal command. It is built with `engine::shell_quote`, and a test runs it through `/bin/sh` with hostile input to prove the quoting holds.

## Source gates (`tests/security.rs`)
- Rust: no `sh -c`, no `Command::new(`, no `osascript` outside the runner.
- Swift: no `Process(`, `NSTask`, `NSAppleScript`, `system(`, `popen(`, `dlopen(`.
- A line can opt out only with a `security-allow` comment that gives the reason.

## Untrusted project content
- Opening or inspecting a folder runs none of its tooling: no npm/composer scripts, no Makefile, no git hooks and no fsmonitor (`core.hooksPath=/dev/null`, `core.fsmonitor=false`, `GIT_OPTIONAL_LOCKS=0`).
- Compose `include:` entries are listed. Only `.yaml`/`.yml` files are read, and paths are canonicalised before use.
- Inspecting a compose file never starts it.
- Project and folder names reach compose only as single argv items. Ignored live tests try injection through both.

## Destructive actions
See `cleanup` and `executor`: a plan, one-time approval, re-plan before execution, typed names for volumes, no force, and an append-only audit log.

## Property and fuzz tests (DD-082)
`tests/parsers_prop.rs` feeds arbitrary and structured random input to every parser of outside data: lsof, git status, compose config JSON, log timestamps, log line splitting and shell quoting. Each parser must never panic, and must keep its invariants (for example, line splitting does not depend on how the stream was chunked). The seed corpus in `tests/corpus/<parser>/` replays on every run; add a file there for each new bug found. This work found and fixed three bugs: a timestamp overflow, a panic on a multibyte lsof field tag, and port 0 being accepted.
