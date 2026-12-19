# Project detector (DD-016)

2026-12-19.

## What it does
- **Files like the CLI picks them**: a folder or a default-named file (`compose.yaml` etc.) also loads the override next to it (`compose.override.yaml`, ...). An explicitly named file (`stack.yaml`) gets no override, the same as `-f`.
- **Resolved by compose itself**: `compose -f <main> [-f <override>] --profile '*' config --format json`, so `include`, overrides, interpolation and `.env` behave exactly like the CLI.
- **Profiles**: every service with its profiles, image and whether it builds; `services` is what a plain `up` starts; `profiles` is the sorted list.
- **Includes**: the files pulled in by `include:` (short and long forms, followed recursively, loops ignored), read from the files' text, for display only.
- `compose up` now passes the override too, so DevDock starts the same thing the CLI would.
- Running projects report the files they were started with (compose's `config_files` label). The project header shows them (`compose.yaml + compose.override.yaml`).

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Unit: include forms, override rules, recursive includes without loops, config parsing with profiles and builds (4) | PASS |
| Live on `spikes/detect-compose`: name, both files, the include, default services `db, web`, profile `dev`; `up` starts db and web, not the profile service, and the override's env is applied | PASS |
| Existing compose and stats live tests, Swift live 12/12 | PASS |
