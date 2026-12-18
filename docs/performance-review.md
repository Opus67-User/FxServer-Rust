# Performance review on December 18

Five investigations covered resource discovery, Lua dispatch and storage, HTTP package selection, OneSync and the Windows package. The strongest candidates for isolated implementation are simple manifest lists and repeated KVP scans. The OneSync prototype needs a bandwidth comparison with real clients.

The [experimental patch](observations/2026-12-18/candidates.patch) contains four independent changes and their regression tests. It is an input to the experiments. The server built directly from this revision retains its current behavior. Use a disposable source copy for the patch.

## Method

The reference was `d1eaf6cb15bec0679912fb5bd519638d886b0ee5`. The comparison executable included all four changes. Independent fixtures exercise each code path. Changes outside those fixtures could come from build layout or machine load. The panel experiment used the **same reference game executable** for both wrappers. The component hash test used a separate executable.

All new trials ran on a Debian 13 x86-64 cloud host with an AMD EPYC 9V74, five visible logical CPUs, a four-CPU quota and 32 GiB of memory. Rust was 1.100.1 in release mode. The Python drivers used Python 3.12.14. Measured workloads and builds ran serially. HTTP, ENet and txAdmin used isolated loopback ports. File data could be in the OS cache. The trials did not include a signed FiveM client or a stock Windows server process.

Columns show independent medians for the baseline and the comparison. A paired saving is the median of baseline minus comparison within each pair. A win means a lower duration for the comparison. The [controls](observations/2026-12-18/controls.json) include executable and patch SHA-256 values.

## Resource discovery

The [catalog probe](../tools/benchmarks/resource_catalog.py) creates 512 resources, discovers all of them and starts only the first. Two scripts check execution order, the resource count and both metadata entries in the last manifest. Startup ends after a successful `/info.json` with the expected active resource. The profile also reports the time spent loading manifests. Each layout had one warm-up pair and 12 measured pairs. Launch order alternated.

| Manifest layout | Ready before → after, ms | Manifest phase before → after, ms | Paired ready saving, ms | Wins |
| --- | ---: | ---: | ---: | ---: |
| Two scalar declarations | 37.65 → 31.54 | 4.45 → 4.19 | 3.48 | 8/12 |
| One `server_scripts` list | 84.24 → 32.96 | 53.81 → 3.92 | 51.48 | 12/12 |
| One comment and two scalars | 78.24 → 30.06 | 50.32 → 3.86 | 46.39 | 12/12 |
| A Lua variable holding a list | 77.30 → 74.06 | 50.06 → 46.50 | 5.98 | 8/12 |

The literal visitor recognizes a single line of quoted values for `server_scripts`, `shared_scripts`, `client_scripts` or `files`, plus simple full-line comments. It records each entry in order. The existing 16 KiB and 128 declaration limits remain. Ambiguous forms, escapes, nested tables, long comments and computed expressions return to the Lua evaluator. The patch compares metadata with forced Lua evaluation and covers duplicates, a late fallback and the 128/129 script boundary.

The 512 matching manifests intentionally concentrate this cost. A separate [corpus check](../src/scripting/manifest.rs) ran over all 220 tracked `fxmanifest.lua` files. The prototype accepted 213 through the literal path. All 765 metadata values and their order within each key matched forced Lua evaluation. The other seven still require Lua. The initial survey found 19 simple one-line `server_scripts` lists in this corpus. Scalar and dynamic fixtures remain on their previous paths. A deployment with few matching manifests should expect a much smaller effect.

## KVP writes and scans

The Lua workload seeds 128 matching keys, checkpoints them with a write to another prefix and opens a first search. Each batch overwrites `a000` 1,000 times with `SetResourceKvpIntNoSync`, reads each value back and optionally opens a new search, checks its first key and closes it. Each variant ran 12 fresh processes with nine measured batches per process.

| Workload | Median before → after, ms | Pairs with a lower time | Batch checksum |
| --- | ---: | ---: | ---: |
| Overwrite, read and reopen | 17.514 → 2.394 | 108/108 | 501500 |
| Overwrite and read | 1.399 → 1.494 | 41/108 | 500500 |

