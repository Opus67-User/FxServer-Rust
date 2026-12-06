# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Complete resource lifecycle and script hosting | 5k7Line | Codex | [codex/resource-lifecycle](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-lifecycle) | Ready for review | 2026-12-06 | Live resource lifecycle, dependency resolution, build callbacks, and Lua scheduling and transfers passed 131 tests in both profiles. The 63 baseline scenarios matched the recorded stock log. A fresh stock capture requires a registration key. [Integrated change](https://github.com/Pandatean/FxServer-Rust/commit/03c775786e38cbb568c3ecc34b53867dd3f0ef02) |
| Resolve resource dependencies and admission | 5k7Line | Codex admission | [codex/resource-manifest-admission](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-manifest-admission) | Ready for review | 2026-12-06 | Manifest and constraint decisions and dependency resolution passed the unit and process tests. [Integrated change](https://github.com/Pandatean/FxServer-Rust/commit/03c775786e38cbb568c3ecc34b53867dd3f0ef02) |
| Schedule live Lua threads and local handlers | 5k7Line | Codex events | [codex/resource-live-events](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-live-events) | Ready for review | 2026-12-06 | Yielding events and scheduler cleanup passed. Seven recorded scheduler observations plus the local-event trace matched. [Integrated change](https://github.com/Pandatean/FxServer-Rust/commit/03c775786e38cbb568c3ecc34b53867dd3f0ef02) |
| Host live Lua exports and build task factories | 5k7Line | Codex exports | [codex/resource-live-exports](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-live-exports) | Ready for review | 2026-12-06 | Callable and vector transfers, restart invalidation, and named and hash build factories passed. The previous synchronous export trace matched. [Integrated change](https://github.com/Pandatean/FxServer-Rust/commit/03c775786e38cbb568c3ecc34b53867dd3f0ef02) |
