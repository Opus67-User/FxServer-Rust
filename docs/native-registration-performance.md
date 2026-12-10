# Native registration after the first resource startup optimization

December 10, 2026. Windows 11 Pro build 26300, Intel Core i7-13700H, rustc 1.100.1 MSVC, Python 3.12.10, locked release builds. The baseline runtime is `79e6105`, which already [caches the two Lua argument factory chunks](resource-activation-performance.md). Executable SHA-256 prefixes are `10e16415c3784271` for the baseline and `ed3d49ba713eee14` for the update.

## What took the remaining time

An initial nine-launch diagnostic measured **64.49 ms** of native registration across 32 resources, close to the previous 62.38 ms. The early group of several families totaled 16.37 ms, entity bindings took 16.32 ms and hash invocation setup took 14.77 ms. Breaking those groups down exposed three costs: scalar converter construction took 12.73 ms across families, entity queries took 10.12 ms including their converters, and the hash dispatch table construction loop took 10.01 ms. Converter time overlaps the family measurements.

A second diagnostic added finer timers inside scalar construction. Calling the factory to bind a native and preparing its error prefix took 6.90 ms. Creating two Rust callbacks took another 2.87 and 1.88 ms, and retrieving the factory took 1.80 ms. These figures come from a separate binary with more per-binding timer calls.

The change reuses the scalar-slot and metatable callbacks within each VM. Binding a converter now passes only its native hash. The converter formats a hash-specific prefix on the error path, using the original formatter captured during setup. In hash dispatch, handlers remain indexed by hash and each distinct argument/result signature gets one Lua table per VM. All bindings and signature tables are ready before the resource script executes. The fast dispatch map retains the same key and handler rules.

## Paired internal timings

Both diagnostic binaries used the same coarse stage boundaries. Each column gives the median of 18 launches, summing time across all 32 resources within each launch. Host load varied. Compare columns within a run. In particular, the 62.38 ms historical measurement and the 63.23 ms updated measurement come from different sessions.

| Stage | Baseline ms | Updated ms |
| --- | ---: | ---: |
| Whole activation loop | 91.04 | 77.25 |
| All native registration | **76.88** | **63.23** |
| Scalar converter construction, included in several families | 14.52 | 5.79 |
| Entity family including queries and RPC setup | 19.03 | 12.24 |
| Entity query setup within that family | 11.75 | 6.04 |
| Early families including convars, resource queries, players and events | 19.18 | 17.84 |
| Hash invocation setup | 17.05 | 15.77 |
| ↳ Dispatch table construction | 11.13 | 6.98 |
| ↳ Invoker wrapper setup | 5.44 | 8.05 |

Registration saved **13.65 ms by difference of medians (17.8%)**, with a median individual saving of 11.80 ms. All 18 pairs favored the update for registration, scalar converters and the dispatch table loop. Invoker wrapper setup took longer in all 18 pairs. Hash invocation setup as a whole improved in 17 pairs. The timers establish the boundaries of that regression. Its cause is open.

## Same 32-resource workload, uninstrumented

The original runner creates 32 empty manifests, enables local game mode on loopback and uses port zero. Readiness runs from process launch through reading the complete first `/info.json` response and validates the discovered count and active resource names. The control discovers all 32 and starts none. Each campaign had one discarded warmup per build and case and 18 measured pairs per case. The runner alternates launch order and the second campaign swaps the two builds' positions. The filesystem cache was warm.

| Campaign | Start 32 baseline → updated, ms | Median individual saving | Faster pairs | Discovery only baseline → updated, ms |
| --- | ---: | ---: | ---: | ---: |
| First | 254.77 → 215.34 | 17.01 ms | 15/18 | 116.59 → 122.17 |
| Repeat | 193.97 → 174.44 | 15.26 ms | 16/18 | 104.29 → 102.50 |
| Pooled | **202.63 → 184.17** | **16.07 ms** | **31/36** | 108.75 → 105.93 |

The difference between pooled ready medians is **18.46 ms (9.1%)**. The first campaign had large outliers, including one discovery-only pair separated by 361 ms. Both campaigns and all samples are included. A separate scalar-only pilot saved 5.78 ms at the median of its pairs. A second pilot comparing signature sharing against the scalar-only build was inconclusive on external readiness (9/18 wins). These pilots do not partition the final ready-time gain. The internal timers isolate the reduction in dispatch-table construction.

