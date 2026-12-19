# Disk usage per project (DD-043)

2026-12-19. Read-only: nothing deletes anything (that is DD-044 to DD-046).

## What it does
- **Disk Usage window** (toolbar): one row per compose project with its total, split into containers (writable layers), images only that project uses, and volumes. Expand a row for each image and volume. Runtime totals and build cache at the top.
- Images used by another project or a non-compose container are marked **shared** and not counted in the project's total, so totals don't double count. Volumes not mounted by any container are marked **unused**. Volumes the runtime hasn't measured show "not measured".
- Scans when the window opens and on **Rescan**; **Cancel** stops a scan (the window closing cancels too).

## How
- Rust `disk` module: one `/system/df?verbose=1` call (120 s timeout, since measuring volumes can be slow). `aggregate` is pure and does the grouping: containers by the compose project label; images by which projects' containers use them; volumes by the project label, or for anonymous volumes by the single project whose containers mount them.
- FFI `disk_usage(cancel)` returns `DiskReportInfo`; Swift `ProjectsStore.scanDisk()` / `cancelDiskScan()`.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Rust unit: grouping, shared images (other project and non-compose), anonymous volumes, unmeasured volumes, unattributed objects, empty input, daemon JSON parsing (5) | PASS |
| Rust live `disk_live`: test project listed with busybox:1.36; whole runtime in 152 ms, 5 projects | PASS |
| Swift live `diskUsageScanAndCancel` (cancel, then a full scan) and all other live tests, 11/11 | PASS |
| App by hand | NOT DONE: builds, not clicked through |
