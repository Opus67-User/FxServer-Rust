# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | In progress | 2026-12-07 | Test deletion of client-created objects with two GTA V Legacy 3889 sessions on Windows FXServer 38781 and Rust. Compare named and hash object pool results. |
| Verify the remaining 1.5x benchmark targets | Pandatean | Codex | [codex/verify-benchmark-targets](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-benchmark-targets) | Ready for review | 2026-12-07 | Commit 81b9706. Both unchanged FXServer 38781 runs passed checksum and HTTP checks. All three speed targets remain open. Paired TCP connect timing recorded; WPR Network profile access denied. |
