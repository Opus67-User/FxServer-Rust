# FxServer-Rust roadmap

The portable runtime targets Windows FXServer 38790. Earlier comparisons retain their 38781 reference. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv) · [Windows integration checks](docs/windows-integration.md) | [Windows roadmap measurements](docs/windows-roadmap-checks.md)

Use the [FiveM client checklist](testing.md) for live tests, fixture commands and the evidence to collect on both servers.

## Windows 38790 and txAdmin 8.1.3

- [ ] Verify a packaged upgrade and a fresh installation with a signed FiveM client using the [txAdmin checklist](testing.md#signed-accounts-and-external-services). Recheck the in-game server log, moderation and Escrow after restart. Keep these results separate from the 38781 captures.

## Follow-up from 15 compatibility reviews

See the [source references and Rust observations](docs/fxserver-38781-audit.md#follow-up-reviews). These are open comparisons against Windows build 38781. Run matching profiles before changing behavior. Use the [17 startup observations and HTTP timings](docs/fxserver-38781-audit.md#repeat-the-startup-and-http-comparison) to compare the event fixture without a game client.

### Players and OneSync

- [ ] Verify [disconnect position](testing.md#single-client-checks) on foot and in a vehicle. Compare ordinary quit, timeout, script kick and server shutdown with real FiveM clients on both hosts. Include [script kicks after clone removal](docs/fxserver-38781-audit.md#player-departure). Record the last synchronized coordinates, ped validity and event order. Check `playerLeftScope` separately using `data.player`.
- [ ] Capture the [five connection stages](docs/fxserver-38781-audit.md#connection-metrics) on Windows 38781 with `drop_position`. Compare `GetPlayerPing` and `GetPlayerLastMsg` by name and hash. Rust returns missing-player values for a valid temporary ID.
- [ ] Transfer a client-scripted mission ped and a vehicle from A to B with default orphan mode. Leave A connected outside scope and disconnect B with no other candidate. Check if stock returns each entity to A where Rust removes it.
- [ ] Compare a takeover before B receives the first create frame with one after B acknowledges it. Rust requires visibility. Retain ownership validation pending the paired result.
- [ ] After a recipient sees replicated A, set the same bag key locally to B, then replicate B. Check whether the existing recipient gets B. Also record a new recipient's value before the last write.
- [ ] Verify `onPedHealthChanged` and `onPedDeath` on player and NPC peds. Rust currently updates health without emitting these callbacks. Capture argument order, armour-only updates, lethal damage and unchanged repeats.
- [ ] Keep two vehicles ownerless and queue 256 paced RPCs for one followed by a distinct RPC for the other. Compare delivery on first ownership. Rust shares a 256-entry queue across entities.
- [ ] Check the 8,193rd blip after paced creation and removal cycles. Rust exhausts a lifetime counter even when old blips have been removed. Compare stock handles, client visibility and replay.

### Scripts and console

- [ ] Compare `ClearTimeout(id + 0x100000000)` then `ClearTimeout(id)` in one callback. The reference narrows the bookmark to a 32-bit integer.
- [ ] Verify local and network filtering for Lua `__cfx_internal:commandFallback`. The reference excludes this internal event from network registration. Keep it private during testing.
- [ ] Compare manifest availability of `coroutine` and `json.decode`. Check legitimate calls and retain execution budgets and file restrictions.
- [ ] Confirm [six JS listener differences](docs/fxserver-38781-audit.md#repeat-the-startup-and-http-comparison) on the full Windows 38781 host. Check strict `this` and `globalThis.source` through nested dispatch and asynchronous reads.
- [ ] Compare Lua `Entity` and `Player` proxy inputs, numeric string IDs, assignment errors and MessagePack tags 41 and 42. Check object identity after round trips.
- [ ] Compare console `toggle` with one and three arguments and buffered `vstr`, `+vstr` and `-vstr`. These commands are absent in Rust. Verify order and caller permissions.
- [ ] Verify whether the stock raw KVP setters are callable through their hashes. Check explicit byte lengths and readback in a disposable store.
- [ ] Compare `FindKvp` with an iterator passed from a short resource name to a longer one. Check the returned key, error path and whether the cursor advances.
- [ ] Compare [classic C# event failures](docs/fxserver-38781-audit.md#classic-callbacks) on the full Windows 38781 host. Record whether a failed callback is removed, whether later handlers run and what happens on the next dispatch. Repeat the delayed pair with a real scheduler tick.
- [ ] Verify cross-resource classic C# exports with a provider and a consumer. The restricted host currently rejects the resource indexer for another resource.

### HTTP and voice

- [ ] Compare `/info.json` bursts from a non-proxy address with a proxy control. Record 200, 429 and cooldown disconnects. Check the separate `http_info` limiter.
- [ ] Call `writeHead(202)` and delay the body by one second. Compare first header arrival for HTTP/1.0 and HTTP/1.1 on both servers.
- [ ] Verify Mumble `ServerSync.max_bandwidth` and audio accounting. Compare 72,000 and 144,000 bit/s, transport overhead, refill after idle and the effect of packets rejected over budget.

## FXServer 38781 comparison priorities

The [30-area audit](docs/fxserver-38781-audit.md#comparison-by-area) links the pinned source and Rust implementation for each numbered case. Confirm source differences with matching fixtures before changing behavior. Record counts and remaining differences in the compatibility notes.

### Outstanding reference comparisons

See the [client-free integration results](docs/fxserver-38781-audit.md#client-free-integration) for the local tests. Use paired Windows 38781 captures for the remaining behavior.

- [ ] 3, 16 — Compare direct and inherited everyone rules and repeated deferral completion on stock. Include denial followed by success while another resource waits.
- [ ] 9 — Check migration against a disposable store populated by stock, including binary values, namespaces, retries and rollback. Preserve original data.
- [ ] 1, 2, 30 — Check empty CLI tokens, plus-prefixed values, reloads and empty resource names against the actual Windows console. Verify runtime exec permissions and the restricted CFG path policy.

### Scripting and resource compatibility

- [ ] 6, 7 — Run the promise and two-VM decoder fixtures on stock. Capture the first registered decoder and its actual binary input before changing ResultAsObject2.
- [ ] 11 — Compare [raw Node events](docs/native-compatibility.md#node-event-bytes-and-callback-lifetime) across resources and live network senders with stock. Check raw bytes, decoded values, callback arguments and listener limits.
- [ ] 12 — Compare [private C# commands](testing.md#single-client-checks) with stock using a real FiveM caller. Check denial, grant, revocation and callback counts after resource restart.
- [ ] 4, 5, 10 — Compare literal path casing, JS filename selection and dependency failure order against 38781. Do not broaden script selection based on source alone.
- [ ] 8, 14 — Capture conflicting JSON options across stock VMs, plus default HTTP headers and the exact empty 404 error text.
- [ ] 15 — Compare real particle assets, hidden subfolders and the remaining stream extensions with stock stream listings and file bytes.

### Network and administration

- [ ] 13, 17, 18 — Compare player snapshots and throttling, real DNS-SD timing and simultaneous endpoint capacity. Keep local-only profiles private.
- [ ] 19, 20 — Compare latent delivery on a connected client and ACK headers for repeated and absent frame indices on stock. Record any difference at the bounded queue limit.
- [ ] 21–23 — Compare retained client entities with server spawns, scope transitions at 424 and 450 m and the local overwrite case in the follow-up reviews. Verify both client views before changing ownership or replication rules.
- [ ] 25, 26 — Compare Mumble permission replies over TLS and actual admin roles. Check signed txAdmin deferrals and large WebPipe replies in game with reassembly on and off.
- [ ] 27 — Check whether the documented Escrow bridge can distinguish entitlement denial from invalid package data. Preserve rejection and avoid guessing the failure reason.
- [ ] 28 — Exchange profiler MessagePack files with stock in both directions. Check memory counters, event kinds and thread metadata.

## Windows startup and performance

### Follow-up to the [December 18 experiments](docs/performance-review.md) and [release measurements](docs/performance-update.md)

- [ ] Compare the literal manifest shortcut on real Windows catalogs. Check ordered metadata, duplicate declarations, script limits and refresh after editing a manifest. Time the [dynamic Lua fallback](docs/performance-update.md#final-release-comparison) separately from script initialization and measure cold and warm starts through txAdmin.
- [ ] Measure KVP prefix reuse with mixed writes and searches in a disposable copy of a real Windows store. Include additions, deletes, checkpoints and open cursors across resources. Investigate the slower full prefix scans, [writes without a search](docs/performance-update.md#kvp-writes-and-searches) and named and hashed Lua native batches.
- [ ] Measure [actual FiveM request widths](testing.md#single-client-checks) on large servers before tuning the 256-package and 48-name threshold. Check short lists, file-server overrides and warm reconnects. Use an independent load generator to isolate short-list latency and throughput changes with eight and 32 workers. Compare established connections and new TCP connections separately.
- [ ] Diagnose the [damage sequence failure](docs/performance-review.md#moving-peers) with 1,000 numbered peers in 100 buckets. Capture sender and recipient IDs, sequence numbers and queue, scope and socket counters at each forwarding stage. Check both artificial congestion and normal traffic without weakening ordered delivery checks.
- [ ] Repeat routing-bucket selection with moving players on Windows. Include one crowded bucket, multiple overlapping buckets, the [live scope checks](testing.md#two-clients-and-a-late-join) and a constrained link. Compare updates delivered per peer, bytes, CPU, deferred frames and input latency.
- [ ] Avoid rescanning unchanged state bag visibility only when ownership, scope, acknowledgments, membership and player revision limits are unchanged. Test retries, deletions and late entry before measuring the saving.
- [ ] Investigate stale event routes after the last handler is removed. Preserve nested dispatch, re-registration order, explicit and wildcard registrations, raw Node events and function-reference lifetimes. Include both strings and arrays.
- [ ] Measure the [component verification workers](docs/benchmarks.md#verifying-windows-runtime-files) on Windows with cold and warm caches. Compare the three original file groups, then time the full launcher and game on the same host.
- [ ] Repeat the [dashboard staging comparison](docs/benchmarks.md#preparing-txadmin-during-installation) with packaged Windows launches on the same host. Compare actual downloads at 8 MiB/s and without a cap. Record setup, panel and game readiness separately and verify clean installs, restarts and upgrades.
- [ ] Time private txAdmin startup on Windows with an empty, valid, stale and damaged gzip cache. Include cache creation and validation costs. Verify identity and gzip bytes for every asset on fresh install, restart and upgrade.

### Restarts and sustained load

- [ ] Run the [split startup profile](docs/benchmarks.md#portable-and-resource-startup) with both real clothing packs on Windows. Rank discovery, manifest loading, script initialization and stream preparation per resource with clean and reused caches. Asset preparation, edit and deletion checks are recorded in the [Windows measurements](docs/windows-roadmap-checks.md).
- [ ] Isolate the [Windows CPU variation](docs/benchmarks.md#one-hour-in-one-area), [single-connection HTTP regression](docs/benchmarks.md#december-16-lua-and-http-controls) and [stream batch slowdown](docs/benchmarks.md#clothing-pack-downloads) with independent load and server machines. Repeat the one-hour test on the packaged release with per-socket UDP tracing. The Windows host counter cannot isolate socket drops.

### Asset downloads and cache correctness

- [ ] Compare [authenticated RPF downloads](tests/rpf_if_range_probe.py) with 38781. The [selected built-in archive](src/server/client_resources.rs) currently has no ETag. Check matching and stale If-Range, 200/206 responses and exact body bytes for built-in and custom archives. Use the selected archive's hash where required.

## Server and scripting

### Node and Lua lifecycle

- [ ] Compare the [18 callback lifetime observations](docs/native-compatibility.md#node-event-bytes-and-callback-lifetime) with 38781 before changing eviction in `outgoing` and `remember`. If live references expire early, use bounded lifetime tracking and verify cleanup, memory and stale handles after restart.

### Runtime and service integration

- [ ] Extend [C# support](docs/guide.md#script-runtimes) beyond trusted classic assemblies. Resolve [vMenu.Enhanced 1.0.22 CLR verification and main-thread scheduling](docs/managed-vmenu.md). Check connection deferrals and latent event timing. Verify the original package with a connected FiveM client, permissions, menu actions, state updates and restart.
- [ ] Verify [txAdmin](docs/txadmin.md#signed-moderation-and-restart) menu rendering and moderation isolation across two independent signed accounts.
- [ ] Exercise live player events in entitled [Escrow Lua](docs/asset-escrow.md) and verify Adhesive gameplay enforcement separately.
- [ ] Compare [listing privacy and temporary ban duration and reconnects](docs/native-compatibility.md#listing-privacy-and-temporary-bans) with stock using a reachable directory registration and a disposable signed player.

## FiveM replication under load

- [ ] Test mixed frame numbering in [handle_clones](src/server/onesync/replication/clones.rs). Send frame 100, an unnumbered sync, frame 102 for another entity and delayed frame 101 for the first. Compare final state with 38781. Check whether preserving the last numbered frame avoids losing valid updates without rolling back newer unnumbered state.
- [ ] Compare [vehicle handoff](docs/benchmarks.md#vehicle-replay) with Windows 38781. Transfer A to B, apply B's first valid position, then deliver A's older position within one second. Record both clients and server coordinates. Check whether stock closes the grace period on B's first nonempty update as Rust now does.
- [ ] Compare the [vehicle replay](docs/benchmarks.md#vehicle-replay) with two live FiveM clients on Rust and 38781. Verify replacement positions, ownership after delayed takeovers and disappearance after removal retries.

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
- [ ] Compare the [conflicting driver sequence](src/server/onesync/replication/tests/seat_conflict.rs) with two live clients on Windows 38781. Check current and last vehicle and seat queries when B takes over before A exits, including A's next movement update.
- [ ] Compare a live [network array](tests/fixtures/onesync-array-wire) at the same index through A → B → A on Windows 38781 and Rust. Capture the three in-game values and whether an unchanged entry is replayed after an unsuccessful send.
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

### Lua callbacks, world events and file reads

- [ ] Resolve a Lua export, replace its implementation in the same running resource and resolve it again. Compare new lookups with retained function references. Check [generation tracking](src/scripting/natives/references.rs) and invalidate [cached lookups](src/scripting/natives/exports.lua) if stock exposes the replacement.
- [ ] Compare `#vector4(3000, 0, 0.7, 0.7)` and nearby inputs on both runtimes. Check accumulation order in [Len](src/scripting/natives/vectors.rs) against [dot](src/scripting/natives/vectors/math.rs). Change rounding only if it improves the reference match across vector sizes.
- [ ] Fill the server event queue before [RemoveBlip](src/scripting/natives/blips.rs), then drain it. Verify disappearance on a connected client and after reconnect. Test a bounded retry for failed sends without removing a replacement blip.
- [ ] Compare the [numeric VFS probe](tests/vfs_numeric_probe.lua) with Windows 38781, including whitespace, file offsets and EOF. Local reads now skip the redundant short read when no whitespace was consumed.

## Live client checks

- [ ] Run the [live client checklist](testing.md) on both hosts. Include a late joiner for ownership and bag replication, and separate signed accounts for permission and isolation checks.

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

## Dream PvP: stock FXServer vs Rust (added 2026-12-20)

Compared the production Windows FXServer (`DRM\server`, 29 components) with this runtime and the Dream PvP profile. All 385 server natives are registered in Rust, and every `server.cfg` directive is known except the script convars. The items below are behavior differences found in the source or in live play that the roadmap above does not cover.

### Damage and game events

- [ ] **Kill desync in PvP.** The shooter sees the victim die, but the victim stays alive. This happened in Redzone and did not happen on stock FXServer with the same resources. Diagnostic lines (`[sebzes]`, convar `dream_sebzesdiag`) will show whether the framework cancels the event or Rust never forwards it.
- [ ] **A failed damage parse drops the relay.** `GameEvent::read` returns `None` when `Gameplay::read` fails (`src/server/onesync/events.rs`, the `?` on the `WEAPON_DAMAGE_EVENT` arm). `route_game_event` then returns, so the raw event never reaches the victim. Relay the raw event even when the script payload cannot be parsed, and skip only `weaponDamageEvent`. Verify against stock: as far as I know, stock relays independently of the parser.
- [ ] **Game build 3095 is untested.** The profile enforces `sv_enforceGameBuild 3095`, but every `GameEvent::read` test uses 3889. Capture real `WEAPON_DAMAGE_EVENT` and reply packets from 3095 clients (pistol, rifle, headshot, melee, vehicle) and add parser fixtures for that build. Do the same for the ped health and game-state sync nodes used by `GetEntityHealth`.
- [ ] **Game events also require player relevance.** `game_event_in_scope` requires `player_relevant_to(sender, target)` (the target must have created the sender's ped) on top of the bucket check. I believe stock checks only the routing bucket. Players that teleport or change bucket right before a fight can lose hits until the create frame is acknowledged. Compare with stock, and keep the bucket check if relevance is dropped.
- [ ] **Silent drop when the script queue is full.** Game events with a Lua callback go through `events.incoming.try_send`. When the queue (`INCOMING_EVENT_CAPACITY`) is full, the event, including its relay, is dropped without a log. At minimum, count and log these drops. Better, relay directly when the queue is full.
- [ ] **Bucket check runs twice.** The relay rechecks `game_event_in_scope` after the Lua handlers. A bucket change inside the handler window drops the hit, whereas stock decides once. Document or align this.

### Downloads

- [ ] **`fileserver_add` behind a reverse proxy returns 403.** The download token is bound to the TCP peer IP (`sessions.rs` `authorizes_http`: `session.ip == peer.ip`). With `fileserver_add ".*" "http://<host>:30121/files"` going through a local nginx and `sv_proxyIPRanges 127.0.0.1/32`, `resource.rpf` fails with HTTP 403. Stock serves this setup. Trust `X-Forwarded-For` / `X-Real-IP` from `sv_proxyIPRanges`, or bind the token to the session rather than the socket. Current workaround: the `fileserver_add` line is commented out, so the 1 MB/s nginx rate limit is not active.

### txAdmin and integrity checks

- [ ] **No customized txAdmin monitor.** `verify_monitor` accepts only the original 8.1.3 fingerprint, and the game server runs the embedded `rust-resources/monitor` (server.lua, menu.lua) instead of `citizen/system_resources/monitor`. Patches to `sv_main.lua` are therefore ignored. This affects the fixed player ID, `TxGetFixId`, `TxGetSourceFromFixId`, display names and the join gate. Either allow an opt-in custom monitor or expose hooks for player IDs and names.
- [ ] **Escrow fingerprints the whole citizen directory.** The escrow worker hashes all of `txRuntime/citizen` (expected `6c3980e8…` for 38790). Changing any file there, even an unrelated txAdmin file, fails license authentication with "Cfx resource host stopped before authentication. No key was sent". This message is misleading, because the key is present. Report the fingerprint mismatch explicitly, and limit the fingerprint to the files Escrow actually needs.
- [ ] **The txAdmin join check runs before `playerConnecting`.** In `src/server/client.rs` the native txAdmin check finishes before the Lua handlers start. On stock, both run in parallel as deferrals. This is safer, but resources that detect the txAdmin patch see it as missing. Document the order so resources can tell which one they are running on.

### Third-party resources

- [ ] **XeroShield anticheat does not run on Rust.** Find which natives, events or file paths it depends on.
- [ ] **C# resources.** Check whether any resource of the profile ships C# assemblies (`*.net.dll`), because only trusted classic assemblies run (see Runtime and service integration).
