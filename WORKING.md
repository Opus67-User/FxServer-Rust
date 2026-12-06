# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Complete resource lifecycle and script hosting | 5k7Line | Codex | [codex/resource-lifecycle](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-lifecycle) | In progress | 2026-12-06 | Resource discovery, start and stop transitions, lifecycle commands and notifications, build-task integration, and combined verification. |
| Resolve resource dependencies and admission | 5k7Line | Codex admission | [codex/resource-manifest-admission](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-manifest-admission) | In progress | 2026-12-06 | Manifest admission, dependency and provide resolution and scoped fixtures for the lifecycle integration. |
| Schedule live Lua threads and local handlers | 5k7Line | Codex events | [codex/resource-live-events](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-live-events) | In progress | 2026-12-06 | Lua scheduler and yielding local handlers, event payloads, and registration cleanup. |
| Host live Lua exports and build task factories | 5k7Line | Codex exports | [codex/resource-live-exports](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-live-exports) | In progress | 2026-12-06 | Yielding exports, callable and vector payloads, reference invalidation, and resource build-task factories. |
| Profile concurrent HTTP throughput regressions | Pandatean | Codex | [codex/profile-concurrent-http](https://github.com/Pandatean/FxServer-Rust/tree/codex/profile-concurrent-http) | Ready for review | 2026-12-06 | Controlled framing and payload across both launch orders with 114,688 standard and 2,293,760 sustained requests. Retained stock wire framing. Formatting, Clippy, 115 Rust tests in each profile, five Python tests and inventory passed. [Evidence](https://github.com/Pandatean/FxServer-Rust/commit/e982803e6cd3188ca3d2ce4da3fb7b7f8427c8a1) |
