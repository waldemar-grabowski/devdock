# DevDock

A desktop app for your local Docker Compose projects, on macOS and Linux. See which projects are running, what they use, which ports they hold and how much disk they take, follow their logs, and clean up safely.

![DevDock project view, dark](docs/screenshots/desktop-dark.png)

## What it does

- **Projects:** every compose project on your runtime, with its containers, CPU and memory, ports and git state. Start, stop, restart, up and down.
- **Logs:** live logs for a project or one service, with levels and search.
- **Ports:** which process and which project holds each listening port, with conflicts highlighted.
- **Disk usage:** images, volumes, containers and build cache per project.
- **Cleanup:** you see exactly what would be removed before anything is. Volumes need their names typed. DevDock refuses if anything changed since the preview, and every clean-up goes in the Activity log.
- **Diagnostics:** a redacted text report for bug reports that you read before copying or saving. Nothing is sent anywhere.
- **Menu bar / tray:** closing the window keeps DevDock running.

| Ports | Disk usage |
|---|---|
| ![Ports](docs/screenshots/ports-dark.png) | ![Disk usage](docs/screenshots/disk-dark.png) |

## Requirements

- A Docker-compatible runtime: Docker Desktop, OrbStack, Colima, Rancher Desktop or Docker Engine on Linux. DevDock finds the socket on its own and honours `DOCKER_HOST`.
- The `docker` CLI with the compose plugin, for up and down.

## Safety

- DevDock runs programs with argument lists only, never through a shell.
- It never starts anything you did not ask for.
- It never removes anything without a preview and your confirmation.

See [docs/security.md](docs/security.md).

## Build from source

You need Rust (stable) and Node 22. On Linux, also install `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev` and `librsvg2-dev`.

```bash
cd desktop
npm ci
npm run tauri dev      # run with hot reload
npm run tauri build    # app bundle in src-tauri/target/release/bundle
```

Core tests:

```bash
cd rust
cargo test --workspace                       # unit and property tests
cargo test --workspace -- --include-ignored  # also against your live runtime
```

## Layout

- `rust/`: the engine (`devdock-docker`), the store and audit log (`devdock-store`), and the bindings (`devdock-ffi`).
- `desktop/`: the Tauri 2 app, with a Svelte front end.
- `docs/`: design notes per feature and the [roadmap](docs/ROADMAP.md).
- `spikes/`: sample compose projects for testing.

## Status

Pre-release. Signed builds and a license come before the first release.
