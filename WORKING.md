# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify live resource KVP lifecycle | 5k7Line | Codex | [codex/live-kvp-lifecycle](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-kvp-lifecycle) | Ready for review | 2026-12-07 | Windows FXServer 38781 matched all 12 live KVP, console, event, and registry observations. Formatting, Clippy, 141 Rust tests per profile, the Lua smoke run, five Python tests, and inventory passed. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/5c6921d) |
| Complete state bag change handlers | 5k7Line | Codex | [codex/state-bag-handlers](https://github.com/Pandatean/FxServer-Rust/tree/codex/state-bag-handlers) | Ready for review | 2026-12-07 | 28 ordered FXServer 38781 records matched. Formatting, Clippy, and 142 Rust tests per profile passed. Client-originated state comparison remains open. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/2208b45) |
| Complete live convar updates and listeners | 5k7Line | Codex | [codex/live-convars](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-convars) | In progress | 2026-12-07 | Compare live typed reads and change listeners, convar read permissions, and replicate setr updates to admitted clients. |
| Complete live public status and player views | 5k7Line | Codex | [codex/live-public-status](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-public-status) | In progress | 2026-12-07 | Compare live status revision fields, resource and player changes, public player records, and sv_playersToken authorization against Windows FXServer 38781. Builds on the live convar branch. |
