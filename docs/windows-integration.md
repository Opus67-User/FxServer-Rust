# Windows integration checks

These are local regression checks on Windows, starting from `dev` at `b7f9c0859`. They do not establish parity with Windows FXServer 38781 or connected FiveM clients.

Both `cargo test --locked` and `cargo test --release --locked` passed 620 tests with 97 ignored in each profile. The local native fixture produced all 63 expected scenario IDs and six completion groups. No paired stock log was used.

## Portable setup

Run `python -B tools/verification/check_monitor_upgrade.py target/release PATH_TO_SYSTEM_RESOURCES` from a checkout with Git history after `cargo build --release --locked`. The first argument can also be the extracted Windows package. Supply the `citizen/system_resources` folder of txAdmin 8.1.3 containing chat and monitor. The probe copies both into a temporary directory and runs the packaged `portable-setup.exe dashboard-resources` entry point without launching a live panel.

The probe restores the old menu from `cc4651438` and the old server script from `c96d8527b` in turn, along with the later menus from `6ee1fdb9a` and `3c875ca7d`. An open Windows file handle prevents replacement after backup creation. Both attempts failed with the original intact. Both retries installed the current file and reused the matching backup. A repeated run preserved contents, modification times and file IDs of both scripts and their backups.

The setup tests use a counting Node installer and loopback HTTP 403 responses. Invalid installations triggered zero requests. A valid installation missing Node required one request across two runs. Simultaneous archive, dictionary and Node failures reported each component once. Each isolated failure and a successful retry were also tested.

## Scripting and process shutdown

Set `NODE_EXECUTABLE` to an absolute path to Node with permission support and run `cargo test --locked --test node_listeners -- --ignored`. Registering and retiring 1,000 different event names no longer exhausts the 256 active-name limit. The test checks shared handlers, raw and decoded delivery, re-registration and a resource restart. Network event permissions are separate from listener lifetime.

Run `node tests/structured_trace_shutdown.cjs target/debug/fxserver-rust.exe`. The resource emits 32 records with 8 KiB payloads on stop. Both immediate and delayed readers received 32 in order. With descriptor 3 blocked, the server waits up to 200 ms for the writer. A local run delivered nine complete records before exit. The count depends on pipe capacity and scheduling. Pending output can be lost when the timeout expires.

The watchdog child process test fills stderr before stalling a script. With a 700 ms deadline the process previously remained alive after 1.53 s. The fixed run exited with status 70 in 781 ms and wrote the crash report. A separate process test fails the first report write, restores the destination and checks that recursive and repeated attempts leave exactly one valid JSON report.

Run `cargo test --locked --bin fxserver-rust` with the following filters to repeat the focused tests.

| Filter | Observed behavior |
| --- | --- |
| `shutdown_tests` | Injected HTTP and game transport failures both preserved the original error. Each of two resources received one stop event. TCP and UDP ports could be rebound immediately. |
| `console::tests` | Colored stderr for `^3Warning: próba` uses one yellow sequence and one reset. Plain output preserves the UTF-8 message without the color code. |
| `profiler::tests` | After the 1,025th entry is rejected, its exit leaves 1,024 open scopes in the JSON trace. Previously only 1,023 remained. |
| `build_tests` | With an always-true build predicate and completion after `Wait(0)`, the predicate, build and completion run once each on start and again on restart. |
| `completion_tests` | A loopback reply exceeding available Lua memory or the event size limit completes the callback and await variants once with status zero. The fallback still needs enough Lua memory for a small error response. |
| `colshapes::tests` | With a budget of 4,096 changes per sample, the later shape receives entry on sample two and exit on sample five. The previous scan missed it across eight saturated samples. |
| `linked_sidecars` | Changing the first 16 bytes of a linked header while preserving size and modification time previously yielded cached version 16 versus clean version 18. Both now return 18. Windows error 1314 required the hard link fallback. The later CI run below covers redirection. |

### Linked stream headers

At `a9371b8`, the [Windows Server 2022 verification job, step 8](https://github.com/Pandatean/FxServer-Rust/actions/runs/50118282119/job/154533330187#step:8:1) passed the dedicated symbolic link test. Linux also passed both link types. The test runs with one stream and again at the 512-file pack threshold. The sidecar points to a file outside `stream/` but inside the resource. After a same-size edit with the old modification time, cached and clean restarts both read header version 18 instead of 16. Redirecting the target through a second symbolic link to an identical header outside the resource caused both restarts to reject the file.

Run `cargo test --locked --bin fxserver-rust linked_sidecars -- --include-ignored` with permission to create symbolic links. The hard link test runs separately. The Windows symbolic link test requires explicit selection and fails on a permission error. The verification workflow selects it on every Windows run.

## Synthetic OneSync traffic

Run `cargo test --release --locked --bin fxserver-rust mass_migration_tick -- --ignored --nocapture`. The two-vehicle test assigns one vehicle to the peer with one free slot and the second to the other eligible peer within the same tick, respecting the 256-entity limit. Over 101 measured ticks after three warmups, the old planner completed 101 transfers and the new planner completed 25,755. Median tick duration rose from 56.8 to 124.8 µs and p95 from 72.3 to 169.2 µs. The work per tick changed substantially. These timings describe a correctness fix under simulated load.

For the [mixed load driver](benchmarks.md#reproduce-the-mixed-load), set `FX_ONESYNC_DICTIONARY` to the absolute path of the prepared `onesync-dictionary.bin`. Set `LOAD_PLAYERS=4`, `LOAD_GROUP=4` and `LOAD_SECONDS=2`. Run `cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture` with `LOAD_NUMBERED=0` and then `1`. The control received 160 sync acknowledgements for 160 movements. Numbered traffic crossed the 32-bit wrap and yielded 160 unique acknowledgements, zero duplicates and zero gaps. The `movement_acks` tests exercise missing and duplicate frames, frame zero and unreliable sequenced delivery.