The existing prefix snapshot already has sorted keys. The patch uses binary search to retain it only when the successful mutation preserves membership. Reads still invalidate the cached value. Tests keep old handles open during inserts and deletes, use both write modes and verify a NUL-truncated key. The write-only control exposes the potential cost of checking membership when callers never reopen the search.

## HTTP configurations

The driver starts 512 custom packages, connects through `initConnect` and sends authenticated `getConfiguration` requests. Names arrive in reverse order. A semicolon bypasses the existing single-resource response cache. The prototype constructs a temporary set for eight or more requested names and 64 or more packages. It still iterates the packages in server order.

| Requested names | Median before → after, µs | Batch p95 before → after, µs | Median wins |
| ---: | ---: | ---: | ---: |
| 2 | 78.0 → 79.8 | 186.3 → 165.3 | 4/12 |
| 10 | 110.0 → 101.6 | 230.0 → 205.3 | 6/12 |
| 128 | 403.1 → 155.6 | 760.2 → 285.0 | 12/12 |
| 512 | 746.8 → 400.7 | 1,135.5 → 674.5 | 12/12 |

These are medians of 12 alternating 100-request batches after one warm-up pair, using a persistent connection per process. Each reply matched the expected bytes, including CRLF. Cross-build SHA-256 checks replaced only the validated loopback file-server URL. Duplicate, unknown, case-mismatched names and an empty segment followed by another valid name gave the expected result. The patch also tests stop, restart and a held snapshot.

The [follow-up](observations/2026-12-18/follow-up.json) repeated 20 pairs at each of 12 widths, then reversed both the build order and the list of widths for another 20 pairs. Each batch still sent 100 requests. The normalized response digests matched across both runs.

| Requested names | Median before → after, µs | Paired saving, µs | Median wins |
| ---: | ---: | ---: | ---: |
| 8 | 171.4 → 174.4 | 2.8 | 24/40 |
| 10 | 182.7 → 198.7 | −7.8 | 16/40 |
| 16 | 218.1 → 173.6 | 32.5 | 29/40 |
| 24 | 216.1 → 169.9 | 40.7 | 33/40 |
| 32 | 212.9 → 134.7 | 69.4 | 36/40 |
| 48 | 237.9 → 133.7 | 101.3 | 39/40 |
| 64 | 326.6 → 197.4 | 131.0 | 39/40 |
| 128 | 449.0 → 219.6 | 221.9 | 40/40 |
| 512 | 910.5 → 491.5 | 421.5 | 40/40 |

The small filters do not justify a threshold of eight. For a 512-package catalog, start a deployment trial at 32 names. Repeat with real client request lists, smaller catalogs and custom file-server mappings. A persistent package index would also affect first-package lookups and snapshot maintenance. It was excluded from the experiment.

[Catalog, prefix scans and earlier pilot samples](observations/2026-12-18/resources.json)

## OneSync

The existing spatial index groups nearby entities by cell. In a busy location, many candidates can fail the final routing check. The experiment keys the same map by routing bucket and cell, keeps the known, owned and global candidates, and retains the final visibility checks. Bucket or radius changes that invalidate the index fall back to a scan. A regression test compares packets and slot events with a full scan across mid-tick player and entity moves. It also reapplies an unchanged player bucket to a ped whose bucket was edited separately.

### Stationary replication

Each pass rebuilds the index, computes occupancy and generates frames for every recipient. The test verifies the final visible set, including the 127-peer cap, and computes a CRC32 over all packets. Each process runs three warm-up passes and 11 timed passes. The table shows medians of the process medians in ten alternating pairs after discarding a primer pair.

| Colocated players | Routing buckets | Before → after, ms per pass | Wins | Packet CRC32 |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 1 | 15.29 → 15.72 | 5/10 | 1539647011 |
| 256 | 4 × 64 | 5.47 → 3.03 | 10/10 | 253666122 |
| 1,000 | 100 × 10 | 48.66 → 2.96 | 10/10 | 2433421404 |

The identical packet CRCs cover stationary clones in a deterministic fixture. The single-bucket median increased by 2.8%. Real transport also budgets frame generation, schedules peers, sends state bags and processes movement.

### Moving peers

