# Resource startup, filtered downloads and KVP on December 18

The final Linux build at `8df2544` includes the manifest change in `8261143`, package selection in `d74ab2b`, KVP journal reuse in `9d4cb4e` and the first-write check in `8df2544`. The reference is `6be4b0f` throughout. The detailed sections below also report the initial release comparison at `9d4cb4e`. All three builds contain the same OneSync code. The [earlier prototypes](performance-review.md) used different builds, KVP rules and HTTP thresholds. Their routing, file verification and gzip experiments remain separate.

The host ran Debian 13 on an AMD EPYC 9V74 with five visible logical CPUs, a four-CPU quota and 32 GiB of RAM. The toolchain was Rust 1.100.1 and Python 3.12.14. Builds, benchmarks and test suites ran serially. The server and load generator shared the host. File data could be cached. These are local comparisons between two Rust versions. Stock Windows and a signed FiveM client were unavailable.

[Final samples and hashes](observations/2026-12-18/final-controls.json) · [Initial startup and response samples](observations/2026-12-18/release-catalog.json) · [Initial Lua and HTTP controls](observations/2026-12-18/release-controls.json) · [Client checks](../testing.md#single-client-checks)

## Final release comparison

The final comparison used the default CPU placement and reversed initial build order between two runs. Each catalog layout used 24 pairs on 512 resources. Each authenticated configuration width used 24 pairs of 100 requests. The Lua controls used 24 process pairs with nine measured batches per process. All 13 standard and nine repeated Lua checksums matched, as did the normalized configuration hashes. Each table entry reports independent medians. A win means a lower duration for `8df2544`.

| Workload | Before → after | Wins |
| --- | ---: | ---: |
| Ready, two scalar declarations | 28.45 → 27.47 ms | 15/24 |
| Ready, one script list | 78.23 → 28.97 ms | 24/24 |
| Ready, comment and scalars | 84.26 → 33.76 ms | 22/24 |
| Ready, Lua variable | 80.13 → 86.81 ms | 7/24 |
| Configuration, 2 names | 99.9 → 83.4 µs | 14/24 |
| Configuration, 10 names | 107.3 → 137.4 µs | 12/24 |
| Configuration, 47 names | 234.2 → 197.6 µs | 17/24 |
| Configuration, 48 names | 232.6 → 113.9 µs | 24/24 |
| Configuration, 128 names | 403.7 → 201.5 µs | 24/24 |
| Configuration, 512 names | 798.5 → 430.5 µs | 24/24 |
| 1,000 fresh KVP inserts and reads | 1.801 → 1.795 ms | 112/216 |
| Overwrite one key, read and reopen | 20.131 → 2.346 ms | 216/216 |
| Overwrite one key and read | 1.474 → 1.465 ms | 116/216 |
| Rotate through 128 keys, read and reopen | 20.504 → 2.454 ms | 216/216 |
| Rotate through 128 keys and read | 1.500 → 1.543 ms | 95/216 |
| Set, read, delete, check absence | 6.181 → 6.305 ms | 102/216 |
| Full prefix scan | 2.964 → 3.146 ms | 97/216 |
| 5,000 named native iterations | 6.304 → 6.553 ms | 96/216 |
| 5,000 hashed native iterations | 7.243 → 7.610 ms | 89/216 |

The list manifest phase alone fell from 46.86 to 3.74 ms. The dynamic phase rose from 49.02 to 52.62 ms. The ten-name HTTP median rose despite a paired median saving of just 0.075 µs. At 128 names, the median batch p95 fell from 731.3 to 424.6 µs. Both reopen workloads won every process pair. Repeated mutations and scans without intervening writes showed smaller regressions. Use the actual workload mix when judging the net effect.

| `/dynamic.json` connection lifetime | Workers | Requests/s before → after | p95 before → after, ms |
| --- | ---: | ---: | ---: |
| Keep-alive within a round | 1 | 12,401 → 11,564 | 0.167 → 0.161 |
| Keep-alive within a round | 8 | 7,701 → 8,488 | 2.541 → 2.143 |
| Keep-alive within a round | 32 | 5,980 → 5,942 | 13.651 → 13.003 |
| New TCP | 1 | 4,767 → 5,159 | 0.368 → 0.343 |
| New TCP | 8 | 3,638 → 3,407 | 4.223 → 4.671 |
| New TCP | 32 | 3,564 → 3,612 | 17.425 → 16.409 |
| Established across rounds | 1 | 8,765 → 8,840 | 0.149 → 0.146 |
| Established across rounds | 8 | 6,223 → 6,172 | 3.199 → 3.175 |
| Established across rounds | 32 | 5,684 → 5,261 | 12.258 → 13.739 |

Each keep-alive and fresh TCP row uses 14 rounds. Each established row uses 32 rounds. The earlier drop at 32 new TCP workers did not repeat, while throughput with 32 established connections fell by 7.4%. This endpoint does not filter resource lists. A separate load host is needed to isolate server cost.

### Repeating the final comparison on separate CPUs

The `pinned_repeat` records in the [final samples](observations/2026-12-18/final-controls.json) put the driver on CPU 0 and the servers on CPUs 1–3. Each workload used 24 pairs in each initial order. List readiness fell from 80.51 to 31.30 ms and improved in all 48 pairs. For dynamic manifests the independent medians rose from 98.89 to 103.30 ms, but the updated build won 27 pairs and the median within-pair saving was 3.43 ms. The two sets of trials differed substantially in absolute time. The direction of the dynamic change was inconclusive.

All five normalized response hashes matched the first comparison. At 48 names the median fell from 230.7 to 113.2 µs and at 128 names it fell from 387.2 to 190.8 µs. Both improved in all 48 pairs. The two-name and ten-name medians rose from 81.0 to 82.2 µs and 106.1 to 108.1 µs. The 47-name median fell from 225.7 to 209.5 µs with only 22 wins. Median batch p95 increased at all three short widths.

## Initial comparison at `9d4cb4e`

The following sections report how the initial three changes affected discovery, joins and Lua storage. The KVP section also compares the later first-write check and a discarded buffer experiment.

### Resource discovery

The server can read full-line comments and simple single-line `server_scripts`, `client_scripts`, `shared_scripts` and `files` arrays without creating a Lua VM for each manifest. The same visitor decides whether unchanged metadata is reusable on refresh. Quoted values retain order and duplicates. Escapes, computed expressions, multiline lists, long comments, ambiguous syntax and inputs over the literal limits go through Lua.

The [corpus check](../src/scripting/manifest.rs) accepted 214 of the 221 tracked manifests. All 769 values and their order within each key matched forced Lua evaluation. The other seven took the Lua path. A [server test](../tests/resource_lifecycle.rs) swaps two equal-length script names, refreshes the catalog and restarts the resource. It checks the metadata and script order before and after the edit.

The [catalog driver](../tools/benchmarks/resource_catalog.py) discovers 512 resources, starts one and checks its script order and the last resource's metadata. Readiness includes a successful `/info.json` response. Each layout used 12 alternating pairs after a warm-up pair, then another 12 pairs with the initial order reversed. Each column gives independent medians. A win means the updated executable took less time in that pair.

| Layout | Ready before → after, ms | Manifest phase before → after, ms | Ready wins |
| --- | ---: | ---: | ---: |
| Scalars | 37.68 → 37.88 | 4.75 → 5.06 | 15/24 |
| Script list | 82.00 → 33.14 | 51.41 → 4.38 | 23/24 |
| Comment and scalars | 71.87 → 31.34 | 45.45 → 3.75 | 23/24 |
| Lua variable | 87.87 → 84.30 | 55.74 → 52.38 | 14/24 |

The manifest phase improved in all 24 pairs for each newly recognized layout. The synthetic catalog concentrates this cost. The improvement on a server with dynamic manifests or expensive script initialization may be much smaller.

### Private txAdmin startup

The [startup driver](../tools/benchmarks/txadmin_startup.py) launched txAdmin 8.1.3 through the regular monitor wrapper and Node 22.23.4. The panel and game used loopback addresses with separate ports. Both executables used the same prepared runtime and a new disposable profile for each launch. Each trial required the panel page and a valid `/info.json` with the monitor running. The first pair warmed up the runtime. The six measured pairs alternated order.

On the default profile, panel readiness took 953.5 → 905.0 ms and game readiness 1,167.5 → 1,121.0 ms. The update won only two of six panel pairs and three of six game pairs. The small profile gives no clear evidence of faster startup. These times exclude installation, artifact downloads and profile preparation.

The optional `--catalog` profile also discovers 512 script-list manifests. It starts `probe000` through `server.cfg`, checks the last manifest and script order, verifies KVP readback and three cursors across a deletion, then writes a success marker. The driver required that marker at game readiness. All 14 catalog launches and the separate game-host test passed.

With the catalog, panel readiness took 735.5 → 718.0 ms and game readiness 1,038.5 → 939.5 ms. The game was ready sooner in four of six measured pairs. The median within-pair saving was only 4.5 ms. The interval between the successful panel and game requests fell from 276.0 to 215.5 ms in independent medians, improving in five of six pairs. The two processes can start concurrently, so this interval does not measure isolated manifest loading. The large variation in panel startup makes the end-to-end difference uncertain.

### HTTP configurations

For at least 256 custom packages and at least 48 requested names, a temporary hash set answers membership queries. The server still walks packages in start order and applies the active file-server mapping. Short lists retain the linear lookup. The tests cover duplicates, case differences, unknown names, the first empty segment, a held configuration and stop followed by restart.

The driver used authenticated `getConfiguration` requests over persistent loopback connections, with reverse-order requests and one warm-up pair per width. The two orders each contributed 12 paired batches of 100 requests per build. Every response matched its expected bytes. Cross-build SHA-256 digests matched after substituting only the verified loopback URL. The table shows medians of batch medians and batch p95s in microseconds.

| Packages | Names | Median before → after, µs | p95 before → after, µs | Median wins |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 2 | 78.4 → 110.3 | 171.8 → 174.4 | 8/24 |
| 256 | 47 | 147.1 → 149.7 | 343.3 → 261.0 | 9/24 |
| 256 | 48 | 149.9 → 106.0 | 256.4 → 219.3 | 21/24 |
| 256 | 128 | 285.8 → 158.8 | 473.7 → 360.9 | 24/24 |
| 512 | 2 | 117.3 → 142.2 | 284.2 → 279.7 | 7/24 |
| 512 | 10 | 124.9 → 149.0 | 290.1 → 453.0 | 9/24 |
| 512 | 47 | 247.2 → 257.0 | 587.4 → 644.9 | 9/24 |
| 512 | 48 | 258.6 → 157.4 | 657.5 → 489.5 | 24/24 |
| 512 | 128 | 423.0 → 205.4 | 788.7 → 351.1 | 24/24 |
| 512 | 512 | 820.2 → 398.2 | 1,474.8 → 1,031.2 | 24/24 |

At 512 packages all five measured widths of 48 or more names improved in every pair. Several smaller widths regressed. Actual join traffic may consist mainly of short requests. The [FiveM checklist](../testing.md#single-client-checks) asks for observed widths and checks file delivery after restart.

### KVP writes and searches

At `9d4cb4e` the journal checked the previous value returned by `BTreeMap::insert`. When both entries contained a value, or both represented deletion, the key list stayed valid. The value cache still evicted the affected key. The first write after a checkpoint, direct SQL writes and changes in membership invalidated a matching prefix. Open handles retained their original ordered keys.

A Lua test holds old searches open across two resources, repeated overwrites, a NUL-truncated name, deletion, reinsertion and a checkpoint. The timed fixture seeds 128 keys, checkpoints and primes a prefix search. Each batch overwrites and reads back one key or rotates through 128 keys. The reopen cases also start a search, verify its first key and close it on every iteration.

| 1,000 updates with readback | Before → after, ms | Faster batches | Checksum |
| --- | ---: | ---: | ---: |
| One key, reopen | 20.294 → 2.511 | 216/216 | 501500 |
| One key, no reopen | 1.525 → 1.560 | 93/216 | 500500 |
| Rotate, reopen | 20.705 → 4.889 | 216/216 | 501500 |
| Rotate, no reopen | 1.627 → 1.662 | 105/216 | 500500 |

These are medians over nine batches per process and 24 process pairs, half in each initial order. Both reopen workloads improved in all 24 process pairs. Both controls without a new search were slightly slower. Each newly touched key after a checkpoint still forced a rescan in the rotating case.

#### First write after a checkpoint

The [next comparison](observations/2026-12-18/journal-comparison.json) uses `8df2544` for the combined check. On the first journal write for a key after a checkpoint, binary search answers whether the full key is already in the ordered snapshot. The search applies only to a matching prefix in a cache of at most 128 keys. Repeated journal overwrites still skip the search. A synchronous or oversized write still invalidates a matching snapshot unconditionally.

The driver used CPU 0 and the servers used CPUs 1–3. Each of three launch orders ran 12 process triples with nine measured batches per process. The table gives medians of 36 process medians in milliseconds. The last column compares the combined check with journal-only reuse.

| Workload | Reference `6be4b0f` | Journal `9d4cb4e` | Combined | Faster processes |
| --- | ---: | ---: | ---: | ---: |
| One key, reopen | 20.654 | 2.489 | 2.413 | 19/36 |
| One key, no reopen | 1.455 | 1.556 | 1.477 | 29/36 |
| Rotate, reopen | 20.375 | 4.899 | 2.463 | 36/36 |
| Rotate, no reopen | 1.552 | 1.595 | 1.540 | 23/36 |
| Set, read, delete, check absence | 6.049 | 6.222 | 6.213 | 21/36 |
| Full prefix scan | 3.068 | 2.998 | 3.243 | 9/36 |

All six checksums matched. Reopening while rotating across 128 keys improved in every process triple. The 32-key full scan slowed down. That control performs no writes inside the timed interval.

The [regression test](../src/scripting/natives/kvp/tests.rs) checks that overwriting a binary key after a checkpoint retains the same key list. The earlier build failed this reuse check. The updated build passes and compares the cached result with a fresh database and journal scan across insertions, deletes, empty results and reinsertion. A separate Lua test checks live values, NUL truncation, isolation and old cursors.

#### Pending value buffers

A [separate experiment](observations/2026-12-18/replace-value.patch) used `get_mut` to reuse the value buffer when a key was already pending. A missing key required another lookup for insertion. The [comparison](observations/2026-12-18/buffer-comparison.json) rotated the reference, `8df2544` and this variant over 36 process triples. The `freshwrites` workload prepares 1,000 distinct keys and checkpoints before timing each insert and readback. The other workloads used the same fixtures as above. All seven checksums matched.

| Workload | Reference, ms | `8df2544`, ms | Reused buffer, ms | Reuse wins over `8df2544` |
| --- | ---: | ---: | ---: | ---: |
| New keys | 1.832 | 1.829 | 2.013 | 11/36 |
| One key, no reopen | 1.460 | 1.419 | 1.462 | 17/36 |
| Rotate, no reopen | 1.489 | 1.514 | 1.574 | 13/36 |
| Set, read, delete, check absence | 5.980 | 5.935 | 5.995 | 16/36 |
| Full prefix scan | 3.001 | 3.141 | 2.969 | 22/36 |
| Rotate, reopen | 21.262 | 2.434 | 2.484 | 13/36 |
| One key, reopen | 19.451 | 2.294 | 2.326 | 17/36 |

Reusing buffers raised the median insertion time by 10% and gave no consistent reduction for overwrites. Only the read-only scan improved in most pairs. The server keeps the single journal insertion.

### OneSync control

The [pinned transport records](observations/2026-12-18/pinned-transport.json) include two alternating pairs under `release`. They used 1,000 loopback ENet peers in 100 overlapping buckets, the driver on CPU 0 and the game server on CPUs 1–3. Each run sent 120,000 numbered movements, 12,000 Lua inputs and 6,000 damage events over six seconds. All four passed with every movement acknowledged exactly once, ordered replies and damage events, and zero server socket drops.

The median active update count fell from 260,316 to 244,728, payload from 1.762 to 1.680 MB/s, while Lua p95 rose from 14.2 to 15.95 ms. CPU use rose from 88.55 to 93.60 ticks/s. Two pairs on a shared machine cannot establish a networking trend. The [earlier sequence failure](performance-review.md#separate-cpu-control) occurred on a different reference executable. The diagnostic driver at `4222e82` retains the sequence check.

### Lua and HTTP controls

All 13 Lua checksums matched across builds and orders. Each standard row uses 18 timed batches per build. The larger native controls used 216 batches of 5,000 iterations. Named calls took 6.547 → 6.628 ms and hashed calls took 7.449 → 7.587 ms, with checksums 909119189 and 909124189. These short intervals include scheduling and output buffering.

| Lua workload | Before → after, ms | Lua workload | Before → after, ms |
| --- | ---: | --- | ---: |
| Arithmetic | 0.075 → 0.047 | Simulation | 0.950 → 1.154 |
| Hash | 1.954 → 2.023 | Convar | 5.195 → 6.041 |
| Resource state | 1.968 → 1.885 | Registry | 19.779 → 18.424 |
| Named, 500 iterations | 0.823 → 0.649 | Hashed, 500 iterations | 0.786 → 0.787 |
| KVP | 3.314 → 3.506 | KVP mutations | 7.322 → 8.253 |
| KVP scan | 3.336 → 3.397 | Files | 18.293 → 19.627 |
| Password | 439.873 → 467.390 | | |

For `/dynamic.json` the standard test used seven measured rounds per ordering and verified connection closure. The established test used 16 measured rounds per ordering with 1,024 requests per round. Each value is the median across rounds.

| Connection lifetime | Workers | Requests/s before → after | p95 before → after, ms |
| --- | ---: | ---: | ---: |
| Keep-alive within a round | 1 | 9,522 → 10,048 | 0.188 → 0.142 |
| Keep-alive within a round | 8 | 6,659 → 7,142 | 2.704 → 2.558 |
| Keep-alive within a round | 32 | 5,379 → 5,468 | 14.925 → 14.445 |
| New TCP | 1 | 4,442 → 4,526 | 0.414 → 0.450 |
| New TCP | 8 | 4,108 → 4,083 | 3.691 → 3.530 |
| New TCP | 32 | 3,087 → 2,750 | 20.198 → 24.660 |
| Established across rounds | 1 | 8,381 → 8,748 | 0.149 → 0.166 |
| Established across rounds | 8 | 4,570 → 4,420 | 4.786 → 5.186 |
| Established across rounds | 32 | 4,828 → 4,846 | 14.965 → 15.997 |

The 32-worker new-connection case lost throughput in 11 of 14 rounds. Established connections at eight workers were slower in 16 of 32 rounds. The status route does not select packages. The shared host cannot attribute every change in these controls to the patch.

### Separate CPU control

The [repeat](observations/2026-12-18/pinned-controls.json) put the Python driver on CPU 0 and both servers on CPUs 1–3. Each width used 16 pairs in each order. All response digests matched the first series. The 48-name threshold continued to separate the consistent improvements from the mixed small-list results.

| Packages | Names | Median before → after, µs | Median wins |
| ---: | ---: | ---: | ---: |
| 256 | 2 | 81.9 → 81.9 | 18/32 |
| 256 | 10 | 102.5 → 123.9 | 14/32 |
| 256 | 47 | 153.6 → 157.2 | 17/32 |
| 256 | 48 | 171.0 → 135.1 | 28/32 |
| 256 | 128 | 274.0 → 150.8 | 32/32 |
| 512 | 2 | 82.4 → 81.2 | 14/32 |
| 512 | 10 | 95.3 → 99.3 | 16/32 |
| 512 | 47 | 223.7 → 201.5 | 18/32 |
| 512 | 48 | 214.5 → 112.0 | 32/32 |
| 512 | 128 | 393.7 → 178.6 | 32/32 |

Across 216 batches in 24 process pairs, 5,000 named and hashed calls took 7.003 → 6.824 and 7.980 → 7.913 ms. KVP read and scan times were close at 3.582 → 3.589 and 3.230 → 3.269 ms. The mutation test still slowed from 6.357 to 6.590 ms. Overwrites without a new search took 1.468 → 1.525 ms on one key and 1.644 → 1.678 ms on rotating keys. All seven workload checksums matched.

With established connections, 1, 8 and 32 workers delivered 8,713 → 8,749, 10,736 → 10,605 and 9,689 → 9,902 requests/s respectively. Median p95 was 0.144 → 0.146, 1.307 → 1.278 and 4.763 → 4.745 ms. This control still shares the host, kernel and CPU quota.

## Verification

The initial tree at `3abdcaa` passed formatting, Clippy, the native inventory and 672 Rust tests in each of debug and release builds. The standard runs skipped 132 opt-in tests each. Separate checks passed 49 Python tests, 63 Lua startup scenarios in six groups and 25 Node tests with Node 24.22.3. The compiled release server had the same SHA-256 as `9d4cb4e`. The two intervening commits changed only the load test diagnostics and benchmark tools. [CI at `ff39700`](https://github.com/Pandatean/FxServer-Rust/actions/runs/50312368672) passed on Windows and Linux.

The final tree at `680a09a` passed the same checks with 673 Rust tests and 132 opt-in skips per build. All 49 Python tests, 63 Lua scenarios and 25 Node tests passed again. The release executable matched the SHA-256 of `8df2544` and completed a separate txAdmin 8.1.3 launch with the catalog, script order and KVP checks enabled.

The [departure fixture](fxserver-38781-audit.md#player-departure) returned the expected valid ped and (−108, 162, 163) during `playerDropped` in the 16 ordinary cases and four additional timeout cases. The final release also passed the four opt-in timeout cases, including both cases with a removed clone. These use synthetic peers. The [live checklist](../testing.md#single-client-checks) still requires on-foot and in-vehicle checks.

```sh
cargo test --locked --bin fxserver-rust exposes_player_sync_positions_through_clone_updates
cargo test --locked --bin fxserver-rust exposes_player_sync_positions_on_timeout -- --ignored --nocapture
```

## Reproduction

Use the benchmark drivers from this checkout and the two pinned source trees. On Linux, run these commands from the repository root with the usual Rust and Python dependencies. Both archives include the same manifest corpus. The scripts validate request bytes, script order and Lua checksums and stop on mismatches.

```sh
set -eu
work=$(mktemp -d)
bench=tools/benchmarks
for pair in 'reference 6be4b0f' 'current 9d4cb4e'
do
    set -- $pair
    mkdir "$work/$1-src"
    git archive "$2" | tar -xf - -C "$work/$1-src"
    (cd "$work/$1-src" && cargo build --locked --release --bin fxserver-rust)
    cp "$work/$1-src/target/release/fxserver-rust" "$work/$1"
done
git ls-tree -rz --name-only 9d4cb4e | grep -z '/fxmanifest\.lua$' > "$work/manifest-paths"
(cd "$work/current-src" && FX_MANIFEST_LIST="$work/manifest-paths" cargo test --locked --bin fxserver-rust compare_literal_manifest_corpus -- --ignored --nocapture)
for side in forward reverse
do
    if [ "$side" = forward ]
    then
        set -- "$work/reference" "$work/current"
        widths='2 10 32 47 48 64 128 256 512'
        sizes='2 32 47 48 64 128 256'
    else
        set -- "$work/current" "$work/reference"
        widths='512 256 128 64 48 47 32 10 2'
        sizes='256 128 64 48 47 32 2'
    fi
    python3 -B "$bench/rust_pair_benchmark.py" "$work/pair-$side.json" "$@"
    python3 -B "$bench/resource_catalog.py" "$work/catalog-$side.json" "$@" --rounds 12 --filter-counts $widths
    python3 -B "$bench/resource_catalog.py" "$work/filters-$side.json" "$@" --rounds 12 --cases filters --filter-packages 256 --filter-counts $sizes
    python3 -B "$bench/http_stability.py" "$work/lua-$side.json" "$@" --lua-control --native-iterations 5000 --lua-cases named hashed rescan writes rotatescan rotatewrites
    python3 -B "$bench/http_stability.py" "$work/est-$side.json" "$@" --established
done
```

To repeat the final comparison against the same reference, build `8df2544` and use the benchmark drivers at `680a09a` or later. The source-built executable matched the SHA-256 of the combined trial. The controls below use the host's default CPU placement.

```sh
mkdir "$work/final-src"
git archive 8df2544 | tar -xf - -C "$work/final-src"
(cd "$work/final-src" && cargo build --locked --release --bin fxserver-rust)
cp "$work/final-src/target/release/fxserver-rust" "$work/final"
for side in forward reverse
do
    if [ "$side" = forward ]
    then
        set -- "$work/reference" "$work/final"
        widths='2 10 47 48 128 512'
    else
        set -- "$work/final" "$work/reference"
        widths='512 128 48 47 10 2'
    fi
    python3 -B "$bench/rust_pair_benchmark.py" "$work/final-pair-$side.json" "$@"
    python3 -B "$bench/resource_catalog.py" "$work/final-catalog-$side.json" "$@" --rounds 12 --filter-counts $widths
    python3 -B "$bench/http_stability.py" "$work/final-lua-$side.json" "$@" --lua-control --native-iterations 5000 --lua-cases named hashed freshwrites rescan writes rotatescan rotatewrites kvpmutation kvpscan
    python3 -B "$bench/http_stability.py" "$work/final-est-$side.json" "$@" --established
done
```

For the separate CPU control, use a Linux host with CPUs 0 through 3 available. These wrappers place the servers on CPUs 1–3. The Python process and its workers use CPU 0.

```sh
mkdir "$work/pinned"
for bin in reference current final
do
    printf '#!/bin/sh\nexec taskset -c 1-3 "%s" "$@"\n' "$work/$bin" > "$work/pinned/$bin"
    chmod 700 "$work/pinned/$bin"
done
for side in forward reverse
do
    if [ "$side" = forward ]
    then
        set -- "$work/pinned/reference" "$work/pinned/current"
        widths='2 10 32 47 48 64 128'
    else
        set -- "$work/pinned/current" "$work/pinned/reference"
        widths='128 64 48 47 32 10 2'
    fi
    for n in 256 512
    do
        taskset -c 0 python3 -B "$bench/resource_catalog.py" "$work/pinned-$n-$side.json" "$@" --rounds 16 --cases filters --filter-packages "$n" --filter-counts $widths
    done
    taskset -c 0 python3 -B "$bench/http_stability.py" "$work/pinned-lua-$side.json" "$@" --lua-control --native-iterations 5000 --lua-cases named hashed kvp kvpmutation kvpscan writes rotatewrites
    taskset -c 0 python3 -B "$bench/http_stability.py" "$work/pinned-est-$side.json" "$@" --established
done
```

For the final CPU control, use the same wrappers. Reverse both the workload order and the request widths along with the executables.

```sh
for side in forward reverse
do
    if [ "$side" = forward ]
    then
        set -- "$work/pinned/reference" "$work/pinned/final"
        widths='2 10 47 48 128'
        cases='dynamic lists filters'
    else
        set -- "$work/pinned/final" "$work/pinned/reference"
        widths='128 48 47 10 2'
        cases='filters lists dynamic'
    fi
    taskset -c 0 python3 -B "$bench/resource_catalog.py" "$work/fallback-$side.json" "$@" --rounds 24 --cases $cases --filter-counts $widths
done
```

For the first write after a checkpoint, copy the same `8df2544` server as `combined` alongside the pinned executables. Each invocation rotates the three initial positions and alternates the order of the 12 process triples.

```sh
cp "$work/final" "$work/combined"
printf '#!/bin/sh\nexec taskset -c 1-3 "%s" "$@"\n' "$work/combined" > "$work/pinned/combined"
chmod 700 "$work/pinned/combined"
for order in 'reference current combined' 'current combined reference' 'combined reference current'
do
    set -- $order
    taskset -c 0 python3 -B "$bench/http_stability.py" "$work/compare-$1.json" "$work/pinned/$1" "$work/pinned/$2" "$work/pinned/$3" --lua-control --lua-cases rescan writes rotatescan rotatewrites kvpmutation kvpscan
done
```

To repeat the buffer experiment, continue with the same pinned binaries and apply the optional patch to a separate copy of `8df2544`.

```sh
mkdir "$work/buffered-src"
git archive 8df2544 | tar -xf - -C "$work/buffered-src"
patch="$PWD/docs/observations/2026-12-18/replace-value.patch"
(cd "$work/buffered-src" && git apply --check "$patch" && git apply "$patch" && cargo build --locked --release --bin fxserver-rust)
cp "$work/buffered-src/target/release/fxserver-rust" "$work/buffered"
printf '#!/bin/sh\nexec taskset -c 1-3 "%s" "$@"\n' "$work/buffered" > "$work/pinned/buffered"
chmod 700 "$work/pinned/buffered"
for order in 'reference combined buffered' 'combined buffered reference' 'buffered reference combined'
do
    set -- $order
    taskset -c 0 python3 -B "$bench/http_stability.py" "$work/reuse-$1.json" "$work/pinned/$1" "$work/pinned/$2" "$work/pinned/$3" --lua-control --lua-cases freshwrites writes rotatewrites kvpmutation kvpscan rotatescan rescan
done
```

For transport, set `FX_ONESYNC_DICTIONARY` to the absolute path of the original 65,536-byte dictionary. Use the same release driver for both executables.

```sh
export FX_ONESYNC_DICTIONARY
for game in reference current current reference
do
    LOAD_EXECUTABLE="$work/$game" LOAD_BUCKETS=1 LOAD_NUMBERED=1 LOAD_PLAYERS=1000 LOAD_GROUP=10 LOAD_SECONDS=6 LOAD_GAME_CPUS=0 \
        taskset -c 1-3 cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture --test-threads=1
done
```

For private txAdmin startup use a trusted prepared `TX_RUNTIME` directory, the original `FX_ONESYNC_DICTIONARY` file and `NODE22` pointing to Node 22.23.4. Install Python `bcrypt` first. The driver creates a disposable profile for each launch, binds loopback ports and stops the entire process group. The timed interval starts after profile creation. Omit trial zero when calculating medians.

```sh
for mode in default catalog
do
    set --
    if [ "$mode" = catalog ]
    then
        set -- --catalog
    fi
    for i in 0 1 2 3 4 5 6
    do
        order='reference current'
        if [ $((i % 2)) -eq 0 ]
        then
            order='current reference'
        fi
        for bin in $order
        do
            python3 -B "$bench/txadmin_startup.py" "$TX_RUNTIME" "$work/$bin" "$FX_ONESYNC_DICTIONARY" --node "$NODE22" "$@" > "$work/tx-$mode-$i-$bin.json"
        done
    done
done
```
