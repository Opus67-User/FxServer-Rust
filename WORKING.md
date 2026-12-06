# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Expose OneSync gameplay to live Lua resources | Pandatean | Codex | [codex/onesync-lua-gameplay](https://github.com/Pandatean/FxServer-Rust/tree/codex/onesync-lua-gameplay) | In progress | 2026-12-06 | Client/server resource events and the OneSync gameplay path, including entity lifecycle, routing and state, with matched fixtures where available. |
| Compare live resource lifecycle against Windows FXServer 38781 | 5k7Line | Codex | [codex/resource-lifecycle-stock-parity](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-lifecycle-stock-parity) | In progress | 2026-12-06 | Fix the deferred build dependency state and initial Lua callback order, and repeat the authenticated fixture comparison. Scope covers startup state and scheduling of existing local Lua fixtures. |
