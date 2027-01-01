# AGENTS.md

FxServer-Rust is a FiveM server written in Rust. The goal is to behave like the original FXServer, run faster and stay easy to maintain.

## How to work

- Do what was asked, end to end: change, test, commit and push on `dev`. Fix problems you run into on the way when they belong to the task.
- Make sensible choices yourself and mention them. Ask only when the answer changes the result or the step cannot be undone.
- For a bug, reproduce it and find the cause before you change code. If a fix does not help, take it back before you try the next one.
- Match the effort to the task. A docs fix needs no test run, a network change does.
- Prefer the simplest solution that works. Reuse what exists before adding files, dependencies or abstractions.
- Say plainly what was tested, what failed and what was not checked.
- Do the work yourself. Start subagents only when the user asks for them.
- These rules win over plugins and skills. For example, do not write the `shortcut:` comments that Ponytail asks for.
- When you are done, remove the worktrees, build folders and test copies you made. Leave those of other sessions.
- This server is for FiveM only. Do no RedM work and do not list RedM in `TODO.md`.
- From a pull request, take only the parts the user names and keep their author.

## Talking to the user

- Reply in the user's language, in short and plain sentences. Lead with the result.
- Write docs, code and commit messages in English.
- During long work, say briefly what you are doing now and then.

## Git

- Work on `dev`. Start with `git fetch` and `git status`, and keep changes you did not make.
- Commit only the files you changed. Write commit messages that say what changed for the user.
- The checkout often holds the user's own uncommitted edits. Work in a separate worktree, push from there, then update the checkout and check that the edits are still the same.
- Do not add AI co-author or "generated with" lines to commits, pull requests or releases.
- Ask before pushing to `main`, publishing a release or rewriting pushed history. A clear request in the chat is enough.

## Code

- Let names, types and small functions explain the code. Do not write comments in any file. Put a needed reason in the commit message or in `docs/`.
- Handle real failures with a clear message that tells the user what to do.
- Clients can send anything. In packet code, `unsafe` blocks and C functions, check lengths, limits and lifetimes, and never let bad input stop the server.
- Add a test when it protects behavior that could break again. Skip tests that only repeat the code.

## Where things are

| Area | Place |
| --- | --- |
| Start and arguments | `src/main.rs`, `src/portable/` |
| Settings and `server.cfg` | `src/config.rs`, `src/config/` |
| Resources and script loop | `src/resources.rs`, `src/scripting/lifecycle.rs`, `src/scripting/lifecycle/` |
| Original Lua files and what they call | `src/scripting/system_files.rs`, `src/scripting/script_host.rs`, `src/scripting/scheduler.rs` |
| Natives | `src/scripting/natives.rs`, `src/scripting/natives/` |
| Real C functions for Lua, such as the `Citizen` markers | `src/scripting/native_functions.c`, `src/scripting/native_functions.rs` |
| Natives with `use_experimental_fxv2_oal` | `src/scripting/natives/oal.rs`, `src/scripting/natives/argument_types.txt` |
| Console commands and permissions | `src/scripting/administration.rs` |
| JavaScript | `src/scripting/node.rs`, `src/scripting/node.js` |
| Native functions for JavaScript | `src/scripting/node/functions.c`, `src/scripting/node/functions.rs` |
| C# and protected scripts in another process | `src/scripting/remote.rs`, `src/scripting/remote/channel.rs`, `src/scripting/csharp.rs`, `src/components/script_host.cpp` |
| Players and packets | `src/server/transport/` |
| OneSync and Fog of War | `src/server/onesync/` |
| HTTP | `src/server/mod.rs`, `src/server/status.rs` |
| Voice chat | `crates/mumble/` |
| Dependencies kept in the repository | `vendor/` |
| Cfx components and Asset Escrow | `src/components/`, `src/escrow.rs`, `tools/packaging/` |
| RedM | `src/server/onesync/replication/redm.rs`, `src/server/onesync/events/redm.rs` |
| Linux package | `tools/linux/`, `src/components/csharp_host.cpp` |

Finding code:

