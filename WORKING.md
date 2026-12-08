# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | In progress | 2026-12-08 | Decode client type-7 pickup clones and verify GetAllObjects before and after deletion with the same two GTA V clients on Windows FXServer 38781 and Rust. |
| Implement Lua resource start and stop | Pandatean | Codex | [codex/resource-start-stop-natives](https://github.com/Pandatean/FxServer-Rust/tree/codex/resource-start-stop-natives) | Ready for review | 2026-12-07 | Named and hash controls use the synchronous lifecycle. 34 normalized Windows FXServer 38781 records matched. Formatting, Clippy, 209 debug and release tests each, five comparator tests, inventory verification, and 63 startup records passed. Three existing external-driver tests were ignored. Reentrant stop and shutdown guards are documented. [Change](https://github.com/Pandatean/FxServer-Rust/commit/23b50ad039ad2d928154e0d6e73d7b5e729a0736) |
| Implement the GetHostId Lua native | Pandatean | Codex | [codex/legacy-host-id](https://github.com/Pandatean/FxServer-Rust/tree/codex/legacy-host-id) | Ready for review | 2026-12-07 | Named and hash queries share the legacy host registry. Eight normalized records matched Windows FXServer 38781, including election, disconnect and re-election with two admitted ENet peers on each server. Formatting, Clippy, 209 debug and release tests each, five comparator tests, inventory verification, and 63 startup records passed. The host driver was run explicitly on both servers outside the default suites. [Change](https://github.com/Pandatean/FxServer-Rust/commit/69b84e381cd0c5bb84f6deec9c42d54d20ebad0e) |
