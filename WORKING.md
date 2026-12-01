# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify GetInstanceId hash dispatch | 5k7Line | Codex | [native/instance-id-hash](https://github.com/Pandatean/FxServer-Rust/tree/native/instance-id-hash) | Ready for review | 2026-12-01 | Windows FXServer 38781 matched all 64 hash probe observations, including eight for GetInstanceId. The combined dev build passed all 67 Rust tests in debug and release. [Change](https://github.com/Pandatean/FxServer-Rust/commit/a3bc5bd) |
| Verify special startup convar float values | 5k7Line | Codex | [native/convar-float-special](https://github.com/Pandatean/FxServer-Rust/tree/native/convar-float-special) | Ready for review | 2026-12-01 | All 16 named results matched stock float bits. Raw integer results through the hash bridge matched 14 of 16, with two signaling NaN bit differences tracked in TODO.md. [Change](https://github.com/Pandatean/FxServer-Rust/commit/4fcf77f) |
| Audit and improve README benchmark performance | 5k7Line | Codex | [perf/readme-benchmark-audit](https://github.com/Pandatean/FxServer-Rust/tree/perf/readme-benchmark-audit) | Ready for review | 2026-12-01 | Reran all four modes in both launch orders. Retained the Windows file-handle change after a 17.2% file-batch improvement and discarded an inline variant with a repeatable hash slowdown. The retained build led stock on 23 of 24 pooled medians. All 67 Rust tests in debug and release and 63 recorded stock parity cases matched. [Report](https://github.com/Pandatean/FxServer-Rust/blob/41702d824554edb5805a1382defd3d990f7d06f5/docs/readme-benchmark-audit.md) |
| Implement local FiveM OneSync for GTA V 3889 | Pandatean | Codex | [codex/rust-fivem-onesync-3889](https://github.com/Pandatean/FxServer-Rust/tree/codex/rust-fivem-onesync-3889) | In progress | 2026-12-01 | OneSync transport and player replication with two live loopback clients, using DevCon and client logs. |
| Verify benchmark file integrity and reproduction | 5k7Line | Codex | [perf/readme-benchmark-audit](https://github.com/Pandatean/FxServer-Rust/tree/perf/readme-benchmark-audit) | In progress | 2026-12-01 | Audit the published file-read optimization, update the benchmark branch from main with approval, and correct the documented output paths and summary inputs. |
