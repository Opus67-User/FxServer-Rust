# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Windows startup and performance

### First priority — portable setup

- [ ] Resume interrupted monitor upgrades in [upgrade_monitor_server](src/portable/setup.rs). Simulate a stop after saving the original `server.lua` but before replacing it. Reuse an existing backup only after verifying its contents and location. Test that retry finishes, a second restart does nothing and a conflicting backup remains untouched.
- [ ] Check an existing `txRuntime` before [dashboard](src/portable/setup.rs) starts dependency downloads. Pair an unexpected host hash or invalid directory with a missing Node installation. Use a counting download stub to verify early failure with zero requests and successful repair of missing dependencies on a valid installation.
- [ ] Report concurrent setup failures together in `dashboard_base` and `runtime_dependencies`. Simulate failures in both workers, collect both results before returning and check that each failed component appears once without leaking credentials. Retest a single failure and a successful retry.
- [ ] Measure [portable setup](src/portable/setup.rs) from launch to the first successful txAdmin HTTP response, then separately to game readiness. Exclude time waiting for user choices. Record per-download bytes, retries, verification, extraction, dashboard preparation and host installation. Compare fresh installs, restarts and upgrades on the same Windows machine. Use `FXSERVER_STARTUP_PROFILE=1` for the game process.
- [ ] Benchmark fetching the OneSync dictionary and Node independently alongside the existing runtime installer. Compare total time and peak CPU, disk and network use on slow and fast connections. Keep concurrency bounded.
- [ ] Evaluate a size-limited cache of verified runtime archives shared by txAdmin and standalone Escrow setup. Test reuse after failed extraction, stale versions, low disk space and repair without overwriting user configuration.

### Next — restarts and sustained load

