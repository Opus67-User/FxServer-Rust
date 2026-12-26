# Windows roadmap checks from cf5cccb95

The starting point was `dev` at `cf5cccb95`. The item numbers below refer to the unchecked lines of that revision in file order. These checks cover local Rust behavior, synthetic workloads and isolated comparisons. There was no paired licensed Windows 38781 session. No new stock matches, named bindings or hash coverage are claimed.

Later fixes to the module paths, shared database parameters and C# cancellation are described under [compatibility](native-compatibility.md#node-module-paths-database-parameters-and-c-cancellation). Trailing nil results, cached exports and command teardown were later [compared with stock](native-compatibility.md#exports-and-command-permissions). The rows below keep the original observations.

## Repeating the checks

Run `cargo build --release --locked` and use the absolute path to the release executable for the Python probes. For example, run `python -B tests/rpf_if_range_probe.py target/release/fxserver-rust.exe`. The tests use disposable profiles. For the original measurements use the executable built at the starting revision. For module tests use `cargo test --release --locked --bin fxserver-rust FILTER -- --include-ignored --nocapture --test-threads=1` with a specific filter. Some ignored tests intentionally expose unconfirmed behavior. Do not treat every ignored test as a passing gate.

## Reference comparisons still needed

| Items | Local observations and entry points |
| --- | --- |
| 1–3 | `tests/fixtures/everyone_scope` covered 20 ACE observations. Four deferral checks passed. `tests/kvp_import_readback.py` imported eight keys, retried without changes and checked two Lua namespaces. The source was synthetic. `tests/console_exec_probe.py` covered ten CLI, reload, permission and path cases. |
| 4–5 | The promise and two-VM probes passed 11 and 12 local checks. The extra `fx_audit_7/trace.lua` recorded no decoder call over 16 empty results. In `tests/node_raw_across.py` both decoded payloads matched but only one raw encoding survived. An 11-byte input became six bytes. |
| 6–9 | `fx_audit_12/check_server.py` exercises attributed commands and restarts. `fx_audit_4/literal_paths.py` distinguishes directory and basename casing. `tests/json_http_capture.py` checked 32 JSON and three HTTP observations. `tests/stream_extensions_probe.py` verified 22 listed files and six exclusions with synthetic assets. |
| 10–15 | `tests/player_listener_burst.py` checked 72 requests across two listeners. `latent_queue_probe` complements the ACK and reassembly tests. `tests/mumble_permissions.py` covered four TLS replies with a synthetic peer. The Escrow bridge still cannot reliably distinguish invalid data from denied entitlement. `tests/profiler_exchange.py` transferred 68 events between Rust processes. Actual clients, admin roles, entitlement checks and stock file exchange remain outstanding. |
| 24–26 | The authenticated RPF probe saw correct bodies in eight responses. Built-in responses lacked ETags and returned 200 for matching If-Range. The single lookup keeps custom precedence and returns the validator with its content. In `node_callback_lifetime` the first callback worked in both directions after 511 more calls and failed in both after 512. |
| 31–34 | `tools/managed/probe_vmenu.py` checked 21 DLLs and reproduced the first-tick CLR failure at `PermissionCategoryAttribute.set_Prefix`. Simulated txAdmin identities and loopback listing checks do not establish live isolation or public visibility. |
| 35–37 | Delayed frame 101 was dropped in both timestamp orders. Keeping 100 would accept both, including an older update. A previous owner could overwrite the new owner's position after 500 ms. In the 256-peer synthetic streaming run with `LOAD_VEHICLES=1`, 511,476 of 512,000 movements were acknowledged. All 51,200 script replies, 25,600 forwarded events and 4,608 downloads were checked. One dropped removal ACK caused a retry. The observer retained generation 15 in sector 413 and generation 14 in sector 412. Retry cessation is indirect evidence of queue drain. |
| 38–41 | The manual command ACE disappeared on teardown. Re-registration changed the handler in six calls but retained the first access mode. The menu completed zero of four pending requests in each delivery mode during admin refresh. Reversing the master order changed the unlicensed privacy flag. See `command_ace_probe.py`, `command_reregistration.lua`, `menu_admins_updated_probe.py` and `listing_master_order_probe.py` under `tests/`. |
| 42–47 | Invalid channel plus self-mute stopped audio without peer notification. A combined context and channel change suppressed the public update. Two recipients missed a pending deletion for 64 busy samples, then both received it on the idle sample. Conflicting seat claims left inconsistent vehicle queries. A bucket round trip delivered two of three expected array values. Eight-byte challenges worked three times without a terminator and zero times with LF or CRLF. |
| 48–50 | After A failed in a cycle, B remained started. Cross-resource export calls returned one value in both directions versus three locally. In `tests/managed_cancel_queue.py`, cancellation completed at 65,528 bytes and was dropped at 65,536 bytes. |
| 51–56 | `node_directory` chose the sibling file even with a trailing slash. `node_scope_boundary` exposed a false package boundary. Normal Node write failure callbacks matched the local Node control, as did five buffer directory cases. Shared binary parameters differed on the second use. The alias probe preserves repeated execution and records the existing byte limit. Node controls are not stock FXServer captures. |
| 58–60 | Warm export lookups retained the original function. The vector length fixture checked 36 cases and exposed two one-step differences. Saturated event delivery lost a blip removal. Manual retry worked after draining. |
| 97–113 | Local loopback, fixture and source checks leave two-client replication, in-game audio, real player sessions, remote proxies, signed RedM and framework admission, live commerce, LAN and directory registration open. A passing local test cannot replace those observations. |

