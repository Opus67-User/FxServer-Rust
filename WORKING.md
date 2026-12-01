# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Support multiple FiveM players in Rust | Pandatean | Codex | [codex/rust-fivem-multiplayer](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-multiplayer) | Live verification incomplete | 2026-12-01 | Two live FiveM clients received distinct IDs and concurrent ENet admission. The first spawned and the second received the correct host ID, then stalled at HS_START_JOINING. A shared world remains unverified. Format, Clippy, and all 65 Rust checks passed in both test profiles. [Branch](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-multiplayer) |
