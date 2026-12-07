# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Deliver outbound HTTP responses to resource scripts | 5k7Line | Codex | [integration/finish-live-services](https://github.com/Pandatean/FxServer-Rust/tree/integration/finish-live-services) | In progress | 2026-12-07 | Recover the reviewed outbound HTTP implementation on the current main base and verify Lua response delivery and resource stop behavior. |
| Verify resource downloads and client cache updates | 5k7Line | Codex | [integration/finish-live-services](https://github.com/Pandatean/FxServer-Rust/tree/integration/finish-live-services) | In progress | 2026-12-07 | Recover the streamed asset work and verify the download and refresh path with the available Windows client fixture. |
| Record and export live Lua profiler traces | 5k7Line | Codex | [integration/finish-live-services](https://github.com/Pandatean/FxServer-Rust/tree/integration/finish-live-services) | In progress | 2026-12-07 | Recover the Lua profiler implementation and verify recording, export, and simultaneous resource HTTP work. |
