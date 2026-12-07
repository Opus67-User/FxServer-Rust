# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Complete the measured differences category: stock system resource distribution and lifecycle | Pandatean | Codex | [codex/system-resource-lifecycle](https://github.com/Pandatean/FxServer-Rust/tree/codex/system-resource-lifecycle) | Ready for review | 2026-12-07 | [b8eaeb1](https://github.com/Pandatean/FxServer-Rust/commit/b8eaeb1431faffde25f9781a2680569e17933b94) closes the category. Original 38781 assets exercised on Rust in debug and release. Chat start, refresh, restart and stop passed. Three JavaScript resources stayed stopped with runtime errors. 200 Rust tests passed per profile, 3 stock-only checks ignored. Formatting, Clippy, Python tests, inventory and Lua smoke passed. Fresh stock executable lifecycle comparison requires a registration key. |
