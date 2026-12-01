# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Support multiple FiveM players in Rust | Pandatean | Codex | [codex/rust-fivem-multiplayer](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-multiplayer) | Live verification incomplete | 2026-12-01 | Two live FiveM clients received distinct IDs and concurrent ENet admission. The first spawned and the second received the correct host ID, then stalled at HS_START_JOINING. A shared world remains unverified. Format, Clippy, and all 65 Rust checks passed in both test profiles. [Branch](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-multiplayer) |
| Verify GetInstanceId hash dispatch | 5k7Line | Codex | [native/instance-id-hash](https://github.com/Pandatean/FxServer-Rust/tree/native/instance-id-hash) | In progress | 2026-12-01 | Compare the existing named native with hash calls in startup Lua VMs and update the dispatch table and probe. |
| Verify special startup convar float values | 5k7Line | Codex | [native/convar-float-special](https://github.com/Pandatean/FxServer-Rust/tree/native/convar-float-special) | In progress | 2026-12-01 | Compare NaN payload tokens and infinity in startup GetConvarFloat calls against stock, correcting verified conversion differences. |
