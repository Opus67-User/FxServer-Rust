# AGENTS.md

FxServer-Rust is a FiveM server written in Rust. The goal is to behave like the original FXServer, run faster and stay easy to maintain.

## How to work

- Do what was asked, end to end: change, test, commit and push on `dev`. Fix problems you run into on the way when they belong to the task.
- Make sensible choices yourself and mention them. Ask only when the answer changes the result or the step cannot be undone.
- Match the effort to the task. A docs fix needs no test run, a network change does.
- Prefer the simplest solution that works. Reuse what exists before adding files, dependencies or abstractions.
- Say plainly what was tested, what failed and what was not checked.

## Talking to the user

- Reply in the user's language, in short and plain sentences. Lead with the result.
- Write docs, code and commit messages in English.
- During long work, say briefly what you are doing now and then.

## Git

- Work on `dev`. Start with `git fetch` and `git status`, and keep changes you did not make.
- Commit only the files you changed. Write commit messages that say what changed for the user.
- Do not add AI co-author or "generated with" lines to commits, pull requests or releases.
- Ask before pushing to `main`, publishing a release or rewriting pushed history. A clear request in the chat is enough.

## Code

- Let names, types and small functions explain the code. Do not write comments in any file. Put a needed reason in the commit message or in `docs/`.
- Handle real failures with a clear message that tells the user what to do.
- Add a test when it protects behavior that could break again. Skip tests that only repeat the code.

## Where things are

| Area | Place |
| --- | --- |
| Start and arguments | `src/main.rs`, `src/portable/` |
| Settings and `server.cfg` | `src/config.rs`, `src/config/` |
| Resources and script loop | `src/resources.rs`, `src/scripting/lifecycle.rs`, `src/scripting/lifecycle/` |
| Original Lua files and what they call | `src/scripting/system_files.rs`, `src/scripting/script_host.rs`, `src/scripting/scheduler.rs` |
| Natives | `src/scripting/natives.rs`, `src/scripting/natives/` |
| Console commands and permissions | `src/scripting/administration.rs` |
| JavaScript | `src/scripting/node.rs`, `src/scripting/node.js` |
| C# | `src/scripting/csharp.rs`, `src/components/csharp.cpp` |
| Players and packets | `src/server/transport/` |
| OneSync and Fog of War | `src/server/onesync/` |
| HTTP | `src/server/mod.rs`, `src/server/status.rs` |
| Cfx components and Asset Escrow | `src/components/`, `src/escrow.rs`, `tools/packaging/` |

Lua values stay in the VM that created them. Resource state changes go through the lifecycle code, so every resource sees the same state.

## Matching the original FXServer

- The reference is Windows build 38781. Native names and hashes are in `docs/server-native-inventory.csv`.
- For script-visible behavior, run the same small resource on both servers and compare the output. Real players and entities need a FiveM client.
- Call something identical only after comparing it. Write known differences in `docs/native-compatibility.md`.
- Register a native only when it does something real.

## Checks

For Rust changes, before pushing:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Add these when they apply:

| Change | Check |
| --- | --- |
| Release or performance | `cargo test --release --locked` |
| JavaScript | `cargo test --locked -- --ignored node_` with `NODE_EXECUTABLE` set |
| C# | [docs/csharp.md](docs/csharp.md#repeat-the-check) |
| Native list or comparison tools | `python -B tools/native_inventory.py` and `python -B -m unittest discover -s tests -p test_native_parity.py` |
| Speed claims | `tools/benchmarks/server_benchmark.py` before and after, release builds, same computer |

Run independent slow checks in parallel when the computer can take it.

## Docs

- `README.md`: setup, features and main benchmark results. Keep it short.
- `TODO.md`: only open bugs and missing features. Remove finished items. Client test cases go in `testing.md`.
- `docs/`: details. Add new commands and settings to `docs/custom-commands.md`.

## Safety

- Never put license keys, tokens, webhook links or passwords in code, commits, logs or reports. Pass a test key through `CFX_BENCH_LICENSE_KEY` and keep temporary configs outside the repository.
- Do not pass the host's environment variables or credentials to scripts.
- Treat resource paths as untrusted. Check that the resolved path stays inside the resource.
- Keep test servers on localhost unless the user asks for a public one.
- Stop only programs you started. Look before deleting something you did not create.
