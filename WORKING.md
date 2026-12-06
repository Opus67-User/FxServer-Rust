# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify live resource KVP lifecycle | 5k7Line | Codex | [codex/live-kvp-lifecycle](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-kvp-lifecycle) | Ready for review | 2026-12-07 | Windows FXServer 38781 matched all 12 live KVP, console, event, and registry observations. Formatting, Clippy, 141 Rust tests per profile, the Lua smoke run, five Python tests, and inventory passed. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/5c6921d) |
| Complete state bag change handlers | 5k7Line | Codex | [codex/state-bag-handlers](https://github.com/Pandatean/FxServer-Rust/tree/codex/state-bag-handlers) | Ready for review | 2026-12-07 | 28 ordered FXServer 38781 records matched. Formatting, Clippy, and 142 Rust tests per profile passed. Client-originated state comparison remains open. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/2208b45) |
| Complete live convar updates and listeners | 5k7Line | Codex | [codex/live-convars](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-convars) | Ready for review | 2026-12-07 | Windows FXServer 38781 matched 31 live convar records, including listener permissions, HTTP visibility, and two ENet admissions. Formatting, Clippy, 144 Rust tests per profile, five Python tests, and inventory passed. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/0d188c5) |
| Complete live public status and player views | 5k7Line | Codex | [codex/live-public-status](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-public-status) | Ready for review | 2026-12-07 | Twelve ordered Windows FXServer 38781 observations matched with an admitted ENet peer. Formatting, Clippy, and 145 Rust tests per profile passed. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/74d5b05) |
| Verify typed reads of live console convars | 5k7Line | Codex | [codex/live-typed-convars](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-typed-convars) | In progress | 2026-12-07 | Compare live string, boolean, integer, and floating-point results through named and hash bindings on Windows FXServer 38781. Builds on the live convar branch. |
| Expose Lua entity pools and network types | 5k7Line | Codex | [codex/lua-entity-pools](https://github.com/Pandatean/FxServer-Rust/tree/codex/lua-entity-pools) | In progress | 2026-12-07 | Implement player-ped and vehicle enumeration, supported game pools, and vehicle and net type queries for the local OneSync world. |
