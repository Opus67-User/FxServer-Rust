# Resource startup, filtered downloads and KVP on December 18

This comparison uses Linux release builds of `6be4b0f` and `9d4cb4e`. The latter includes the manifest change in `8261143`, package selection in `d74ab2b` and KVP snapshot reuse in `9d4cb4e`. Both builds contain the same OneSync code. The [earlier prototypes](performance-review.md) used different builds, KVP rules and HTTP thresholds. Their routing, file verification and gzip experiments remain separate.

The host ran Debian 13 on an AMD EPYC 9V74 with five visible logical CPUs, a four-CPU quota and 32 GiB of RAM. The toolchain was Rust 1.100.1 and Python 3.12.14. Builds, benchmarks and test suites ran serially. The server and load generator shared the host. File data could be cached. These are local comparisons between two Rust versions. Stock Windows and a signed FiveM client were unavailable.

[Startup and response samples](observations/2026-12-18/release-catalog.json) · [Lua checksums, HTTP trials and executable hashes](observations/2026-12-18/release-controls.json) · [Client checks](../testing.md#single-client-checks)

## Resource discovery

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

## Private txAdmin startup

The [startup driver](../tools/benchmarks/txadmin_startup.py) launched txAdmin 8.1.3 through the regular monitor wrapper and Node 22.23.4. The panel and game used loopback addresses with separate ports. Both executables used the same prepared runtime and a new disposable profile for each launch. Each trial required the panel page and a valid `/info.json` with the monitor running. The first pair warmed up the runtime. The six measured pairs alternated order.

On the default profile, panel readiness took 953.5 → 905.0 ms and game readiness 1,167.5 → 1,121.0 ms. The update won only two of six panel pairs and three of six game pairs. The small profile gives no clear evidence of faster startup. These times exclude installation, artifact downloads and profile preparation.

The optional `--catalog` profile also discovers 512 script-list manifests. It starts `probe000` through `server.cfg`, checks the last manifest and script order, verifies KVP readback and three cursors across a deletion, then writes a success marker. The driver requires that marker at game readiness. This check passed through the private panel and in the separate game-host test.

## HTTP configurations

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

## KVP writes and searches

The journal now checks the previous value returned by `BTreeMap::insert`. When both entries contain a value, or both represent deletion, the key list stays valid. The value cache still evicts the affected key. The first write after a checkpoint, direct SQL writes and changes in membership invalidate a matching prefix as before. Open handles retain their original ordered keys.

A Lua test holds old searches open across two resources, repeated overwrites, a NUL-truncated name, deletion, reinsertion and a checkpoint. The timed fixture seeds 128 keys, checkpoints and primes a prefix search. Each batch overwrites and reads back one key or rotates through 128 keys. The reopen cases also start a search, verify its first key and close it on every iteration.

| 1,000 updates with readback | Before → after, ms | Faster batches | Checksum |
| --- | ---: | ---: | ---: |
| One key, reopen | 20.294 → 2.511 | 216/216 | 501500 |
| One key, no reopen | 1.525 → 1.560 | 93/216 | 500500 |
| Rotate, reopen | 20.705 → 4.889 | 216/216 | 501500 |
| Rotate, no reopen | 1.627 → 1.662 | 105/216 | 500500 |

These are medians over nine batches per process and 24 process pairs, half in each initial order. Both reopen workloads improved in all 24 process pairs. Both controls without a new search were slightly slower. Each newly touched key after a checkpoint still forces a rescan in the rotating case.

## OneSync control

The [pinned transport records](observations/2026-12-18/pinned-transport.json) include two alternating pairs under `release`. They used 1,000 loopback ENet peers in 100 overlapping buckets, the driver on CPU 0 and the game server on CPUs 1–3. Each run sent 120,000 numbered movements, 12,000 Lua inputs and 6,000 damage events over six seconds. All four passed with every movement acknowledged exactly once, ordered replies and damage events, and zero server socket drops.

The median active update count fell from 260,316 to 244,728, payload from 1.762 to 1.680 MB/s, while Lua p95 rose from 14.2 to 15.95 ms. CPU use rose from 88.55 to 93.60 ticks/s. Two pairs on a shared machine cannot establish a networking trend. The [earlier sequence failure](performance-review.md#separate-cpu-control) occurred on a different reference executable. The diagnostic driver at `4222e82` retains the sequence check.

## Lua and HTTP controls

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

## Separate CPU control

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

The combined tree at `3abdcaa` passed formatting, Clippy, the native inventory and 672 Rust tests in each of debug and release builds. The standard runs skipped 132 opt-in tests each. Separate checks passed 49 Python tests, 63 Lua startup scenarios in six groups and 25 Node tests with Node 24.22.3. The compiled release server had the same SHA-256 as `9d4cb4e`. The two later commits changed only the load test diagnostics and benchmark tools.

The [departure fixture](fxserver-38781-audit.md#player-departure) returned the expected valid ped and (−108, 162, 163) during `playerDropped` in the 16 ordinary cases and four additional timeout cases. These use synthetic peers. The [live checklist](../testing.md#single-client-checks) still requires on-foot and in-vehicle checks.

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

For the separate CPU control, use a Linux host with CPUs 0 through 3 available. These wrappers place the servers on CPUs 1–3. The Python process and its workers use CPU 0.

```sh
mkdir "$work/pinned"
for bin in reference current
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
