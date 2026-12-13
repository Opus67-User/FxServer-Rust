# FxServer-Rust DONE

Completed milestones and available Lua bindings for Windows FXServer 38781.
The [local Cfx worker](docs/asset-escrow.md#trusted-lua-resources) ran the protected tuff-hud server export and plaintext shared Lua before and after HUD restart on Windows builds 38781 and 38790. The [encrypted shared Lua check](docs/asset-escrow.md#encrypted-shared-lua) passed with an isolated RoadPhone Pro fixture on 38781.

See the [open roadmap](TODO.md) and [compatibility findings](docs/native-compatibility.md).

## Local listeners and resource delivery

- [x] Match stock TCP listener policies and HTTP negotiation. Compare the implemented `net_tcpConnLimit` against stock, then verify connection timeout, trusted proxy ranges and HTTP/1.1 versus optional HTTP/2 over TLS on the advertised endpoint. Compare the negotiated protocol and observable close/reconnect behavior. [Local TCP limit evidence](docs/native-compatibility.md#per-address-tcp-connection-limit) · [Stock listener sources](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-net/src)
- [x] Compare the local UDP `getstatus` reply against stock and add authenticated RCON alongside `getinfo`. Compare returned player/status fields, disabled RCON, an authorized read-only command and its console output. [Local UDP status checks](docs/native-compatibility.md#loopback-udp-status) · [Stock game server](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp)
- [x] Compare the implemented `sv_httpFileServerProxyOnly` rule against stock. Run a direct client and a configured proxy against a stream file and `resource.rpf`, including the archive exception. [Local download policy checks](docs/native-compatibility.md#proxy-only-resource-downloads) · [Stock download handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/FilesHttpHandler.cpp)

## Resource hosts, built-ins and persistence

- [x] Verify cross-resource managed events, additional native results and cleanup during non-tick background tasks beyond the classic local event and delay checks. [Managed results](docs/resource-host-comparison.md#classic-managed-execution)
- [x] Extend the [opt-in Node host](docs/node-runtime.md) beyond the [stock fixtures](docs/node-runtime.md#stock-windows-38781-comparison) for conditional resolution, ESM, binary values, native dispatch and asynchronous callbacks. Extend the [local SQL checks](docs/local-mysql.md) to additional transaction and restart scenarios beyond the [SQL value checks](docs/local-mysql.md#sql-values-on-windows), and compare event and export behavior with 38781. [Host checks](docs/runtime-verification.md#integrated-runtime-follow-up) [Node results](docs/resource-host-comparison.md#node-modules-and-callbacks) and [Transactions and framework results](docs/resource-host-comparison.md#sql-and-frameworks)
- [x] Extend the [classic managed starter](docs/mono-runtime.md) to support dependency resolution, tick cadence under load, event arguments, native results and cleanup across pending callbacks. Compare supported Mono and v2 behavior with 38781. [Host checks](docs/runtime-verification.md#host-execution) [Managed results](docs/resource-host-comparison.md#classic-managed-execution)
- [x] Compare multiple providers of the same alias, additional virtual devices and concurrent stream visibility after the [mounted resource and refresh checks](docs/native-compatibility.md#resource-streams-and-live-mounts). [Stock VFS](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/vfs-impl-server/src) [20 paired records](docs/resource-host-comparison.md#mounts-and-concurrent-writes)
- [x] Compare embedded Lua JSON options and malformed input, MessagePack options, extensions and buffered packers, vector identity, diagnostics and load readers. All 116 records matched. [Lua records](docs/resource-host-comparison.md#embedded-lua)
- [x] Resolve the remaining full traceback difference in the [embedded Lua comparison](docs/resource-host-comparison.md#embedded-lua). Compare nested errors and scheduler frames without weakening the VM limits. All 24 [additional records](tests/fixtures/traceback/) matched. See the [host probe](docs/native-compatibility.md#cfxlua-host-probe), [JSON defaults](docs/native-compatibility.md#json-module-defaults), [MessagePack](docs/server-msgpack.md) and [vectors](docs/server-vectors.md).
- [x] Compare first build, cached restart, failure, repair and client packages using stock yarn and webpack and a trusted external Rust prebuild step. Check chat selection and UI file access after refresh and restart. [Build and chat results](docs/resource-host-comparison.md#builders-and-chat)
- [x] Compare no-CFG dashboard startup and exercise restored warnings, ban targeting and shutdown admission in the portable monitor. [Monitor results](docs/resource-host-comparison.md#portable-txadmin)

## OneSync blip lifecycle

- [x] Remove server-created markers across repeated calls and client reconnects using local handles keyed by the server token. [Two-player observations](docs/onesync-transform-rpc.md#repeated-blip-removal-after-reconnect)

## Windows release preview

- [x] Package a prebuilt local server and verify txAdmin 8.1.2 launch, heartbeat, HTTP status and one real client. [Setup and test scope](docs/txadmin.md#portable-windows-preview)

## Node packages and character persistence

- [x] Run supported server natives by name and hash from JavaScript and use the same host for compiled TypeScript. Both probes called the local `ox_lib` SQLite export and returned `42`. [Node native and TypeScript checks](docs/node-runtime.md#server-natives-and-compiled-typescript)
- [x] Support [Node version selection and installed CommonJS packages](docs/node-runtime.md#node-version-selection) and compare conditional package exports with stock build 38781.
- [x] Report the local OneSync mode at startup and compare single-client QBCore and ESX character save and reload plus Qbox offline persistence. [Dependencies, fixtures and results](docs/runtime-verification.md#package-and-character-checks-on-2026-12-12)
- [x] Compare stock chat initialization and targeted delivery on a real client. [Chat fixture and results](docs/runtime-verification.md#node-and-chat-checks)

## Resource runtime extensions

- [x] Reconcile the stock resource filesystem with the port's canonical local roots. Compare supported mount names, explicit references, live remount after refresh, and read/write visibility across resources. Reuse the verified file grants and document intentionally restricted paths. [Stock VFS](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/vfs-impl-server/src) · [Rust file bindings](src/scripting/natives/resource_files.rs) · [Stream, grant and remount evidence](docs/native-compatibility.md#resource-streams-and-live-mounts)

- [x] Compare declared CommonJS package resolution, classic C# Tick and Delay, function-based OxMySQL transactions and pool recovery after a single lost connection against build 38781. [Host checks](docs/runtime-verification.md#resource-runtime-comparisons-on-2026-12-12) · [Node](docs/node-runtime.md) · [Managed](docs/mono-runtime.md) · [Database](docs/local-mysql.md)

## Local database integration

- [x] Run real MySQL queries and asynchronous Lua callbacks with the [opt-in Node host](docs/node-runtime.md). Compare the pinned OxMySQL release, QBCore offline saves, ESX job loading and Qbox inventory persistence with 38781. [Host checks](docs/runtime-verification.md#integrated-runtime-follow-up) · [Setup and comparison](docs/local-mysql.md) · [Observed markers](docs/observations/2026-12-12/mysql-interop.txt)

## Additional server contracts from the source audit

- [x] Connect Cfx licensing and client resource authorization to local Rust server creation. Verify an entitled protected ped, two invalid markers, signed client delivery and a reconnect after resource restart with the original Windows components. [Scope and results](docs/asset-escrow.md#observed-results) · [C++ bridge](src/components/escrow.cpp) · [Local verifier](tools/verify_escrow.py)
- [x] Compare live `getEndpoints` replies for an empty list, one address, and multiple addresses before and after a configuration change using the same token. Compare adjacent request sizes around `sv_maxClientEndpointRequestSize` and a limit change during an upload. [Stock endpoint selection](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp) · [Rust HTTP tests](tests/native_startup.rs) · [Nine matching HTTP responses](docs/server-audit-comparisons.md#client-http)
- [x] Compare global lockdown and explicit inactive/strict bucket overrides using the same client-created entity. [Stock clone admission](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) · [Rust clone checks](src/server/onesync/replication.rs) · [Four matching decisions](docs/server-audit-comparisons.md#lockdown)
- [x] Compare distant occupied vehicle visibility, moving-object update intervals, ordinary scope exit and stale-owner migration with two GTA clients. Record the four replication settings, capture times and owner on both runtimes. [Stock replication](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) · [Rust replication](src/server/onesync/replication.rs) · [Two-client settings, intervals and owners](docs/server-audit-comparisons.md#two-client-replication)
- [x] Compare rectangle-edge removals and global/per-client used and sent ID counts before and after removal, including empty-pool console output on Windows. [Stock commands](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) · [Rust commands](src/scripting/administration.rs) · [Edge and count observations](docs/server-audit-comparisons.md#rectangle-and-object-counts)

## Server contract regressions

- [x] Explain the [vehicle displacement after scope exit](docs/onesync-scope.md#live-comparison-on-2026-12-12). Trace the first stale transform through culling and re-entry after the [two-client control comparison](docs/onesync-scope.md#client-transforms-before-the-handoff). [Earlier comparison](docs/server-audit-comparisons.md#two-client-replication) and [vehicle re-entry and ownership](docs/onesync-scope.md#vehicle-re-entry-and-ownership).
- [x] Run the [ordinary scope exit probe](docs/onesync-scope.md) with two clients on each server and compare the empty vehicle and driver positions and ownership. [Earlier two-client observations](docs/server-audit-comparisons.md#two-client-replication) and [97 live samples across three runs](docs/onesync-scope.md#live-comparison-on-2026-12-12).
- [x] Check [JS and managed execution markers and real upstream framework startup](docs/runtime-verification.md). [Integrated checks](docs/runtime-verification.md#integrated-runtime-follow-up) cover six successful primary probes, a disconnected OxMySQL export and the classic constructor. Database-backed scenarios remain open.
- [x] Probe installed txAdmin 8.1.2 mode selection and launch two successive Rust game-server children with status and clean shutdown checks. [Monitor probe](docs/txadmin.md)
- [x] Handle private Mumble context updates and rejected channel changes. Exercise listener removal, radio target replacement and resubscription over two TLS streams. [Voice checks](docs/voice-parity.md)
- [x] Check seven pinned framework manifests and run three isolated Lua startup probes. [Framework checks](docs/framework-tests.md)
- [x] Compile and inspect a starter against classic and v2 CitizenFX assemblies without executing managed code. [Assembly checks](docs/mono-runtime.md)
- [x] Emit the registration URL through the structured trace channel and verify one notification alongside the Lua callback and notices. [Local provider test](docs/server-audit-comparisons.md#signed-providers-and-registration)
- [x] Install optional system chat on a fresh Windows starter, verify the resource packages, check the difference between HTTP and Lua `hardcap` state and exercise the 32-slot pending admission limit. [Setup and verification](docs/base-resources.md)

| Rust behavior | Local regression evidence |
| --- | --- |
| Two live Rust clients verified default event overflow and the state bag override. | [200 callbacks from the 540-event burst](docs/latent-resource-events.md#live-queue-retest) and [historical state write count and corrected behavior](docs/onesync-lua-gameplay.md#live-state-bag-limit-override) |
| Two live GTA V Legacy 3889 clients received virtual slot 128, observed each other and verified isolation and state after reentry. | [Rust results](docs/onesync-wire.md#live-rust-virtual-slot-check) and [stock mode evidence](docs/onesync-wire.md#live-protocol-and-acknowledgment-comparison) |
| OneSync supports selectable positive acknowledgments for local replication. | [ARQ wire tests](docs/onesync-wire.md#local-arq-recovery) cover mode changes, retries, old reports and scope stability. [Acknowledgment evidence](docs/onesync-wire.md#local-nak-recovery) |
| Local OneSync big mode assigns and reuses virtual slots per observer across distance and bucket transitions. | [Loopback admission and simulated replication](docs/onesync-wire.md#local-virtual-player-slots) cover 1,000 peers and 1,000 simulated players separately. [Mode evidence](docs/onesync-wire.md#live-protocol-and-acknowledgment-comparison) · [Admission reply](src/server/client.rs) |
| Latent transfers share a configurable pending count across protocols and use bounded V2 pacing and retries. | [Transfer limits, byte boundaries and scheduler checks](docs/latent-resource-events.md#local-transfer-limits-and-pacing) |
| Per-peer resource, latent and state bag limits isolate bursts. The bounded Lua queue holds one default ordinary burst. | [Two-peer ENet and Lua checks](docs/latent-resource-events.md#event-limits-and-lua-delivery) verify four ordered callbacks per protocol and 200 accepted events before the drop notice. [Wire evidence](docs/onesync-wire.md) |
| `getEndpoints` reads the live `sv_endpoints` list for an authorized session. The client POST limit reads `sv_maxClientEndpointRequestSize` when the upload completes and defaults to 100 KiB. | The HTTP process fixture reuses a token across configuration changes and checks 127, 128 and 129 bytes plus both directions of a mid-upload limit change. [HTTP tests](tests/native_startup.rs) |
| LAN admission applies the Steam requirement, minimum trust and maximum variance to the peer's verified IP provider. | The process fixture changes policy between joins and checks rejection of client-supplied identity claims. [Admission tests](tests/native_startup.rs) |
| Clone admission inherits `sv_entityLockdown` unless the bucket has an explicit mode, including inactive. | The clone fixture tests inherited and overridden policies. [Replication tests](src/server/onesync/replication.rs) |
| Non-big OneSync reads `onesync_distanceCulling`, `onesync_distanceCullVehicles`, `onesync_radiusFrequency` and `onesync_forceMigration`. | Wire fixtures check occupied vehicle visibility, updates at 108 and 324 units, and stale-owner transfer separately from scope-exit transfer. [Replication tests](src/server/onesync/replication.rs) |
| `onesync_clearArea` queues deletion of non-player entities inside the half-open rectangle. `onesync_showObjectIds` reports global and per-client counts. | Tests check players, rectangle boundaries, resource/console dispatch and object reservation lifetimes. [World tests](src/server/onesync/world.rs) · [Command dispatch](src/scripting/administration.rs) |
| A successful registration dispatches `_cfx_internal:nucleusConnected`, initializes `web_baseUrl` and processes notices for the running resources and convars. | A loopback provider and a Lua listener exercise success and notice selection. Production registration requires an issued `CFX_NUCLEUS_TOKEN` and `CFX_LICENSE_KEY_TOKEN` in the server process environment. [Registration fixture](src/server/registration/tests.rs) |

## 1.5× benchmark targets

Measure each workload against stock in both launch orders. [Current results](docs/benchmarks.md#mixed-numeric-lua-prototype-and-transport-measurements) · [Feasibility plan](docs/performance-next-steps.md)

- [x] Repeated model-name hashing and reads of distinct absent resource KVP keys.
- [x] Integer Lua arithmetic with the normal instruction budget.
- [x] Mixed Lua arithmetic with the normal instruction budget.

### Startup capabilities

- [x] Prepare a local Windows server-data directory with the [pinned Freeroam resources and OneSync setup](docs/windows-server-data.md).
- [x] Implement the stock `increase_pool_size` command and publish accepted values through `sv_poolSizesIncrease`. [Validation and publication](docs/server-pools.md) · [Stock registration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp) · [Rust defaults](src/config.rs)
- [x] Add [MessagePack options, extension registration, iteration and auxiliary calls](docs/server-msgpack.md) after the [default pack/unpack comparison](docs/native-compatibility.md#resource-messagepack).
- [x] Implement [vector constructors, concatenation, iteration and custom operand metamethods](docs/server-vectors.md) and compare the probe with the pinned Lua fork. [Earlier vector operations](docs/native-compatibility.md#resource-vector-operations)

- [x] Run the Rust server with TOML configuration, a configurable loopback listener, and Ctrl+C shutdown.
- [x] Expose HTTP status through `/healthz`, `/info.json`, `/dynamic.json`, and `/players.json`.
- [x] Discover resources in bracketed categories, prefer `fxmanifest.lua`, and support legacy `__resource.lua` discovery.
- [x] Run opted-in local shared scripts before server scripts, with a separate VM per resource and bounded startup execution.
- [x] Register all 376 currently available canonical server hashes and check them against the named startup inventory. [Seven entity hash additions](docs/native-compatibility.md#server-entity-hash-dispatch)
- [x] Expose 376 named Lua natives during resource startup. Each is checked individually in the inventory below.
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

- [x] Cache the serialized dynamic status response for a stable local player count. Verify the response after joins and disconnects and measure the preparation cost separately from HTTP throughput. [Cache measurements](docs/benchmarks.md#cached-dynamic-status)

## Resource lifecycle and script hosting

- [x] Discover resource subtrees asynchronously through the Lua name and hash for `ScanResourceRoot`. The startup regression covers result metadata, warnings, and path containment. [Resource scan evidence and stock limits](docs/native-compatibility.md#asynchronous-resource-discovery-from-lua)

- [x] Start and stop resources directly from Lua through the named and hash bindings. Live checks covered synchronous lifecycle events, nested calls, dependencies, protected resources, repeated calls, and null arguments. [Lua resource control comparison](docs/native-compatibility.md#lua-resource-start-and-stop)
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
- [x] Compile bounded text strings and reader callbacks with `load` in the resource VM. Support `pcall`, `xpcall` and traceback-only debug access. The host fixture matches 23 of 23 saved FXServer 38781 observations. Local checks cover syntax diagnostics, explicit environments, binary rejection, and execution and compilation budgets. [Text loader evidence](docs/native-compatibility.md#bounded-resource-text-loading)
- [x] Port CfxLua vector component indexing, swizzles, arithmetic, quaternion rotation and vector math globals. [414 stock comparisons](docs/native-compatibility.md#resource-vector-operations)
- [x] Expose default resource Lua MessagePack packing and unpacking. Windows FXServer 38781 matched 20 encoding records, 26 decoding records and 26 decoder errors. [MessagePack comparison](docs/native-compatibility.md#resource-messagepack)
- [x] Implement resource JSON encode/decode, null substitution, and array and object markers. Matched 28 records on Windows FXServer 38781. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Match per-call JSON pretty printing, indent selection and single-line arrays in 12 stock formatting cases. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Compare conflicting JSON `pretty` and `indent` settings across eight fresh stock 38781 and Rust launch pairs. Stable results matched in all 56 observations. Stock showed both possible conflict outcomes. [Layout observations](docs/native-compatibility.md#conflicting-layout-options)
- [x] Encode CfxLua vectors and quaternions as JSON objects. Eight stock observations cover component order, nesting and formatting. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Encode vector and quaternion arrays with the per-call JSON `vectorarray` option. All 11 fresh stock FXServer 38781 observations matched, including component order, non-finite values, return counts, types, and formatting. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Encode JSON objects with per-call key order and per-object ordering tables or callbacks. Twelve resource records matched FXServer 38781. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Match Lua JSON decoder errors for missing colons, commas and container terminators. Fifteen stock 38781 records cover messages, result counts and byte offsets. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Accept trailing commas in JSON objects and arrays. Three stock 38781 records cover nested containers, literal punctuation in strings, and returned byte positions. [JSON conversion](docs/native-compatibility.md#resource-json-conversion)
- [x] Decode nested non-finite JSON numbers. Sixteen fresh stock 38781 records matched Lua float classification, byte positions, and diagnostics. [Nested non-finite decoding](docs/native-compatibility.md#nested-non-finite-json-numbers)
- [x] Decode binary JSON strings and keys. Sixteen fresh stock 38781 records matched byte values, offsets, and string diagnostics. [Binary decoding](docs/native-compatibility.md#binary-json-strings-and-keys)
- [x] Support module defaults for JSON layout, key sorting, vector arrays, and null substitution. All 18 fresh stock 38781 observations matched. [JSON module defaults](docs/native-compatibility.md#json-module-defaults)
- [x] Support JSON default and extended decoder presets. All 23 fresh stock 38781 records matched, including comment handling, error positions, and the tested decimal rounding difference. [JSON decoder presets](docs/native-compatibility.md#json-decoder-presets)
- [x] Support the JSON `empty_table_as_array` module default and per-call override. All 20 fresh stock 38781 observations matched for plain and explicitly tagged tables at the root and inside containers. [JSON empty table shape](docs/native-compatibility.md#json-empty-table-shape)
- [x] Support JSON `with_hole` for ordinary Lua tables. All 29 fresh stock 38781 observations matched for the default, overrides, and dense and sparse table shapes around the density cutoff. [JSON sparse arrays](docs/native-compatibility.md#json-sparse-arrays)
- [x] Verify JSON encoding of small `table.pack` results and explicit `n` fields. The existing encoder matched all 27 fresh stock 38781 observations. [JSON encoding of packed Lua tables](docs/native-compatibility.md#json-encoding-of-packed-lua-tables)
- [x] Run the new lifecycle and script hosting scenarios on Windows FXServer 38781 with a registration key, capture ordered records, and compare them to the Rust fixtures. [Live comparison](docs/native-compatibility.md#live-resource-lifecycle-and-script-hosting)
- [x] Match the dependency state observed when a successful asynchronous build resumes a waiting resource. [Live verification](docs/native-compatibility.md#live-resource-lifecycle-and-script-hosting)
- [x] Match the initial completion order of the yielding export and local event in the shared fixture. [Live verification](docs/native-compatibility.md#live-resource-lifecycle-and-script-hosting)

## Server configuration and administration

- [x] Load local `+exec server.cfg` files and command-line `+set` inputs using stock command ordering and startup phases. Compare quoting, nested `exec`, duplicated values, early settings, and missing config files. [Startup CFG results](docs/native-compatibility.md#startup-cfg-command-processing)
- [x] Bind config-defined TCP and UDP endpoints and report binding errors at startup. Stock and Rust served two endpoints for each protocol, reported both occupied-port cases, and delivered the `quit` reason to the client. [Live administration comparison](docs/native-compatibility.md#server-configuration-and-administration)
- [x] Implement the live console and resource-owned `RegisterCommand`, `ExecuteCommand`, and command enumeration. The callback source, parsed and raw arguments, resource ownership, and stop cleanup matched stock. [Live administration comparison](docs/native-compatibility.md#server-configuration-and-administration)
- [x] Implement ACE entries and principal inheritance for console users, resources, and players. The tested authorization decisions matched after adding and removing grants and inherited principals. [Live administration comparison](docs/native-compatibility.md#server-configuration-and-administration)

## Native call bridge, console, and storage

- [x] Add named and hash bindings for the Lua console buffer and output listeners. Seven stock records matched, including callback removal on resource stop. [Lua console output](docs/native-compatibility.md#lua-console-output)

- [x] Match OneSync colshape enter and exit delivery against FXServer 38781 with two connected GTA V clients. [Live colshape behavior](docs/native-compatibility.md#live-colshape-events)

- [x] Add eight canonical OneSync RPC hashes for entity transforms, freezing, ped decoration, hair tint, and area blips. Match 26 Lua result cases against FXServer 38781. [RPC hash dispatch](docs/native-compatibility.md#onesync-rpc-hash-dispatch)
- [x] Add ten named and hash OneSync vehicle setters. Match 47 Lua results and 23 owner-targeted packets against FXServer 38781. [Vehicle setters](docs/onesync-transform-rpc.md#vehicle-setters)
- [x] Add eleven named and hash OneSync ped appearance setters. Match 48 Lua results and 24 owner-targeted packets against FXServer 38781. [Ped appearance setters](docs/onesync-transform-rpc.md#ped-appearance-setters)
- [x] Add seven named and hash OneSync ped inventory calls. Match 32 Lua results and 16 owner-targeted packets against FXServer 38781. [Ped inventory RPCs](docs/onesync-transform-rpc.md#ped-inventory-rpcs)

- [x] Dispatch 40 startup natives by their pinned hashes through `Citizen.InvokeNative` and compare startup cases against FXServer 38781.
- [x] Add hash dispatch for the named `GetInstanceId()` binding and verify it against FXServer 38781. [Instance ID results](docs/native-compatibility.md#lua-instance-ids)
- [x] Add 23 colshape instantiation, geometry, and query natives with float pointer results for the getters. [Colshape comparison](docs/native-compatibility.md#colshape-natives)
- [x] Beat the stock medians for mixed explicit-result hash dispatch and repeated typed KVP reads in both launch orders. Verify checksums, raw string coercion, and KVP visibility across resource VMs. [Benchmark results](docs/benchmarks.md#direct-hash-dispatch-and-cached-kvp-reads)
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
- [x] Provide an import path for existing stock resource KVP stores. Stock uses RocksDB and Rust persists to SQLite with a journal. Compare reads, key types, binary values, resource isolation and prefix enumeration after importing a copy of a populated stock store, including a repeated import. [Persistence and recovery evidence](docs/native-compatibility.md#resource-key-value-storage) [Verified stock import](docs/native-compatibility.md#stock-kvp-import)
- [x] Reopen typed resource KVP in a new server process after synchronized writes and an explicit `FlushResourceKvp`. Verify `*NoSync` readback and deletion of persisted keys. [Server KVP handlers][upstream-kvp]
- [x] Compare acknowledged no-sync inserts, overwrites and deletes after abrupt process termination before a flush. [Three-launch recovery probe](tests/kvp_recovery/probe.lua)
- [x] Verify KVP behavior during live resource stop and restart. Nine ordered Windows FXServer 38781 records cover retained values, writes and flushes during resource stop, deletion, prefix scans, and isolation. [Live KVP lifecycle](docs/native-compatibility.md#live-resource-kvp-lifecycle)
- [x] Run the multi-native Lua parity resource through the server executable in `cargo test` and verify that all script groups complete during startup.

## Client sessions and resource delivery

- [x] Honor the ScriptHook convar in the HTTP admission reply. All four combinations of the flag and local OneSync mode matched stock 38781. [Comparison](docs/native-compatibility.md#scripthook-admission-flag)

- [x] Return configured pure level and enhanced host support in local admission replies. Four HTTP scenarios matched stock 38781, including suppression of enhanced host support under OneSync. [Comparison](docs/native-compatibility.md#configured-local-admission-fields)

- [x] Run the native pistol damage probe against stationary, moving, and covered targets on direct and delayed connections. All six target and transport combinations matched Windows FXServer 38781. [Native pistol damage evidence](docs/local-onesync.md#native-pistol-damage) · [Local OneSync verification](docs/local-onesync.md#pending-live-verification)

- [x] Reproduce the stock warm stream index behavior for assets registered during Lua resource startup. [Lua stream registration](docs/native-compatibility.md#lua-stream-registration)

- [x] Deliver Adaptive Cards through `deferrals.presentCard` and dispatch submission callbacks. Compare table and JSON cards, acceptance, rejection, and invalid submissions with FXServer 38781. Verify Continue and Decline in the FiveM UI with GTA V Legacy 3889. [Adaptive Card comparison](docs/native-compatibility.md#adaptive-card-deferrals)

- [x] Implement local `playerConnecting` cancellation, progress and handover from multiple resources, and the temporary-to-final ID transition through `playerJoining`. Compare acceptance and rejection with FXServer 38781. [Local admission comparison](docs/native-compatibility.md#local-player-connection-deferrals)

- [x] Bind local UDP discovery alongside HTTP and validate the first FiveM client request in the Rust server. Check discovery fields and admission responses through the CLI.
- [x] Establish a one-player loopback FiveM session from `initConnect` through resource download, ENet, and spawn using a real Windows client. [Live verification](docs/local-fivem-session.md)
- [x] Verify two live GTA V Legacy 3258 clients spawn and observe each other through the Rust LAN server. [Live verification](docs/local-fivem-session.md#two-client-multiplayer-verification)
- [x] Verify that two live GTA V Legacy 3889 clients spawn and observe each other through the Rust loopback server in OneSync mode. [Live verification](docs/local-onesync.md#windows-live-verification)
- [x] Verify OneSync spawn and mutual visibility on the other GTA V Legacy build used by the local presets. Two real 3258 executables spawned and saw each other with fixed OneSync slots. [Build 3258 verification](docs/local-onesync.md#gta-v-legacy-3258)
- [x] Verify automobile creation and position updates, player ladder ascent, and game-generated ped replication between two live GTA V Legacy 3889 clients. [Entity probe](docs/local-onesync.md#entity-probe-results)
- [x] Verify a client-owned car handoff and a mounted vehicle weapon's remote damage with two live GTA V Legacy 3889 clients under injected delay and loss. [Driving probe](docs/local-onesync.md#driving-probe-results)
- [x] Verify OneSync entity streaming, occupied vehicle migration on owner disconnect, and clone removal after burst loss with two live 3889 clients. The surviving client kept its seat and the same vehicle network ID during an 800 ms burst with 69 dropped datagrams. [Live burst verification](docs/local-onesync.md#occupied-migration-during-packet-loss)
- [x] Observe multipart clone frames and recovery after fragment loss under population load. Verify that population coverage follows the player's vehicle during sustained driving. Both runtimes delivered all 40 objects, matched six ordered records, and retired and acquired 22 driver sectors after a targeted fragment drop. [Live population and loss comparison](docs/local-onesync.md#population-coverage-during-driving)
- [x] Maintain the LAN player registry across join, normal exit, server drop, and reconnect. Two GTA V Legacy 3889 clients verified event ordering, roster enumeration, and name and loopback identifier cleanup against FXServer 38781. [Live roster and local regression](docs/native-compatibility.md#live-player-roster) · [Server-initiated removal](docs/native-compatibility.md#server-initiated-removal-with-two-gta-v-clients)
- [x] Verify that the effect from a real player pistol shot appears at the shooter-reported impact coordinates on a second live 3889 client. [Pistol probe](docs/local-onesync.md#player-pistol-impacts)
- [x] Negotiate 13-bit or opt-in 16-bit object IDs in the fixed-slot local OneSync mode. Verify HTTP admission, object grants, client clones, and acknowledgments with ENet peers. [Mode and packet widths](docs/onesync-wire.md#mode-and-packet-widths)
- [x] Run the built-in outfit replication probe on two GTA V Legacy 3889 clients. Both clients observed the same model, component, drawable, and texture. [Outfit replication](docs/local-onesync.md#outfit-replication)
- [x] Implement the roster queries `GetNumPlayerIndices`, `GetPlayerFromIndex`, `DoesPlayerExist`, and `GetPlayerName` by name and hash. [Player roster](docs/native-compatibility.md#player-roster)
- [x] Rename and drop players through named and hash natives and publish the resulting Lua and transport notifications. [Player administration](docs/native-compatibility.md#player-administration)
- [x] Read the connected player's GUID and TCP endpoint by name and hash. [Player identity queries](docs/native-compatibility.md#player-identity-queries)
- [x] Read actual ENet round-trip time, last received message age, and online time by name and hash. [Player connection metrics](docs/native-compatibility.md#player-connection-metrics)
- [x] Expose the validated loopback endpoint as the player IP identifier, with indexed and typed lookups by name and hash. [Player session identifiers](docs/native-compatibility.md#player-session-identifiers)
- [x] Resolve `player:` state bag names through the connected player registry by name and hash. [Player state bag name lookup](docs/native-compatibility.md#player-state-bag-name-lookup)
- [x] Build resource packages from manifest `files`, shared scripts, and client scripts. Five stock records matched, including archive bytes and advertised hashes before and after restart, and `server_only` and stopped-resource exclusions. [Resource package comparison](docs/native-compatibility.md#client-resource-packages)
- [x] Serve resource downloads and streamed assets. GTA V Legacy 3889 verified a clean download, reuse from the local cache after relaunch, and a new archive after a resource refresh. Four ordered Windows FXServer 38781 cache and missing-file records matched. Authenticated HTTP tests check streamed bytes, hashes, live refresh, and missing assets. [Download evidence](docs/native-compatibility.md#client-resource-downloads-and-streaming)
- [x] Support per-resource file server selection and invalidation on configuration changes. Six authenticated client configuration records matched after adding and removing live `fileserver` mappings. [File server comparison](docs/native-compatibility.md#per-resource-file-servers)

## Network events and OneSync

- [x] Compare fixed-slot player bag initial and live values, startup burst limits and a late rate override against Windows 38781 with two GTA V Legacy clients. [Fixed slots](docs/onesync-lua-gameplay.md#fixed-slot-player-bag-visibility) and [Infinity](docs/onesync-lua-gameplay.md#live-state-bag-limit-override)
- [x] Track the two additional used object IDs on stock after the four lockdown attempts and bucket changes. Compare vehicle lifetimes before attributing the difference to ID accounting. [Rectangle and object counts](docs/server-audit-comparisons.md#rectangle-and-object-counts) [Bucket return evidence](docs/onesync-control.md#returning-to-a-routing-bucket)

- [x] Preserve the owner notification after early sync. Compare repeated object control, four admitted peers, stale transfer attempts and linked train disconnects. [Handoff evidence](docs/onesync-control.md#handoff-under-repeated-control-requests)

- [x] Compare live creates, updates and removals with stock in [ARQ](docs/onesync-wire.md#local-arq-recovery) and NAK modes under the same loss schedule and verify the surviving client's entity state. [Acknowledgment evidence](docs/onesync-wire.md#local-nak-recovery) [Paired evidence](docs/onesync-control.md)
- [x] Compare attachment-relative colshape positions and enter/leave events on moving attached entities, then repeat after detach and deletion. [Colshape observations](docs/native-compatibility.md#live-colshape-events) [Paired evidence](docs/onesync-control.md)
- [x] Repeat the two-client type-8 pickup placement comparison against
  Windows FXServer 38781 after the `DoesEntityExist` result fix. Check the
  live and deleted handle through the named and hash paths. [Placement comparison](docs/onesync-lua-gameplay.md#type-8-pickup-placement) [Paired evidence](docs/onesync-control.md)

- [x] Compare the [seven new entity hashes](docs/native-compatibility.md#server-entity-hash-dispatch) on stock. All 11 ordered rows matched on Windows FXServer 38781 and Rust. [Reference](tests/fixtures/native_bridge_entities/stock-38781.txt)
- [x] Compare the arguments and visibility of `entityCreating`, `entityCreated`, `entityRemoved`, `playerEnteredScope`, `playerLeftScope`, and player/entity bucket changes for two local players. Verify cancellation, late join and scope reentry without duplicate notifications. [Control and removal evidence](docs/onesync-control.md) · [Stock game state](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) · [Stock natives](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp)

- [x] Compare server-created vehicles and objects, owner assignment, and state bag visibility with two stock GTA V clients. All eight ordered records matched Windows FXServer 38781, including both clients' observations after explicit deletion. [Live verification](docs/onesync-server-entities.md#live-creation-ownership-and-deletion)
- [x] Compare explicit deletion, orphan modes, owner disconnect and retargeting with stock GTA V clients. Eight creation and deletion records and seven orphan-mode records matched Windows FXServer 38781 with two GTA V Legacy 3889 clients. [Lifecycle evidence](docs/onesync-server-entities.md#live-orphan-policy)
- [x] Compare culling overrides against stock while crossing the distance and bucket boundaries. Verify the world-grid exception. All eight controlled records matched Windows FXServer 38781 with two 3889 clients in fixed-slot OneSync on each runtime. [Live culling evidence](docs/onesync-wire.md#culling-overrides)
- [x] Compare population deltas and bucket transitions, including occupied vehicles and disabled population, with stock clients. Six ordered application records and all four per-player grid counts matched Windows FXServer 38781 after the fix. [Live bucket and population comparison](docs/local-onesync.md#occupied-vehicles-and-disabled-population) · [Lockdown branch ready for review](https://github.com/Pandatean/FxServer-Rust/commit/8b2924f)

The current live baseline is loopback GTA V Legacy 3889 with non-big
OneSync. See
[WORKING.md](WORKING.md) for in-progress and reviewed branches before
claiming an item.

- [x] Connect live Lua resource events to authenticated clients and support the first Lua-driven OneSync gameplay path with `CreateVehicle`, entity and scope events, routing bucket moves, and server-written state bags. [Local gameplay probe](docs/onesync-lua-gameplay.md)
- [x] Port ten named and hash train state queries. Match 100 Lua results on FXServer 38781 with an admitted OneSync peer. [Train state queries](docs/onesync-server-entities.md#train-state-queries)
- [x] Match global state bag change callbacks across named and hash registration, filter matching, removal, and resource restart. [Stock callback comparison](docs/onesync-lua-gameplay.md#state-bag-change-handlers)
- [x] Add six named and hash bindings for server-created blips. Match 19 Lua checks and nine normalized broadcast packets per peer against FXServer 38781. Verify replay of five shared packets and target-token removal in Rust. [Blip comparison](docs/onesync-lua-gameplay.md#server-created-blips)
- [x] Verify blip creation, sprite changes, and removal on the GTA V HUD with two real clients. Six ordered HUD observations matched FXServer 38781. Both Rust clients removed the marker and both stock clients retained it. [Two-client minimap probe](docs/onesync-lua-gameplay.md#two-client-minimap-probe) · [Blip comparison](docs/onesync-lua-gameplay.md#server-created-blips)
- [x] Add named and hash bindings for object and ped creation. Six normalized Lua records and two creation RPC packets matched FXServer 38781 with two admitted peers. Both client-assisted handles resolved to the clones carrying their creation tokens. [Creation comparison](docs/onesync-server-entities.md#object-and-ped-creation)
- [x] Verify server-created ped streaming, client-created object placement, and seat occupancy after `CreatePedInsideVehicle` with GTA V clients. Thirteen ordered records matched FXServer 38781 with two GTA V Legacy 3889 sessions on each runtime. [Loopback creation comparison](docs/onesync-server-entities.md#object-and-ped-creation) · [Live creation comparison](docs/onesync-server-entities.md#live-entity-placement)
- [x] Compare boat, aircraft, trailer, train, object and door clones with stock clients. Check linked train carriages, controller changes and removal. All 23 ordered records matched FXServer 38781 with two GTA V Legacy 3889 clients per runtime. [Implemented clone schemas](docs/onesync-server-entities.md) · [Live clone type comparison](docs/onesync-server-entities.md#live-clone-type-comparison)
- [x] Expose `GetAllObjects` by name and hash. Six stock observations matched, including ordered server-created handles and visibility before and after the sync worker processed deletion. [Object pool comparison](docs/onesync-lua-gameplay.md#getallobjects)
- [x] Compare server deletion of two client-created objects with two GTA V Legacy 3889 sessions. All thirteen stock records matched, including both deletions within the Lua callback and the removals observed by both clients. [Live object pool comparison](docs/onesync-lua-gameplay.md#client-created-object-deletion)
- [x] Compare `GetAllObjects` for client-created doors and type-7 pickups with two connected GTA V Legacy 3889 clients. All 38 stock records matched, including the pool before and after each registered clone's deletion. [Door and pickup comparison](docs/onesync-lua-gameplay.md#client-created-door-and-pickup-deletion)
- [x] Admit and delete client-created type-8 pickup placement clones with two GTA V Legacy 3889 clients. The placement stayed out of all four object pool queries before and after deletion on stock and Rust. [Stock placement comparison](docs/onesync-lua-gameplay.md#type-8-pickup-placement)

### State bags

[Two-client comparison fixture and rate trials](docs/onesync-lua-gameplay.md#live-state-bag-comparison-fixture)

- [x] Compare client-originated V2 state bag writes, ownership changes, and rate-limit outcomes against FXServer 38781 with two GTA V Legacy 3889 clients. The legacy ingress check uses local ENet coverage. The project owner closed the live legacy comparison because the test clients negotiate V2. [Live state bag comparison](docs/onesync-lua-gameplay.md#live-state-bag-comparison-fixture)
- [x] Compare live entity and player bags, filters, callback order, scope replay and deletion with stock. Both runtimes produced the same 19 ordered records with two GTA V Legacy 3889 clients. [Live state bag comparison](docs/onesync-lua-gameplay.md#live-state-bag-comparison-fixture)

### Network events and voice

- [x] Relay encrypted Mumble UDP voice and tunneled Opus on the game port with channel listeners, direct targets and nonce recovery. Both GTA V Legacy 3889 clients switched to UDP. [Five saved stock observations matched](docs/local-mumble-voice.md#embedded-client-transport) · [100 decoded Opus packets](docs/mumble-audio-test.md)

- [x] Run opt-in local TLS Mumble control and tunneled channel audio for admitted players. Verify channels, mute changes, and reconnect cleanup. [Local voice evidence](docs/local-mumble-voice.md)

- [x] Compare registered client and server Lua events with Windows FXServer 38781 and two 3889 clients. Six cases matched for MessagePack, sender and recipient selection, registration, and ordering. The rate trial matched the disconnect reason and exposed a difference in Lua callback delivery. [Live event comparison](docs/latent-resource-events.md#live-resource-event-comparison)
- [x] Compare bidirectional latent events with Windows FXServer 38781 and two 3889 clients. Four cases matched for the upload, targeted download, and both broadcast recipients with a 12,288-byte binary value and typed companion data. [Live event comparison](docs/latent-resource-events.md#live-resource-event-comparison)
- [x] Fix the local Mumble TLS validity window for embedded FiveM clients. Both GTA V Legacy 3889 clients connected and joined channel 450 on Rust and Windows FXServer 38781. [Live Mumble connection](docs/local-mumble-voice.md#verification)

### Protocol modes and live verification

- [x] Verify stock big and fixed-slot modes with two GTA V Legacy 3889 clients. Stock big mode assigned virtual slot 128 twice. Stock fixed-slot mode and Rust assigned distinct slots 128 and 127. [Live mode comparison](docs/onesync-wire.md#live-protocol-and-acknowledgment-comparison)
- [x] Compare NAK and ARQ under induced packet loss with two stock GTA V Legacy 3889 clients. Both runs completed the same gameplay checks, including the canceled-entity removal, while the proxy recorded random and burst losses. [Live loss comparison](docs/onesync-wire.md#live-protocol-and-acknowledgment-comparison)
- [x] Compare the Lua gameplay fixture across Rust and Windows FXServer 38781 with two GTA V Legacy 3889 clients. Record the shared event, vehicle, isolation, and cancellation results, and the stock differences in fixed-slot bag observation and the owner-disconnect removal notification. [Live gameplay comparison](docs/onesync-lua-gameplay.md#windows-fxserver-38781-live-gameplay-comparison)

- [x] Expose the three boat condition queries by name and hash. [Stock clone comparison](docs/onesync-server-entities.md#boat-condition-queries)
- [x] Expose the ped task reset natives by name and hash. [Stock RPC comparison](docs/onesync-transform-rpc.md#ped-task-resets)

- [x] Expose the ped protection and flag setters by name and hash. [Stock RPC comparison](docs/onesync-transform-rpc.md#ped-protection-and-flag-setters)
- [x] Expose six vehicle entry and exit task natives by name and hash. [Stock RPC comparison](docs/onesync-transform-rpc.md#vehicle-entry-and-exit-tasks)

## Script HTTP, public status, and diagnostics

- [x] Publish 96 by 96 PNG files with `load_server_icon` and preserve the previous icon on failure. All six startup HTTP comparisons matched stock 38781. [Server icon evidence](docs/native-compatibility.md#server-icons)

- [x] Implement resource-scoped `SetHttpHandler`. Five stock records matched for request metadata, text and binary bodies, cancellation, response headers, and removal on resource stop. [HTTP handler comparison](docs/native-compatibility.md#resource-scoped-http-handlers)
- [x] Implement outbound script HTTP requests and callback delivery. Nine stock records matched for redirects, response bytes and headers, errors, native entry points, and suppression of callbacks after resource stop. [Outbound HTTP comparison](docs/native-compatibility.md#outbound-script-http-requests)
- [x] Verify that an untrusted HTTPS certificate reaches the awaiting Lua resource as an error in the local server. [Outbound HTTP evidence](docs/native-compatibility.md#outbound-script-http-requests)
- [x] Publish live `/info.json`, `/dynamic.json`, and `/players.json` as resources, convars, and players change. Version propagation, roster privacy, and `sv_playersToken` rotation matched the Windows FXServer 38781 probe. [Live status comparison](docs/native-compatibility.md#live-status-and-player-privacy)
- [x] Serve opt-in loopback UDP `getstatus` with the connected count, optional player names, and published server variables. Local tests cover live enablement, private variables, and rate limiting. [UDP status evidence](docs/native-compatibility.md#loopback-udp-status)
- [x] Enforce `net_tcpConnLimit` across TCP listeners. A local process test verified closing an excess connection and accepting a reconnect after a slot was released. [TCP limit evidence](docs/native-compatibility.md#per-address-tcp-connection-limit)
- [x] Enforce the `sv_httpFileServerProxyOnly` download policy. Local HTTP checks cover the stream restriction, trusted peer addresses, archive exception, and existing session authentication. [Proxy-only downloads](docs/native-compatibility.md#proxy-only-resource-downloads)
- [x] Match `sv_requestParanoia` access to public status routes for each supported setting. [Stock information handler][upstream-status] · [Rust status routes](src/server/status.rs) · [Request policy comparison](docs/native-compatibility.md#public-status-request-policy)
- [x] Implement profiler recording and export, including script scopes and `/profileData.json`. Eight Windows FXServer 38781 records matched, and Perfetto opened both traces with the nested Lua scopes attributed to their resource. [Trace comparison](docs/native-compatibility.md#script-profiler-recording-and-export) [Profiler][upstream-profiler] · [Profile endpoint][upstream-status]
- [x] Emit JSON events on inherited descriptor 3 through the named and hash bindings for `PrintStructuredTrace`. Eighteen normalized records matched Windows FXServer 38781. [Structured trace comparison](docs/native-compatibility.md#structured-script-trace-output)
- [x] Format supplied frames and the startup Lua call stack through `FormatStackTrace`. [Stack trace comparison](docs/native-compatibility.md#formatstacktrace)
- [x] Add tick and resource metrics plus the `/perf` endpoint. Nine Windows FXServer 38781 records matched for tick histograms, live authentication, and request bursts over loopback and the server's own private IPv4 interface. [Metrics comparison](docs/native-compatibility.md#live-server-metrics)
- [x] Report stalled script and game transport loops, including the active Lua resource or callback. Verify warning and watchdog termination with a controlled Lua callback stall in an isolated server process. [Watchdog verification](docs/native-compatibility.md#server-loop-watchdog) · [Stock watchdog][upstream-watchdog]
- [x] Verify the local watchdog's network and OneSync diagnostics in a child test process, including the warning order and exit code. [Watchdog verification](docs/native-compatibility.md#server-loop-watchdog)
- [x] Compare scheduler and cross-resource stack traces through the available Lua host. Windows FXServer 38781 and Rust returned three matching results across seven cases. [Scheduler stack comparison](docs/native-compatibility.md#scheduler-stack-traces)
- [x] Compare private HTTP and legacy UDP listing heartbeats using controlled receivers in both runtimes. Verify the advertised port, privacy, host and IP overrides, and fallback status structure. Exercise manual heartbeats through the Rust console. [Listing heartbeat comparison](docs/native-compatibility.md#server-listing-heartbeat)

## Release gates

- [x] Audit the pinned named Lua surface through resource startup. The audit verifies the 376 canonical bindings and checks that all four aliases resolve to their canonical functions. [Named Lua coverage](docs/native-compatibility.md#port-status)

- [x] Audit the checked canonical names against the functions registered in a startup Lua VM.
- [x] Exercise the 19 startup query and file bindings from the dev compatibility batch in the checked-in stock comparison.
- [x] Pass formatting, Clippy, debug and release tests, and an end-to-end startup check on each supported platform. The verification workflow passed on Windows Server 2022 and Ubuntu 24.04 at `932a5ae`. [Verification run](https://github.com/Pandatean/FxServer-Rust/actions/runs/48109163005)
- [x] Re-run the unchanged status and Lua benchmark after performance work. Publish native timings, HTTP throughput, latency, checksums, and any regressions in the English README. The December 8 release candidate comparison verified all 13 workload checksums in both launch orders. [Summary](README.md#performance-benchmark) · [Measurements](docs/benchmarks.md#bcrypt-key-words-and-s-box-layout)

- [x] Match five deprecated commerce natives by Lua name and hash, including their return values and warnings. [Stock comparison](docs/native-compatibility.md#deprecated-commerce-natives)

## Native-by-native checklist

Available named Lua bindings. The [release gates](TODO.md#release-gates) track behavioral compatibility.
See the [canonical inventory](docs/server-native-inventory.csv) for hashes and RPC mappings.
See the [ped combat and flee task RPC comparison](docs/onesync-transform-rpc.md#ped-combat-and-flee-tasks) for the corresponding stock observations.
See the [player camera, focus, and voice position comparison](docs/native-compatibility.md#player-camera-focus-and-voice-positions) for the corresponding stock observations.

<details>
<summary>A–F</summary>

- [x] `AddBlipForArea`
- [x] `AddBlipForCoord`
- [x] `AddBlipForEntity`
- [x] `AddBlipForRadius`
- [x] `CanPlayerStartCommerceSession`
- [x] `ApplyForceToEntity`
- [x] `AddConvarChangeListener`
- [x] `AddPedDecorationFromHashes`
- [x] `AddStateBagChangeHandler`
- [x] `CancelEvent`
- [x] `ClearPedProp`
- [x] `ClearPedSecondaryTask`
- [x] `ClearPedTasks`
- [x] `ClearPedTasksImmediately`
- [x] `ClearPlayerWantedLevel`
- [x] `CreateColshapeCircle`
- [x] `CreateColshapeCuboid`
- [x] `CreateColshapeCylinder`
- [x] `CreateColshapePolygon`
- [x] `CreateColshapeRectangle`
- [x] `CreateColshapeSphere`
- [x] `CreateObject`
- [x] `CreateObjectNoOffset`
- [x] `CreatePed`
- [x] `CreatePedInsideVehicle`
- [x] `CreateVehicle`
- [x] `CreateVehicleServerSetter`
- [x] `DeleteColshape`
- [x] `DeleteEntity`
- [x] `DeleteFunctionReference`
- [x] `DeleteResourceKvp`
- [x] `DeleteResourceKvpNoSync`
- [x] `DeleteTrain`
- [x] `DoesBoatSinkWhenWrecked`
- [x] `DoesColshapeExist`
- [x] `DoesEntityExist`
- [x] `DoesPlayerOwnSku`
- [x] `DoesPlayerExist`
- [x] `DoesTrainStopAtStations`
- [x] `DropPlayer`
- [x] `DuplicateFunctionReference`
- [x] `EnableEnhancedHostSupport`
- [x] `EndFindKvp`
- [x] `EnsureEntityStateBag`
- [x] `ExecuteCommand`
- [x] `FindKvp`
- [x] `FlushResourceKvp`
- [x] `FormatStackTrace`
- [x] `FreezeEntityPosition`

</details>

<details>
<summary>G</summary>

- [x] `GetAirDragMultiplierForPlayersVehicle`
- [x] `GetAllObjects`
- [x] `GetAllPeds`
- [x] `GetAllVehicles`
- [x] `GetBlipSprite`
- [x] `GetColshapeCircleData`
- [x] `GetColshapeCuboidData`
- [x] `GetColshapeCylinderData`
- [x] `GetColshapePolygonData`
- [x] `GetColshapeRectangleData`
- [x] `GetColshapeSphereData`
- [x] `GetConsoleBuffer`
- [x] `GetConvar`
- [x] `GetConvarBool`
- [x] `GetConvarFloat`
- [x] `GetConvarInt`
- [x] `GetCurrentPedWeapon`
- [x] `GetCurrentResourceName`
- [x] `GetEntitiesInRadius`
- [x] `GetEntityAttachedTo`
- [x] `GetEntityCollisionDisabled`
- [x] `GetEntityCoords`
- [x] `GetEntityFromStateBagName`
- [x] `GetEntityHeading`
- [x] `GetEntityHealth`
- [x] `GetEntityMaxHealth`
- [x] `GetEntityModel`
- [x] `GetEntityOrphanMode`
- [x] `GetEntityPopulationType`
- [x] `GetEntityRotation`
- [x] `GetEntityRotationVelocity`
- [x] `GetEntityRemoteSyncedScenesAllowed`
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
- [x] `GetHeliBodyHealth`
- [x] `GetHeliDisableExplodeFromBodyDamage`
- [x] `GetHeliEngineHealth`
- [x] `GetHeliGasTankHealth`
- [x] `GetHeliMainRotorDamageScale`
- [x] `GetHeliMainRotorHealth`
- [x] `GetHeliPitchControl`
- [x] `GetHeliRearRotorDamageScale`
- [x] `GetHeliRearRotorHealth`
- [x] `GetHeliRollControl`
- [x] `GetHeliTailRotorDamageScale`
- [x] `GetHeliTailRotorHealth`
- [x] `GetHeliThrottleControl`
- [x] `GetHeliYawControl`
- [x] `GetHostId`
- [x] `GetInstanceId`
- [x] `GetInvokingResource`
- [x] `GetIsHeliEngineRunning`
- [x] `GetIsVehicleEngineRunning`
- [x] `GetIsVehiclePrimaryColourCustom`
- [x] `GetIsVehicleSecondaryColourCustom`
- [x] `GetLandingGearState`
- [x] `GetLastPedInVehicleSeat`
- [x] `GetNetTypeFromEntity`
- [x] `GetNumPlayerIdentifiers`
- [x] `GetNumPlayerIndices`
- [x] `GetNumResourceMetadata`
- [x] `GetNumResources`
- [x] `GetPasswordHash`
- [x] `GetPedArmour`
- [x] `GetPedCauseOfDeath`
- [x] `GetPedDesiredHeading`
- [x] `GetPedInVehicleSeat`
- [x] `GetPedMaxHealth`
- [x] `GetPedRelationshipGroupHash`
- [x] `GetPedScriptTaskCommand`
- [x] `GetPedScriptTaskStage`
- [x] `GetPedSourceOfDamage`
- [x] `GetPedSourceOfDeath`
- [x] `GetPedSpecificTaskType`
- [x] `GetPedStealthMovement`
- [x] `GetPlayerCameraRotation`
- [x] `GetPlayerEndpoint`
- [x] `GetPlayerFakeWantedLevel`
- [x] `GetPlayerFocusPos`
- [x] `GetPlayerFromIndex`
- [x] `GetPlayerFromStateBagName`
- [x] `GetPlayerGuid`
- [x] `GetPlayerIdentifier`
- [x] `GetPlayerIdentifierByType`
- [x] `GetPlayerInvincible`
- [x] `GetPlayerLastMsg`
- [x] `GetPlayerMaxArmour`
- [x] `GetPlayerMaxHealth`
- [x] `GetPlayerMeleeWeaponDamageModifier`
- [x] `GetPlayerName`
- [x] `GetPlayerPed`
- [x] `GetPlayerPeerStatistics`
- [x] `GetPlayerPing`
- [x] `GetPlayerRoutingBucket`
- [x] `GetPlayerTeam`
- [x] `GetPlayerTimeInPursuit`
- [x] `GetPlayerTimeOnline`
- [x] `GetPlayerWantedCentrePosition`
- [x] `GetPlayerWantedLevel`
- [x] `GetPlayerWeaponDamageModifier`
- [x] `GetPlayerWeaponDefenseModifier`
- [x] `GetPlayerWeaponDefenseModifier_2`
- [x] `GetRegisteredCommands`
- [x] `GetResourceByFindIndex`
- [x] `GetResourceCommands`
- [x] `GetResourceKvpFloat`
- [x] `GetResourceKvpInt`
- [x] `GetResourceKvpString`
- [x] `GetResourceMetadata`
- [x] `GetResourcePath`
- [x] `GetResourceState`
- [x] `GetSeatPedIsUsing`
- [x] `GetSelectedPedWeapon`
- [x] `GetStateBagKeys`
- [x] `GetStateBagValue`
- [x] `GetThrusterSideRcsThrottle`
- [x] `GetThrusterThrottle`
- [x] `GetTrainBackwardCarriage`
- [x] `GetTrainCarriageEngine`
- [x] `GetTrainCarriageIndex`
- [x] `GetTrainCruiseSpeed`
- [x] `GetTrainDirection`
- [x] `GetTrainForwardCarriage`
- [x] `GetTrainState`
- [x] `GetTrainTrackIndex`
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
- [x] `GetVehicleFlightNozzlePosition`
- [x] `GetVehicleHandbrake`
- [x] `GetVehicleHeadlightsColour`
- [x] `GetVehicleHomingLockonState`
- [x] `GetVehicleHornType`
- [x] `GetVehicleInteriorColour`
- [x] `GetVehicleLightsState`
- [x] `GetVehicleLockOnTarget`
- [x] `GetVehicleLivery`
- [x] `GetVehicleNeonColour`
- [x] `GetVehicleNeonEnabled`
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
- [x] `GiveWeaponComponentToPed`
- [x] `GiveWeaponToPed`

</details>

<details>
<summary>H–R</summary>

- [x] `HasEntityBeenMarkedAsNoLongerNeeded`
- [x] `HasVehicleBeenDamagedByBullets`
- [x] `HasVehicleBeenOwnedByPlayer`
- [x] `IsAceAllowed`
- [x] `IsColshapeCircle`
- [x] `IsColshapeCuboid`
- [x] `IsColshapeCylinder`
- [x] `IsColshapeEntityTypeSet`
- [x] `IsColshapePolygon`
- [x] `IsColshapeRectangle`
- [x] `IsColshapeSphere`
- [x] `IsBoatAnchoredAndFrozen`
- [x] `IsBoatWrecked`
- [x] `IsDuplicityVersion`
- [x] `IsEntityPositionFrozen`
- [x] `IsEntityVisible`
- [x] `IsFlashLightOn`
- [x] `IsHeliTailBoomBreakable`
- [x] `IsHeliTailBoomBroken`
- [x] `IsPedAPlayer`
- [x] `IsPedHandcuffed`
- [x] `IsPedInAnyVehicle`
- [x] `IsPedInVehicle`
- [x] `IsPedRagdoll`
- [x] `IsPedStrafing`
- [x] `IsPedUsingActionMode`
- [x] `IsPlayerAceAllowed`
- [x] `IsPlayerCommerceInfoLoaded`
- [x] `IsPlayerEvadingWantedLevel`
- [x] `IsPlayerInFreeCamMode`
- [x] `IsPlayerUsingSuperJump`
- [x] `IsPointInsideColshape`
- [x] `IsPrincipalAceAllowed`
- [x] `IsTrainCaboose`
- [x] `IsVehicleEngineStarting`
- [x] `IsVehicleExtraTurnedOn`
- [x] `IsVehicleSirenOn`
- [x] `IsVehicleTyreBurst`
- [x] `IsVehicleWindowIntact`
- [x] `LoadResourceFile`
- [x] `LoadPlayerCommerceData`
- [x] `MumbleCreateChannel`
- [x] `MumbleIsPlayerMuted`
- [x] `MumbleSetPlayerMuted`
- [x] `NetworkGetEntityFromNetworkId`
- [x] `NetworkGetEntityOwner`
- [x] `NetworkGetFirstEntityOwner`
- [x] `NetworkGetNetworkIdFromEntity`
- [x] `NetworkGetVoiceProximityOverrideForPlayer`
- [x] `PerformHttpRequestInternal`
- [x] `PerformHttpRequestInternalEx`
- [x] `PrintStructuredTrace`
- [x] `ProfilerEnterScope`
- [x] `ProfilerExitScope`
- [x] `ProfilerIsRecording`
- [x] `RegisterCommand`
- [x] `RegisterConsoleListener`
- [x] `RegisterResourceAsset`
- [x] `RegisterResourceAsEventHandler`
- [x] `RegisterResourceBuildTaskFactory`
- [x] `RemoveBlip`
- [x] `RemoveConvarChangeListener`
- [x] `RemoveAllPedWeapons`
- [x] `RemoveStateBagChangeHandler`
- [x] `RequestPlayerCommerceSession`
- [x] `RemoveWeaponComponentFromPed`
- [x] `RemoveWeaponFromPed`

</details>

<details>
<summary>S–Z</summary>

- [x] `SaveResourceFile`
- [x] `ScanResourceRoot`
- [x] `ScheduleResourceTick`
- [x] `SetBlipSprite`
- [x] `SetColshapeEntityType`
- [x] `SetConvar`
- [x] `SetConvarReplicated`
- [x] `SetConvarServerInfo`
- [x] `SetCurrentPedWeapon`
- [x] `SetEntityCoords`
- [x] `SetEntityDistanceCullingRadius`
- [x] `SetEntityIgnoreRequestControlFilter`
- [x] `SetEntityHeading`
- [x] `SetEntityOrphanMode`
- [x] `SetEntityRotation`
- [x] `SetEntityRemoteSyncedScenesAllowed`
- [x] `SetEntityRoutingBucket`
- [x] `SetEntityVelocity`
- [x] `SetGameType`
- [x] `SetHttpHandler`
- [x] `SetMapName`
- [x] `SetPedAmmo`
- [x] `SetPedArmour`
- [x] `SetPedCanRagdoll`
- [x] `SetPedComponentVariation`
- [x] `SetPedConfigFlag`
- [x] `SetPedDefaultComponentVariation`
- [x] `SetPedEyeColor`
- [x] `SetPedFaceFeature`
- [x] `SetPedHairTint`
- [x] `SetPedHeadBlendData`
- [x] `SetPedHeadOverlay`
- [x] `SetPedHeadOverlayColor`
- [x] `SetPedIntoVehicle`
- [x] `SetPedPropIndex`
- [x] `SetPedRandomComponentVariation`
- [x] `SetPedRandomProps`
- [x] `SetPedResetFlag`
- [x] `SetPedToRagdoll`
- [x] `SetPedToRagdollWithFall`
- [x] `SetPlayerControl`
- [x] `SetPlayerCullingRadius`
- [x] `SetPlayerInvincible`
- [x] `SetPlayerModel`
- [x] `SetPlayerName`
- [x] `SetPlayerRoutingBucket`
- [x] `SetPlayerWantedLevel`
- [x] `SetResourceKvp`
- [x] `SetResourceKvpFloat`
- [x] `SetResourceKvpFloatNoSync`
- [x] `SetResourceKvpInt`
- [x] `SetResourceKvpIntNoSync`
- [x] `SetResourceKvpNoSync`
- [x] `SetRoutingBucketEntityLockdownMode`
- [x] `SetRoutingBucketPopulationEnabled`
- [x] `SetStateBagValue`
- [x] `SetVehicleAlarm`
- [x] `SetVehicleBodyHealth`
- [x] `SetVehicleColourCombination`
- [x] `SetVehicleColours`
- [x] `SetVehicleCustomPrimaryColour`
- [x] `SetVehicleCustomSecondaryColour`
- [x] `SetVehicleDirtLevel`
- [x] `SetVehicleDoorBroken`
- [x] `SetVehicleDoorsLocked`
- [x] `SetVehicleNumberPlateText`
- [x] `StartFindKvp`
- [x] `StartResource`
- [x] `StateBagHasKey`
- [x] `StopResource`
- [x] `TaskCombatPed`
- [x] `TaskDriveBy`
- [x] `TaskEnterVehicle`
- [x] `TaskEveryoneLeaveVehicle`

[Ped movement task RPC comparison](docs/onesync-transform-rpc.md#ped-movement-tasks)

- [x] `TaskGoStraightToCoord`
- [x] `TaskGoToCoordAnyMeans`
- [x] `TaskGoToEntity`
- [x] `TaskHandsUp`
- [x] `TaskLeaveAnyVehicle`
- [x] `TaskLeaveVehicle`
- [x] `TaskPlayAnim`
- [x] `TaskPlayAnimAdvanced`
- [x] `TaskReactAndFleePed`
- [x] `TaskShootAtCoord`
- [x] `TaskShootAtEntity`
- [x] `TaskWarpPedIntoVehicle`
- [x] `TriggerClientEventInternal`
- [x] `TriggerEventInternal`
- [x] `TriggerLatentClientEventInternal`
- [x] `VerifyPasswordHash`
- [x] `WasEventCanceled`

</details>

### Lua aliases

[RPC behavior and local verification](docs/onesync-transform-rpc.md#lua-aliases)

- [x] `ApplyPedOverlay` → `AddPedDecorationFromHashes`
- [x] `N_0xce5d0e5e315db238` → `AddBlipForArea`
- [x] `SetPedDecoration` → `AddPedDecorationFromHashes`
- [x] `SetPedHairColor` → `SetPedHairTint`

[upstream-resources]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp
[upstream-dependencies]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp
[upstream-script-loader]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptingComponent.cpp
[upstream-build-tasks]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceBuildTasks.cpp
[upstream-scheduler]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua
[upstream-resource-events]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceEventComponent.cpp
[upstream-resource-lifecycle]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/Resource.cpp
[upstream-lua-host]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp
[upstream-kvp]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp
[upstream-status]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp
[upstream-profiler]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/Profiler.cpp
[upstream-watchdog]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerWatchdog.cpp