- With a language server, look up definitions, references and callers there before you search the text.
- Its warnings are hints. Do not fix the ones in `vendor/` or in test scripts that pass wrong values on purpose. The commands under [Checks](#checks) decide.
- It knows the FiveM functions in Lua only with a local `.luarc.json`, which is not in the repository. Without it, `undefined-global` for a FiveM function is not a bug.

Lua values stay in the VM that created them. Resource state changes go through the lifecycle code, so every resource sees the same state.

## Matching the original FXServer

- The reference is Windows build 38781. Native names and hashes are in `docs/server-native-inventory.csv`.
- For script-visible behavior, run the same small resource on both servers and compare the output. Real players and entities need a FiveM client.
- Call something identical only after comparing it. Write known differences in `docs/native-compatibility.md`.
- Register a native only when it does something real.
- Do not imitate. If the original runs its own Lua file or a C function, do the same. Never let a function report something it is not.
- Do not check our server with a function we wrote ourselves. `debug.getinfo` once hid Lua code as C, and `string.dump` showed it.
- Compare defaults, all options and wrong arguments, not only what we already support.
- Repeat a comparison in every mode scripts use: with and without `use_experimental_fxv2_oal`, and with a JavaScript file in the same resource.
- The source in `reference/` explains the rules, the running original decides. It crashes on some calls, so print the name before each call.
- Many license checks in a short time end in HTTP 429. Wait a few minutes.
- A new native needs its binding, a line in `wrappers.txt` and `argument_types.txt`, the list in `oal.rs` if it returns nothing, a test and docs.

## Anticheats and protected scripts

- Do not read, trace or work around their protection or license checks. Fix general differences from the original and test them with our own scripts.
- They can overwrite their own files and block the server after repeated failures. Start them only when the user asks, from a fresh copy.
- Ask their owner which function or value is wrong. That finds the cause faster than guessing.

## Checks

While working, run only the tests of the part you change: `cargo test --locked <name>`. For Rust changes, before pushing:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

Add these when they apply:

| Change | Check |
| --- | --- |
| Release or performance | `cargo test --release --locked --workspace` |
| JavaScript | `cargo test --locked -- --ignored node_` with `NODE_EXECUTABLE` set |
| C# | [docs/csharp.md](docs/csharp.md#repeat-the-check) |
| Native list or comparison tools | `python -B tools/native_inventory.py` and `python -B -m unittest discover -s tests -p test_native_parity.py` |
| Speed claims | `tools/benchmarks/server_benchmark.py` before and after, release builds, same computer |

GitHub runs the checks on Windows and Linux after a push. Do not wait for them and do not watch them: run the local checks, push and finish. Say in the report that the GitHub checks were not awaited. Keep Windows-only code and tests behind `cfg(windows)`.

The `rust-review` plugin starts many subagents. Run it only when the user asks, and do not commit its `.rust-review-results/` folder.

Run independent slow checks in parallel when the computer can take it.

A network test can time out when several test groups run at once. Repeat it alone before you call it broken or fine.

## Release

1. Push `dev` once the local checks pass. Do not wait for the GitHub checks.
2. Build from a clean worktree with `CFX_ESCROW_BRIDGE` set: `tools/packaging/package-windows.ps1 -SingleFile -Destination <new folder>`. Do not redirect its output inside PowerShell, that stops the build. For a test build add `-Fast`: about 2 minutes instead of 12, but the server runs a little slower. Never publish such a build.
3. Run the C# check and the comparisons with the release build, and start `FXServer.exe` on a copy of a server folder.
4. Point the README links to the new tag, raise `src/portable/release.txt` to the version after it (users see an update notice based on this file), push `dev`, and create the pre-release `v0.1.0-beta.N` on that commit with `FXServer.exe`, its SHA-256 and what was not tested.
5. Merge `dev` into `main` with a merge commit when the user asks for it.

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
- Never stop the user's running server. A running `FXServer.exe` can be renamed, so keep it as a backup and put the new one in place. It works after a full restart.
- Do not test inside the user's server folder. `FXServer.exe` creates files next to itself and can listen on all addresses.
- Rights that go beyond the original, such as full C# access, come only from `server.cfg`, never from a script.
