# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Expose OneSync gameplay to live Lua resources | Pandatean | Codex | [codex/onesync-lua-gameplay](https://github.com/Pandatean/FxServer-Rust/tree/codex/onesync-lua-gameplay) | In progress | 2026-12-06 | Client/server resource events and the OneSync gameplay path, including entity lifecycle, routing and state, with matched fixtures where available. |
| Compare live resource lifecycle against Windows FXServer 38781 | 5k7Line | Codex | [codex/resource-lifecycle-stock-parity](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-lifecycle-stock-parity) | Ready for review | 2026-12-06 | Fixed the two observed differences. Authenticated Windows FXServer 38781 matched all 112 primary and 36 supplemental ordered records. Formatting, Clippy, and 131 tests passed in debug and release. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/a2a56c629c16b6558fc61ef58fe366e578bc2b38) |
