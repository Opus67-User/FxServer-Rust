# Resource activation on Windows, December 9, 2026

Preparing scalar and string argument converters accounted for 102.3 ms of the 160.6 ms spent activating 32 empty resources in the baseline diagnostic. Every participating native compiled one of the same two Lua chunks. The release change compiles each chunk on first use in a VM and retains it in that VM's private registry. Each binding still calls the chunk with its own arguments and gets its own conversion closure. This preserves hash-specific error prefixes, the chunk names, conversion code, resource isolation and normal startup for every resource.

## End-to-end result

The [original fixture and investigation](https://github.com/Pandatean/FxServer-Rust/blob/00b2bd5b946f0046fa57673da7429d2802e76fc0/docs/end-to-end-performance.md) measured 65.0 ms with 32 resources discovered and 235.9 ms with all 32 started. The 170.9 ms difference is an external measurement ending at the first complete HTTP status response. A fresh standalone baseline gave 63.5 and 232.2 ms. The table compares two new, uninstrumented release builds tested in the same session.

| Time from process launch to first complete `/info.json` | Baseline median | Updated median | Difference of medians |
| --- | ---: | ---: | ---: |
| Discover 32, start none | 76.34 ms | 75.98 ms | 0.36 ms |
| Discover and start all 32 | 239.83 ms | 142.24 ms | 97.59 ms (40.7%) |
| Activation cost estimated by subtracting the control medians | 163.49 ms | 66.26 ms | 97.23 ms (59.5%) |

One discarded warmup per cell, then 18 pairs per cell in alternating build order, on loopback with a warm filesystem. Each build started a new process against the same case directory. The fixture validated the discovery count and active resource names. The median of the 18 individual savings for starting all 32 was **94.23 ms**, ranging from 67.05 to 113.72 ms. All 18 pairs favored the updated build. Baseline-first and updated-first subsets had median savings of 94.85 and 86.02 ms. The benchmark includes scheduling and first HTTP service. Absolute timings can move between sessions.

## Time inside the server

Two separate diagnostic binaries used monotonic timestamps on the main thread. Each row is the median of nine per-process totals across all 32 resources. Timer output was collected after the activation loop. The diagnostics and the external comparison are different launches. Independent medians need not add exactly. Scalar and string preparation are **inside** native registration.

| Stage | Baseline ms | Updated ms |
| --- | ---: | ---: |
| Complete configured activation loop | 160.57 | 69.52 |
| Admission, starting event and dependency/build checks inside preparation | 0.05 | 0.05 |
| VM creation, app data and startup scope setup | 1.32 | 1.32 |
| Native registration, all families | 153.14 | 62.38 |
| ↳ Scalar converter preparation | 84.77 | 12.26 |
| ↳ String converter preparation | 17.55 | 0.93 |
| Scheduler registration | 0.34 | 0.32 |
| User script loop (empty manifests) | 0.01 | 0.01 |
| Client package preparation | 5.48 | 5.29 |
| Publication and immediate start notification inside preparation | 0.05 | 0.05 |

Within registration the largest baseline call group, `entities::register`, went from 75.65 to 15.63 ms. It uses the same converter builders as several other groups. Native hash dispatch table registration alone took 14.66 and 14.50 ms. The timings favor a shared change to converter construction. The server still creates each resource's VM, builds the full binding tables, packages the resource and notifies listeners.

## Runtime checks

The existing Windows default Lua and HTTP workload ran on both releases in both process launch orders. All 13 Lua workload checksums matched across all batches and builds. Each median below pools 18 Lua batches per build. Each HTTP result pools 14 trial values per build per cell, totaling 57,344 measured requests across both orders and builds. All connection-close counts matched the requested policy. These comparisons use Rust on both sides. A stock registration key was unavailable.

| Lua batch, ms | Baseline | Updated | Lua batch, ms | Baseline | Updated |
| --- | ---: | ---: | --- | ---: | ---: |
| Arithmetic | 0.032 | 0.027 | Mixed simulation | 0.881 | 0.871 |
| Model hash | 1.544 | 1.525 | Integer convar | 7.718 | 7.388 |
| Resource state | 2.647 | 2.637 | Mixed named calls | 0.899 | 0.841 |
| Mixed hash calls | 0.759 | 0.753 | Registry | 28.910 | 29.145 |
| KVP reads | 2.991 | 2.802 | KVP mutations | 8.226 | 8.115 |
| KVP prefix scans | 2.373 | 2.387 | Resource files | 107.325 | 106.416 |
| Three cost-11 password verifications | 263.146 | 264.179 | | | |

| Status mode / workers | Baseline req/s | Updated req/s | Baseline p95 ms | Updated p95 ms |
| --- | ---: | ---: | ---: | ---: |
| Keep-alive / 1 | 16,036 | 15,888 | 0.071 | 0.069 |
| Keep-alive / 8 | 14,715 | 14,607 | 1.231 | 1.239 |
| Keep-alive / 32 | 14,333 | 14,266 | 4.695 | 4.595 |
| Fresh TCP / 1 | 83.06 | 75.75 | 16.759 | 16.825 |
| Fresh TCP / 8 | 6,433 | 6,919 | 1.701 | 1.697 |
| Fresh TCP / 32 | 7,608 | 7,462 | 6.427 | 6.477 |

Fresh-TCP throughput fell in both orders at one worker (5.9% and 11.8%) and at 32 workers (2.3% and 2.2%). The loopback client and servers shared the Windows host. The cause of the throughput differences remains unverified. Mixed hash calls also rose slightly within each order despite a lower pooled median. These checks cover synthetic startup and loopback status. The native parity fixture produced identical results on the two release executables for all 63 typed observations and six completion groups.

## Reproduce

Formatting and Clippy passed. Both debug and release test suites passed
241 tests each, with 40 marked ignored in each profile. All six Python
parity-tool tests passed. The native inventory check verified 385 hashes,
four aliases and 78 RPC entries.

Windows 11 Pro build 26300, Intel Core i7-13700H, rustc 1.100.1 MSVC, Python 3.12.10. Baseline source `bd7c238` has the same runtime as the original `a24c967` research baseline. Baseline and updated executable SHA-256 digests begin `7bf835da7fb21765` and `c3538dbeab8694bc`. The [evidence bundle](resource-activation-evidence.zip) contains the original startup fixture, measurement driver, diagnostic-only patches and raw samples.

1. Unpack the bundle outside the repository. Set `FX_STAGE_DIR` to its absolute path and `PYTHONPATH` to the absolute repository root containing `tools/server_benchmark.py`. In separate checkouts of the baseline and this change, build with `cargo build --release --locked` and copy the executables into that directory as `base.exe` and `fast.exe`.
2. Run the following in PowerShell. The driver writes a JSON file for each run. Copy the archived results elsewhere first if you want to compare raw samples.
3. For stage attribution, apply `stages.patch` to a disposable baseline checkout and `candidate-stages.patch` to a disposable updated checkout. Build both with the same release command and copy the executables as `detailed.exe` and `fastdiag.exe`. The stage commands report nanoseconds accumulated per phase in JSON and median milliseconds on stdout.

```powershell
python -B "$env:FX_STAGE_DIR/run.py" bench base fast
python -B "$env:FX_STAGE_DIR/run.py" runtime base fast
python -B "$env:FX_STAGE_DIR/run.py" runtime fast base
python -B "$env:FX_STAGE_DIR/run.py" stage detailed
python -B "$env:FX_STAGE_DIR/run.py" stage fastdiag
```
