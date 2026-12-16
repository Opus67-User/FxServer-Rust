# AGENTS.md

## Before every request

Run `git status` and fetch `origin` before planning, editing, or delegating.
Always work on `dev`. Check this file for local changes and changes on
`origin/dev` and `origin/main`. Preserve local edits while reconciling differences.

## Priorities

Correctness, maintainability, and verified FXServer behavior come before speed
of delivery, patch size, and performance. Take the time to understand the call
path and prove the result. Optimize after establishing correct behavior and a
measured baseline.

Use the repository as the handoff between chats and models. Confirm branch
heads, claims, and test evidence before relying on a previous summary. Use
`TODO.md` to find work, `README.md` for setup and benchmark summaries,
`docs/benchmarks.md` for historical measurements, and
`docs/native-compatibility.md` for the pinned reference and known differences.
Work on the requested behavior and keep unrelated changes out of the patch.
When asked to continue the port without a specific target, choose an open
TODO item whose prerequisites are available. Check the history of `dev` for
existing work on that item before starting a new implementation.

## Communication and handoff

Reply in the requester's language. Write repository documentation and commit
messages in English. Keep the README focused on setup, current capabilities,
and verified benchmark results. Keep detailed evidence in `docs/` so later
agents can reproduce it.

The main chat takes requested changes through verification, commit, and push on `dev`.
Resolve routine test failures and Git conflicts within scope.
For a handoff, record the branch and commit, the checks that actually passed,
and any known differences or work still open.

## Roadmap

Keep only unfinished work in `TODO.md`. Remove verified items and keep
reproducible evidence in the relevant documentation.

## Code style

- Write new handwritten Rust, Lua, and Python code without line comments, block comments, Rust doc comments, or explanatory Python docstrings. Use descriptive names, types, tests, and direct control flow to explain behavior. Put compatibility reasoning and measurements in Markdown.
- Preserve mandatory headers and tool directives. Leave existing comments alone when they are outside the requested change.
- Prefer the simplest working design. Reuse existing types, helpers, and module boundaries. Extract a helper when it removes meaningful duplication or makes an invariant easier to check.
- Use the least visibility needed. Add dependencies or abstractions only when they solve a concrete problem that the existing code cannot handle cleanly.
- Design for real inputs, including configurations already in use, and handle failures with context. Keep state consistent after a failed operation. Use focused regression tests when existing coverage misses the behavior.

## Where changes belong

| Area | Files and responsibilities |
| --- | --- |
| CLI and configuration | `src/main.rs` handles arguments. `src/config.rs` defines settings. See `src/config/` for loading, validation, startup commands and convars. |
| Discovery and lifecycle | `src/resources.rs` discovers manifests. `src/scripting/lifecycle.rs` manages resources and `lifecycle/event_loop.rs` runs the script loop. |
| Networking | `src/server/transport/` handles connections and packets. Under `src/server/onesync/`, `world/` exposes script operations and `replication/` synchronizes clients. |
| Manifests and native calls | `src/scripting/manifest.rs` reads script declarations. `src/scripting/natives.rs` registers native families, and the modules in `src/scripting/natives/` implement their behavior. |
| HTTP | `src/server/mod.rs` binds and shuts down the listener. `src/server/status.rs` owns routes and serialized startup status. |
| Evidence | `tests/fixtures/native_parity/` runs on both servers. `tools/native_parity.py` compares logs, `tools/native_inventory.py` verifies the inventory, and `tools/benchmarks/server_benchmark.py` measures HTTP and Lua workloads. |

Keep Lua handles in their owning VM. Update lifecycle state through the
shared owner so a resource's private Lua state slot and other resource VMs
observe the same transition. Preserve the ability to update the prepared slot
at the Lua memory ceiling. Keep port `0` available for isolated tests.

Preserve resource containment, text-only Lua loading, and the VM's source,
memory, and instruction limits. Treat manifest and script paths as resource
inputs. Verify canonical paths before accessing them. Do not expose host
environment values or credentials to scripts.

