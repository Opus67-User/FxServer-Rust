# Performance TODO

## P2 · Network and game ticks

Profile recorded workloads first. Measure CPU, lock time and p95 tick duration. Validate gameplay with at most two clients.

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

- **Controls** — Run the [paired Lua and HTTP suite](tools/benchmarks/rust_pair_benchmark.py) in both launch orders. Compare with the [startup measurements](docs/benchmarks.md#startup-scaling).
- **Registry benchmark** — Time `GetResourcePath` separately. In nine batches, 5,000 reads took a median 1.70 ms alone and 10.43 ms with the registry probe’s Lua filename pattern.
