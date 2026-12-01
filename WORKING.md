# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Load FXServer startup CFG and CLI convars | 5k7Line | Codex | [config/startup-cfg](https://github.com/Pandatean/FxServer-Rust/tree/config/startup-cfg) | Ready for review | 2026-12-01 | Local +exec and +set startup matched 96 ordered Lua observations, 3 HTTP variable outcomes and 4 diagnostics against Windows FXServer 38781 without a game client. The existing 63 native scenarios also matched and all 76 Rust tests passed in debug and release. [Change](https://github.com/Pandatean/FxServer-Rust/commit/fdf5246) |
