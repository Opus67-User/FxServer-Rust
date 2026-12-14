# Performance TODO

Start with **duplicate resource scans**, **Lua VM setup** and **small stream files**. The timings below describe the current build. Measure each change against it before merging.

## P0 · Faster startup

Windows x64 · i7-13700H · [1158e5860](https://github.com/Pandatean/FxServer-Rust/commit/1158e5860e6b9c5979613666fc857054f7958a47) · release build · loopback. Median time from launch to the first successful `/info.json` response after one warm-up. Excludes installation, txAdmin, authentication and joins.

| Controlled workload | Median ready time | What to investigate |
| --- | ---: | --- |
| 128 manifests, one resource started, same CFG via path / `@` | 71 / 90 ms | `@` builds the resource catalog twice |
| 512 manifests, same test | 160 / 291 ms | `@` was slower in all nine pairs at both sizes |
| 128 server-only resources, no scripts | 76 ms | Discovery and lifecycle cost |
| Same 128 resources, 128 tiny Lua files split across 1 / 16 / 128 VMs | 83 / 111 / 380 ms | Median peak working set rose from 16.9 to 87.4 MiB |
| 4 MiB of streams, 1 / 1,024 files | 19 / 103 ms | Many small reads even with a warm index |
| 1,024 streams, 31 / 32 MiB total | 99 / 41 ms | Pack threshold. Sequential downloads took 78 / 81 ms |

- [ ] **Reuse discovery for `exec @resource/...`.** Pass the [CFG catalog](src/config/startup.rs) to [server creation](src/server/instance.rs) when roots, system chat settings and inputs still match. Test nested CFGs, duplicate names and path containment.
- [ ] **Measure VM setup by stage.** Separate [manifests](src/scripting/manifest.rs), [VM creation](src/scripting/mod.rs), native registration and script execution. Report the slowest resources on demand.
- [ ] **Compile built-in Lua helpers once.** Follow the [invoker pattern](src/scripting/natives/invoke.rs) for `resource_base.lua`, `events.lua` and `vfs.lua`. Keep closures, hooks and budgets VM-local. Resource input stays text-only.
- [ ] **Precompute [native layouts](src/scripting/natives/invoke.rs).** Share immutable signature IDs and give each VM a direct handler lookup. Verify all 376 bindings and result types.
- [ ] **Tune [stream packing](src/server/client_resources/custom/packed.rs).** Test a file-count threshold alongside 32 MiB. Check first-build time, warm starts, disk usage, download p95 and hashes after edits.

## P1 · Launch, refresh and downloads

- [ ] [Portable EXE](src/portable/setup.rs) — Separate first install, warm txAdmin launch and child restart. Overlap independent downloads. Keep digest checks and user files intact.
- [ ] [Cfx startup](src/components/windows.rs) — Time file hashing separately from authentication. Test bounded read-ahead while retaining file locks and digest order.
- [ ] [Refresh](src/scripting/lifecycle.rs) — Reuse unchanged literal manifests by content. Re-evaluate dynamic ones. Test provider order, moves and removals.
- [ ] [Script globs](src/scripting/manifest/globs.rs) — Share ordered wildcard matches across managed, Node and Lua loaders within a stable phase. Recheck paths after builds or writes.
- [ ] [RPF archives](src/server/client_resources/custom.rs) — Plan offsets and read directly into the final buffer. Check peak memory and byte equality on the 48 MiB archive case.
- [ ] [Concurrent downloads](src/server/client_resources/custom/packed.rs) — Replace locked seek/read pairs with positional reads where supported. Test partial chunks, cancellation and pack replacement.

## P1 · Scripts and storage

- [ ] [Idle resources](src/scripting/lifecycle/event_loop.rs) — Track ready resources and deadlines incrementally. Measure idle CPU and wake jitter. Preserve budget resets, nested scheduling and restart order.
- [ ] [Local events](src/scripting/natives/events.rs) — Skip decoding for empty MessagePack arrays and create a fresh table in each receiving VM. Check cancellation and reentrancy. 1,000 empty events took 8 / 16 / 53 ms with 1 / 4 / 16 listeners.
- [ ] [JSON](src/scripting/json/decode.rs) — Avoid building a throwaway JSON tree when validating normalized extended input. Match error offsets, nulls and depth limits.
- [ ] [Node timers](src/scripting/node.js) — Report the next deadline to [Rust](src/scripting/node.rs) to avoid polling and copying sleeping timers. Preserve completion wakeups and callback order.
- [ ] [Managed events](src/scripting/lifecycle.rs) — Keep managed recipients in start order to avoid scanning all resources per batch. Test restarts and queue limits.
- [ ] [KVP](src/scripting/natives/kvp.rs) — Compare incremental eviction against clearing all 1,024 entries. Test hot keys mixed with scans and writes. 8,192 cyclic reads took 1.52 / 3.06 ms over 1,024 / 2,048 keys.
- [ ] [Resource files](src/scripting/natives/resource_files.rs) — Test bounded buffer preallocation for large reads. Preserve containment, binary strings and edit visibility. Small-file control was 108 ms for 1,000 named + hash read pairs.
- [ ] [Outbound HTTP](src/scripting/natives/outbound_http.rs) — Test curl connection reuse per resource. Keep headers, credentials, limits and cancellation isolated.

## P2 · Network and game ticks

Profile recorded workloads first. Measure CPU, lock time and p95 tick duration. Validate gameplay with at most two clients. No live gameplay tests were run for this review.

- [ ] [Sessions](src/server/sessions.rs) — Track earliest expiry to skip full slot sweeps on each lookup. Test timeouts, drops, reconnects and slot reuse.
- [ ] [OneSync scope](src/server/onesync/replication/frames.rs) — Compute the occupied vehicle set once per tick if it stays valid. Filter candidates by routing bucket while retaining entities leaving scope.
- [ ] [Frame lock](src/server/onesync/replication/frames.rs) — Release the world guard before encoding and compression if a consistent scope snapshot suffices. Check concurrent removals.
- [ ] [Ownership](src/server/onesync/replication/ownership.rs) — Select the five highest slots in one pass before comparing distance. Preserve ties, missing focus and train migration.
- [ ] [Sync trees](src/server/onesync/replication/sync_tree.rs) — Copy aligned bytes in bulk. Compare exact bits for both ID widths, partial bytes and truncated input.
- [ ] [State bags](src/server/onesync/state_bags.rs) — Track changed revisions and scope transitions per peer. Preserve late joins, deletion markers, batch limits and send retries.
- [ ] [RPC routing](src/server/transport/host/events.rs) — Index player IDs to peers. Resolve ownership again for deferred sends. Test migration and ID reuse.
- [ ] [Radius queries](src/server/onesync/world/queries.rs) — For distance queries, sort once by distance and break ties by creation order. Check ties, boundaries and attachments.
- [ ] [Mumble](src/server/voice/udp.rs) — Index established UDP routes to avoid two member scans per packet. Test rebinding, disconnect, fallback and whispers.
- [ ] [HTTP status](src/server/status.rs) — Serialize `/players.json` directly without an intermediate JSON tree. Keep public and authenticated responses separate.
- [ ] [Metrics](src/metrics.rs) — Snapshot counters under lock and format after release. Measure tick p95 while scraping hundreds of resources.

## Verification

Build with `cargo build --release --locked --bin fxserver-rust`. Alternate builds on the same host. Separate first run from warm medians and compare peak memory, tail latency and checksums.

- **CFG and VM** — Nine runs each, `local_game=true`, port 0. Start one resource via `+exec resources/probe000/test.cfg` or `+exec @probe000/test.cfg` containing `ensure probe000`. For VMs, ensure all 128 and distribute identical `assert(GetCurrentResourceName())` scripts evenly using `unit*.lua`.
- **Custom probes** — Use [startup_stream_benchmark.measure](tools/benchmarks/startup_stream_benchmark.py) for seven warm runs per equal-sized `.ytd` layout with verified downloads. Vary listeners in [resource_performance](tools/benchmarks/resource_performance.py) across 16 active VMs for five runs. For KVP, set each integer value to 1, flush, prime each key and time nine batches of 8,192 cyclic reads. Check that each sum is 8,192.
- **[Rust controls](tools/benchmarks/server_benchmark.py)** — Eight workers on `/dynamic.json`, seven rounds. Keep-alive reached 16,599 req/s at 0.99 ms p95, fresh TCP 5,106 req/s at 1.56 ms p95. Named / hashed Lua mixes took 0.63 / 0.69 ms per 500 iterations.
- **Registry benchmark** — Time `GetResourcePath` separately. In nine batches, 5,000 reads took a median 1.70 ms alone and 10.43 ms with the registry probe’s Lua filename pattern.
