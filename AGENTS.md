# AGENTS.md

## Before every request

At the start of every repository request, including follow-ups and resumed
work, run `git status` and fetch `origin` before planning, editing, or
delegating. Check `AGENTS.md` and `WORKING.md` for local changes and changes
on `origin/main`. If you read either file earlier in the conversation,
check for changes since that reading. Read the current instructions and
the latest `origin/main:WORKING.md` before proceeding. Preserve any local
edits while reconciling differences.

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
When asked to continue the port without a specific target, choose an unclaimed
TODO item whose prerequisites are available. Check reviewed branches for
existing work on that item before starting a new implementation.

## Communication and handoff

Reply in the requester's language. Write repository documentation and commit
messages in English. Keep the README focused on setup, current capabilities,
and verified benchmark results. Keep detailed evidence in `docs/` so later
agents can reproduce it.

Take requested changes through verification, commit, and push on the working
branch. Resolve routine test failures and Git conflicts within scope.
For a handoff, record the branch and commit, the checks that actually passed,
and any known differences or work still open. Keep the ledger entry current
so another chat can pick up the same branch and evidence.

## Roadmap

Keep pending items in `TODO.md` and completed items in `DONE.md`. Preserve the
item and its verification links when moving it to `DONE.md`.

## Code style

- Write new handwritten Rust, Lua, and Python code without line comments, block comments, Rust doc comments, or explanatory Python docstrings. Use descriptive names, types, tests, and direct control flow to explain behavior. Put compatibility reasoning and measurements in Markdown.
- Preserve mandatory headers and tool directives. Leave existing comments alone when they are outside the requested change.
- Prefer the simplest working design. Reuse existing types, helpers, and module boundaries. Extract a helper when it removes meaningful duplication or makes an invariant easier to check.
- Use the least visibility needed. Add dependencies or abstractions only when they solve a concrete problem that the existing code cannot handle cleanly.
- Design for real inputs, including configurations already in use, and handle failures with context. Keep state consistent after a failed operation. Use focused regression tests when existing coverage misses the behavior.

## Where changes belong

| Area | Files and responsibilities |
| --- | --- |
| CLI and configuration | `src/main.rs` handles arguments. `src/config.rs` owns TOML defaults, validation, relative paths, and startup convars. |
| Discovery and lifecycle | `src/resources.rs` discovers manifests. `src/scripting/mod.rs` owns resource startup, VM lifetime, and shared resource state. |
| Manifests and native calls | `src/scripting/manifest.rs` reads script declarations. `src/scripting/natives.rs` registers native families, and the modules in `src/scripting/natives/` implement their behavior. |
| HTTP | `src/server/mod.rs` binds and shuts down the listener. `src/server/status.rs` owns routes and serialized startup status. |
| Evidence | `tests/fixtures/native_parity/` runs on both servers. `tools/native_parity.py` compares logs, `tools/native_inventory.py` verifies the inventory, and `tools/server_benchmark.py` measures HTTP and Lua workloads. |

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

Move a binding from `TODO.md` to `DONE.md` when the named Lua entry point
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

## Working ledger

Read the latest `origin/main:WORKING.md` before claiming work. An active
entry covers its task and listed files or subsystem. Coordinate with the
listed owner before overlapping an active scope.

Before editing task files or delegating work, add an entry to `WORKING.md`
on `main` with the task, requester, agent or owner, working branch, status,
date, and scope. Leave the feature work on its own branch. Update the entry
on `main` when scope changes or work becomes blocked or ready for review.
Link the branch, commit, or review and summarize what was verified.
Mark abandoned work as released so another agent can pick it up.

After verifying that a task's merge has landed on `origin/main`, immediately
remove its row from `WORKING.md` and publish the ledger update. Include the
landing commit in the handoff. For legacy rows with `Merged` in the `Status`
column, verify their landing commits and remove those rows too. Preserve the
file and all other rows.

Ledger-only updates are authorized for `WORKING.md` on `main`. The explicit
permission rule below still applies to every push that includes any other
changes. Fetch before editing the ledger, preserve other entries, and push
without force. If another change wins the race, fetch again, check for a new
overlapping claim, then reapply your ledger update on the latest `main`.


## Git and collaboration

Never push to `main` without the user's explicit permission for that push.
This applies to direct pushes and any operation that updates the remote
`main` ref. General permission to commit and push applies to the working
branch. Recheck the scope of the approval before merging stacked branches.
The ledger-only exception above applies to `WORKING.md` updates.

Work on a separate branch. Fetch `origin` and branch from the current
`origin/main`, or reuse an existing branch for the task. Before reusing a
branch, check the working tree and compare it with the fetched `origin/main`.
Bring a stale branch up to date before continuing. Fast-forward when possible,
merge `origin/main` into a published working branch when histories diverge,
and rebase only unpublished work. Preserve user changes and obtain explicit
approval before rewriting published history.

When work is delegated, give each agent a separate branch and worktree.
Choose lightweight models for focused tasks when they have the needed tools.
Define ownership, review each commit, and verify the combined result. Check
that the worktree still exists before reusing it. Recover a missing worktree
from its saved branch and rerun checks on the recovered checkout.

Keep commits scoped to verified changes and use the configured Git identity.
Push completed commits to the working branch as each milestone passes. For an
authorized merge, check that the intended work is in the merge and verify the
remote branch after pushing. Then remove the completed task's ledger row as
described in the working ledger rules.

Keep FXServer registration keys out of source, commits, logs, and reports.
Use the benchmark's `CFX_BENCH_LICENSE_KEY` environment variable and
temporary configuration outside the repository.
