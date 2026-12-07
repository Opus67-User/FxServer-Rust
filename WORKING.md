# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | Ready for review | 2026-12-07 | The independent network worker matched all 13 live Windows FXServer 38781 records with two GTA V Legacy 3889 sessions on each runtime. Both deletions were visible before the Lua callback returned. The previous Rust executable failed the revised fixture. Formatting, Clippy, 205 debug and release tests each, and 63 startup records passed. Doors and pickups remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/d62e07d21016ac9e2b428b980d9ca080645cfd87) |
| Implement Lua console output natives | Pandatean | Codex | [codex/console-output-natives](https://github.com/Pandatean/FxServer-Rust/tree/codex/console-output-natives) | Ready for review | 2026-12-07 | Named and hash console buffer and listeners implemented. Seven live records matched Windows FXServer 38781. Formatting, Clippy, 207 debug and release tests each, five comparator tests, inventory verification, and 63 startup records passed. Three existing external-driver tests were ignored. Rust captures Lua output and routed administration diagnostics, keeps at most 1 MiB, and suppresses recursive listener delivery. [Change](https://github.com/Pandatean/FxServer-Rust/commit/c2bc6e1fc08976bc261e74c940061e60e6fe306b) |