## Runtime verification

The default Windows benchmark ran in both launch orders. All 13 Lua workloads had matching checksums across both builds, and all 57,344 measured status requests had the expected connection policy. These Rust-to-Rust comparisons shared the host with other workloads. Large timing shifts even in arithmetic and bcrypt limit attribution of runtime differences to the registration change. The stock benchmark credential was unavailable.

| Lua batch, ms | Baseline | Updated | Lua batch, ms | Baseline | Updated |
| --- | ---: | ---: | --- | ---: | ---: |
| Arithmetic | 0.073 | 0.051 | Mixed simulation | 1.406 | 0.910 |
| Model hash | 2.394 | 1.609 | Integer convar | 11.078 | 8.657 |
| Resource state | 4.316 | 2.874 | Mixed named calls | 1.323 | 0.877 |
| Mixed hash calls | 0.973 | 0.715 | Registry | 50.475 | 34.885 |
| KVP reads | 4.668 | 3.006 | KVP mutations | 17.674 | 9.230 |
| KVP prefix scans | 3.796 | 2.553 | Resource files | 194.240 | 131.502 |
| Three cost-11 password verifications | 331.046 | 278.658 | | | |

In the updated-first order alone, integer convar, registry, KVP mutation and file batch times increased by 8.0%, 5.6%, 18.0% and 16.0%. A targeted check exercised the changed paths in four alternating launch pairs. Every 2,000-iteration batch returned 34,000. General hash fallback using a table argument measured 5.441 → 5.367 ms and a named getter invoking a scalar `__data` metamethod measured 1.406 → 1.460 ms (3.8% higher). Both release builds produced identical results on all 63 typed native parity observations.

| Status mode / workers | Baseline req/s | Updated req/s | Baseline p95 ms | Updated p95 ms |
| --- | ---: | ---: | ---: | ---: |
| Keep-alive / 1 | 4,847 | 4,631 | 0.220 | 0.218 |
| Keep-alive / 8 | 12,741 | 12,497 | 1.258 | 1.205 |
| Keep-alive / 32 | 12,763 | 12,455 | 5.346 | 5.214 |
| Fresh TCP / 1 | 83.28 | 80.40 | 16.237 | 16.253 |
| Fresh TCP / 8 | 3,613 | 4,035 | 2.522 | 2.662 |
| Fresh TCP / 32 | 4,210 | 4,069 | 11.068 | 11.708 |

## Reproduce

Formatting and Clippy passed. Debug and release passed 241 Rust tests each
with 40 marked ignored in each profile. The convar test now exercises
distinct hash-specific errors after replacing the global formatter.
All six Python parity-tool tests passed and the inventory check verified
385 hashes, four aliases and 78 RPC entries.

Extract the [drivers, diagnostic patches and raw samples](native-registration-evidence.zip) outside the repository. Set `FX_STAGE_DIR` to that directory and `PYTHONPATH` to the repository root. Build `79e6105` and the updated revision in separate checkouts with `cargo build --release --locked`. Copy the executables into the evidence directory as `base.exe` and `fast.exe`. Use a separate copy of the archived samples when rerunning these commands.

```powershell
python -B "$env:FX_STAGE_DIR/run.py" bench base fast
python -B "$env:FX_STAGE_DIR/run.py" bench fast base
python -B "$env:FX_STAGE_DIR/run.py" runtime base fast
python -B "$env:FX_STAGE_DIR/run.py" runtime fast base
python -B "$env:FX_STAGE_DIR/fallback.py"
```

For the internal comparison, apply `base-timers.patch` to the baseline and `fast-timers.patch` to the update in disposable checkouts. Build in release mode, copy the binaries as `bd.exe` and `fd.exe`, and run `python -B "$env:FX_STAGE_DIR/run.py" stage bd fd`. The stage JSON records nanoseconds. For the individual scalar-construction timers, apply `detail-timers.patch` to a clean baseline checkout and run the resulting `detail.exe` with `stage detail`.
