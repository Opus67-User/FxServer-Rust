# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify and fix hexadecimal `GetConvarFloat()` rounding | Pandatean | Codex | [`native/convar-float-rounding`](https://github.com/Pandatean/FxServer-Rust/tree/native/convar-float-rounding) | Ready for review | 2026-11-30 | Console float parsing. All 10 rounding cases matched stock FXServer 38781 bit for bit. All 45 existing parity cases and 28 Rust tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/bf8bc06) |
