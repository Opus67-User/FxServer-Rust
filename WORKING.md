# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify live resource KVP lifecycle | 5k7Line | Codex | [codex/live-kvp-lifecycle](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-kvp-lifecycle) | Ready for review | 2026-12-07 | Windows FXServer 38781 matched all 12 live KVP, console, event, and registry observations. Formatting, Clippy, 141 Rust tests per profile, the Lua smoke run, five Python tests, and inventory passed. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/5c6921d) |
