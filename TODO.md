# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## FXServer 38781 comparison priorities

The [30-area audit](docs/fxserver-38781-audit.md#comparison-by-area) links the pinned source and Rust implementation for each numbered case. Confirm source differences with matching fixtures before changing behavior. Record counts and remaining differences in the compatibility notes.

### Admission, permissions and existing server data

- [ ] 16 — Hold one resource's deferral open while a second calls `done("denied")` then `done()`. Compare the final decision, reason and player events. Include a second success-only control. Preserve the rejection if stock does.
- [ ] 3 — In a disposable ACL, give `builtin.everyone` a parent with a synthetic permission. Compare an unrelated principal, the parent and everyone under allow and deny. Check both console and Lua results before changing inheritance traversal.
- [ ] 9 — Test migration from an existing stock KVP store to SQLite. Use a copy and verify resource isolation, binary bytes, enumeration, retry and rollback. Preserve original data and never silently overwrite an existing target.
- [ ] 1, 2, 30 — Compare CLI and runtime command parsing for empty or plus-prefixed values, empty resource names and runtime `exec`. Check command permissions, nested file limits and missing-file errors.

### Scripting and resource compatibility

- [ ] 6 — Add paired fixtures for `promise.new` initializers, `all`, `map` and `first`. Implement missing helpers with matching ordering, rejection and callback errors.
- [ ] 7 — Test custom `Citizen.ResultAsObject2` decoders across VMs, including binary input and a failing decoder. Preserve default object results.
- [ ] 11 — Compare and implement raw Node event listener registration, aliases and listener limits. Verify sender identity, binary payloads, decoded listener coexistence and cleanup after restart.
- [ ] 12 — Extend the trusted classic C# fixture with static and private event handlers and attributed commands. Check registration, restricted access, invocation and removal on restart.
- [ ] 4, 5, 10 — Compare literal path casing, filename selection and failed dependency constraints. Record the scripts actually loaded, all diagnostics and which dependencies started.
- [ ] 8, 14 — Capture conflicting JSON layout options across fresh VMs and HTTP defaults against a loopback responder. Preserve observed variation separately from deterministic differences.
- [ ] 15 — Compare particle assets and dot directories in stock and Rust stream listings. Verify download bytes and resource containment before changing the extension filter.

### Network and administration

- [ ] 13, 17, 18 — Check status throttling and snapshot cadence, DNS-SD timing and peer allocation across two UDP endpoints. Keep loopback-only configurations private.
- [ ] 19, 20 — Deliver 17 concurrent latent events and compare clone acknowledgements with repeated and absent frame indices. Record per-peer delivery, queue drain and frame headers.
- [ ] 21–23 — Compare retained client entities with server spawns, scope transitions at 424 and 450 m and late-join state after a local overwrite. Verify both client views before changing ownership or replication rules.
- [ ] 25, 26 — Capture Mumble permission replies, txAdmin authentication retries and large WebPipe responses with event reassembly enabled and disabled.
- [ ] 27 — Check whether the documented Escrow bridge can distinguish entitlement denial from invalid package data. Preserve rejection and avoid guessing the failure reason.
- [ ] 28 — Test stock profiler MessagePack save and view commands. Verify file exchange in both directions, invalid inputs and existing JSON export.
- [ ] 29 — Review stock commerce queue and connection event coverage against the package-only path using offline fixtures. Keep live store actions out of this audit.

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

## FiveM compatibility investigations

Reproduce each case on Windows FXServer 38781 and Rust with the same inputs before changing behavior. Treat the proposed fixes as hypotheses. For network cases record what the sending client, receiving client and server each observe.

### Permissions, sessions and privacy

- [ ] In [command registration](src/scripting/administration.rs), grant `builtin.everyone command.foo allow` manually, register a public `foo`, then stop its resource. Compare `IsPrincipalAceAllowed` before and after. Track rule origins if unregistering removes the manual grant.
- [ ] Register the same command twice in one resource, switching from public to restricted and back. Check the handler and actual access from an unprivileged client after each change. Reconcile the automatic ACE with `unrestricted` if needed.
- [ ] Trigger `adminsUpdated` while [replyWhenReady](tools/portable/monitor/menu.lua) awaits a WebPipe response. Try terminating pending requests before invalidating sessions. Verify exactly one response per request, no hung panel and no data shared across two signed accounts.
- [ ] In [Listing::for_masters](src/server/listing.rs), reverse the order of a custom HTTP master and the Cfx master without a license. Compare the `private` field using captured requests in an isolated fixture. Determine visibility before constructing payloads if order changes it unexpectedly.
- [ ] In [Lease::update](src/server/voice.rs), combine an invalid channel with `self_mute=true`. Compare audio and peer notifications. Validate the channel before applying changes if the reference rejects the entire update.
- [ ] Send a valid channel change and `plugin_context` in one Mumble UserState. Check that listeners receive the public change without the private field. Test splitting the forwarded update from the private state.

### OneSync and discovery

- [ ] Keep the first 32 keys changing in [Bags::updates](src/server/onesync/state_bags.rs) while deleting key 33. Check every recipient and the pending deletion count. Try a per-recipient rotating cursor if later keys starve.
- [ ] In [update_seat](src/server/onesync/world.rs), deliver A entering, B claiming the same seat, then A leaving. Compare seat-to-ped and ped-to-vehicle Lua queries. Reconcile displaced occupants without clearing the new occupant.
- [ ] In [Arrays::send](src/server/onesync/arrays.rs), move a player from bucket A to B and back with different values at the same index. Verify A is restored without leaking B's data. Invalidate slot delivery records on transitions if needed.
- [ ] Compare [info_response](src/server/discovery.rs) with eight-byte LAN challenges followed by LF, CRLF or no terminator. Check a ninth byte separately. Apply the length check to the parsed challenge only if the reference does so.

### Resource and script behavior

- [ ] In [start_one](src/scripting/lifecycle.rs), create an A → B → A dependency cycle and fail A after B starts. Record states and lifecycle events in both VMs. Test rollback of newly started dependants without stopping pre-existing resources.
- [ ] Return `1, nil, nil` through a cross-resource export. Compare `select('#', ...)` and positions in both directions. Check [pack_results and unpack_values](src/scripting/messagepack.rs) for lost array length before changing encoding.
- [ ] Disconnect a managed HTTP request with the [callback queue](src/scripting/managed/callbacks.rs) at 64 KiB. Check whether `cancel_request` drops the cancellation. Retain a bounded retry if needed and verify one C# callback and complete cleanup.
- [ ] Give `a.js` and `a/index.js` different exports. Compare `require('./a/')` with `require('./a')` in [CommonJS resolve and find](src/scripting/node_commonjs.js). Preserve directory intent through normalization.
- [ ] Test `require('#x')` under `app_node_modules/` with a local imports map and under a real `node_modules/` boundary. Check complete path components in `scope` and `resolve` without broadening resource access.
- [ ] Queue two writes in [Writable](src/scripting/node_stream.js) and fail the first. Compare error, close and callback order. Drain queued callbacks with the correct error exactly once on destruction.
- [ ] Call [resourceFiles.readdirSync](src/scripting/node.js) with buffer encoding and non-ASCII names. Compare returned types and filename bytes, including directory entries, before adding encoding handling.
- [ ] Send the same parameter table containing byte 0xFF twice through [databaseStrings](src/scripting/node.lua). Compare both bound binary values. Try mapping each visited table to its converted copy and test nested references.
- [ ] Execute a 950 KiB file through nine relative aliases in [load_files](src/config/startup.rs). Measure reads and command order. Consider canonical cache keys while preserving path containment, repeated execution, cycle detection and the byte budget.
- [ ] Nest 1,025 scopes in [Profiler::enter and exit](src/profiler.rs). Inspect JSON nesting at the depth limit. Track rejected depth if an unmatched exit closes a valid outer scope.
- [ ] In an isolated process, make [report](src/diagnostics.rs) fail its first file write, restore the directory and retry. Check whether the reporting guard needs resetting after failure. Verify exactly one valid JSON report and no recursive reporting.

### Shutdown, diagnostics and resource startup

- [ ] Inject HTTP listener and game transport failures separately in [server run](src/server/mod.rs). Check whether early error returns bypass `stop_all`. Route failures through shared cleanup if needed. Preserve the original error, release ports and deliver exactly one stop event to each running resource.
- [ ] Run the server twice in one test process with idle piped stdin. Check whether the first [console reader](src/server/mod.rs) keeps the lock or consumes the next command. If confirmed, give one reader explicit ownership and verify commands reach only the active run.
- [ ] Fill an unread stderr pipe in a child process with a stalled script. Check whether [watchdog report](src/watchdog.rs) can still exit with code 70 by the configured deadline. Isolate termination from blocked output if necessary. Retest diagnostics with a working reader.
- [ ] Emit 32 [structured trace records](src/structured_trace.rs) then quit immediately. Compare descriptor 3 output, ordering and exit time with a fast reader and a blocked reader. Try a bounded drain on normal shutdown if records are lost.
- [ ] Compare colored and plain warning output in [render](src/console.rs) using `^3Warning: próba` on stderr. Check classification and ANSI resets. If needed, classify the message before ANSI conversion while skipping leading color codes.
- [ ] Make `shouldBuild` always return true and invoke `finish(true)` after `Wait(0)`. Count calls across [BuildTasks::poll](src/scripting/natives/build_tasks.rs) and [start_one](src/scripting/lifecycle.rs) with a bounded test timeout. If successful completion starts another build, consume readiness once for that start attempt. Verify subsequent restarts still build.

### Lua callbacks and world events

- [ ] Return a large local HTTP response near the Lua memory ceiling. [complete](src/scripting/natives/outbound_http.rs) removes the pending entry before converting values. Check callbacks and awaiting coroutines for unresolved requests. Test a bounded error path and verify exactly one completion and no retained request.
- [ ] Resolve a Lua export, replace its implementation in the same running resource and resolve it again. Compare new lookups with retained function references. Check [generation tracking](src/scripting/natives/references.rs) and invalidate [cached lookups](src/scripting/natives/exports.lua) if stock exposes the replacement.
- [ ] Compare `#vector4(3000, 0, 0.7, 0.7)` and nearby inputs on both runtimes. Check accumulation order in [Len](src/scripting/natives/vectors.rs) against [dot](src/scripting/natives/vectors/math.rs). Change rounding only if it improves the reference match across vector sizes.
- [ ] Sustain 4,096 membership changes per sample and trigger a later shape in [Shapes::sample](src/scripting/natives/colshapes.rs). Check delivery and event order across ticks. Test a rotating cursor if the last shape starves, keeping the per-sample cap.
- [ ] Fill the server event queue before [RemoveBlip](src/scripting/natives/blips.rs), then drain it. Verify disappearance on a connected client and after reconnect. Test a bounded retry for failed sends without removing a replacement blip.

## FiveM performance experiments

Use repeated release trials on the same host. Record baseline and candidate CPU, elapsed time and peak memory alongside the correctness checks below. Keep changes only when the measured benefit justifies the complexity.

### Replication and transport

- [ ] With dropped ACKs and a large removal backlog, compare a full sort in [frame_for_tick](src/server/onesync/replication/frames.rs) with selecting and ordering only the first 32 due removals. Check identical retry order and eventual drain.
- [ ] Run [SpatialIndex::select](src/server/onesync/replication/spatial.rs) with 256 players and a 100 m custom radius. Try cell filtering for small overrides. Compare every visibility set with a full scan, including boundary crossings.
- [ ] In dense 256-player scenes, reuse the 2D distance from `position_allows` in `frame_for_tick`. Compare tick p95 and transmitted records, including priority ties.
- [ ] Share decoding of player nodes 28 and 29 between [coordinates and decoded_position](src/server/onesync/replication/entity_data.rs). Verify existing rounding and defaults for missing fields in full and partial syncs.
- [ ] Cache each candidate distance once in [reserve_near](src/server/onesync/world/spawning.rs). Count evaluations for 256 players and compare selected owners for ties and missing positions.
- [ ] Benchmark [rpc_pending_creation](src/server/onesync/world.rs) hits and misses with 128 pending spawns. Try a handle index and check removal on creation, expiration and disconnect.
- [ ] Compare rebuilding coverage in [Population::update](src/server/onesync/population.rs) with retaining it in the grid. Test 128 stationary and moving clients. Check identical sector assignments and packet order.
- [ ] Send 1,000 entity RPCs via [send_entity_rpc](src/server/transport/host/events.rs). Compare per-call and end-of-batch ENet flushes using datagram counts, ordering and p95 latency. Include isolated RPCs.
- [ ] With 1,000 stable peers, compare sorting and rotating every tick in [update_peers](src/server/transport/host/replication.rs) with a membership cache traversed in two slices. Check fairness and reconnects.
- [ ] Profile [allows_token_hash and admit_with_source](src/server/sessions.rs) at 100, 500 and 1,000 players. Count scans for token, address, GUID and free slots. Reuse indexes where beneficial and verify occupied addresses, slot reuse and reconnects.

### HTTP and server discovery

- [ ] Compare [metrics check_peer](src/metrics.rs) and [RequestLimits::allow](src/server/resource_http.rs) with time-ordered eviction using 5,000 synthetic addresses in unit fixtures. Measure lock hold time above 4,000 entries. Preserve eviction decisions and 429 responses.
- [ ] Repeat anonymous [players.json](src/server/status.rs) requests with 128 peers. Try caching the anonymous representation by count. Compare bytes after joins and leaves and keep authenticated data separate.
- [ ] In [resource HTTP dispatch](src/server/resource_http.rs), skip the body reader task for known empty bodies. Measure single-connection throughput and p99. Check Lua `setDataHandler` timing with empty, delayed and chunked bodies.
- [ ] Write LAN [discovery responses](src/server/discovery.rs) directly into a prefixed byte buffer. Compare allocations and bytes for identical getinfo and getstatus requests.
- [ ] Configure three local mock masters in [Listing::run](src/server/listing.rs), delaying the first two. Compare bounded concurrent sends with sequential delivery. Check arrival times, payloads, retry intervals and shutdown.

### Resource startup and scripting

- [ ] Stop 100, 500 and 1,000 resource pairs. Compare full scans in [remove_dependant](src/scripting/manifest/admission.rs) with reverse dependency tracking. Verify event order and cleanup after restart.
- [ ] Run [Expansion::visit](src/scripting/manifest/globs.rs) on `**/*.lua` with 40,000 unrelated files and one script. Count visits and skip impossible empty directory matches. Verify nested matches, order and traversal limits.
- [ ] Profile cold [load_resource](src/resources.rs) across many small manifests. Try combining fingerprint and literal metadata scans. Compare metadata and cache invalidation for dynamic and static manifests.
- [ ] Encode a key larger than `MAX_BYTES` in [Encoder::table](src/scripting/json/encode.rs). Check length before copying where possible. Measure peak allocation while preserving Lua error behavior.
- [ ] Compare bulk writes of plain spans and fixed escape buffers in `Encoder::string` with byte-wise encoding. Check exact bytes on long ASCII, embedded NULs and control characters.
- [ ] Run 1,000 and 10,000 sequential `p(1)` calls in [packer append](src/scripting/messagepack/packer.rs). Measure copied bytes and try reusing storage. Verify snapshots, size limits and final encoded bytes.
- [ ] With 64 occupied [KVP search handles](src/scripting/natives/kvp.rs), request a large uncached prefix. Check capacity before collecting keys if the 65th call can return −1 without querying storage. Verify reuse after closing a handle.
- [ ] Compare `collect_keys` with a linear merge of ordered SQL and pending journal keys. Include inserts, overwrites and deletions under a large prefix. Verify ordering and uniqueness.
- [ ] Delay Lua string creation in [ScriptCall::resolve](src/scripting/managed/callbacks.rs) until a branch consumes it. Profile repeated C# file saves and native calls, verifying file bytes and return values.
- [ ] Trace serialization of 500 KiB query results through [oxmysql complete and dispatch](src/scripting/oxmysql.js). Try retaining validated serialized results across batching. Compare latency, binary values, errors and batch limits.
- [ ] Count `GetPlayerName` calls per join in [the monitor menu](tools/portable/monitor/menu.lua) with several admins. Try one lookup per player and verify the same per-admin events and permissions.
- [ ] Reuse the UTF-8 validation result in [load_file](src/config/startup.rs) for large valid configs. Compare startup time and verify unchanged handling of malformed lines.

### Lua I/O, callbacks and diagnostics

- [ ] Run 100 delayed requests against a local endpoint. Compare [PerformHttpRequestAwait](src/scripting/natives/outbound_http.lua) polling every tick with resuming on completion. Measure scheduler p95 and check response values, out-of-order completion and resource shutdown.
- [ ] Read 10,000 short lines with `f:lines()` through [the Lua VFS](src/scripting/natives/resource_files/vfs.rs). Count opens and reads. Try reusing buffered input while preserving cursor behavior, file replacement detection and access checks.
- [ ] Trace [numeric reads](src/scripting/natives/resource_files/vfs.lua) on a 200-byte file of numbers with and without leading whitespace. Avoid repeating a short read at the same offset when no whitespace was consumed. Compare values, file offsets and EOF behavior with 38781.
- [ ] Use `pcall` to look up exports from 10,000 missing resources. Measure Lua memory after collection. Try inserting [per-resource cache tables](src/scripting/natives/exports.lua) only after successful resolution. Check identical errors and later successful registration.
- [ ] Compare per-component allocations in [vector formatting](src/scripting/natives/vectors.rs) with writing to a single reserved string. Measure repeated Lua `tostring` calls and compare output bytes with 38781, including negative zero.
- [ ] Poll many delayed [build tasks](src/scripting/natives/build_tasks.rs). Compare allocations and tick time when checking unfinished jobs in place instead of removing and reinserting them. Preserve cancellation and callback reentrancy.
- [ ] Record 1 MiB followed by 1,499 one-byte writes in [console output](src/scripting/natives/console_output.rs). Compare repeated front drains with tracking a start offset. Verify identical retained bytes and record limits, including split UTF-8 input.
- [ ] Profile [watchdog resource labels](src/watchdog.rs) with many empty callbacks. Compare shared resource names and static tick labels with per-call string creation. Count allocations and compare stalled-callback diagnostics.
- [ ] Send nested 500 KiB JSON through [script_event and emit](src/structured_trace.rs). Compare intermediate JSON values with borrowed serialization. Measure allocations and verify identical records and size-limit behavior.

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
