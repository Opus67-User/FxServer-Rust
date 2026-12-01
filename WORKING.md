# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement local FiveM OneSync for GTA V 3889 | Pandatean | Codex | [codex/rust-fivem-onesync-3889](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-onesync-3889) | Ready for review | 2026-12-01 | Two live GTA V Legacy 3889 clients spawned and observed each other on loopback in debug and release. The debug run confirmed remote player removal. Formatting, Clippy, and all 85 Rust tests passed in both profiles. [Change](https://github.com/Pandatean/FxServer-Rust/commit/3fc3bd43cc0314637f328933dfd0bdf9f6b2106a) |
| Extend local 3889 OneSync entities and population | Pandatean | Codex | [codex/rust-fivem-onesync-3889](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-onesync-3889) | Ready for review | 2026-12-01 | Two live GTA V Legacy 3889 clients verified shared car ID, remote driver and position, ladder ascent, and game-generated ped replication in debug and release. Formatting, Clippy, and all 87 Rust tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/fd1ed0de33ec2d0a55e2cc488d1dd89d1c51f0a9) |
| Extend OneSync driving and delayed replication | Pandatean | Codex | [codex/rust-fivem-onesync-3889](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-onesync-3889) | Ready for review | 2026-12-01 | Two live GTA V Legacy 3889 clients verified control handoff, position updates and remote Rhino cannon damage at 160 and 200 ms nominal RTT with 1% UDP loss. Single-shot hit consistency remains open. Formatting, Clippy, and all 90 Rust tests passed. [Change](https://github.com/Pandatean/FxServer-Rust/commit/ec3577b114734067a1b5cf1f995e555ebd9247b2) |
| Verify 3889 player pistol impacts | Pandatean | Codex | [codex/rust-fivem-onesync-3889](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-onesync-3889) | In progress | 2026-12-01 | Normal player pistol firing and two-client comparison of bullet impact positions. |
| Load FXServer startup CFG and CLI convars | 5k7Line | Codex | [config/startup-cfg](https://github.com/Pandatean/FxServer-Rust/tree/config/startup-cfg) | In progress | 2026-12-01 | Port +exec and +set ordering, CFG quoting and nested execution, and early versus replay convar visibility. Verify through stock 38781 startup Lua and HTTP without a game client. |
