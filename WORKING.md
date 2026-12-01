# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Load FXServer startup CFG and CLI convars | 5k7Line | Codex | [config/startup-cfg](https://github.com/Pandatean/FxServer-Rust/tree/config/startup-cfg) | Ready for review | 2026-12-01 | Local +exec and +set startup matched 96 ordered Lua observations, 3 HTTP variable outcomes and 4 diagnostics against Windows FXServer 38781 without a game client. The existing 63 native scenarios also matched and all 76 Rust tests passed in debug and release. [Change](https://github.com/Pandatean/FxServer-Rust/commit/fdf5246) |
| Port colshape geometry and Lua natives | 5k7Line | Codex | [natives/colshapes](https://github.com/Pandatean/FxServer-Rust/tree/natives/colshapes) | Ready for review | 2026-12-01 | 23 named and hash bindings matched 72 ordered Windows FXServer 38781 observations across two Lua VMs. All 99 tests passed in debug and release. Live entity events and resource-stop cleanup are pending. [Change](https://github.com/Pandatean/FxServer-Rust/commit/4710700) |
| Port startup Lua FormatStackTrace | 5k7Line | Codex | [natives/format-stack-trace](https://github.com/Pandatean/FxServer-Rust/tree/natives/format-stack-trace) | Ready for review | 2026-12-01 | Nine typed observations matched Windows FXServer 38781 by bytes, including stack frames, reset between files, and raw MessagePack. All 99 tests passed in debug and release. Live scheduler and cross-runtime boundaries are pending. [Change](https://github.com/Pandatean/FxServer-Rust/commit/725cc88) |
| Port live player roster Lua natives | 5k7Line | Codex | [natives/player-roster](https://github.com/Pandatean/FxServer-Rust/tree/natives/player-roster) | Ready for review | 2026-12-01 | Four named and hash roster bindings. Stock Windows FXServer 38781 matched 12 empty or single-client records and 7 scheduler records. Two live GTA V Legacy 3889 clients verified the Rust roster through both departures. Stock two-client parity and live reconnect remain open. All 100 Rust tests passed in debug and release. [Change](https://github.com/Pandatean/FxServer-Rust/commit/5daa70b) |
