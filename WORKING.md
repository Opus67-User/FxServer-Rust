# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement all four Lua aliases | Pandatean | Codex | [codex/lua-aliases](https://github.com/Pandatean/FxServer-Rust/tree/codex/lua-aliases) | Ready for review | 2026-12-07 | Four aliases and three canonical bindings, with ten locally verified OneSync ENet deliveries, including late-join replay. Formatting, Clippy, debug and release suites, native inventory, and the 63-record startup smoke passed. Live stock and GTA V effects remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/6b0f2f659f4e5237f7be37eb8865c06f20d77922) |
| Verify the OneSync State bags category | Pandatean | Codex | [codex/verify-state-bags](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-state-bags) | Ready for review | 2026-12-07 | Two GTA V Legacy 3889 clients produced 19 matching stock records. Both servers accepted 125 of 250 V2 writes and delivered the same overflow reason. The requester closed the live legacy comparison. Local ENet covers legacy ingress, and all eight targeted state bag tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/caf21f2287fc4af8362a611b1b7daeda42b38698) |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | Ready for review | 2026-12-07 | Script deletions now use the OneSync worker. All six object pool observations match Windows FXServer 38781 without connected clients, including the immediate and settled deletion results. Formatting, Clippy, 203 debug and release tests each, Python checks, and 63 startup records passed. Live client-created objects remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/12fcb01b2ef1e98b9bfafada2385fe63a5403eab) |
