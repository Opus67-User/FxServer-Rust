# Performance TODO

## P1 · Launch, refresh and downloads

- [ ] [Portable EXE](src/portable/setup.rs) — Measure child restart time separately from [dashboard startup](docs/txadmin.md) on large profiles with licensed assets.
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

- **Custom probes** — Vary listeners in [resource_performance](tools/benchmarks/resource_performance.py) across 16 active VMs for five runs. For KVP, set each integer value to 1, flush, prime each key and time nine batches of 8,192 cyclic reads. Check that each sum is 8,192.
- **Controls** — Run the [paired Lua and HTTP suite](tools/benchmarks/rust_pair_benchmark.py) in both launch orders. Compare with the [startup measurements](docs/benchmarks.md#startup-scaling).
- **Registry benchmark** — Time `GetResourcePath` separately. In nine batches, 5,000 reads took a median 1.70 ms alone and 10.43 ms with the registry probe’s Lua filename pattern.
