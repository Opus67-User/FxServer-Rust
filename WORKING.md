# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | Ready for review | 2026-12-07 | The independent network worker matched all 13 live Windows FXServer 38781 records with two GTA V Legacy 3889 sessions on each runtime. Both deletions were visible before the Lua callback returned. The previous Rust executable failed the revised fixture. Formatting, Clippy, 205 debug and release tests each, and 63 startup records passed. Doors and pickups remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/d62e07d21016ac9e2b428b980d9ca080645cfd87) |
| Verify the remaining 1.5x benchmark targets | Pandatean | Codex | [codex/verify-benchmark-targets](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-benchmark-targets) | Ready for review | 2026-12-07 | Commit d762bff caches dynamic status JSON. Isolated preparation measured 17-20x faster; HTTP results were mixed. Rejected write coalescing after a concurrent keep-alive regression. Both FXServer 38781 runs passed checksum and HTTP checks; all three 1.5x targets remain open. Fmt, Clippy, 204 debug and release tests each, Python checks, and 63 startup records passed. |
