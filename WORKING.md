# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | In progress | 2026-12-07 | Test deletion of client-created objects with two GTA V Legacy 3889 sessions on Windows FXServer 38781 and Rust. Compare named and hash object pool results. |
| Verify the native call bridge category | Pandatean | Codex | codex/verify-native-bridge | In progress | 2026-12-07 | OneSync RPC hash dispatch and stock argument/result probes, plus live colshape delivery. GetAllObjects is handled on its separate review branch. |
