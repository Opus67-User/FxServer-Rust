# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Verify non-native player lifecycle and release checks | 5k7Line | Codex | [codex/non-native-roadmap](https://github.com/Pandatean/FxServer-Rust/tree/codex/non-native-roadmap) | In progress | 2026-12-09 | Server-owned entities (8 records), roster reconnect (5), orphan modes (7), fixed-slot culling (8), and occupied bucket transitions (6) matched FXServer 38781 with two GTA V Legacy 3889 clients per runtime. The 40-object multipart test matched six records and 22 sector releases and acquisitions. Both clients requested the deliberately dropped frame in the controlled repeat. Rust-only migration survived an 800 ms loss burst. Stock retained grid assignments when a bucket disabled population; Rust cleared them. Work on the grid wire behavior and scoped request-control effect continues on dev at 24a162a. Legacy 3258 stock startup advertised OneSync off; the two-client comparison remains open. Native implementation, performance targets, signed admission, and public listing are deferred. [Population evidence](https://github.com/Pandatean/FxServer-Rust/commit/32be5c0) |
| Research end-to-end server performance | Repository requester | Codex | [Pandateam/performance-research](https://github.com/Pandatean/FxServer-Rust/tree/Pandateam/performance-research) | Ready for review | 2026-12-09 | Measured 81 Windows release startups, 117 Lua batches and 14,336 status requests. Verified stream downloads and documented prioritized experiments. Rust-only measurements. [Report](https://github.com/Pandatean/FxServer-Rust/blob/00b2bd5/docs/end-to-end-performance.md) |
| Optimize 32-resource activation | Repository requester | Codex | [Pandateam/resource-startup](https://github.com/Pandatean/FxServer-Rust/tree/Pandateam/resource-startup) | In progress | 2026-12-09 | Stage diagnostics, Lua startup and repeated release benchmarks. |
