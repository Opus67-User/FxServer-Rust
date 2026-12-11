# Server performance investigation, December 9, 2026

The largest reproducible startup difference in these fixtures was activating 32 resources that had already been discovered. Their manifests contained no scripts or assets. Median time to the first complete status response rose from 65.0 to 235.9 ms. Splitting the same trivial Lua program into 128 files cost 14.3 ms at the median. Starting one resource with 32 MiB of stream assets took 100.8–109.1 ms, depending on file count. These differences rank experiments on this host. They do not predict production savings.

## Measurements

Windows 11 Pro build 26300, Intel Core i7-13700H, rustc 1.100.1 MSVC release, Python 3.12.10, runtime revision `a24c967f32f465655a75ee512f1a2654906dd87b`. Executable SHA-256 `92cf6ec6129e923255716d8d0ebae1ddc387995c01d4f24a96b96abb55cb7d51`. All launches used loopback. The Windows file cache was left warm. Each startup case used an isolated fixture directory, local game mode, port zero and a new process. Timing started immediately before process launch and ended when Python read the first complete `/info.json` response. It includes process launch, Rust startup, HTTP and observer scheduling. The listening log alone is too early and a successful TCP connect can precede script readiness.

Each case had one warmup and nine measured launches in shuffled order. The runner validated discovered and active resource counts, Lua execution for the script cases, and advertised and downloaded SHA-1 hashes for every stream file. The 128 statements did the same work in both script cases. Stream files were synthetic bytes with recognized extensions. No game client, GPU, WAN or physical cold-disk measurement was involved. [Runner](../tools/startup_stream_benchmark.py) · [Raw samples](startup-stream-samples.json)

| Fixture | Median ready, ms | Observed min–max, ms | Median authenticated GET time, ms |
| --- | ---: | ---: | ---: |
| No custom resources | 56.7 | 52.3–73.4 | |
| Discover 32, start none | 65.0 | 59.7–78.3 | |
| Discover and start 32 empty resources | 235.9 | 224.6–256.3 | |
| Same 32 declared server-only | 224.0 | 214.9–234.8 | |
| Start one empty resource | 70.8 | 59.3–86.1 | |
| One resource, one Lua file | 62.3 | 59.6–82.4 | |
| One resource, 128 Lua files | 76.6 | 68.1–92.1 | |
| One resource, one 32 MiB stream file | 100.8 | 96.7–123.3 | 14.77 |
| One resource, 128 stream files totaling 32 MiB | 109.1 | 103.4–133.5 | 19.09 |

GET time sums the client request-to-last-byte intervals on one existing HTTP connection, fetching files serially. Admission, configuration and checksum calculation are outside those intervals. Both download cases transferred exactly 32 MiB per launch. They model a cache miss on loopback. Real time to playable also includes client cache lookup, mounting, model loading and frame stalls. The single-resource startup ranges overlap, so a small difference such as one empty resource versus one Lua file is inconclusive.

A separate Rust-only run used the default workloads and sampling functions in the existing Windows harness. The table gives median batch times across nine measured batches. All 13 checksums were stable within the run. The two mixed native workloads use different resource names and their checksums differ by design. Timings use output markers as in the paired harness. [Workload definitions](../tools/server_benchmark.py) · [Raw Lua and HTTP results](runtime-workload-samples.json)

| Lua batch | Iterations | Median ms | Lua batch | Iterations | Median ms |
| --- | ---: | ---: | --- | ---: | ---: |
| Integer arithmetic | 25,000 | 0.034 | Mixed simulation | 25,000 | 0.844 |
| Model hash | 25,000 | 1.747 | Integer convar | 25,000 | 7.646 |
| Resource state | 25,000 | 2.623 | Mixed named calls | 500 | 0.936 |
| Mixed hash calls | 500 | 0.742 | Registry and Lua pattern | 5,000 | 28.995 |
| KVP reads | 5,000 | 2.871 | KVP mutations | 2,000 | 8.103 |
| KVP prefix scans | 300 | 2.356 | Named and hashed file reads | 1,000 pairs | 103.625 |
| Synchronous bcrypt at cost 11 | 3 | 261.623 | | | |

Median trial throughput and median per-trial p95 for `/dynamic.json`, seven trials per cell, 14,336 measured requests. All fresh-connection responses closed and all keep-alive responses allowed reuse. The client and server shared a host. The stock registration key was unavailable, so speed ratios for this revision remain unmeasured.

