# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | Ready for review | 2026-12-07 | Script deletions now use the OneSync worker. All six object pool observations match Windows FXServer 38781 without connected clients, including the immediate and settled deletion results. Formatting, Clippy, 203 debug and release tests each, Python checks, and 63 startup records passed. Live client-created objects remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/12fcb01b2ef1e98b9bfafada2385fe63a5403eab) |
| Verify the native call bridge category | Pandatean | Codex | codex/verify-native-bridge | In progress | 2026-12-07 | OneSync RPC hash dispatch and stock argument/result probes, plus live colshape delivery. GetAllObjects is handled on its separate review branch. |
