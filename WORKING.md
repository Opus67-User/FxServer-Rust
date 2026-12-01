# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Support multiple FiveM players in Rust | Pandatean | Codex | [codex/rust-fivem-multiplayer](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-multiplayer) | Live verification incomplete | 2026-12-01 | Two live FiveM clients received distinct IDs and concurrent ENet admission. The first spawned and the second received the correct host ID, then stalled at HS_START_JOINING. A shared world remains unverified. Format, Clippy, and all 65 Rust checks passed in both test profiles. [Branch](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-multiplayer) |
| Verify GetInstanceId hash dispatch | 5k7Line | Codex | [native/instance-id-hash](https://github.com/Pandatean/FxServer-Rust/tree/native/instance-id-hash) | Ready for review | 2026-12-01 | Windows FXServer 38781 matched all 64 hash probe observations, including eight for GetInstanceId. The combined dev build passed all 67 Rust tests in debug and release. [Change](https://github.com/Pandatean/FxServer-Rust/commit/a3bc5bd) |
| Verify special startup convar float values | 5k7Line | Codex | [native/convar-float-special](https://github.com/Pandatean/FxServer-Rust/tree/native/convar-float-special) | Ready for review | 2026-12-01 | All 16 named results matched stock float bits. Raw integer results through the hash bridge matched 14 of 16, with two signaling NaN bit differences tracked in TODO.md. [Change](https://github.com/Pandatean/FxServer-Rust/commit/4fcf77f) |