## Local measurements

These are focused release or optimized microbenchmarks. Workers shared a Windows machine with concurrent compiler activity. CPU, allocation counts and elapsed time describe different quantities. Use the paired server benchmark in the README for HTTP and Lua results across the combined change.

| Items | Measurement and decision |
| --- | --- |
| 16 | `cargo test --locked --test commerce_offline` covers lookup coalescing, disconnection and reconnect isolation. The pinned source also has online and offline command queues, deletion acknowledgements and server join and leave events. The Rust package lookup does not implement these operations. No live store calls were made. |
| 17–20 | `python -B tools/benchmarks/setup_downloads.py --rounds 4` measured 45 MiB of synthetic loopback traffic per run. Two versus three workers took 3.899 vs 3.948 s throttled and 0.526 vs 0.532 s fast. The shared cache holds one verified archive up to 256 MiB. A failed extraction followed by retry required one download instead of two. Tests simulate storage exhaustion, stale content and unwritable cache paths. `resource_startup.py --streams` measured 27,749 files across two packs, 20,879 ms cold and 712 ms reused. Both same-size edits and deletions were visible. Discovery still overlaps manifest loading. |
| 25–30 | For 512 archives, last-archive lookup p95 dropped from 7.2 to 4.6 µs. First lookup stayed at 1.5 µs. Merging scheduler deadlines reduced due-list p95 from 659.1 to 43.3 µs but increased full tick p95 from 65.23 to 73.12 ms. Only the test retains the merge. With 1,000 peers, queuing 500,000 targeted latent events took 438 ms using the player index versus 2,456 ms scanning. At 1,024 queued joins, the duplicate lookup experiment took 367 µs vs 4,905 µs for the scan. The admission queue still uses scans. Releasing fragments while copying did not reduce peak allocation (2,666,021 bytes legacy and 2,640,929 bytes V2). Timeout left 340 bytes of table capacity and dropping the peer released it. |
| 57 | `console_restart_tests` starts two servers in one process with piped stdin. The original second run timed out at five seconds. A single reader now forwards commands to the active receiver. |
| 61–67 | Selecting and ordering 32 removals preserved 387 encoded frames and reduced measured time from 154 to 38 ms. At 100 m, 1,536 visibility sets matched full scans. Shared player decoding matched 1,026 field-length combinations. Spawn distance evaluations fell from 510 to 256 for 256 players. With 128 pending spawns, handle lookup hits fell from 335 to 78 ns and misses from 430 to 41 ns. Retained coverage reduced CPU time over 4,000 updates from 1,125 to 1,000 ms stationary and 1,359 to 1,203 ms moving. |
| 68 | With 1,000 entity RPCs, batching reduced datagrams from 1,000 to 32 and raised p95 latency from 37 to 913 µs. Both variants preserved order over 12,012 RPCs. The isolated median was 54 µs for each. Per-call flushing remains in use. |
| 69–72 | Peer scheduling for 20,000 ticks with 1,000 stable peers fell from 326 to 65 ms but doubled vector capacity to 16 KiB. At 1,000 players, 200,000 token checks took 17.5 vs 752 ms. Ordered HTTP limiter eviction improved saturated inserts but slowed updates and has unresolved tie behavior. It remains experimental. The cached 128-player snapshot measured 129,840 requests/s in process with 3.9 µs p95. |
| 74–78 | Three discovery responses were byte-identical with one fewer allocation each. Three local mock masters received equivalent JSON. Separate loops reduced third arrival from 529 to 1.48 ms in the experiment. Removing 1,000 dependency pairs took 1.07 vs 25.54 ms. The 40,001-file glob needed two visits and 80,004 budget units instead of failing at the 100,000 cap. Elapsed time rose from 2,591 to 3,186 ms for 15 scans. The change fixes budget accounting. Cold manifest tests cover static and dynamic metadata reuse. For 100,000 static parses the single scan took 431.88 vs 478.29 ms. Full startup savings remain unmeasured. |
| 79–82 | Rejecting oversized JSON keys before copying cut measured peak extra allocation from 1,048,835 to 1,686 bytes. Bulk string encoding preserved ASCII, NUL and control-byte output. At 10,000 sequential MessagePack writes the packer copied 100 million bytes. Buffer reuse did not reduce copying and increased CPU time. With 64 KVP searches open, 256 rejected searches took 0.158 vs 725 ms. Releasing a handle allowed all 8,192 keys to be read. |
| 83–84 | The ordered KVP journal merge covered 16,384 keys with inserts, replacements and deletions. A hundred scans fell from 631 to 329 ms. Deferring managed Lua key allocation reduced 10,000 native calls from 37.92 to 34.35 ms. The 500-save fixture checked file contents and results. |
| 85–88 | `node tests/oxmysql_batch.cjs` checks serialized result reuse. The 500 KiB, 1,000-row case fell from 6.72 to 5.28 ms. `tests/menu_join_probe.py` checked 27 simulated cases per variant. Eight admins now require one name lookup per join. Four paired runs of 100,000 joins took 2.48 vs 1.67 s. The interrupted upgrade test covers both old menu hashes and the old server script. Valid CFG input reuses UTF-8 validation. `tools/benchmarks/http_await_probe.py` checked 600 responses and six shutdowns. Promise wakeups increased scheduler p95 from 37 to 41 ms, so polling remains. |
| 89–96 | Smaller VFS reads left 10,002 opens and 10,001 reads, with identical CPU time. The numeric probe skips redundant reads without whitespace. Stock comparison is pending. After 10,000 failed export lookups, retained Lua memory fell from 1,404 to 16.75 KiB. In-place build polling avoided 4,096 allocations per round. Console output retains a byte offset across short writes. Shared tick labels removed 2,097,152 allocations over 1,048,576 calls. Borrowed trace encoding reduced measured allocations per nested record from 6,187 to 12 with identical bytes and size limits. |

