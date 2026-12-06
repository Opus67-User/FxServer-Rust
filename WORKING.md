# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Expose OneSync gameplay to live Lua resources | Pandatean | Codex | [codex/onesync-lua-gameplay](https://github.com/Pandatean/FxServer-Rust/tree/codex/onesync-lua-gameplay) | In progress | 2026-12-06 | Client/server resource events and the OneSync gameplay path, including entity lifecycle, routing and state, with matched fixtures where available. |
| Complete server configuration and administration | 5k7Line | Codex | [codex/server-administration](https://github.com/Pandatean/FxServer-Rust/tree/codex/server-administration) | In progress | 2026-12-06 | Configured TCP and UDP endpoints, shutdown, server console, resource command ownership, and ACE authorization. Player command ingress is scoped to the console packet and leaves OneSync gameplay routing to its existing owner. |
