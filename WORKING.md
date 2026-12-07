# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Report stalled server loops and watchdog shutdown | Pandatean | Codex | [codex/server-loop-watchdog](https://github.com/Pandatean/FxServer-Rust/tree/codex/server-loop-watchdog) | Ready for review | 2026-12-07 | [0c9a86f](https://github.com/Pandatean/FxServer-Rust/commit/0c9a86fb2a9d75f54df640378c344999702e538f) monitors script and ENet game transport work with OneSync and Lua context. Isolated Lua stall produced one diagnostic and terminated with code 70. Warning-only recovery and normal quit passed. 201 Rust tests passed per profile, 3 stock-only checks ignored. Formatting, Clippy, Python checks, native inventory, and 63-result Lua smoke passed. Stock watchdog behavior was checked against source. |
