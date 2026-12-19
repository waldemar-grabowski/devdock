# Log viewer and stream hardening (DD-035, DD-078)

2026-12-19.

## Log viewer (DD-035)
- Keeps the newest **100,000** lines per container (trimmed in chunks; "oldest N trimmed" shown).
- **Search** filters lines (case-insensitive) with a match count.
- **Copy** copies all lines, or only the matching ones while searching.
- **Follow** toggle: auto-scroll to the newest line, or stay put to read.

## Stream hardening (DD-078)
- Rust splits chunks into lines (a chunk can hold several lines or end mid-line; CRLF handled) and sends **batches**: up to 1000 lines, or every 50 ms while lines arrive. One FFI crossing per batch instead of per line.
- **Backpressure**: at most 200,000 lines wait for the main actor. Beyond that a batch is dropped and **counted** ("N dropped" in the toolbar) rather than lost silently; memory stays bounded.

## Tests (2026-12-19)
| Check | Result |
|---|---|
| Unit: line splitting across chunks, CRLF, trailing partial line | PASS |
| Rust soak on `spikes/logs-compose`: 100,000 lines arrive in order, none lost or duplicated, in 100 batches | PASS |
| Swift soak through the bridge: 100,000 lines in 0.24 s, 0 dropped, first/last correct; search count; a 10k-line buffer keeps the newest and counts the trimmed ones exactly | PASS |
| Swift live 15/15 | PASS |
| Viewer by hand | NOT DONE |