## FXServer compatibility

Use stock Windows FXServer build 38781 as the reference unless the task
explicitly changes the target. Look up names, hashes, aliases, and RPC mappings
in `docs/server-native-inventory.csv`. Use the pinned declarations, generated
Lua wrappers, native handlers, and executable behavior to establish the
contract. Implement that contract in original Rust or Lua.

Check the behavior callers can observe, including arguments and defaults,
Lua result types and counts, error messages, coercion and metamethod calls,
binary strings and NUL bytes, state transitions, and side effects. Reuse the
native argument conversion helpers where their behavior matches. Register
a binding only when the required server behavior exists.

Use equivalent fixtures and configuration for both runtimes. Include the
reference system resources and reproduce the same discovery order for
Windows registry comparisons. Keep any measured differences visible.
Use real client and entity contexts for any claim about networking or OneSync.

Remove a native from the missing list when its named Lua entry point
is available. Record which actual stock scenarios matched in the compatibility
notes. A source review, a passing unit test, or a registered name alone is
insufficient evidence for a 1:1 claim.

Track named bindings, `Citizen.InvokeNative` hash coverage, and stock parity
independently. For each verified milestone, report the observable behavior
tested and the actual number of matched cases. Note remaining prerequisites
for wider compatibility in `TODO.md`.

## Verification and performance

For Rust behavior changes, run the relevant tests through the normal startup
or native entry point and run the standard checks.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
```

For parity tooling and inventory changes, run the relevant Python checks.

```sh
python -B -m unittest discover -s tests -p test_native_parity.py
python -B tools/native_inventory.py
```

Use `cargo run --locked -- tests/native-parity.toml` for a local Lua smoke
test. For a stock comparison, capture separate logs and run
`python -B tools/native_parity.py stock.log rust.log`. Keep the expected
scenario IDs, fixture output, and comparator tests in sync. Report the actual
differences and name any checks that could not be run.

When optimizing, compare release builds on the same host with comparable
inputs and repeated trials. Run the existing benchmark before and after
the change. Include Lua native timings alongside HTTP throughput and latency
when reporting performance. Check the workload checksums and disclose
regressions and measurement limits. Keep measured results and reproduction
steps in the English README.

## Git and collaboration

Keep only `dev` and `main`. Always develop, test, commit and push on `dev`,
including fixes, documentation and release preparation. Do not create task
branches. After fetching, switch to `dev` before editing. If it is missing
locally, run `git switch --track origin/dev`. Preserve any existing work.

Compare `dev` with `origin/dev` and `origin/main`. Fast-forward where possible.
Merge divergent published history into `dev` and verify the combined result.
Never rewrite published history without explicit approval.

When creating a new Codex chat in this project, set reasoning effort to
Low (Light) unless the user explicitly requests a different level.

When the user requests subagents, open separate Codex chats in this project
for the assignments. The main chat coordinates non-overlapping file ownership
on `dev`, records the starting commit and reserves shared files for integration.
Serialize work that touches the same files. Do not delegate recursively.

Each worker chat runs focused checks and makes a local commit on `dev` for
its own verified changes. Use explicit paths with `git commit --only -- <paths>`.
Preserve other chats' staged and unstaged work. Never stage the whole tree,
reset, stash, switch branches, merge or push from a worker chat. Report the
commit ID, changed files, checks and remaining gaps. If there is no justified
change, report the finding without making an empty commit.

Only the main chat reconciles remote history, reviews every worker commit,
resolves integration issues, runs the standard checks on the combined tree,
updates shared documentation and pushes the reviewed result to `dev`.
Verify the remote commit after pushing. Use the configured Git identity.

Never update remote `main` without the user's explicit permission for that
specific push or merge. Check the approved scope before publishing, verify
the remote commit afterwards and leave the working tree on `dev`.

Keep FXServer registration keys out of source, commits, logs, and reports.
Use the benchmark's `CFX_BENCH_LICENSE_KEY` environment variable and
temporary configuration outside the repository.
