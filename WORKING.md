# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement all four Lua aliases | Pandatean | Codex | [codex/lua-aliases](https://github.com/Pandatean/FxServer-Rust/tree/codex/lua-aliases) | Ready for review | 2026-12-07 | Four aliases and three canonical bindings, with ten locally verified OneSync ENet deliveries, including late-join replay. Formatting, Clippy, debug and release suites, native inventory, and the 63-record startup smoke passed. Live stock and GTA V effects remain open. [Change](https://github.com/Pandatean/FxServer-Rust/commit/6b0f2f659f4e5237f7be37eb8865c06f20d77922) |
| Verify the OneSync State bags category | Pandatean | Codex | [codex/verify-state-bags](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-state-bags) | Ready for review | 2026-12-07 | Two GTA V Legacy 3889 clients produced 19 matching stock records. Both servers accepted 125 of 250 V2 writes and delivered the same overflow reason. The requester closed the live legacy comparison. Local ENet covers legacy ingress, and all eight targeted state bag tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/caf21f2287fc4af8362a611b1b7daeda42b38698) |
| Separate completed work from the roadmap | Pandatean | Codex | [codex/roadmap-done](https://github.com/Pandatean/FxServer-Rust/tree/codex/roadmap-done) | Ready for review | 2026-12-07 | Moved 296 checked items to DONE.md and kept 223 open items in TODO.md. The startup audit checks the two files against the pinned native inventory. Formatting, Clippy, debug, release and Python checks passed. |
| Work through script HTTP, public status, and diagnostics | Pandatean | Codex | [codex/script-diagnostics](https://github.com/Pandatean/FxServer-Rust/tree/codex/script-diagnostics) | In progress | 2026-12-07 | Compare scheduler stack traces and implement and verify listing heartbeat and fallback status. Based on the separately reviewed roadmap split. |
