# Working on FxServer-Rust

This is the coordination log for the repository. The copy on `main` is the
source of truth for active work. Read it before picking a task from
[TODO.md](TODO.md).

| Task | Requested by | Working owner | Branch | Status | Updated | Scope or result |
| --- | --- | --- | --- | --- | --- | --- |
| Implement the GetAllObjects Lua native | ddoma4 | Codex | [codex/get-all-objects](https://github.com/Pandatean/FxServer-Rust/tree/codex/get-all-objects) | In progress | 2026-12-07 | Verify and close the live deletion timing difference. Scope covers independent Lua and network processing and the two-client object pool fixture. |
| Verify the remaining 1.5x benchmark targets | Pandatean | Codex | [codex/verify-benchmark-targets](https://github.com/Pandatean/FxServer-Rust/tree/codex/verify-benchmark-targets) | In progress | 2026-12-07 | Isolate and measure Windows HTTP connection and status response costs and synchronous cost-11 verification. Compare any candidate with the current Rust release and FXServer 38781 under the original workloads. |