- [ ] Rank the slowest resources by discovery, manifest loading, script initialization and stream preparation. Compare clean and reused caches with the [large clothing pack](docs/benchmarks.md#large-streaming-resources). Verify changed and deleted assets are reflected after restart.
- [ ] Investigate the [resource registry slowdown](docs/benchmarks.md#udp-isolation-during-download-bursts) and lower shared-CPU download throughput. Repeat both launch orders and preserve the movement ACK, ordered event and file integrity checks.
- [ ] Isolate the [Windows CPU variation](docs/benchmarks.md#one-hour-in-one-area), [single-connection HTTP regression](docs/benchmarks.md#december-16-lua-and-http-controls) and [stream batch slowdown](docs/benchmarks.md#clothing-pack-downloads) with independent load and server machines. Repeat the one-hour test on the packaged release with per-socket UDP tracing. The Windows host counter cannot isolate socket drops.

### Asset downloads and cache correctness

- [ ] Check sidecar invalidation in [find_streams](src/server/client_resources/custom.rs) and `StreamMetadata::header`. Point a `.stream_raw` link at a file inside the resource but outside `stream/`. Edit only the target and compare cached and clean restarts. If metadata diverges, track the canonical target or bypass caching for that case. Keep external targets inaccessible.
- [ ] Compare authenticated built-in and custom RPF downloads against 38781. [download](src/server/client.rs) asks the custom package list for the hash even when [the built-in archive](src/server/client_resources.rs) supplied the bytes. Check ETag, matching and stale If-Range, 200/206 responses and exact body bytes. Use the selected archive's hash where required.
- [ ] Measure repeated package searches in [download and file_hash](src/server/client_resources/custom.rs). Request the first and last archives among hundreds of resources. Try returning content and validator from one lookup. Compare release CPU and p95 latency across repeated runs while preserving resource precedence, hashes and range responses.

## Server and scripting

### Node and Lua lifecycle

- [ ] Reclaim empty listener registrations across [removeEventListener](src/scripting/node.js) and [the Lua bridge](src/scripting/node.lua). Register and remove 1,000 distinct event names one at a time, crossing the 256-name limit. Release the bridge handler only after the last listener leaves. Verify shared listeners, re-registration and exactly one delivery after restart.
- [ ] Check callback lifetime in `outgoing` and `remember`. Save an exported callback, pass 512 more in separate calls, then invoke the first in both bridge directions. Compare with 38781 before changing eviction. If live references expire early, use bounded lifetime tracking and verify cleanup, memory and stale handles after restart.
- [ ] Profile [scheduler due](src/scripting/scheduler.rs) with 10,000 `Wait(0)` threads and one delayed timer expiring per tick. Compare sorting the entire ready list with merging ordered next-tick entries and sorted expired timers. Measure release tick p95 and CPU, checking callback order and cancellation against the baseline.

### Network queues and memory

- [ ] Profile [queue_latent_event](src/server/transport/host/events.rs) with 100, 500 and 1,000 peers. Try the existing `player_peers` lookup for single targets and keep broadcasts separate. Compare CPU for a fixed event count and verify recipients, pacing, disconnects and reused player IDs.
- [ ] Measure connection bursts and cancelled joins in [queue_connect and remove](src/server/transport/host/admission.rs). Count address and token comparisons and queue scans as the load doubles. If they dominate, try indexed duplicate checks and cheaper cancellation. Preserve FIFO order and verify index cleanup on rejection, timeout and reconnect.
- [ ] Measure peak allocations when [receive](src/server/latent_events.rs) assembles several large latent events. Compare retaining fragments during concatenation with releasing them as they are copied. Verify byte equality for both protocol versions with uneven, reordered and duplicate fragments. Check memory returns to baseline after timeout and disconnect.

- [ ] Extend [C# support](docs/guide.md#script-runtimes) beyond trusted classic assemblies. Resolve [vMenu.Enhanced 1.0.22 CLR verification and main-thread scheduling](docs/managed-vmenu.md). Check connection deferrals and latent event timing. Verify the original package with a connected FiveM client, permissions, menu actions, state updates and restart.
- [ ] Verify [txAdmin](docs/txadmin.md#signed-moderation-and-restart) menu rendering and moderation isolation across two independent signed accounts.
- [ ] Exercise live player events in entitled [Escrow Lua](docs/asset-escrow.md) and verify Adhesive gameplay enforcement separately.
- [ ] Compare [listing privacy and temporary ban duration and reconnects](docs/native-compatibility.md#listing-privacy-and-temporary-bans) with stock using a reachable directory registration and a disposable signed player.

## FiveM replication under load

- [ ] Test mixed frame numbering in [handle_clones](src/server/onesync/replication/clones.rs). Send frame 100, an unnumbered sync, frame 102 for another entity and delayed frame 101 for the first. Compare final state with 38781. Check whether preserving the last numbered frame avoids losing valid updates without rolling back newer unnumbered state.
- [ ] Check the previous owner's grace period after [set_owner](src/server/onesync/replication/ownership.rs). Transfer A to B, apply B's first valid position, then deliver A's older position within one second. Compare both clients and server coordinates with 38781. If B should win, close the grace period on B's first valid update and retain coverage for A's earlier in-flight updates.
- [ ] Exercise simultaneous migrations in `update_ownership`. Let two entities leave scope together with one free slot on B and another eligible player C. Check whether the second planned assignment is skipped when B fills. Try reserving capacity during selection or retrying C. Verify both transfers in one tick, ownership limits and tick duration during mass migration.
- [ ] Add numbered traffic to [the mixed load driver](tests/server_administration/active_load.rs). Keep the unnumbered run as a control. In `movement` and `route`, preserve unreliable delivery when adding a frame record. In `service`, match each ACK to a peer and frame instead of counting every `msgPackedAcks` packet. Exercise duplicate, missing and wrapped frames, including the [special frame-zero encoding](src/server/onesync/codec.rs). Report unique ACKs, duplicates and gaps separately.
- [ ] Check the state observers actually receive. Replay [the reordered vehicle cases](src/server/onesync/replication/tests/reordering.rs) during the [256-peer workload](docs/benchmarks.md#reproduce-the-mixed-load). Decode removals in `service` instead of skipping 33 bits. Acknowledge the correct generation and deliberately drop one removal ACK. After retries, verify the old vehicle is gone, its replacement survives and pending removals drain. Check final positions as well as packet counts.

## Two-client checks

- [ ] OneSync — compare slot reuse, concurrent migrations, late owner updates under packet loss, asynchronous callbacks, deletion timing, train control and distance transitions in big mode.
- [ ] Verify network arrays in GTA and simultaneous state bag writes at the rate limit, including initial player bag replacement.
- [ ] Check RPC effects during ownership changes, tied positions, pending creation, disconnect and ID reuse. Recheck variable NPC, appearance and moving vehicle outcomes.
- [ ] Compare legacy game events, optional fields and in-game effects across the installed builds.
- [ ] Compare latent event payload limits, pacing and [cleanup](docs/native-compatibility.md#network-event-delivery) with stock for both versions.
- [ ] Compare Mumble playback at different distances, whispers, listeners, fallback under loss and external voice coexistence.
- [ ] Check pool allocation and title changes during failed downloads. Test pure mode, enhanced host, ScriptHook, incompatible builds and interrupted joins and cleanup.

## Tools and services

- [ ] Compare [relay rewriting and metrics](docs/native-compatibility.md#relay-urls-and-metrics) with Windows 38781 through a remote proxy, including cooldown and recovery.
- [ ] Compare watchdog termination, profiler frame timings and allocation counters on Windows.
- [ ] Verify [RedM admission](docs/native-compatibility.md#redm-admission) with a signed client. Add RDR3 replication and mount state.
- [ ] Verify live Tebex package changes with an authorized test store.

## Deferred comparisons

- [ ] Check signed character admission with two players across ESX, QBCore, Qbox and ox. Verify pma-voice with its client scripts.
- [ ] Check late joins with multiple eligible owners in a populated OneSync world. Extend the [128-peer event comparison](docs/native-compatibility.md#network-event-delivery) to mixed replication and script traffic during disconnects.
- [ ] Complete the stock comparison suite using equivalent settings, resources and client scenarios.

## LAN and public hosting

- [ ] Verify signed admission with linked and unlinked accounts, key rotation and provider-issued server identity.
- [ ] Verify [Windows mDNS discovery](docs/txadmin.md#lan-discovery), UDP responses, downloads, join and reconnect from a second LAN computer before testing internet play.
- [ ] Verify [licensed registration](docs/txadmin.md#optional-licensed-directory-registration) with provider-issued credentials, a live callback and public directory visibility.
