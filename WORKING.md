# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify and fix hexadecimal `GetConvarFloat()` rounding | Pandatean | Codex | [`native/convar-float-rounding`](https://github.com/Pandatean/FxServer-Rust/tree/native/convar-float-rounding) | Merged | 2026-11-30 | Console float parsing. All 10 rounding cases matched stock FXServer 38781 bit for bit. All 45 existing parity cases and 28 Rust tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/bf8bc06) |
| Automate the multi-native resource startup smoke test | Pandatean | Codex | [`test/native-startup-smoke`](https://github.com/Pandatean/FxServer-Rust/tree/test/native-startup-smoke) | In progress | 2026-11-30 | Run the checked-in Lua parity resource through the Rust server executable and check the startup results. Owns the Rust integration test and its TODO entry. |