| Workers | Keep-alive req/s | Keep-alive p95 ms | Fresh TCP req/s | Fresh TCP p95 ms |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 12,107 | 0.060 | 67 | 16.612 |
| 8 | 15,775 | 0.969 | 5,428 | 1.744 |
| 32 | 14,879 | 4.567 | 7,525 | 6.579 |

## Experiments in priority order

1. **Resource activation.** Discovery executes each manifest in a temporary VM. Starting a resource creates its runtime VM, installs native handlers and scheduler, executes script declarations, optionally builds client packages, and delivers lifecycle notifications. Measure these stages individually at 1, 32 and 128 resources. In particular, `invoke::register` iterates the binding definitions in every VM, linearly searches raw bindings for matching handlers, then builds per-VM tables. Time the search, table creation and embedded Lua wrapper loading separately. First prototype an indexed lookup preserving first-match behavior and precomputed immutable signature descriptors if that part is material. Keep functions, tables, memory and upvalues per VM. Verify global registration, runtime state visibility, error paths, restarts and memory-ceiling behavior. The 170.9 ms activation difference includes all stages. Marking genuinely server-only resources saved about 12 ms for this fixture and still left most of the activation cost. [Startup sequence](../src/scripting/lifecycle.rs) · [Native registration](../src/scripting/natives/invoke.rs)