## Additional experiments and limits

- **63.** Twelve alternating pairs with 256 synthetic players produced identical checksums for 65,024 records including priority ties. Reusing the 2D distance increased tick p95 from 16.19 to 17.11 ms and CPU time from 1,242 to 1,313 ms. The candidate and temporary harness were discarded.
- **73.** Twelve pairs of 5,000 empty requests measured 4,926 vs 4,929 requests/s with p99 of 0.420 vs 0.429 ms. Skipping reader creation showed no consistent benefit. Both versions passed the four Lua timing cases including delayed and chunked bodies. Repeat the functional check with `python -B tests/resource_http_body_probe.py target/release/fxserver-rust.exe`.
- **90.** Run `lua tests/vfs_numeric_probe.lua` under Lua 5.4. The in-memory test reduced reads from 204 to 154 for 100 values with matching offsets and four EOF checks.
- **92.** Five release runs of two million Lua conversions each produced 76 million bytes per run. Median elapsed time fell from 3.541 to 1.590 s. All four stored 38781 examples matched byte for byte including negative zero. Use the module filter `scripting::natives::vectors::tests::`.
- **94–96.** Fifty console batches fell from 4,589.7 to 81.4 ms with the same bytes across split UTF-8 writes. For watchdog labels, 8,388,608 calls fell from 1,978 to 822 ms. Run `node tests/structured_trace_shutdown.cjs target/release/fxserver-rust.exe` to check trace shutdown. Fast and delayed readers received 32/32 records each. A blocked reader received 9/32 before the bounded shutdown.

