# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | Ready for review | 2026-12-07 | The independent network worker matched all 13 live Windows FXServer 38781 records with two GTA V Legacy 3889 sessions on each runtime. Both deletions were visible before the Lua callback returned. The previous Rust executable failed the revised fixture. Formatting, Clippy, 205 debug and release tests each, and 63 startup records passed. Doors and pickups remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/d62e07d21016ac9e2b428b980d9ca080645cfd87) |
| Implement local player connection deferrals | Pandatean | Codex | [codex/local-connection-deferrals](https://github.com/Pandatean/FxServer-Rust/tree/codex/local-connection-deferrals) | Ready for review | 2026-12-07 | Commit 903ee43. Matched 15 HTTP records in seven FXServer 38781 cases and two live GTA V Legacy 3889 joining records per server. The Rust test confirms abandoned admission cleanup. Fmt, Clippy, 205 debug and release tests each, Python checks, and 63 startup records passed. Adaptive Cards, signed admission, and drop lifecycle remain open. |
| Implement Adaptive Card deferrals | Pandatean | Codex | [codex/local-connection-deferrals](https://github.com/Pandatean/FxServer-Rust/tree/codex/local-connection-deferrals) | Ready for review | 2026-12-07 | Commit 09f9dd7. Matched two FXServer 38781 HTTP card cases including Lua callbacks, acceptance, rejection and invalid submissions. Fmt, Clippy, 205 debug and release tests each, Python checks, and 63 startup records passed. GTA V card UI remains untested. |
