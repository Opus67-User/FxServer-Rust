# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement all four Lua aliases | Pandatean | Codex | [codex/lua-aliases](https://github.com/Pandatean/FxServer-Rust/tree/codex/lua-aliases) | Ready for review | 2026-12-07 | Four aliases and three canonical bindings, with ten locally verified OneSync ENet deliveries, including late-join replay. Formatting, Clippy, debug and release suites, native inventory, and the 63-record startup smoke passed. Live stock and GTA V effects remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/6b0f2f659f4e5237f7be37eb8865c06f20d77922) |
| Verify the OneSync State bags category | Pandatean | Codex | [codex/verify-state-bags](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-state-bags) | Blocked on legacy ingress | 2026-12-07 | The verified change is ready for review. Two real 3889 clients produced 19 matching stock 38781 records. Both servers accepted 125 of 250 V2 writes and delivered the same overflow reason. Formatting, Clippy, and 202 tests in debug and release passed. Stock always advertises V2 to these clients. Live legacy ingress still needs a compatible sender. [Change](https://github.com/Pandatean/FxServer-Rust/commit/c6d2e2498cafc083755923fa8107b7519d077dec) |