Of 19 additional Python server probes, 17 completed with their expected local outcomes, including detection of the managed cancellation drop. Two reported differences. Run `python -B tests/node_raw_across.py target/release/fxserver-rust.exe` for the encoding change in item 5 and `python -B tests/writable_failure_probe.py target/release/fxserver-rust.exe` for item 53. The isolated Writable shim delivered one of two callbacks after failure. The normal server and local Node control both delivered two.

## Combined release comparison

On Windows, compare the code at `cf5cccb95` and `bdd48ec` with the commands in the [README](https://github.com/Opus67-User/FxServer-Rust/blob/2db8cd424684476651bed17b540946df9e441d78/README.md#december-roadmap-comparison). Each column pools both launch orders. HTTP uses 14 trials per cell and shows the median of the individual trial p95 values. Lua uses 18 batches per build and probe. All 13 workload checksums matched across both builds and both launch orders. These are localhost measurements. An earlier control using two copies of the baseline measured 6,181 and 7,190 requests/s with one persistent connection. Small differences are difficult to attribute to the changes.

| HTTP mode / workers | Before req/s | After req/s | Before p95 ms | After p95 ms |
| --- | ---: | ---: | ---: | ---: |
| keep_alive/1 | 4,581 | 4,902 | 0.2979 | 0.2810 |
| keep_alive/8 | 6,041 | 6,073 | 2.3550 | 2.4141 |
| keep_alive/32 | 6,632 | 6,648 | 9.4805 | 8.7497 |
| new_tcp/1 | 164 | 173 | 16.0913 | 15.9425 |
| new_tcp/8 | 3,894 | 3,988 | 2.6250 | 2.5924 |
| new_tcp/32 | 3,806 | 3,879 | 11.9920 | 11.8176 |

| Lua batch | Before ms | After ms | Checksum |
| --- | ---: | ---: | ---: |
| arithmetic | 0.0397 | 0.1370 | 1097952912 |
| hash | 2.2207 | 3.7410 | 249328651 |
| convar | 7.1982 | 9.3801 | 600000 |
| state | 2.0764 | 3.0914 | 25000 |
| simulation | 1.4076 | 1.7125 | 1420646235 |
| named | 0.6891 | 1.1072 | 735157013 |
| hashed | 0.8732 | 1.2794 | 735157513 |
| registry | 22.5148 | 37.5737 | 155000 |
| kvp | 4.4522 | 5.9488 | 165000 |
| kvpmutation | 14.9075 | 25.2584 | 2001000 |
| kvpscan | 2.9512 | 3.8880 | 1493693568 |
| files | 220.4472 | 384.4727 | 22000 |
| password | 352.8396 | 414.0643 | 3 |

[Raw trial data](observations/2026-12-16/roadmap.json) includes the same-binary control, forward and reverse runs and two additional Lua-only runs. For the latter, run the same Python harness with process affinity mask 16 on Windows before launching either child, skipping the HTTP phase. The child processes inherited that mask. In both orders combined, named batches measured 0.8099 → 0.7560 ms and hashed batches 0.9542 → 0.8923 ms. Registry batches still rose from 22.0927 to 22.7799 ms and KVP reads from 4.1205 to 4.4767 ms. The host was shared and no overall performance improvement is established.

## Integrated checks

At `bdd48ec32`, formatting, Clippy with warnings denied, and the locked release build passed. Both debug and release test suites passed 662 tests with 131 ignored per profile. The local native smoke run emitted 63 cases and six pass groups. The parity comparator and KVP import suites each passed six Python tests. The inventory check covered 385 hashes, four aliases and 78 RPC mappings. The explicit Node listener restart test passed. The monitor upgrade check passed interrupted installation, recovery and repeat installation for both historical menu versions and the server script.

The Windows host denied symbolic link creation with error 1314. Hard links cannot demonstrate redirected path behavior. The remaining comparisons require the reference runtime, appropriate identities and services, real clients or an independent load machine as listed in the [live client checklist](../testing.md).
