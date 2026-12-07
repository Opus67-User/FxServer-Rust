# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | In progress | 2026-12-07 | Test deletion of client-created objects with two GTA V Legacy 3889 sessions on Windows FXServer 38781 and Rust. Compare named and hash object pool results. |
| Verify the native call bridge category | Pandatean | Codex | [codex/verify-native-bridge](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-native-bridge) | Ready for review | 2026-12-07 | Commit 4082e59. Eight RPC hashes, 26 stock Lua result matches, and four two-client colshape callback matches. Rust debug and release suites, fmt, clippy, Python parity tests, inventory, and Lua smoke passed. Broader hash and pointer parity remains in TODO.md. |