2. **Script discovery and loading.** Compare explicit paths, disjoint globs and overlapping recursive globs on the same nested file set. Capture directory enumerations, file opens, bytes, compile time and top-level execution. Each glob expansion currently creates a fresh traversal. Test directory-entry reuse within a single expansion before broader reuse. Invalidate across script side effects, resource writes, dependency changes and refresh. Preserve repeat declarations, stable order, error locations, shared-before-server semantics, canonical containment, text-only input and Lua limits. Automatic concatenation changes local scope and source locations. For manifests, measure unchanged-resource refresh separately and establish which inputs can affect a manifest before reusing its output. [Glob traversal](../src/scripting/manifest/globs.rs) · [Lua source loading](../src/scripting/mod.rs) · [Cfx resource manifest](https://docs.fivem.net/docs/scripting-reference/resource-manifest/)

3. **Assets, join time and memory.** Local-game startup walks the stream tree, reads the files, probes optional sidecars, hashes the contents and retains their bytes. The archive path reads members, builds RPF2 and hashes the result. A normal stream GET already clones a shared byte buffer. Time read, hash and archive generation separately and collect peak working set and private bytes. First test bounded preallocation from the validated file length and computing the content digest during the checked read. For expensive restarts, experiment with reusing immutable package snapshots after proving inputs are unchanged, including sidecars, file additions/removals, alias registrations and manifest patterns. Publish bytes, metadata and hash together, preserve access checks and memory budgets. Concurrent staging needs a bound on total in-flight bytes and deterministic publication. [Package construction and downloads](../src/server/client_resources/custom.rs) · [Compatibility fixtures](native-compatibility.md#client-resource-packages)

   For gameplay, replay the established first join, cached rejoin and single changed resource sequence with two real Legacy 3889 clients. Record bytes per resource, time to configuration, first and last byte, mount completion, first spawn and client frame-time p95. The existing live comparison already observed one archive fetch, zero, then one replacement. Add representative clothing, vehicles and maps and a simultaneous-join pass. A warm client that fetched zero bytes needs a client-side load trace. Test the existing per-resource file-server mapping with an authenticated cache only when transfer dominates. Verify correct replacement and missing-file behavior before enabling it. [Existing client cache sequence](native-compatibility.md#client-resource-downloads-and-streaming) · [Cfx proxy setup](https://docs.fivem.net/docs/server-manual/proxy-setup/) · [Cfx profiler](https://docs.fivem.net/docs/scripting-manual/debugging/using-profiler/)

4. **Lua calls, events and timers.** Profile named calls and hash calls with production-like argument mixes, including marker, string, allocation and fallback cases. Use call count multiplied by measured cost to prioritize. The slow file batch performs 2,000 actual file reads. Trace opens and reads, then test immutable resource data separately from mutable paths visible to `SaveResourceFile` or external writers. Profile registry path matching separately from native lookups. The timer scheduler scans all resource VMs for the next deadline, scans pending entries inside each VM, and collects due entries during ticks. Compare 10, 1,000 and 10,000 sleeping timers with a fixed number of ready callbacks. If scans dominate, index deadlines and dispatch ready callbacks in their existing registration order, including cancellation, nested scheduling and yields. For event/export fan-out, vary payload size and recipients and count MessagePack encodes/decodes, temporary delivery lists and coroutine resumes. Reuse an immutable route snapshot only if add/remove/re-entrant dispatch semantics match. [Scheduler](../src/scripting/scheduler.rs) · [Event delivery](../src/scripting/natives/events.rs) · [Registry and file audit](readme-benchmark-audit.md)

5. **OneSync entity streaming and networking.** Per-recipient frame construction traverses the player list to build occupied vehicles, scans all entities, sorts candidates and encodes selected clone records. Measure entities examined, candidates sorted, records encoded, fragments sent, retransmits and network tick p95/p99 versus players and entities per bucket. Start with one occupied-vehicle snapshot per stable send batch. Next test a per-bucket candidate index, taking the union with previously visible entities so departures still issue removals. Cache encoded payloads only when revision and encoding mode match. Preserve priority, per-recipient acknowledgement and retry state, owner changes, custom radii, re-entry and multipart recovery. Validate wire sequences plus two real clients under loss. The current two-client compatibility work and simulated high-count throughput answer different questions. [Replication frame](../src/server/onesync/replication.rs) · [Transport](../src/server/transport.rs) · [Live OneSync evidence](local-onesync.md)

6. **Status, storage, voice and other services.** Profile fresh TCP connect, accept/wakeup, first byte and body completion separately for stock and Rust. The one-worker p95 is over 16 ms here and earlier diagnostics identified connect-time delays. Measure server and client CPU before changing the HTTP stack. For KVP, separate synchronous writes, no-sync mutations, checkpoint and explicit flush. Measure stalls and recovery as well as median batch time. Measure synchronous bcrypt per call with varied inputs at full cost. For voice, a packet already shares its bytes across recipients but visits the entire player map. Measure candidates, queue drops and p99 with concurrent talkers in different channels before adding channel membership indexes. For outbound HTTP and database-backed user scripts, separate queue delay, local processing and remote service time. Include idle CPU, memory, sustained churn and shutdown in the workload. [HTTP and bcrypt experiments](benchmarks.md) · [KVP recovery journal](../src/scripting/natives/kvp/journal.rs) · [Voice forwarding](../src/server/voice.rs)

## Reproduction and decision rule

Build the measured revision in release mode. From this research branch, point the runner at that executable. Keep the host, filesystem, power plan and background workload comparable across candidate and baseline.

```powershell
cargo build --release --locked
python -B tools/startup_stream_benchmark.py .\target\release\fxserver-rust.exe startup-samples.json
```

The supplemental Lua/HTTP pass reused these calls from the repository root with the release executable and a fresh temporary directory. The regular stock comparison and its four modes remain documented in the README.

```python
from contextlib import ExitStack
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from tools import server_benchmark as benchmark

binary = Path("target/release/fxserver-rust.exe").resolve()
with TemporaryDirectory() as temporary, ExitStack() as stack:
    root = Path(temporary)
    names = benchmark.write_fixtures(root, benchmark.PROBES)
    server, _ = benchmark.launch(stack, binary, root, names, "<unused>", False)
    for label in benchmark.PROBES:
        samples = server.lua_samples(label)
        assert len({checksum for _, checksum in samples}) == 1
        print(label, median(elapsed for elapsed, _ in samples), samples[0][1])
    print(benchmark.run_http({"rust": server}, ["rust"]))
```

For each candidate, alternate two release builds, report distributions and peak memory, and repeat with a representative resource pack. Use CPU sampling, File I/O and network traces to identify the phase responsible. Exercise relevant stock fixtures and both launch orders of the unchanged suite. Include Lua timings, HTTP latency and throughput, and client join/tick measurements for changes touching those paths. The current 1.5× targets still open in the repository are full-cost synchronous bcrypt and fresh TCP at one and 32 workers. [Benchmark commands](../README.md#performance-benchmark) · [Windows recording profiles](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/recording-for-resource-based-analysis)
