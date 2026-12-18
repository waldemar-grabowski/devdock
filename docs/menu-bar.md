# Menu-bar mode

## What it does
- **Menu-bar icon** (`MenuBarExtra`, window style): a box with the number of running containers. Empty box when nothing runs, a warning triangle when Docker is unreachable.
- **Panel**: connection status, every project with running counts and **Start/Stop**, idle Recent projects with **Up**, the last error (dismissable), **Open DevDock**, Settings, Quit.
- **Settings** (DevDock → Settings…): "Show DevDock in the Dock" (off = menu-bar app, activation policy `.accessory`) and "Show menu bar icon". Each is disabled while the other is off, so the app can't become unreachable.
- **Closing the window keeps DevDock running** (`applicationShouldTerminateAfterLastWindowClosed` → false).
- The store is created and starts watching at app launch, not when the window appears, so the menu bar stays live with no window open. "Open With" / `open -a` are queued in the app delegate until the store is wired, and go straight to `store.up`. The window selects the project via `store.lastOpened`.

## Tests (2026-12-18)
| Check | Result |
|---|---|
| Swift live tests (TSan): `runningContainers`, `isConnected`, `lastOpened` added to the up/down test | PASS, 7/7, no reports |
| Settings window renders; Dock toggle off → `lsappinfo` type `UIElement`, on → `Foreground`; saved in defaults | PASS (by hand) |
| Close the main window → process keeps running | PASS |
| `open -a DevDock spikes/sample-compose` with the window closed → project up, one window | PASS |
| Menu-bar icon and panel | NOT VERIFIED. The icon was not visible on this Mac's menu bar, which is full (hidden-items chevron, notch). Scripts can't list menu-bar items without Accessibility permission. Needs a look by hand |
