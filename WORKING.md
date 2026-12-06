# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Expose OneSync gameplay to live Lua resources | Pandatean | Codex | [codex/onesync-lua-gameplay](https://github.com/Pandatean/FxServer-Rust/tree/codex/onesync-lua-gameplay) | Ready for review | 2026-12-07 | Verified GTA V Legacy 3889 two-client Lua gameplay, vehicle RPC, bucket scope, state replication and owner cleanup. Follow-up fixes reclaim state bag deletion capacity and test both local and replicated churn. Formatting, Clippy, 136 Rust tests in each profile, five Python tests and inventory passed. Stock executable gameplay comparison remains open. [Live verification](https://github.com/Pandatean/FxServer-Rust/commit/7042c6f9685e45ba343e0844123eb112c1253132) · [Deletion fix](https://github.com/Pandatean/FxServer-Rust/commit/9a75c0d660b545ce0c38b5565becf2c273e4bcfb) |
| Complete server configuration and administration | 5k7Line | Codex | [codex/server-administration](https://github.com/Pandatean/FxServer-Rust/tree/codex/server-administration) | In progress | 2026-12-06 | Configured TCP and UDP endpoints, shutdown, server console, resource command ownership, and ACE authorization. Player command ingress is scoped to the console packet and leaves OneSync gameplay routing to its existing owner. |