The [active load driver](../tests/server_administration/active_load.rs) joins real loopback ENet connections with synthetic peers. `LOAD_BUCKETS=1` assigns groups of actual server IDs to separate routing buckets through a console-only Lua command. Each assignment is read back before spawning. The same movement coordinates repeat in each group. The driver checks the owner of every received clone create and update against the recipient's group. `LOAD_BUCKETS=0` leaves the peers in the default bucket and spreads the groups across the map.

Each peer sends 20 numbered movements, two Lua inputs and one damage event per second. The server defers remaining clone frames after reaching a third of its 20 ms service interval at an eight-recipient boundary. A shorter selection path can therefore deliver more updates, raising network traffic. The active interval ends before the two-second drain for outstanding replies. Use `LIVE_TRANSPORT` for updates and delivered payload MB/s in that interval. The older `RESULT` byte and update totals include the drain.

Six pairs used 256 peers and four pairs used 1,000. Each pair switched build order from the previous one. The driver checked ordered Lua replies and damage forwards and required at least 99% movement acknowledgments. The table includes unsuccessful runs. The input latency is the median of each run's p95 Lua round trip.

| Placement | Updates in 6 s before → after | Payload before → after, MB/s | Input p95 before → after, ms | Server CPU before → after, ticks/s |
| --- | ---: | ---: | ---: | ---: |
| 256 in 16 buckets, shared CPUs | 424,862 → 453,804 | 1.945 → 2.115 | 16.05 → 9.25 | 72.65 → 56.25 |
| 256 spread across the map, shared CPUs | 444,037 → 453,891 | 2.090 → 2.115 | 13.55 → 10.40 | 59.95 → 59.55 |
| 1,000 in 100 buckets, shared CPUs | 241,236 → 979,577 | 1.662 → 6.070 | 23.85 → 26.30 | 94.05 → 101.45 |

The fourth 1,000-peer reference run on shared CPUs failed its movement check. It received 116,385 of 120,000 unique acknowledgments. The server socket recorded 3,745 drops and the driver's worst send delay reached 259 ms. The Lua p95 rose to 378.3 ms. The other seven runs in that set acknowledged all movements with zero socket drops. All eight delivered 12,000 ordered Lua replies and 6,000 damage events each. All runs used the same four-CPU quota. Linux records 100 CPU ticks per second of core time on this host.

All 24 runs at 256 peers passed, with 737,280 unique movements acknowledged in total, zero duplicate or unexpected acknowledgments and zero server socket drops. At the same coordinates in different buckets the comparison reduced CPU time in all six pairs and Lua p95 in five. The spread control also had a lower Lua p95 in five pairs while CPU time barely changed. The latency difference alone does not isolate a cause.

At 1,000 peers with shared scheduling, the comparison delivered over four times as many clone updates. The median payload rate rose by a factor of 3.65. Reducing the time spent selecting candidates left more of the frame budget available to send updates. Evaluate bandwidth and fairness before adopting this change.

The results mix server and driver scheduling. Repeat with the driver pinned to a different core, then with independent machines and real clients. The reproduction commands include the separate-CPU control.

