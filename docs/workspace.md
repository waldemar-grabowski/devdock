# Git status and package manifests (DD-017, DD-018)

2026-12-19. Read-only.

## What it does
The project header shows the project folder's git branch, ahead/behind its upstream, changed, untracked and conflicted file counts ("clean" when none), and the kinds of package manifests found in the folder (Node, Rust, Go, Python, PHP, Ruby, Java, Kotlin, Elixir, Swift, Deno). It loads when a project is selected.

## How
- `git status --porcelain=v2 --branch` by argv, empty environment, `GIT_OPTIONAL_LOCKS=0` (never takes the index lock), 5 s timeout.
- **No code from the repository runs**: `-c core.fsmonitor=false -c core.hooksPath=/dev/null`. Checked by hand that a plain `git status` does run a repo-configured fsmonitor script; the test plants one and asserts it did not run.
- Manifests: file names directly in the folder only; nothing is read or executed.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Unit: porcelain v2 parsing (branch, upstream, ahead/behind, changed, renames, conflicts, untracked, detached) | PASS |
| Real temp repo: counts, not-a-repo → none, hostile fsmonitor not run, manifests | PASS |
| Swift live: this repo's branch and Package.swift; `/` is not a repo; 13/13 | PASS |
