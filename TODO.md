# FxServer-Rust TODO

The reference is the official Windows
FXServer build **38781** and its [pinned CitizenFX source][upstream]. The [native inventory](docs/server-native-inventory.csv)
contains **385 canonical server-side Lua natives** and **4 aliases**. Of those
385 natives, 78 have direct OneSync RPC entries.

**The Lua runtime exposes 204 of 385 named bindings. The other 181 are pending.** The native
checklist tracks whether a binding is available. Full behavioral parity is
tracked by the release gates below. See the
[compatibility findings](docs/native-compatibility.md) and the
[measured performance](README.md#performance-benchmark).

## Available and tested

### Remaining 1.5× benchmark targets

Measure each workload against stock in both launch orders. [Current results](docs/benchmarks.md#mixed-numeric-lua-prototype-and-transport-measurements) · [Feasibility plan](docs/performance-next-steps.md)

- [x] Repeated model-name hashing and reads of distinct absent resource KVP keys.
- [x] Integer Lua arithmetic with the normal instruction budget.
- [x] Mixed Lua arithmetic with the normal instruction budget.
- [ ] Synchronous bcrypt verification at the original work factor.
- [ ] Fresh TCP throughput with one worker and with 32 workers.

### Startup capabilities

- [x] Run the Rust server with TOML configuration, a configurable loopback listener, and Ctrl+C shutdown.
- [x] Expose HTTP status through `/healthz`, `/info.json`, `/dynamic.json`, and `/players.json`.
- [x] Discover resources in bracketed categories, prefer `fxmanifest.lua`, and support legacy `__resource.lua` discovery.
- [x] Run opted-in local shared scripts before server scripts, with a separate VM per resource and bounded startup execution.
- [x] Expose 204 named Lua natives during resource startup. Each is checked individually in the inventory below.
- [x] Compare all 63 checked-in Lua scenarios with equivalent resource registries against the reference executable.
- [x] Compare metadata, path and file natives against stock, including binary data and default resource write permissions.
- [x] Compare explicit resource write grants, alias resolution, target file bytes, and denied writes against stock.
- [x] Compare resource enumeration in stock registry order with identical startup inputs, including a 73-resource cohort.
- [x] Verify the upstream native inventory against the pinned FXServer artifact.
- [x] Run the 23-case Lua probe against the actual reference executable and reproduce the resource count and ordering differences.
- [x] Compare 16 live edge cases for `GetHashKey()` and `GetResourceState()`, including coercion, embedded NUL bytes, signed hashes, and case-sensitive names.
- [x] Re-run the same HTTP and Lua benchmark after optimizing both natives. In the repeated-name and own-resource workloads, Rust was 1.73× and 1.82× faster, respectively, than the prior Rust release build.
- [x] Pass the Rust tests in debug and release on Windows and the Python parity-comparator suite.

## Resolve differences already measured

- [x] Identify the stock system resources and document their roles, discovery, and source-backed startup conditions. [System resources](docs/native-compatibility.md#bundled-system-resources)
- [x] Define the stock built-in distribution policy. Verify externally supplied chat startup, refresh, restart, and stop, and verify that JavaScript built-ins report an unsupported runtime and stay stopped. [System resources](docs/native-compatibility.md#bundled-system-resources)
- [x] Match indexed enumeration and snapshot refresh timing after a live resource registry change. The stock and Rust snapshots retained their prior indexed entries until the next `GetNumResources` call. [Live registry probe](docs/native-compatibility.md#live-resource-kvp-lifecycle)
- [x] Expand the live probe to cover event dispatch, hash-based invocation, resource stop and restart, and console writes. The same fixture matched Windows FXServer 38781 across all four paths. [Live probe](docs/native-compatibility.md#live-resource-kvp-lifecycle)
- [x] Repeat the concurrent HTTP and native workloads on one host with the old optimized and current releases. [Repeat benchmark](docs/benchmarks.md#repeat-benchmark-on-the-same-windows-host)
- [x] Profile concurrent HTTP with 8 and 32 keep-alive workers. Isolate the measured cost of chunked response framing in the Windows loopback benchmark. [Comparison and remaining attribution limits](docs/benchmarks.md#concurrent-http-regression-investigation)

## Resource lifecycle and script hosting

Implementation landed in [the resource lifecycle merge](https://github.com/Pandatean/FxServer-Rust/commit/f65e740eb31835b78ff36c53711e77c7d1cb289c).

- [x] Add live discovery and lifecycle commands for `refresh`, `start`, `ensure`, `stop`, and `restart`, including category selection and refresh after removal or relocation. [Server resource commands][upstream-resources]
- [x] Resolve `dependency` and `provide` across start, stop, and restart, including missing and cyclic dependencies and competing providers. [Dependency loader][upstream-dependencies]
- [x] Enforce manifest `game` and `fx_version` requirements and the `/server`, `/onesync`, `/gameBuild`, and `/native` dependency constraints. [Resource admission rules][upstream-resources]
- [x] Expand local Lua script globs from `shared_script` and `server_script` at startup and verify the execution order against stock.
- [x] Load explicit local `@resource/path` Lua scripts into the consuming VM. Compare shared and server script order, resource identity, alias lookup, and continuation after a missing resource or file. [Script loader][upstream-script-loader]
- [x] Gate resource startup on build-task callbacks, expose generated scripts on success, and unregister factories when their owner stops. [Resource build tasks][upstream-build-tasks]
- [x] Run `Citizen.CreateThread`, `Wait`, and `SetTimeout` in the live Lua scheduler and cancel work when its VM stops. [Lua scheduler][upstream-scheduler]
- [x] Implement local event registration, removal, dispatch, and cancellation during startup. Compare argument types, `source`, handler order, and error continuation. [Local event comparison](docs/native-compatibility.md#local-lua-events)
- [x] Resume yielding local event handlers, transfer callable and vector values, and clear registrations on stop or restart. [Resource events][upstream-resource-events] · [Lua scheduler][upstream-scheduler]
- [x] Emit cancellable `onResourceStarting` and the immediate and queued start and stop notifications. [Resource lifecycle][upstream-resource-lifecycle] · [Server resource commands][upstream-resources]
- [x] Implement synchronous startup exports from manifests and Lua registration. Compare arguments, return values, calling resources, reference lifetimes, and missing exports. [Resource export comparison](docs/native-compatibility.md#resource-exports-and-function-references)
- [x] Resume yielding export callbacks, transfer callable and vector values, and invalidate cached exports and references when the provider stops or restarts. [Lua scheduler][upstream-scheduler] · [Lua host][upstream-lua-host]
- [x] Track Cfx Lua runtime helpers and JavaScript and C# host coverage in the [script host compatibility table](docs/native-compatibility.md#script-host-coverage).
- [x] Run a standalone CfxLua host fixture for vectors, MessagePack and JSON conversion, script loading, and error traces. Record the observed differences against stock. [Host probe](docs/native-compatibility.md#cfxlua-host-probe)
- [x] Run the new lifecycle and script hosting scenarios on Windows FXServer 38781 with a registration key, capture ordered records, and compare them to the Rust fixtures. [Live comparison](docs/native-compatibility.md#live-resource-lifecycle-and-script-hosting)
- [x] Match the dependency state observed when a successful asynchronous build resumes a waiting resource. [Live verification](docs/native-compatibility.md#live-resource-lifecycle-and-script-hosting)
- [x] Match the initial completion order of the yielding export and local event in the shared fixture. [Live verification](docs/native-compatibility.md#live-resource-lifecycle-and-script-hosting)

## Server configuration and administration

- [x] Load local `+exec server.cfg` files and command-line `+set` inputs using stock command ordering and startup phases. Compare quoting, nested `exec`, duplicated values, early settings, and missing config files. [Startup CFG results](docs/native-compatibility.md#startup-cfg-command-processing)
- [x] Bind config-defined TCP and UDP endpoints and report binding errors at startup. Stock and Rust served two endpoints for each protocol, reported both occupied-port cases, and delivered the `quit` reason to the client. [Live administration comparison](docs/native-compatibility.md#server-configuration-and-administration)
- [x] Implement the live console and resource-owned `RegisterCommand`, `ExecuteCommand`, and command enumeration. The callback source, parsed and raw arguments, resource ownership, and stop cleanup matched stock. [Live administration comparison](docs/native-compatibility.md#server-configuration-and-administration)
- [x] Implement ACE entries and principal inheritance for console users, resources, and players. The tested authorization decisions matched after adding and removing grants and inherited principals. [Live administration comparison](docs/native-compatibility.md#server-configuration-and-administration)

## Native call bridge, console, and storage

- [x] Dispatch 40 startup natives by their pinned hashes through `Citizen.InvokeNative` and compare startup cases against FXServer 38781.
- [x] Add hash dispatch for the named `GetInstanceId()` binding and verify it against FXServer 38781. [Instance ID results](docs/native-compatibility.md#lua-instance-ids)
- [ ] Extend hash dispatch to new native families, the pinned aliases, and pointer and vector results. Seven object-returning hashes and the tested coordinate result forms have stock comparisons. [Object results](docs/native-compatibility.md#object-results-through-the-native-bridge) · [Entity coordinates](docs/onesync-lua-gameplay.md#entity-coordinates)
- [x] Add 23 colshape instantiation, geometry, and query natives with float pointer results for the getters. [Colshape comparison](docs/native-compatibility.md#colshape-natives)
- [ ] Compare live OneSync colshape enter and exit delivery against FXServer 38781 with two connected GTA V clients. Local tests cover clone movement, altitude, type filters, disconnect, and resource stop. [Live colshape behavior](docs/native-compatibility.md#live-colshape-events)
- [x] Beat the stock medians for mixed explicit-result hash dispatch and repeated typed KVP reads in both launch orders. Verify checksums, raw string coercion, and KVP visibility across resource VMs. [Benchmark results](docs/benchmarks.md#direct-hash-dispatch-and-cached-kvp-reads)
- [ ] Verify argument coercion, omitted arguments, result types and counts, output parameters, error text, and side effects against the same stock build.
- [x] Add `GetConvarFloat()` for startup convars and compare decimal and hexadecimal conversions against stock.
- [x] Match the tested hexadecimal `GetConvarFloat()` rounding boundaries against stock, including halfway values, subnormals, overflow, signed zero, and long significands.
- [x] Verify typed reads for live console values and the observed floating-point edge cases. The Windows FXServer 38781 probe matched all 41 records, including hexadecimal rounding from subnormal to normal. [Typed live convar comparison](docs/native-compatibility.md#typed-reads-after-live-console-writes)
- [x] Share startup changes from `SetGameType`, `SetMapName`, `EnableEnhancedHostSupport`, `SetConvar`, and `SetConvarServerInfo` across Lua resources and publish the resulting HTTP status.
- [x] Compare decimal startup convar boundaries, including long significands, exponent limits, signed zero, and rounding ties.
- [x] Match named `GetConvarFloat()` results for NaN payload tokens and infinity in startup convars. [Special float values](docs/native-compatibility.md#special-convar-float-values)
- [x] Preserve the signaling NaN bit in the integer result of hash-based `GetConvarFloat()` calls. [Special float values](docs/native-compatibility.md#special-convar-float-values)
- [x] Make `set`, `setr`, `sets`, and the corresponding Lua setters update the same live convar store. Readback, permission checks, ENet replication and `/info.json` matched the Windows FXServer 38781 probe. [Live convar comparison](docs/native-compatibility.md#live-console-variables-and-replication)
- [x] Register and remove Lua convar listeners during startup. Compare name matching, callback arguments and ordering, and no-op assignments. [Convar listener comparison](docs/native-compatibility.md#convar-change-listeners)
- [x] Apply convar permissions to live notifications and release listeners when a resource stops or restarts. [Live convar comparison](docs/native-compatibility.md#live-console-variables-and-replication)
- [x] Implement typed resource KVP reads and writes, prefix iteration, and deletion. Compare resource isolation, missing keys, numeric return types, and iteration handle behavior. [Server KVP handlers][upstream-kvp]
- [x] Reopen typed resource KVP in a new server process after synchronized writes and an explicit `FlushResourceKvp`. Verify `*NoSync` readback and deletion of persisted keys. [Server KVP handlers][upstream-kvp]
- [x] Compare acknowledged no-sync inserts, overwrites and deletes after abrupt process termination before a flush. [Three-launch recovery probe](tests/kvp_recovery/probe.lua)
- [x] Verify KVP behavior during live resource stop and restart. Nine ordered Windows FXServer 38781 records cover retained values, writes and flushes during resource stop, deletion, prefix scans, and isolation. [Live KVP lifecycle](docs/native-compatibility.md#live-resource-kvp-lifecycle)
- [x] Run the multi-native Lua parity resource through the server executable in `cargo test` and verify that all script groups complete during startup.

## Client sessions and resource delivery

- [x] Bind local UDP discovery alongside HTTP and validate the first FiveM client request in the Rust server. Check discovery fields and admission responses through the CLI.
- [x] Establish a one-player loopback FiveM session from `initConnect` through resource download, ENet, and spawn using a real Windows client. [Live verification](docs/local-fivem-session.md)
- [x] Verify two live GTA V Legacy 3258 clients spawn and observe each other through the Rust LAN server. [Live verification](docs/local-fivem-session.md#two-client-multiplayer-verification)
- [x] Verify that two live GTA V Legacy 3889 clients spawn and observe each other through the Rust loopback server in OneSync mode. [Live verification](docs/local-onesync.md#windows-live-verification)
- [x] Verify automobile creation and position updates, player ladder ascent, and game-generated ped replication between two live GTA V Legacy 3889 clients. [Entity probe](docs/local-onesync.md#entity-probe-results)
- [x] Verify a client-owned car handoff and a mounted vehicle weapon's remote damage with two live GTA V Legacy 3889 clients under injected delay and loss. [Driving probe](docs/local-onesync.md#driving-probe-results)
- [x] Verify that the effect from a real player pistol shot appears at the shooter-reported impact coordinates on a second live 3889 client. [Pistol probe](docs/local-onesync.md#player-pistol-impacts)
- [ ] Run the native pistol damage probe against stationary, moving, and covered targets on direct and delayed connections. [Pending live verification](docs/local-onesync.md#pending-live-verification)
- [ ] Verify OneSync entity streaming, occupied vehicle migration on owner disconnect, and clone removal after burst loss with two live 3889 clients. [Pending live verification](docs/local-onesync.md#pending-live-verification)
- [ ] Observe multipart clone frames and recovery after fragment loss under population load. Verify that population coverage follows the player's vehicle during sustained driving. [Pending live verification](docs/local-onesync.md#pending-live-verification)
- [x] Negotiate 13-bit or opt-in 16-bit object IDs in the fixed-slot local OneSync mode. Verify HTTP admission, object grants, client clones, and acknowledgments with ENet peers. [Mode and packet widths](docs/onesync-wire.md#mode-and-packet-widths)
- [x] Run the built-in outfit replication probe on two GTA V Legacy 3889 clients. Both clients observed the same model, component, drawable, and texture. [Outfit replication](docs/local-onesync.md#outfit-replication)
- [ ] Verify OneSync spawn and mutual visibility on other supported GTA V builds.
- [ ] Verify signed admission with a registered Cfx.re server and compare incompatible build or protocol responses and cleanup when a client cancels or loses the connection during setup. [Connection method][upstream-connect] · [Game server][upstream-game-server]
- [ ] Implement `playerConnecting` deferrals and cancellation. Compare accept and reject outcomes, multi-resource progress, handover data, and the transition from a temporary `source` to the joined player ID. [Connection method][upstream-connect] · [Deferrals][upstream-deferrals]
- [ ] Maintain the player registry and its natives across join, normal exit, server drop, and reconnect. With two real clients, verify `playerJoining` and `playerDropped` ordering, player enumeration, identifiers, and cleanup. [Game server][upstream-game-server] · [Player natives][upstream-player-natives]
- [x] Implement the roster queries `GetNumPlayerIndices`, `GetPlayerFromIndex`, `DoesPlayerExist`, and `GetPlayerName` by name and hash. [Player roster](docs/native-compatibility.md#player-roster)
- [x] Read the connected player's GUID and TCP endpoint by name and hash. [Player identity queries](docs/native-compatibility.md#player-identity-queries)
- [x] Read actual ENet round-trip time, last received message age, and online time by name and hash. [Player connection metrics](docs/native-compatibility.md#player-connection-metrics)
- [x] Expose the validated loopback endpoint as the player IP identifier, with indexed and typed lookups by name and hash. [Player session identifiers](docs/native-compatibility.md#player-session-identifiers)
- [x] Resolve `player:` state bag names through the connected player registry by name and hash. [Player state bag name lookup](docs/native-compatibility.md#player-state-bag-name-lookup)
- [x] Build resource packages from manifest `files`, shared scripts, and client scripts. Five stock records matched, including archive bytes and advertised hashes before and after restart, and `server_only` and stopped-resource exclusions. [Resource package comparison](docs/native-compatibility.md#client-resource-packages)
- [x] Serve resource downloads and streamed assets. GTA V Legacy 3889 verified a clean download, reuse from the local cache after relaunch, and a new archive after a resource refresh. Authenticated HTTP tests check streamed bytes, hashes, live refresh, and missing assets. [Download evidence](docs/native-compatibility.md#client-resource-downloads-and-streaming)
- [x] Support per-resource file server selection and invalidation on configuration changes. Six authenticated client configuration records matched after adding and removing live `fileserver` mappings. [File server comparison](docs/native-compatibility.md#per-resource-file-servers)

## Network events and OneSync

The current live baseline is loopback GTA V Legacy 3889 with non-big
OneSync. The checked items describe implemented behavior in this checkout. See
[WORKING.md](WORKING.md) for in-progress and reviewed branches before
claiming an item.

- [x] Connect live Lua resource events to authenticated clients and support the first Lua-driven OneSync gameplay path with `CreateVehicle`, entity and scope events, routing bucket moves, and server-written state bags. [Local gameplay probe](docs/onesync-lua-gameplay.md)
- [x] Match global state bag change callbacks across named and hash registration, filter matching, removal, and resource restart. [Stock callback comparison](docs/onesync-lua-gameplay.md#state-bag-change-handlers)

### Entity creation, ownership, and scope

- [ ] Compare server-created vehicles and objects, owner assignment, and state bag visibility with two stock GTA V clients. [Implementation and local checks](docs/onesync-server-entities.md)
- [ ] Compare explicit deletion, orphan modes, owner disconnect and retargeting with stock GTA V clients. [Local lifecycle checks](docs/onesync-server-entities.md)
- [ ] Compare boat, aircraft, trailer, train, object and door clones with stock clients. Check linked train carriages, controller changes and removal. [Implemented clone schemas](docs/onesync-server-entities.md)
- [ ] Compare the timing, arguments, and visibility of `entityCreating`, `entityCreated`, `entityRemoved`, `playerEnteredScope`, `playerLeftScope`, and the player/entity bucket change events. Verify cancellation, late join, and scope reentry without duplicate notifications. [OneSync state][upstream-onesync] · [OneSync natives][upstream-onesync-natives]
- [ ] Compare culling overrides against stock while crossing the distance and bucket boundaries. Verify the world-grid exception. [Local Lua and clone checks](docs/onesync-wire.md#culling-overrides)
- [ ] Compare population deltas and bucket transitions, including occupied vehicles and disabled population, with stock clients. [Population wire evidence](docs/local-onesync.md) · [Lockdown branch ready for review](https://github.com/Pandatean/FxServer-Rust/commit/8b2924f)
- [ ] Compare GTA V network array updates with stock clients. Local ENet tests covered late join, binary payloads, bucket isolation and release on disconnect. [Wire format and limits](docs/onesync-wire.md#synchronized-arrays)
- [ ] Expand the OneSync RPC bridge beyond entity transforms and `CreateVehicle`. [Transform payload and owner tests](docs/onesync-transform-rpc.md) Use the 78 inventoried RPC definitions and verify each family with connected clients. Cover target selection, missing or changing owners, pending creations, result types, and observable client effects. [Native inventory](docs/server-native-inventory.csv) · [Server RPC implementation][upstream-onesync-rpc]

### State bags

[Two-client comparison fixture and rate trials](docs/onesync-lua-gameplay.md#live-state-bag-comparison-fixture)

- [x] Compare client-originated V2 state bag writes, ownership changes, and rate-limit outcomes against FXServer 38781 with two GTA V Legacy 3889 clients. The legacy ingress check uses local ENet coverage. The project owner closed the live legacy comparison because the test clients negotiate V2. [Live state bag comparison](docs/onesync-lua-gameplay.md#live-state-bag-comparison-fixture)
- [x] Compare live entity and player bags, filters, callback order, scope replay and deletion with stock. Both runtimes produced the same 19 ordered records with two GTA V Legacy 3889 clients. [Live state bag comparison](docs/onesync-lua-gameplay.md#live-state-bag-comparison-fixture)

### Network events and voice

- [ ] Extend the stock comparison for registered client/server Lua events. Cover MessagePack, sender context, targeted delivery, broadcasts, registration, ordering and rate limits with two stock clients. [Local event budget evidence](docs/onesync-wire.md#regular-resource-event-limits) [Server event routing][upstream-resources] · [Lua scheduler][upstream-scheduler]
- [ ] Compare bidirectional latent event delivery with stock. Local ENet covers throttling, duplicate fragments, binary data and reconnect. [Local verification](docs/latent-resource-events.md)
- [ ] Expand stock OneSync game-event coverage beyond vehicle component control request and reply. Compare additional callback families, request-control policy and blocking options with stock clients. [Local cancellable event verification](docs/onesync-game-events.md)
- [x] Run opt-in local TLS Mumble control and tunneled channel audio for admitted players. Verify channels, mute changes, and reconnect cleanup. [Local voice evidence](docs/local-mumble-voice.md)
- [ ] Compare built-in Mumble voice against FXServer 38781 with two GTA V Legacy 3889 clients. Verify UDP media, proximity, whispers, listeners, and external voice-server coexistence. [Voice server natives][upstream-voice]

### Protocol modes and live verification

- [ ] Verify stock big mode and fixed-slot modes with real clients. Local ENet tests cover negotiation, extended client and server IDs, and vehicle-component event widths. [Mode and packet widths](docs/onesync-wire.md#mode-and-packet-widths)
- [ ] Compare the clone acknowledgment styles with two stock GTA V clients under induced packet loss. Local NAK tests cover missing fragments, updates and removals, stale acknowledgments, scope events and ID reuse. [Recovery tests](docs/onesync-wire.md)
- [ ] Run the local Lua gameplay fixture on stock Windows FXServer 38781 with equivalent spawn, OneSync, and resource settings. Compare ordered results for event delivery, vehicle creation, bucket reentry, state bags, cancellation, and owner disconnect. [Gameplay probe](docs/onesync-lua-gameplay.md)

## Script HTTP, public status, and diagnostics

- [x] Implement resource-scoped `SetHttpHandler`. Five stock records matched for request metadata, text and binary bodies, cancellation, response headers, and removal on resource stop. [HTTP handler comparison](docs/native-compatibility.md#resource-scoped-http-handlers)
- [x] Implement outbound script HTTP requests and callback delivery. Nine stock records matched for redirects, response bytes and headers, errors, native entry points, and suppression of callbacks after resource stop. [Outbound HTTP comparison](docs/native-compatibility.md#outbound-script-http-requests)
- [x] Publish live `/info.json`, `/dynamic.json`, and `/players.json` as resources, convars, and players change. Version propagation, roster privacy, and `sv_playersToken` rotation matched the Windows FXServer 38781 probe. [Live status comparison](docs/native-compatibility.md#live-status-and-player-privacy)
- [ ] Match server listing heartbeat, privacy settings, and fallback status data through supported Cfx registration. Compare the payload with a controlled receiver before checking normal listing visibility with an authorized test server. [Listing heartbeat][upstream-game-server]
- [x] Implement profiler recording and export, including script scopes and `/profileData.json`. Eight Windows FXServer 38781 records matched, and Perfetto opened both traces with the nested Lua scopes attributed to their resource. [Trace comparison](docs/native-compatibility.md#script-profiler-recording-and-export) [Profiler][upstream-profiler] · [Profile endpoint][upstream-status]
- [x] Format supplied frames and the startup Lua call stack through `FormatStackTrace`. [Stack trace comparison](docs/native-compatibility.md#formatstacktrace)
- [ ] Compare stack traces across scheduler boundaries and runtime transitions when those hosts are available.
- [x] Add tick and resource metrics plus the `/perf` endpoint. Eight Windows FXServer 38781 records matched for tick histogram structure, live authentication, and loopback requests. [Metrics comparison and rate-limit difference](docs/native-compatibility.md#live-server-metrics)
- [x] Report stalled script and game transport loops, including the active Lua resource or callback. Verify warning and watchdog termination with a controlled Lua callback stall in an isolated server process. [Watchdog verification](docs/native-compatibility.md#server-loop-watchdog) · [Stock watchdog][upstream-watchdog]

## Release gates

- [x] Audit the checked canonical names against the functions registered in a startup Lua VM.
- [x] Exercise the 19 startup query and file bindings from the dev compatibility batch in the checked-in stock comparison.
- [ ] Bind every canonical name and all four aliases in the pinned inventory. Audit the full Lua surface.
- [ ] Maintain a live comparison case for every implemented native. Cover ordinary input, edge input, and state transitions or client effects where applicable.
- [ ] Pass the full reference comparison with equivalent configuration, resource registry, and client scenarios. Record the exact FXServer build, Rust revision, platform, and comparison output.
- [ ] Keep a repeatable two-client test session for the shipped protocol and OneSync modes. Record the client build, fixtures, settings, and which normal and failure scenarios passed against stock.
- [ ] Pass formatting, Clippy, debug and release tests, and an end-to-end startup check on each supported platform.
- [ ] Re-run the unchanged status and Lua benchmark after performance work. Publish native timings, HTTP throughput, latency, checksums, and any regressions in the English README.
- [ ] Assign each native family to an isolated development branch, review its evidence, and commit and push each verified change.

### Local verification commands

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
python -B -m unittest discover -s tests -p test_native_parity.py
python -B tools/native_inventory.py
```

[upstream]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08
[upstream-resources]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp
[upstream-dependencies]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp
[upstream-script-loader]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptingComponent.cpp
[upstream-build-tasks]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceBuildTasks.cpp
[upstream-scheduler]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua
[upstream-resource-events]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceEventComponent.cpp
[upstream-resource-lifecycle]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/Resource.cpp
[upstream-lua-host]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp
[upstream-server-startup]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp
[upstream-console]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/Console.Commands.cpp
[upstream-resource-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp
[upstream-ace]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/se/Security.cpp
[upstream-convars]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/Console.Variables.cpp
[upstream-convar-replication]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerConsoleReplication.cpp
[upstream-console-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp
[upstream-kvp]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp
[upstream-connect]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp
[upstream-deferrals]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientDeferral.cpp
[upstream-player-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp
[upstream-game-server]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp
[upstream-package]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceFilesComponent.cpp
[upstream-client-config]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GetConfigurationMethod.cpp
[upstream-downloads]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/FilesHttpHandler.cpp
[upstream-streams]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceStreamComponent.cpp
[upstream-reassembly]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/EventReassemblyComponent.cpp
[upstream-onesync]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp
[upstream-server-entity-creation]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L3285
[upstream-array-updates]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ArrayUpdatePacketHandler.cpp
[upstream-onesync-rpc]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp
[upstream-state-bag-packets]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/StateBagPacketHandler.cpp
[upstream-net-game-events]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/NetGameEventPacketHandler.cpp
[upstream-onesync-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp
[upstream-state-bags]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/StateBagComponent.cpp
[upstream-voice]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/ServerMumbleVoice.cpp
[upstream-resource-http]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceHttpHandler.cpp
[upstream-outbound-http]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/HttpScriptFunctions.cpp
[upstream-status]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp
[upstream-profiler]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/Profiler.cpp
[upstream-perf]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PerfHttpHandler.cpp
[upstream-watchdog]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerWatchdog.cpp

## Native-by-native checklist

Check a native here when its named Lua binding is available in the runtime.
The release gates above track full compatibility. Hashes and RPC mappings
are in the [canonical inventory](docs/server-native-inventory.csv).

<details>
<summary>A–F (51 natives)</summary>

- [ ] `AddBlipForArea`
- [ ] `AddBlipForCoord`
- [ ] `AddBlipForEntity`
- [ ] `AddBlipForRadius`
- [x] `AddConvarChangeListener`
- [ ] `AddPedDecorationFromHashes`
- [x] `AddStateBagChangeHandler`
- [ ] `ApplyForceToEntity`
- [ ] `CanPlayerStartCommerceSession`
- [x] `CancelEvent`
- [ ] `ClearPedProp`
- [ ] `ClearPedSecondaryTask`
- [ ] `ClearPedTasks`
- [ ] `ClearPedTasksImmediately`
- [ ] `ClearPlayerWantedLevel`
- [x] `CreateColshapeCircle`
- [x] `CreateColshapeCuboid`
- [x] `CreateColshapeCylinder`
- [x] `CreateColshapePolygon`
- [x] `CreateColshapeRectangle`
- [x] `CreateColshapeSphere`
- [ ] `CreateObject`
- [x] `CreateObjectNoOffset`
- [ ] `CreatePed`
- [ ] `CreatePedInsideVehicle`
- [x] `CreateVehicle`
- [x] `CreateVehicleServerSetter`
- [x] `DeleteColshape`
- [x] `DeleteEntity`
- [x] `DeleteFunctionReference`
- [x] `DeleteResourceKvp`
- [x] `DeleteResourceKvpNoSync`
- [ ] `DeleteTrain`
- [ ] `DoesBoatSinkWhenWrecked`
- [x] `DoesColshapeExist`
- [x] `DoesEntityExist`
- [x] `DoesPlayerExist`
- [ ] `DoesPlayerOwnSku`
- [ ] `DoesPlayerOwnSkuExt`
- [ ] `DoesTrainStopAtStations`
- [ ] `DropPlayer`
- [x] `DuplicateFunctionReference`
- [x] `EnableEnhancedHostSupport`
- [x] `EndFindKvp`
- [x] `EnsureEntityStateBag`
- [x] `ExecuteCommand`
- [x] `FindKvp`
- [ ] `FlagServerAsPrivate`
- [x] `FlushResourceKvp`
- [x] `FormatStackTrace`
- [x] `FreezeEntityPosition`

</details>

<details>
<summary>G (172 natives)</summary>

- [ ] `GetAirDragMultiplierForPlayersVehicle`
- [ ] `GetAllObjects`
- [x] `GetAllPeds`
- [x] `GetAllVehicles`
- [ ] `GetBlipSprite`
- [x] `GetColshapeCircleData`
- [x] `GetColshapeCuboidData`
- [x] `GetColshapeCylinderData`
- [x] `GetColshapePolygonData`
- [x] `GetColshapeRectangleData`
- [x] `GetColshapeSphereData`
- [ ] `GetConsoleBuffer`
- [x] `GetConvar`
- [x] `GetConvarBool`
- [x] `GetConvarFloat`
- [x] `GetConvarInt`
- [ ] `GetCurrentPedWeapon`
- [x] `GetCurrentResourceName`
- [ ] `GetEntitiesInRadius`
- [ ] `GetEntityAttachedTo`
- [x] `GetEntityCollisionDisabled`
- [x] `GetEntityCoords`
- [x] `GetEntityFromStateBagName`
- [x] `GetEntityHeading`
- [x] `GetEntityHealth`
- [x] `GetEntityMaxHealth`
- [x] `GetEntityModel`
- [x] `GetEntityOrphanMode`
- [x] `GetEntityPopulationType`
- [ ] `GetEntityRemoteSyncedScenesAllowed`
- [x] `GetEntityRotation`
- [x] `GetEntityRotationVelocity`
- [x] `GetEntityRoutingBucket`
- [x] `GetEntityScript`
- [x] `GetEntitySpeed`
- [x] `GetEntityType`
- [x] `GetEntityVelocity`
- [x] `GetGameBuildNumber`
- [x] `GetGameName`
- [x] `GetGamePool`
- [x] `GetGameTimer`
- [x] `GetHashKey`
- [ ] `GetHeliBodyHealth`
- [ ] `GetHeliDisableExplodeFromBodyDamage`
- [ ] `GetHeliEngineHealth`
- [ ] `GetHeliGasTankHealth`
- [ ] `GetHeliMainRotorDamageScale`
- [ ] `GetHeliMainRotorHealth`
- [ ] `GetHeliPitchControl`
- [ ] `GetHeliRearRotorDamageScale`
- [ ] `GetHeliRearRotorHealth`
- [ ] `GetHeliRollControl`
- [ ] `GetHeliTailRotorDamageScale`
- [ ] `GetHeliTailRotorHealth`
- [ ] `GetHeliThrottleControl`
- [ ] `GetHeliYawControl`
- [ ] `GetHostId`
- [x] `GetInstanceId`
- [x] `GetInvokingResource`
- [ ] `GetIsHeliEngineRunning`
- [x] `GetIsVehicleEngineRunning`
- [x] `GetIsVehiclePrimaryColourCustom`
- [x] `GetIsVehicleSecondaryColourCustom`
- [ ] `GetLandingGearState`
- [x] `GetLastPedInVehicleSeat`
- [ ] `GetMount`
- [x] `GetNetTypeFromEntity`
- [x] `GetNumPlayerIdentifiers`
- [x] `GetNumPlayerIndices`
- [ ] `GetNumPlayerTokens`
- [x] `GetNumResourceMetadata`
- [x] `GetNumResources`
- [x] `GetPasswordHash`
- [x] `GetPedArmour`
- [x] `GetPedCauseOfDeath`
- [x] `GetPedDesiredHeading`
- [x] `GetPedInVehicleSeat`
- [x] `GetPedMaxHealth`
- [ ] `GetPedRelationshipGroupHash`
- [ ] `GetPedScriptTaskCommand`
- [ ] `GetPedScriptTaskStage`
- [x] `GetPedSourceOfDamage`
- [x] `GetPedSourceOfDeath`
- [ ] `GetPedSpecificTaskType`
- [ ] `GetPedStealthMovement`
- [ ] `GetPlayerCameraRotation`
- [x] `GetPlayerEndpoint`
- [ ] `GetPlayerFakeWantedLevel`
- [ ] `GetPlayerFocusPos`
- [x] `GetPlayerFromIndex`
- [x] `GetPlayerFromStateBagName`
- [x] `GetPlayerGuid`
- [x] `GetPlayerIdentifier`
- [x] `GetPlayerIdentifierByType`
- [ ] `GetPlayerInvincible`
- [x] `GetPlayerLastMsg`
- [ ] `GetPlayerMaxArmour`
- [ ] `GetPlayerMaxHealth`
- [ ] `GetPlayerMeleeWeaponDamageModifier`
- [x] `GetPlayerName`
- [x] `GetPlayerPed`
- [ ] `GetPlayerPeerStatistics`
- [x] `GetPlayerPing`
- [x] `GetPlayerRoutingBucket`
- [ ] `GetPlayerTeam`
- [ ] `GetPlayerTimeInPursuit`
- [x] `GetPlayerTimeOnline`
- [ ] `GetPlayerToken`
- [ ] `GetPlayerWantedCentrePosition`
- [ ] `GetPlayerWantedLevel`
- [ ] `GetPlayerWeaponDamageModifier`
- [ ] `GetPlayerWeaponDefenseModifier`
- [ ] `GetPlayerWeaponDefenseModifier_2`
- [x] `GetRegisteredCommands`
- [x] `GetResourceByFindIndex`
- [x] `GetResourceCommands`
- [x] `GetResourceKvpFloat`
- [x] `GetResourceKvpInt`
- [x] `GetResourceKvpString`
- [x] `GetResourceMetadata`
- [x] `GetResourcePath`
- [x] `GetResourceState`
- [ ] `GetSeatPedIsUsing`
- [ ] `GetSelectedPedWeapon`
- [x] `GetStateBagKeys`
- [x] `GetStateBagValue`
- [ ] `GetThrusterSideRcsThrottle`
- [ ] `GetThrusterThrottle`
- [ ] `GetTrainBackwardCarriage`
- [ ] `GetTrainCarriageEngine`
- [ ] `GetTrainCarriageIndex`
- [ ] `GetTrainCruiseSpeed`
- [ ] `GetTrainDirection`
- [ ] `GetTrainForwardCarriage`
- [ ] `GetTrainState`
- [ ] `GetTrainTrackIndex`
- [x] `GetVehicleBodyHealth`
- [x] `GetVehicleColours`
- [x] `GetVehicleCustomPrimaryColour`
- [x] `GetVehicleCustomSecondaryColour`
- [x] `GetVehicleDashboardColour`
- [x] `GetVehicleDirtLevel`
- [x] `GetVehicleDoorLockStatus`
- [x] `GetVehicleDoorStatus`
- [x] `GetVehicleDoorsLockedForPlayer`
- [x] `GetVehicleEngineHealth`
- [x] `GetVehicleExtraColours`
- [ ] `GetVehicleFlightNozzlePosition`
- [x] `GetVehicleHandbrake`
- [ ] `GetVehicleHeadlightsColour`
- [ ] `GetVehicleHomingLockonState`
- [x] `GetVehicleHornType`
- [x] `GetVehicleInteriorColour`
- [x] `GetVehicleLightsState`
- [x] `GetVehicleLivery`
- [ ] `GetVehicleLockOnTarget`
- [x] `GetVehicleNeonColour`
- [ ] `GetVehicleNeonEnabled`
- [x] `GetVehicleNumberPlateText`
- [x] `GetVehicleNumberPlateTextIndex`
- [x] `GetVehiclePedIsIn`
- [x] `GetVehiclePetrolTankHealth`
- [x] `GetVehicleRadioStationIndex`
- [x] `GetVehicleRoofLivery`
- [x] `GetVehicleSteeringAngle`
- [x] `GetVehicleTotalRepairs`
- [x] `GetVehicleType`
- [x] `GetVehicleTyreSmokeColor`
- [x] `GetVehicleWheelType`
- [x] `GetVehicleWindowTint`
- [ ] `GiveWeaponComponentToPed`
- [ ] `GiveWeaponToPed`

</details>

<details>
<summary>H–R (70 natives)</summary>

- [ ] `HasEntityBeenMarkedAsNoLongerNeeded`
- [ ] `HasVehicleBeenDamagedByBullets`
- [x] `HasVehicleBeenOwnedByPlayer`
- [x] `IsAceAllowed`
- [ ] `IsBoatAnchoredAndFrozen`
- [ ] `IsBoatWrecked`
- [x] `IsColshapeCircle`
- [x] `IsColshapeCuboid`
- [x] `IsColshapeCylinder`
- [x] `IsColshapeEntityTypeSet`
- [x] `IsColshapePolygon`
- [x] `IsColshapeRectangle`
- [x] `IsColshapeSphere`
- [x] `IsDuplicityVersion`
- [x] `IsEntityPositionFrozen`
- [x] `IsEntityVisible`
- [ ] `IsFlashLightOn`
- [ ] `IsHeliTailBoomBreakable`
- [ ] `IsHeliTailBoomBroken`
- [x] `IsPedAPlayer`
- [ ] `IsPedHandcuffed`
- [ ] `IsPedInAnyVehicle`
- [ ] `IsPedInVehicle`
- [ ] `IsPedOnMount`
- [ ] `IsPedRagdoll`
- [ ] `IsPedStrafing`
- [ ] `IsPedUsingActionMode`
- [x] `IsPlayerAceAllowed`
- [ ] `IsPlayerCommerceInfoLoaded`
- [ ] `IsPlayerCommerceInfoLoadedExt`
- [ ] `IsPlayerEvadingWantedLevel`
- [ ] `IsPlayerInFreeCamMode`
- [ ] `IsPlayerUsingSuperJump`
- [x] `IsPointInsideColshape`
- [x] `IsPrincipalAceAllowed`
- [ ] `IsTrainCaboose`
- [x] `IsVehicleEngineStarting`
- [ ] `IsVehicleExtraTurnedOn`
- [x] `IsVehicleSirenOn`
- [x] `IsVehicleTyreBurst`
- [ ] `IsVehicleWindowIntact`
- [ ] `LoadPlayerCommerceData`
- [ ] `LoadPlayerCommerceDataExt`
- [x] `LoadResourceFile`
- [x] `MumbleCreateChannel`
- [x] `MumbleIsPlayerMuted`
- [x] `MumbleSetPlayerMuted`
- [x] `NetworkGetEntityFromNetworkId`
- [x] `NetworkGetEntityOwner`
- [x] `NetworkGetFirstEntityOwner`
- [x] `NetworkGetNetworkIdFromEntity`
- [ ] `NetworkGetVoiceProximityOverrideForPlayer`
- [x] `PerformHttpRequestInternal`
- [x] `PerformHttpRequestInternalEx`
- [ ] `PrintStructuredTrace`
- [x] `ProfilerEnterScope`
- [x] `ProfilerExitScope`
- [x] `ProfilerIsRecording`
- [x] `RegisterCommand`
- [ ] `RegisterConsoleListener`
- [x] `RegisterResourceAsEventHandler`
- [ ] `RegisterResourceAsset`
- [x] `RegisterResourceBuildTaskFactory`
- [ ] `RemoveAllPedWeapons`
- [ ] `RemoveBlip`
- [x] `RemoveConvarChangeListener`
- [x] `RemoveStateBagChangeHandler`
- [ ] `RemoveWeaponComponentFromPed`
- [ ] `RemoveWeaponFromPed`
- [ ] `RequestPlayerCommerceSession`

</details>

<details>
<summary>S–Z (92 natives)</summary>

- [x] `SaveResourceFile`
- [ ] `ScanResourceRoot`
- [ ] `ScheduleResourceTick`
- [ ] `SetBlipSprite`
- [x] `SetColshapeEntityType`
- [x] `SetConvar`
- [x] `SetConvarReplicated`
- [x] `SetConvarServerInfo`
- [ ] `SetCurrentPedWeapon`
- [x] `SetEntityCoords`
- [x] `SetEntityDistanceCullingRadius`
- [x] `SetEntityHeading`
- [ ] `SetEntityIgnoreRequestControlFilter`
- [x] `SetEntityOrphanMode`
- [ ] `SetEntityRemoteSyncedScenesAllowed`
- [x] `SetEntityRotation`
- [x] `SetEntityRoutingBucket`
- [x] `SetEntityVelocity`
- [x] `SetGameType`
- [x] `SetHttpHandler`
- [x] `SetMapName`
- [ ] `SetPedAmmo`
- [ ] `SetPedArmour`
- [ ] `SetPedCanRagdoll`
- [ ] `SetPedComponentVariation`
- [ ] `SetPedConfigFlag`
- [ ] `SetPedDefaultComponentVariation`
- [ ] `SetPedEyeColor`
- [ ] `SetPedFaceFeature`
- [ ] `SetPedHairTint`
- [ ] `SetPedHeadBlendData`
- [ ] `SetPedHeadOverlay`
- [ ] `SetPedHeadOverlayColor`
- [ ] `SetPedIntoVehicle`
- [ ] `SetPedPropIndex`
- [ ] `SetPedRandomComponentVariation`
- [ ] `SetPedRandomProps`
- [ ] `SetPedResetFlag`
- [ ] `SetPedToRagdoll`
- [ ] `SetPedToRagdollWithFall`
- [ ] `SetPlayerControl`
- [x] `SetPlayerCullingRadius`
- [ ] `SetPlayerInvincible`
- [ ] `SetPlayerModel`
- [ ] `SetPlayerName`
- [x] `SetPlayerRoutingBucket`
- [ ] `SetPlayerWantedLevel`
- [x] `SetResourceKvp`
- [x] `SetResourceKvpFloat`
- [x] `SetResourceKvpFloatNoSync`
- [x] `SetResourceKvpInt`
- [x] `SetResourceKvpIntNoSync`
- [x] `SetResourceKvpNoSync`
- [x] `SetRoutingBucketEntityLockdownMode`
- [x] `SetRoutingBucketPopulationEnabled`
- [x] `SetStateBagValue`
- [ ] `SetVehicleAlarm`
- [ ] `SetVehicleBodyHealth`
- [ ] `SetVehicleColourCombination`
- [ ] `SetVehicleColours`
- [ ] `SetVehicleCustomPrimaryColour`
- [ ] `SetVehicleCustomSecondaryColour`
- [ ] `SetVehicleDirtLevel`
- [ ] `SetVehicleDoorBroken`
- [ ] `SetVehicleDoorsLocked`
- [ ] `SetVehicleNumberPlateText`
- [x] `StartFindKvp`
- [ ] `StartResource`
- [x] `StateBagHasKey`
- [ ] `StopResource`
- [ ] `TaskCombatPed`
- [ ] `TaskDriveBy`
- [ ] `TaskEnterVehicle`
- [ ] `TaskEveryoneLeaveVehicle`
- [ ] `TaskGoStraightToCoord`
- [ ] `TaskGoToCoordAnyMeans`
- [ ] `TaskGoToEntity`
- [ ] `TaskHandsUp`
- [ ] `TaskLeaveAnyVehicle`
- [ ] `TaskLeaveVehicle`
- [ ] `TaskPlayAnim`
- [ ] `TaskPlayAnimAdvanced`
- [ ] `TaskReactAndFleePed`
- [ ] `TaskShootAtCoord`
- [ ] `TaskShootAtEntity`
- [ ] `TaskWarpPedIntoVehicle`
- [ ] `TempBanPlayer`
- [x] `TriggerClientEventInternal`
- [x] `TriggerEventInternal`
- [x] `TriggerLatentClientEventInternal`
- [x] `VerifyPasswordHash`
- [x] `WasEventCanceled`

</details>

### Lua aliases

- [ ] `ApplyPedOverlay` → `AddPedDecorationFromHashes`
- [ ] `N_0xce5d0e5e315db238` → `AddBlipForArea`
- [ ] `SetPedDecoration` → `AddPedDecorationFromHashes`
- [ ] `SetPedHairColor` → `SetPedHairTint`