[Stationary probes](observations/2026-12-18/probes.json) · [Transport results](observations/2026-12-18/transport.json) · [FiveM client checks](../testing.md#two-clients-and-a-late-join)

## Costs still under investigation

### Removed listeners

The [event probe](../src/scripting/natives/events.rs) dispatches 1,000 local MessagePack events to 1, 4 and 16 Lua VMs. It compares a name that was never registered with another name whose only handler in every VM was removed. It alternates order over nine measured pairs after one warm-up pair. No handler ran in either case. The checksums cover the payload bytes.

| Payload | Never registered, 16 VMs | Removed, 1 VM | Removed, 4 VMs | Removed, 16 VMs |
| --- | ---: | ---: | ---: | ---: |
| Empty arguments, 1 byte | 0.045 ms | 1.15 ms | 4.54 ms | 21.21 ms |
| One string, 260 bytes | 0.045 ms | 2.47 ms | 6.61 ms | 27.85 ms |
| Array of 256 integers, 260 bytes | 0.045 ms | 28.85 ms | 101.20 ms | 440.76 ms |

These are different registration histories on the reference executable. Removing a Lua handler clears its entry while the Rust route remains registered. Payload decoding can still reach every VM. Before pruning a route, verify wildcard and explicit registrations, reentrant removal and re-addition, cancellation order, raw Node listeners and side effects of deserializing function references.

### Unchanged state bags

The [bag probe](../src/server/onesync/state_bags.rs) creates one replicated key per player, acknowledges the initial updates and runs three warm-up passes and 21 measured passes. Only each bag's owner is visible. No further updates were returned.

| Peers | Visibility checks per pass | Median, ms | p95, ms |
| ---: | ---: | ---: | ---: |
| 128 | 16,384 | 0.050 | 0.070 |
| 256 | 65,536 | 0.189 | 0.211 |
| 512 | 262,144 | 0.766 | 0.915 |
| 1,000 | 1,000,000 | 3.441 | 4.552 |

The current code checks scope before using the revision delta. This counts calls with a cheap equality predicate and excludes world lookups and transport. A shortcut needs to invalidate on scope, bag membership, ownership, create acknowledgments and player revision limits. It must still deliver outstanding retries and deletions.

## Private txAdmin and Windows artifacts

### Fresh installation

A reanalysis of the [December 17 Windows runs](observations/2026-12-17/windows-portable.json) suggests testing an overlap in `dashboard_base`. For each of six 8 MiB/s installs, subtract Cfx download, verification and extraction times from the Node runtime time. Node ran 6.58–7.40 seconds longer. The subsequent dashboard and game host phases together took a median 846 ms. For six uncapped installs Node finished 1.85–2.80 seconds earlier.

The 846 ms is a phase duration. Any saving depends on how much preparation can safely overlap the remaining download. Only start that work in a verified private staging directory. Keep rollback and publication dependent on all successful jobs. Measure full Windows startup with empty caches before adopting this change.

### Component verification

The [hashing probe](../tests/component_hash.rs) reads the extracted 38790 files and compares four consecutive filename batches with four batches balanced by size. The latter includes the cost of obtaining file lengths and assigns the largest remaining file to the lightest batch. Both use a 64 KiB buffer per worker and the original sorted order for the final SHA-256. Every trial checks the pinned digest. Each group had one warm-up pair and 16 measured pairs.

| File group | Files | Consecutive → balanced, ms | Wins |
| --- | ---: | ---: | ---: |
| Components and DLLs | 100 | 88.60 → 70.80 | 16/16 |
| Monitor | 155 | 10.77 → 8.11 | 13/16 |
| Mono | 195 | 29.28 → 10.53 | 16/16 |

One contiguous batch received 114.0 of the 137.0 MB of components. A single 91.2 MB DLL limits the benefit of balancing. This isolated Linux test excludes Windows locking behavior, DLL loading and cold storage.

### Prepared panel cache

The [private panel experiment](../tools/benchmarks/txadmin_map.py) uses a prepared txAdmin 8.1.3 runtime and Node 22.23.4. Each launch creates a temporary private profile. txAdmin starts the reference Rust game. The timer begins immediately before launching the wrapper. It records the panel root and the game's first `/info.json` response. Both responses must succeed with the expected version and resources.

A temporary wrapper reuses the gzip bytes of the 8,094,434-byte JavaScript source map. The experiment seeds a 2,100,467-byte gzip file before timing and checks both raw and compressed SHA-256 on every cache hit. After readiness it requests all 69 assets with identity and gzip encoding, compares decoded contents with disk and checks the ordered digest of the response bodies. All 26 launches matched, including both warm-ups.

| Endpoint | Normal → cached, ms | Paired saving, ms | Wins |
| --- | ---: | ---: | ---: |
| Panel | 837.5 → 731.5 | 115 | 9/12 |
| Game | 1,033.5 → 852.0 | 132 | 10/12 |

This estimates the benefit of a verified hit. Cache creation, recovery and downloads are outside the timing. A first installation with an empty cache cannot use this saving. The experiment aborts on a mismatch. A deployed cache would need safe regeneration, invalidation on upgrade and the existing file limits.

[Panel and file hash samples](observations/2026-12-18/startup.json)

## General Lua and HTTP controls

The standard release comparison ran once in each executable order and once with two copies of the reference. All 13 Lua checksums matched across all three runs. The following times pool the nine measured batches from each of the two comparison orders. The driver uses timestamps on the begin and end log lines. Scheduling and output buffering affect short batches.

| Lua workload | Before → after, ms | Lua workload | Before → after, ms |
| --- | ---: | --- | ---: |
| Arithmetic | 0.103 → 0.081 | Simulation | 1.009 → 1.036 |
| Hash | 2.045 → 2.114 | Convar | 5.300 → 6.123 |
| Resource state | 1.741 → 1.891 | Registry | 16.954 → 18.446 |
| Named, 500 iterations | 0.695 → 0.779 | Hashed, 500 iterations | 0.802 → 0.861 |
| KVP | 3.414 → 3.467 | KVP mutations | 7.316 → 7.034 |
| KVP scan | 3.527 → 3.488 | Files | 17.910 → 20.748 |
| Password | 434.397 → 440.539 | | |

In 12 more process pairs with 5,000 iterations per native batch, named calls took 6.143 → 5.953 ms and hashed calls took 7.038 → 7.084 ms. The two batch checksums were 909119189 and 909124189. The arithmetic and simulation controls took 0.030 → 0.029 and 0.975 → 1.006 ms.

With the initial launch order reversed in a further 12 process pairs, rescan batches still improved in every pair at 17.485 → 2.467 ms. The overwrite and read control worsened again at 1.393 → 1.498 ms. These controls also repeated convars at 5.356 → 5.213 ms, files at 15.288 → 15.682 ms, registry at 13.842 → 13.900 ms, hash at 2.031 → 2.021 ms and resource state at 1.810 → 1.813 ms. All repeated workload checksums matched.

For `/dynamic.json`, each standard row pools seven rounds per order. The longer established-connection test used two copies of each build, 16 measured rounds per ordering and a second ordering with the build positions swapped. Each established round used 1,024 requests in total. The p95 column reports the median of each round's p95.

| Connection lifetime | Workers | Requests/s before → after | p95 before → after, ms |
| --- | ---: | ---: | ---: |
| Keep-alive within a round | 1 | 10,354 → 9,651 | 0.201 → 0.165 |
| Keep-alive within a round | 8 | 6,291 → 6,579 | 3.309 → 2.680 |
| Keep-alive within a round | 32 | 6,142 → 6,054 | 13.335 → 12.872 |
| New TCP | 1 | 5,303 → 5,155 | 0.315 → 0.312 |
| New TCP | 8 | 4,318 → 4,049 | 3.324 → 3.499 |
| New TCP | 32 | 3,334 → 3,823 | 19.883 → 16.425 |
| Established across rounds | 1 | 9,137 → 9,080 | 0.141 → 0.140 |
| Established across rounds | 8 | 6,796 → 6,432 | 2.870 → 3.071 |
| Established across rounds | 32 | 5,852 → 5,922 | 11.858 → 12.347 |

Two identical reference executables also differed by 14.7% in the short single-worker keep-alive test. The gap was much smaller with established connections. At eight established connections throughput decreased in both orderings. Client and server shared CPU time, so repeat with an independent load generator before attributing these changes to the patch. The results only support specific workloads.

## Reproduction

Use this review revision on `dev`. The patch also applies to the original reference, which lacks the new measurement tools. The following Linux commands keep both builds and all generated files in a temporary directory. They require the repository Rust toolchain, Python 3 and the usual build dependencies.

```sh
set -eu
work=$(mktemp -d)
mkdir "$work/base" "$work/trial"
git archive HEAD | tar -x -C "$work/base"
cp -R "$work/base/." "$work/trial/"
patch="$PWD/docs/observations/2026-12-18/candidates.patch"
(cd "$work/trial" && git apply --check "$patch" && git apply "$patch")
(cd "$work/base" && cargo build --locked --release --bin fxserver-rust)
(cd "$work/trial" && cargo build --locked --release --bin fxserver-rust)
cp "$work/base/target/release/fxserver-rust" "$work/before"
cp "$work/trial/target/release/fxserver-rust" "$work/after"
before="$work/before"
after="$work/after"
cp "$before" "$work/twin"
bench=tools/benchmarks
python3 -B "$bench/resource_catalog.py" "$work/catalog.json" "$before" "$after" --rounds 12
python3 -B "$bench/resource_catalog.py" "$work/width.json" "$before" "$after" --rounds 20 --cases filters --filter-counts 2 6 8 10 12 16 24 32 48 64 128 512
python3 -B "$bench/resource_catalog.py" "$work/reverse-width.json" "$after" "$before" --rounds 20 --cases filters --filter-counts 512 128 64 48 32 24 16 12 10 8 6 2
python3 -B "$bench/http_stability.py" "$work/kvp.json" "$before" "$after" --lua-control --lua-cases rescan writes
python3 -B "$bench/rust_pair_benchmark.py" "$work/aa.json" "$before" "$work/twin"
python3 -B "$bench/rust_pair_benchmark.py" "$work/ab.json" "$before" "$after"
python3 -B "$bench/rust_pair_benchmark.py" "$work/ba.json" "$after" "$before"
python3 -B "$bench/http_stability.py" "$work/lua.json" "$after" "$before" --lua-control --native-iterations 5000 --lua-cases named hashed arithmetic simulation
python3 -B "$bench/http_stability.py" "$work/reversed.json" "$after" "$before" --lua-control --lua-cases rescan writes convar files registry hash state
cp "$before" "$work/base0"
cp "$before" "$work/base1"
cp "$after" "$work/test0"
cp "$after" "$work/test1"
python3 -B "$bench/http_stability.py" "$work/keep.json" "$work/base0" "$work/test0" "$work/test1" "$work/base1" --established
python3 -B "$bench/http_stability.py" "$work/inverse.json" "$work/test1" "$work/base1" "$work/base0" "$work/test0" --established
```

Run the ignored probes one at a time. Repeat the replication probe in alternating order from both temporary source directories. The two times following each `P2` label are median and p95 in nanoseconds. The last field is the CRC32 for events and replication or the sum of visibility checks for bags. The normal regression test can also run without an artifact.

```sh
cargo test --locked --release --bin fxserver-rust indexed_frames_follow_bucket_changes_during_a_tick
cargo test --locked --release --bin fxserver-rust -- --ignored --nocapture --test-threads=1 profile_removed_event_listeners p2_profile_clean_player_bags
git ls-files -z '*fxmanifest.lua' > "$work/manifest-paths"
export FX_MANIFEST_LIST="$work/manifest-paths"
for src in "$work/base" "$work/trial"
do
    (cd "$src" && cargo test --locked --release --bin fxserver-rust compare_literal_manifest_corpus -- --ignored --nocapture)
    (cd "$src" && cargo test --locked --release --bin fxserver-rust p2_profile_bucketed_replication -- --ignored --nocapture --test-threads=1)
done
```

For the optional remaining probes, set `FX_HASH_ARTIFACT` to the extracted Windows 38790 directory, `FX_ONESYNC_DICTIONARY` to the original dictionary file, `TX_RUNTIME` to the prepared `txRuntime` directory and `NODE22` to the absolute path of Node 22.23.4. The panel test requires Python `bcrypt` and `psutil`. Use a disposable trusted installation. The transport fixture uses the same test binary to launch either release directly on loopback. Alternate order on successive pairs. Repeat the 256-peer test with `LOAD_BUCKETS=0` for the spread control.

```sh
cargo test --release --locked --test component_hash -- --ignored --nocapture --test-threads=1
python3 -B "$bench/txadmin_map.py" "$work/panel.json" "$TX_RUNTIME" "$before" "$FX_ONESYNC_DICTIONARY" --node "$NODE22" --rounds 12
for game in "$before" "$after"
do
    LOAD_EXECUTABLE="$game" LOAD_BUCKETS=1 LOAD_NUMBERED=1 LOAD_PLAYERS=256 LOAD_GROUP=16 LOAD_SECONDS=6 \
        cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture --test-threads=1
    LOAD_EXECUTABLE="$game" LOAD_BUCKETS=1 LOAD_NUMBERED=1 LOAD_PLAYERS=1000 LOAD_GROUP=10 LOAD_SECONDS=6 \
        cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture --test-threads=1
    LOAD_EXECUTABLE="$game" LOAD_BUCKETS=1 LOAD_NUMBERED=1 LOAD_PLAYERS=1000 LOAD_GROUP=10 LOAD_SECONDS=6 LOAD_GAME_CPUS=0 \
        taskset -c 1-3 cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture --test-threads=1
done
```
