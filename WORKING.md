# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify and fix hexadecimal `GetConvarFloat()` rounding | Pandatean | Codex | [`native/convar-float-rounding`](https://github.com/Pandatean/FxServer-Rust/tree/native/convar-float-rounding) | Merged | 2026-11-30 | Console float parsing. All 10 rounding cases matched stock FXServer 38781 bit for bit. All 45 existing parity cases and 28 Rust tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/bf8bc06) |
| Automate the multi-native resource startup smoke test | Pandatean | Codex | [`test/native-startup-smoke`](https://github.com/Pandatean/FxServer-Rust/tree/test/native-startup-smoke) | Merged | 2026-11-30 | The binary completes all five Lua script groups and reports `starting` during resource startup. All 29 Rust tests passed in debug and release on Windows. A deliberately failing Lua assertion failed the smoke test as expected. The release binary matched all 45 scenarios in the FXServer 38781 reference log. [Merge](https://github.com/Pandatean/FxServer-Rust/commit/727ae3a) |
| Integrate main into dev | Pandatean | Codex (dev) | [dev](https://github.com/Pandatean/FxServer-Rust/tree/dev) | In progress | 2026-11-30 | Merge the shared history, retain both branches' convar rounding coverage, and verify the existing parity fixtures. |
| Port the server game timer | Pandatean | Codex (dev) | [dev](https://github.com/Pandatean/FxServer-Rust/tree/dev) | In progress | 2026-11-30 | Implement and verify the named Lua GetGameTimer binding and update its independent TODO entry. |
| Record script host coverage | Pandatean | Codex (dev) | [dev](https://github.com/Pandatean/FxServer-Rust/tree/dev) | In progress | 2026-11-30 | Document CfxLua helpers and JavaScript and C# host coverage separately from the named Lua native inventory. |
| Expand local Lua manifest script globs | Pandatean | Codex | [`resource/local-lua-globs`](https://github.com/Pandatean/FxServer-Rust/tree/resource/local-lua-globs) | In progress | 2026-11-30 | Match stock expansion for local `shared_script` and `server_script` declarations, including path containment and startup order. Owns manifest script resolution and its targeted tests. |
