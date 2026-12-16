# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv) · [Windows integration checks](docs/windows-integration.md) | [Windows roadmap measurements](docs/windows-roadmap-checks.md)

## FXServer 38781 comparison priorities

The [30-area audit](docs/fxserver-38781-audit.md#comparison-by-area) links the pinned source and Rust implementation for each numbered case. Confirm source differences with matching fixtures before changing behavior. Record counts and remaining differences in the compatibility notes.

### Outstanding reference comparisons

See the [client-free integration results](docs/fxserver-38781-audit.md#client-free-integration) for the local tests. Use paired Windows 38781 captures for the remaining behavior.

- [ ] 3, 16 — Compare direct and inherited everyone rules and repeated deferral completion on stock. Include denial followed by success while another resource waits.
- [ ] 9 — Check migration against a disposable store populated by stock, including binary values, namespaces, retries and rollback. Preserve original data.
- [ ] 1, 2, 30 — Check empty CLI tokens, plus-prefixed values, reloads and empty resource names against the actual Windows console. Verify runtime exec permissions and the restricted CFG path policy.

### Scripting and resource compatibility

- [ ] 6, 7 — Run the promise and two-VM decoder fixtures on stock. Capture the first registered decoder and its actual binary input before changing ResultAsObject2.
- [ ] 11 — Preserve original raw bytes across resources and network senders. Compare raw and decoded events, callback arguments and listener limits with stock.
- [ ] 12 — Resolve private C# handler support within the restricted host. Compare attributed commands, real ACL decisions and resource restarts with stock.
- [ ] 4, 5, 10 — Compare literal path casing, JS filename selection and dependency failure order against 38781. Do not broaden script selection based on source alone.
- [ ] 8, 14 — Capture conflicting JSON options across stock VMs, plus default HTTP headers and the exact empty 404 error text.
- [ ] 15 — Compare real particle assets, hidden subfolders and the remaining stream extensions with stock stream listings and file bytes.

### Network and administration

- [ ] 13, 17, 18 — Compare player snapshots and throttling, real DNS-SD timing and simultaneous endpoint capacity. Keep local-only profiles private.
- [ ] 19, 20 — Compare latent delivery on a connected client and ACK headers for repeated and absent frame indices on stock. Record any difference at the bounded queue limit.
- [ ] 21–23 — Compare retained client entities with server spawns, scope transitions at 424 and 450 m and late-join state after a local overwrite. Verify both client views before changing ownership or replication rules.
- [ ] 25, 26 — Compare Mumble permission replies over TLS and actual admin roles. Check signed txAdmin deferrals and large WebPipe replies in game with reassembly on and off.
- [ ] 27 — Check whether the documented Escrow bridge can distinguish entitlement denial from invalid package data. Preserve rejection and avoid guessing the failure reason.
- [ ] 28 — Exchange profiler MessagePack files with stock in both directions. Check memory counters, event kinds and thread metadata.

## Windows startup and performance

### First priority — portable setup

- [ ] Measure [portable setup](src/portable/setup.rs) from launch to the first successful txAdmin HTTP response, then separately to game readiness. Exclude time waiting for user choices. Record per-download bytes, retries, verification, extraction, dashboard preparation and host installation. Compare fresh installs, restarts and upgrades on the same Windows machine. Use `FXSERVER_STARTUP_PROFILE=1` for the game process.
- [ ] Repeat the [two and three worker download comparison](tools/benchmarks/setup_downloads.py) with the actual runtime installer, OneSync dictionary and Node on slow and fast connections. Compare total time at each concurrency limit. Throttled loopback trials with synthetic bodies showed no speedup. Record peak CPU, disk and network use including extraction.

### Next — restarts and sustained load

- [ ] Separate discovery from manifest loading in [resource startup profiling](tools/benchmarks/resource_startup.py). Rank discovery, manifest loading, script initialization and stream preparation per resource with both clothing packs and clean and reused caches. Asset preparation, edit and deletion checks are recorded in the [Windows measurements](docs/windows-roadmap-checks.md).
- [ ] Investigate the [resource registry slowdown](docs/benchmarks.md#udp-isolation-during-download-bursts) and lower shared-CPU download throughput. Repeat both launch orders and preserve the movement ACK, ordered event and file integrity checks.
- [ ] Isolate the [Windows CPU variation](docs/benchmarks.md#one-hour-in-one-area), [single-connection HTTP regression](docs/benchmarks.md#december-16-lua-and-http-controls) and [stream batch slowdown](docs/benchmarks.md#clothing-pack-downloads) with independent load and server machines. Repeat the one-hour test on the packaged release with per-socket UDP tracing. The Windows host counter cannot isolate socket drops.

### Asset downloads and cache correctness

- [ ] Run the [linked sidecar regression](docs/windows-integration.md) with symbolic link privileges. Verify cached and clean restarts agree for a target outside stream/ but inside the resource and reject redirection outside the resource. Windows hard link coverage passed.
- [ ] Compare [authenticated RPF downloads](tests/rpf_if_range_probe.py) with 38781. The [selected built-in archive](src/server/client_resources.rs) currently has no ETag. Check matching and stale If-Range, 200/206 responses and exact body bytes for built-in and custom archives. Use the selected archive's hash where required.

## Server and scripting

### Node and Lua lifecycle

- [ ] Check callback lifetime in `outgoing` and `remember`. Save an exported callback, pass 512 more in separate calls, then invoke the first in both bridge directions. Compare with 38781 before changing eviction. If live references expire early, use bounded lifetime tracking and verify cleanup, memory and stale handles after restart.

### Network queues and memory

- [ ] Validate a persistent duplicate index and FIFO cancellation strategy against the [admission burst measurements](src/server/transport/host/admission_burst.rs). Check all rejection, timeout, activation and reconnect paths and measure end-to-end admission before changing the queue.

### Runtime and service integration

- [ ] Extend [C# support](docs/guide.md#script-runtimes) beyond trusted classic assemblies. Resolve [vMenu.Enhanced 1.0.22 CLR verification and main-thread scheduling](docs/managed-vmenu.md). Check connection deferrals and latent event timing. Verify the original package with a connected FiveM client, permissions, menu actions, state updates and restart.
- [ ] Verify [txAdmin](docs/txadmin.md#signed-moderation-and-restart) menu rendering and moderation isolation across two independent signed accounts.
- [ ] Exercise live player events in entitled [Escrow Lua](docs/asset-escrow.md) and verify Adhesive gameplay enforcement separately.
- [ ] Compare [listing privacy and temporary ban duration and reconnects](docs/native-compatibility.md#listing-privacy-and-temporary-bans) with stock using a reachable directory registration and a disposable signed player.

## FiveM replication under load

- [ ] Test mixed frame numbering in [handle_clones](src/server/onesync/replication/clones.rs). Send frame 100, an unnumbered sync, frame 102 for another entity and delayed frame 101 for the first. Compare final state with 38781. Check whether preserving the last numbered frame avoids losing valid updates without rolling back newer unnumbered state.
- [ ] Check the previous owner's grace period after [set_owner](src/server/onesync/replication/ownership.rs). Transfer A to B, apply B's first valid position, then deliver A's older position within one second. Compare both clients and server coordinates with 38781. If B should win, close the grace period on B's first valid update and retain coverage for A's earlier in-flight updates.
- [ ] Extend the [vehicle replay](tests/server_administration/vehicle_replay.rs) in the [256-peer workload](docs/benchmarks.md#reproduce-the-mixed-load) to the remaining creation and ownership transitions. Verify internal removal backlog drain directly after the observer sees a retry and confirm final positions with real clients.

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

### Lua callbacks and world events

- [ ] Resolve a Lua export, replace its implementation in the same running resource and resolve it again. Compare new lookups with retained function references. Check [generation tracking](src/scripting/natives/references.rs) and invalidate [cached lookups](src/scripting/natives/exports.lua) if stock exposes the replacement.
- [ ] Compare `#vector4(3000, 0, 0.7, 0.7)` and nearby inputs on both runtimes. Check accumulation order in [Len](src/scripting/natives/vectors.rs) against [dot](src/scripting/natives/vectors/math.rs). Change rounding only if it improves the reference match across vector sizes.
- [ ] Fill the server event queue before [RemoveBlip](src/scripting/natives/blips.rs), then drain it. Verify disappearance on a connected client and after reconnect. Test a bounded retry for failed sends without removing a replacement blip.

## FiveM performance experiments

Use repeated release trials on the same host. Record baseline and candidate CPU, elapsed time and peak memory alongside the correctness checks below. Keep changes only when the measured benefit justifies the complexity.

### HTTP and server discovery

- [ ] Resolve equal-timestamp eviction ordering in the [peer limiter experiment](src/peer_eviction_probe.rs). Measure lock hold time above 4,000 entries with 5,000 synthetic addresses. Verify the resource HTTP 429 response end to end and include update overhead before adopting an index.

### Lua I/O, callbacks and diagnostics

- [ ] Compare the [numeric VFS probe](tests/vfs_numeric_probe.lua) with Windows 38781, including whitespace, file offsets and EOF. Local reads now skip the redundant short read when no whitespace was consumed.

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
