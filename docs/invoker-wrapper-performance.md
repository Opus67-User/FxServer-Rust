# InvokeNative wrapper initialization on Windows

The historical 5.44 to 8.05 ms change was reproducible in direction. The table shows fresh release process medians in milliseconds, summed across 32 resource VMs before taking the median. Each comparison used 18 paired launches after warmup and alternated launch order. Separate column medians need not sum to the total.

| Build and experiment | Rust helpers | Load chunk | Initialize wrappers | Total |
| --- | ---: | ---: | ---: | ---: |
| Earlier registration (79e6105) | 0.03 | 4.17 | 0.29 | 4.52 |
| Later registration (3beae51), same campaign | 0.02 | 6.25 | 0.27 | 6.54 |
| Later registration, optimization baseline | 0.02 | 6.27 | 0.26 | 6.54 |
| Cached bytecode, same campaign | 0.02 | 0.96 | 2.38 | 3.35 |

Pausing Lua GC only during the diagnostic registration window changed the earlier and later load medians to 4.15 and 4.25 ms and their total medians to 4.47 and 4.56 ms. This attributes most of the regression to collection during the source load. The timers cannot distinguish collector subphases. Production uses normal GC. A process-local cache holds compiled bytes of the embedded invoke.lua including debug information. Each VM loads them into its own environment and creates its own closures. The first compilation and dump are included. Some cost moved into initialization, with a net saving of 3.19 ms (48.8%) and 18 of 18 faster pairs.

## End-to-end startup

Two independent 18-pair campaigns used the same start32 and discover32 fixtures, reversing the initial build order between campaigns. Each time includes process launch through the first verified /info.json resource list. All measurements below use release executables without stage timers.

| Median ms | Baseline | Cache |
| --- | ---: | ---: |
| Start 32, first campaign | 131.65 | 130.82 |
| Start 32, second campaign | 134.67 | 131.10 |
| Start 32, pooled | 132.06 | 131.04 |
| Discover 32 without starting, pooled | 74.55 | 74.80 |

The pooled start medians differed by 1.02 ms (0.8%). The median within-pair saving was 6.45 ms, with 24 wins out of 36.

## Runtime checks

The server benchmark used nine Lua batches per probe. Checksums matched between builds for all 13 workloads. Named native calls took 0.8468 and 0.8461 ms and hashed calls took 0.6950 and 0.6947 ms respectively. Simulation increased from 0.8328 to 0.8454 ms. The local parity run matched 63 observations and six completed groups between Rust releases. No fresh stock comparison was run.

HTTP results below are median requests/s and median trial p95 latency in ms, seven trials per configuration. One runtime campaign ran baseline first. Small runtime differences should be interpreted with that order limitation. Connection closure counts agreed in each configuration.

| HTTP / clients | Baseline req/s | Cache req/s | Baseline p95 | Cache p95 |
| --- | ---: | ---: | ---: | ---: |
| Keep-alive / 1 | 11960 | 12342 | 0.080 | 0.066 |
| Keep-alive / 8 | 15904 | 15949 | 0.978 | 0.993 |
| Keep-alive / 32 | 14986 | 15010 | 4.456 | 4.276 |
| Fresh TCP / 1 | 64 | 65 | 16.331 | 16.325 |
| Fresh TCP / 8 | 5765 | 6880 | 1.598 | 1.534 |
| Fresh TCP / 32 | 7788 | 7609 | 6.326 | 6.435 |

## Reproduction

Extract the [drivers and raw samples](invoker-wrapper-evidence.zip) outside the repository. Set FX_STAGE_DIR to the extraction directory, CARGO_TARGET_DIR to an absolute Cargo build directory and PYTHONPATH to the extraction directory and repository root separated by a semicolon on Windows. Use disposable checkouts and run each build command at its checkout root. The profile helper temporarily instruments and restores three source files.

1. At 79e6105 run `python -B -c "from measure import profile; profile('old')"`.
2. At 3beae51 run `python -B -c "from measure import build,profile; build('base'); profile('current')"`.
3. At the revision containing the cache run `python -B -c "from measure import build,profile; build('fast'); profile('updated')"`.
4. With FX_DIAG_PAUSE unset run `python -B -c "from measure import run; run('stage','old','current'); run('stage','current','updated'); run('bench','base','fast'); run('bench','fast','base'); run('runtime','base','fast')"`.
5. With FX_DIAG_PAUSE=1 run `python -B -c "from measure import run; run('stage','current','old')"` for the GC experiment. The drivers write JSON under FX_STAGE_DIR.
