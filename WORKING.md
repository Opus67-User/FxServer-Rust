# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Deliver outbound HTTP responses to resource scripts | 5k7Line | Codex | [codex/live-outbound-script-http](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-outbound-script-http) | In progress | 2026-12-07 | Implement the outbound HTTP native entry points and Lua callback delivery. Compare redirects, binary data, errors, and resource stop behavior. |
| Verify resource downloads and client cache updates | 5k7Line | Codex | [codex/live-resource-downloads](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-resource-downloads) | In progress | 2026-12-07 | Compare initial downloads, cached reconnects, and refreshed packages with a real Windows GTA V 3889 client. Check streamed assets and missing files. |
| Record and export live Lua profiler traces | 5k7Line | Codex | [codex/live-resource-profiler](https://github.com/Pandatean/FxServer-Rust/tree/codex/live-resource-profiler) | In progress | 2026-12-07 | Implement profiler recording, named and hashed Lua scopes, resource attribution, and the profileData HTTP endpoint. |
