# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | Ready for review | 2026-12-07 | The independent network worker matched all 13 live Windows FXServer 38781 records with two GTA V Legacy 3889 sessions on each runtime. Both deletions were visible before the Lua callback returned. The previous Rust executable failed the revised fixture. Formatting, Clippy, 205 debug and release tests each, and 63 startup records passed. Doors and pickups remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/d62e07d21016ac9e2b428b980d9ca080645cfd87) |
| Implement PrintStructuredTrace | Pandatean | Codex | [codex/structured-trace-native](https://github.com/Pandatean/FxServer-Rust/tree/codex/structured-trace-native) | Ready for review | 2026-12-07 | Named and hash binding emit to inherited descriptor 3. 18 normalized Windows FXServer 38781 records matched, with one JSON parse diagnostic per runtime. Formatting, Clippy, 208 debug and release tests each, five comparator tests, inventory verification, and 63 startup records passed. Three existing external-driver tests were ignored. Runtime source metadata, parse diagnostic details, and queue bounds are documented. [Change](https://github.com/Pandatean/FxServer-Rust/commit/e791114aa4ab681f23d05d214fc723b28caa5ee9) |
