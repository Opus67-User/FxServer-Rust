# FxServer-Rust TODO

The reference is the official Windows
FXServer build **38781** and its [pinned CitizenFX source][upstream]. The [native inventory](docs/server-native-inventory.csv)
contains **385 canonical server-side Lua natives** and **4 aliases**. Of those
385 natives, 78 have direct OneSync RPC entries.

**The Lua runtime exposes 376 of 385 named bindings. The other 9 are pending.** Completed work and available bindings are recorded in [DONE.md](DONE.md). Full behavioral parity is
tracked by the release gates below. See the
[compatibility findings](docs/native-compatibility.md) and the
[measured performance](README.md#performance-benchmark).

## 1.5× benchmark targets

Measure each workload against stock in both launch orders. [Current results](docs/benchmarks.md#remaining-15-benchmark-targets-on-windows) · [Feasibility plan](docs/performance-next-steps.md) · [HTTP experiments](docs/benchmarks.md#http-write-coalescing-and-live-status-caching)

- [ ] Synchronous bcrypt verification at the original work factor.
- [ ] Fresh TCP throughput with one worker and with 32 workers.

## Server component audit

Scope: Windows build 38781, Rust main at `1ebee4c`, and the separately published dev work at `5f0aaeb`. The [Windows component manifest][stock-components] includes two game-state implementations, three scripting language families, and Windows-specific administration tools. The 385-name inventory covers only the generated Lua server API. The tasks below identify missing behavior or name the comparison still needed. Existing working implementations and their fixtures are indexed in [DONE.md](DONE.md).

| Stock Windows components | Where to follow the behavior in Rust | Open comparison |
| --- | --- | --- |
| `citizen:server:main`, `citizen:server:instance`, `conhost:server` | [Entry point](src/main.rs), [CFG replay](src/config/startup.rs), [live commands and ACL](src/scripting/administration.rs) | Monitor launch, icon and pool commands, remote console. |
| `citizen:resources:core`, `citizen:resources:metadata:lua`, `vfs:core`, `vfs:impl:server` | [Discovery](src/resources.rs), [manifest evaluation](src/scripting/manifest.rs), [resource lifecycle](src/scripting/lifecycle.rs) | Mount behavior, build tasks with real JS providers, stock built-ins. |
| `scripting:server`, `citizen:scripting:core`, `citizen:scripting:lua`, `citizen:scripting:node`, `citizen:scripting:mono`, `citizen:scripting:mono-v2` | [VM setup](src/scripting/mod.rs), [scheduler](src/scripting/scheduler.rs), [native registration](src/scripting/natives.rs) | CfxLua libraries, named versus hash invocation, JS and managed hosts. |
| `net:base`, `net:packet`, `net:tcp-server`, `net:http-server`, `citizen:server:net`, `http-client` | [Listeners](src/server/endpoints.rs), [game transport](src/server/transport.rs), [outbound HTTP](src/scripting/natives/outbound_http.rs) | Off-host sessions, HTTP negotiation, proxy handling, latent transfer limits. |
| `citizen:server:impl`, `pool-sizes-state`, `svadhesive` | [Admission](src/server/client.rs), [sessions](src/server/sessions.rs), [listing](src/server/listing.rs), [client packages](src/server/client_resources.rs) | Pool limits, signed admission, registration and account-backed services. For proprietary behavior, use public interfaces and authorized stock observations. |
| `citizen:server:state:fivesv`, `citizen:server:state:rdr3sv`, `voip-server:mumble` | [OneSync](src/server/onesync/mod.rs), [replication](src/server/onesync/replication.rs), [voice](src/server/voice.rs) | Big mode, positive acknowledgments, RDR3 state and audible voice delivery. |
| `citizen:server:monitor`, `citizen:server:fxdk`, `citizen:server:gui`, `citizen:devtools` | [Startup](src/main.rs), [metrics](src/metrics.rs), [profiler](src/profiler.rs), [watchdog](src/watchdog.rs) | txAdmin child lifecycle, SDK IPC, GUI and profiling coverage. |

### Additional server contracts from the source audit

Compared Rust `main` at [47b224a](https://github.com/Pandatean/FxServer-Rust/commit/47b224ad446b71bba5a1d2819bc2b849920dfb2a) with the pinned [FXServer 38781 source][upstream]. These are source findings. The checks in each row still need a stock run.

- [ ] Return configured game endpoints from `POST /client` method `getEndpoints`. Rust returns an empty array for an authorized local session. Stock reads the current `sv_endpoints` and splits it on whitespace. Compare the default, one address and two addresses in configured order, then change the setting and repeat with the same session token. [Stock handler][upstream-connect] · [Rust dispatch](src/server/client.rs)
- [ ] Honor `sv_maxClientEndpointRequestSize` on `/client`. Rust fixes the body limit at 100 KiB, which matches the stock default. Set a smaller limit and compare valid form bodies exactly at the boundary and one byte over it, including the returned error. [Stock HTTP handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientHttpHandler.cpp) · [Rust body reader](src/server/client.rs)
- [ ] Apply identity-provider policy during admission. Stock evaluates `sv_authMinTrust`, `sv_authMaxVariance` and the linked Steam requirement. Rust exposes `enforceSteamAuth` in HTTP status. Once signed admission is available, compare actual join decisions and rejection reasons for authorized test accounts with different linked providers. [Stock admission][upstream-connect] · [Rust admission](src/server/client.rs) · [Rust status](src/server/status.rs)
- [ ] Apply the server-wide `sv_entityLockdown` default when a routing bucket has no explicit mode. Rust already checks per-bucket lockdown on clone admission. Compare the same non-player clone in an unconfigured bucket, a bucket with an explicit inactive override and a bucket with an explicit strict override. [Stock clone admission][upstream-onesync] · [Rust world state](src/server/onesync/world.rs)
- [ ] Wire the stock replication settings into the non-big OneSync path. Compare `onesync_distanceCulling` and `onesync_distanceCullVehicles` with a distant occupied vehicle, `onesync_radiusFrequency` with a moving non-player object at two distances, and `onesync_forceMigration` when an owner leaves scope. Record visibility, update intervals and ownership separately. Rust already has scope and per-entity radius fixtures. [Stock replication][upstream-onesync] · [Rust replication](src/server/onesync/replication.rs)
- [ ] Add the OneSync console commands `onesync_clearArea` and `onesync_showObjectIds`. Verify that clearing a rectangle preserves players, includes its lower edges and excludes its upper edges. Compare global and per-client used/sent ID counts before and after creating and removing an object. [Stock commands][upstream-onesync] · [Rust command dispatch](src/scripting/administration.rs)
- [ ] Complete the resource-visible side of successful Cfx registration. Stock emits `_cfx_internal:nucleusConnected` with the HTTPS URL and sets `web_baseUrl` to the host. It then processes server notices against convars and started resources. Extend the existing registration task with a listening resource and matching/nonmatching notice fixtures. [Stock registration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerNucleusMock.cpp) · [Stock notice rules](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/NoticeLogicProcessor.cpp) · [Rust listing](src/server/listing.rs)

### Resource hosts, built-ins and persistence

- [ ] Run JavaScript shared and server scripts through a Node resource host. Compare module resolution, Node version selection, tick callbacks, native calls, events and exports across JS and Lua. Stop and restart the provider while callbacks are pending. Rust currently rejects JS at resource startup. [Host comparison](docs/native-compatibility.md#script-host-coverage) · [Rust lifecycle](src/scripting/lifecycle.rs)
- [ ] Load managed server resource assemblies. Compare the stock Mono and Mono v2 launch paths, dependency resolution, tick scheduling, event arguments, native results and cleanup after restart with one small resource for each host. [Stock components][stock-components] · [Host comparison](docs/native-compatibility.md#script-host-coverage)
- [ ] Close the remaining script-visible CfxLua library gaps. Extend JSON parity to module options, custom key order, binary decoding, non-finite numbers (including vector components), and malformed inputs. Implement and compare MessagePack calls, remaining vector and quaternion operations, protected calls, bounded text loading, and tracebacks in a resource VM. Preserve VM limits and record intentional sandbox differences. [Resource JSON](docs/native-compatibility.md#resource-json-conversion) · [Host fixture](tests/fixtures/cfxlua_host_probe/) · [VM setup](src/scripting/mod.rs) · [Vector implementation](src/scripting/natives/vectors.rs)
- [ ] Run the stock `yarn` and `webpack` resources end to end once JS hosting is available. Compare first build, up-to-date restart, failed build and the client package produced after a successful rebuild. Compare stock chat selection and actual client UI after a refresh with the existing Rust console-only chat fixture. [Built-in resource evidence](docs/native-compatibility.md#bundled-system-resources)
- [ ] Support the txAdmin monitor lifecycle. Compare launching without a CFG, starting the managed game-server child, exchanging management state, and stopping or restarting the child. Stock selects a dedicated monitor instance and has a separate child-side monitor path. [Launcher and monitor sources](docs/native-compatibility.md#bundled-system-resources)
- [ ] Reconcile the stock resource filesystem with the port's canonical local roots. Compare supported mount names, explicit references, live remount after refresh, and read/write visibility across resources. Reuse the verified file grants and document intentionally restricted paths. [Stock VFS][stock-vfs] · [Rust file bindings](src/scripting/natives/resource_files.rs)
- [ ] Provide an import path for existing stock resource KVP stores. Stock uses RocksDB and Rust persists to SQLite with a journal. Compare reads, key types, binary values, resource isolation and prefix enumeration after importing a copy of a populated stock store, including a repeated import. [Persistence and recovery evidence](docs/native-compatibility.md#resource-key-value-storage)

### Listener, admission and resource delivery

- [ ] Support non-loopback gameplay and discovery. Rust requires loopback binds for `local_game`; a working public status listener alone cannot admit a remote player. Compare discovery, configuration download, ENet join, session cleanup and reconnect from a second host. Verify stock multicast DNS advertisement separately from UDP `getinfo`. [Rust configuration](src/config.rs) · [Discovery](src/server/discovery.rs) · [Stock game server][upstream-game-server]
- [ ] Add the stock UDP `getstatus` and authenticated RCON services alongside `getinfo`. Compare returned player/status fields, disabled RCON, an authorized read-only command and its console output. [Rust discovery](src/server/discovery.rs) · [Stock game server][upstream-game-server]
- [ ] Match stock TCP listener policies and HTTP negotiation. Compare `net_tcpConnLimit`, connection timeout, trusted proxy ranges and HTTP/1.1 versus optional HTTP/2 over TLS on the advertised endpoint. Verify the negotiated protocol and observable close/reconnect behavior. [Stock listener sources][stock-net] · [Rust endpoints](src/server/endpoints.rs)
- [ ] Implement the file-download policy selected by `sv_httpFileServerProxyOnly`. Compare a direct client and a configured proxy fetching a stream file and `resource.rpf`, including the archive exception. Existing file-server fixtures compare advertised URLs. [Stock download handler][stock-files] · [Rust download handler](src/server/client.rs)
- [ ] Implement the stock `increase_pool_size` command and publish accepted values through `sv_poolSizesIncrease`. Compare an allowed request, an unknown pool, an out-of-range value and the value a joining client sees. Rust currently seeds the server-info string. [Stock registration][upstream-connect] · [Rust defaults](src/config.rs)
- [ ] Verify pure level, enhanced host support and ScriptHook behavior in a joining GTA client, and compare the remaining fixed admission flags. [Four matched admission replies](docs/native-compatibility.md#configured-local-admission-fields) Track signed account identifiers and provider availability alongside the existing registration and token tasks. [Rust admission reply](src/server/client.rs) · [Stock connection method][upstream-connect]

### Game state, events and scripting contracts

- [ ] Implement OneSync big mode, including virtual slot assignment and reuse, player visibility outside the fixed-slot limit, and scope transitions across buckets. Rust advertises `onesync_big = false` even with extended object IDs. Reuse the two-client stock slot comparison before testing a larger population. [Mode evidence](docs/onesync-wire.md#live-protocol-and-acknowledgment-comparison) · [Admission reply](src/server/client.rs)
- [ ] Implement the selectable positive-acknowledgment replication mode. The local Rust path uses NAK recovery. Compare creates, updates and removals with stock in each mode under the same loss schedule and verify the surviving client's entity state. [Acknowledgment evidence](docs/onesync-wire.md#local-nak-recovery)
- [ ] Add RedM server mode across manifest admission, client game negotiation, RDR3 sync trees, player and entity replication and resource startup. Validate two RedM sessions before checking the two mount natives. The current manifest admission checks for GTA V. [Stock game-state components][stock-components] · [Rust manifest admission](src/scripting/manifest/admission.rs)
- [ ] Reconcile latent event pacing, maximum accepted payload, pending limits and retry behavior with stock for both packet versions. Record delivered bytes, completion timing and disconnect cleanup under the same load. Current queue, payload and pacing bounds are documented. [Latent transport](docs/latent-resource-events.md)
- [ ] Compare state-bag and resource event limiter overrides and burst callback delivery. Check the sender, an unaffected peer and Lua callback counts before and after the threshold. [Wire evidence](docs/onesync-wire.md) · [Rust state-bag ingress](src/server/onesync/state_bags/ingress.rs)
- [ ] Compare attachment-relative colshape positions and enter/leave events on moving attached entities, then repeat after detach and deletion. Current live colshape cases cover other movement and lifecycle paths. [Colshape observations](docs/native-compatibility.md#live-colshape-events)
- [ ] Verify remaining script-visible entity and RPC effects with a real game client. Use the existing per-family wire fixtures for ped tasks, inventory, animation and vehicle state, then compare the affected owner and observer after migration. Include older supported build layouts where the node fields differ. [RPC family evidence](docs/onesync-transform-rpc.md) · [Lua gameplay observations](docs/onesync-lua-gameplay.md)

### Administration, HTTP and diagnostics

- [ ] Implement Windows FxDK server mode and its SDK IPC lifecycle. Compare launch, ready notification, resource control and shutdown. Separately compare the stock `svgui` player list and network object viewer with a running instance. [FxDK sources][stock-fxdk] · [GUI sources][stock-gui]
- [ ] Finish script HTTP comparisons. For inbound requests compare mixed-case header keys, per-peer limits and monitor routing. For outbound requests compare TLS success and failure and stock Cfx.re relay URL handling. Existing fixtures cover binary bodies, redirects and cancellation. [Inbound evidence](docs/native-compatibility.md#resource-scoped-http-handlers) · [Outbound evidence](docs/native-compatibility.md#outbound-script-http-requests)
- [ ] Compare the metrics endpoint from a separate host and a trusted proxy, including socket cooldown and recovery. The existing private-interface comparison used a client on the server host. [Metrics evidence](docs/native-compatibility.md#live-server-metrics)
- [ ] Compare watchdog lane coverage, warning sequence and Windows desktop termination behavior. Compare profiler resource timing and allocator counters beyond the captured Lua scheduler slices. Record platform-specific diagnostics and which stock capture fields a server run actually produces. [Watchdog scope](docs/native-compatibility.md#server-loop-watchdog) · [Profiler scope](docs/native-compatibility.md#script-profiler-recording-and-export)

The [dev comparison](https://github.com/Pandatean/FxServer-Rust/commit/5f0aaeb) already contains the two-client clone comparison, twelve array wire observations, four voice control observations and game-event policy work. For the existing main-branch rows below, integrate or reuse those fixtures before scheduling new runs. Real GTA array production/consumption, audible voice delivery and further game-event callbacks still need evidence.

## Native call bridge, console, and storage

- [ ] Extend hash dispatch to remaining native families and verify additional pointer and vector results. Evaluate the original client hashes associated with the pinned Lua aliases independently from the canonical server hashes. Seven object-returning hashes and the tested coordinate result forms have stock comparisons. [Object results](docs/native-compatibility.md#object-results-through-the-native-bridge) · [Entity coordinates](docs/onesync-lua-gameplay.md#entity-coordinates)
- [ ] Verify argument coercion, omitted arguments, result types and counts, output parameters, error text, and side effects against the same stock build.

## Client sessions and resource delivery

- [ ] Verify signed admission with a registered Cfx.re server and compare incompatible build or protocol responses and cleanup when a client cancels or loses the connection during setup. [Connection method][upstream-connect] · [Game server][upstream-game-server]

## Network events and OneSync

The current live baseline is loopback GTA V Legacy 3889 with non-big
OneSync. See
[WORKING.md](WORKING.md) for in-progress and reviewed branches before
claiming an item.

### Entity creation, ownership, and scope

- [ ] Compare boat, aircraft, trailer, train, object and door clones with stock clients. Check linked train carriages, controller changes and removal. [Implemented clone schemas](docs/onesync-server-entities.md)
- [ ] Compare the timing, arguments, and visibility of `entityCreating`, `entityCreated`, `entityRemoved`, `playerEnteredScope`, `playerLeftScope`, and the player/entity bucket change events. Verify cancellation, late join, and scope reentry without duplicate notifications. [OneSync state][upstream-onesync] · [OneSync natives][upstream-onesync-natives]
- [ ] Compare GTA V network array updates with stock clients. Local ENet tests covered late join, binary payloads, bucket isolation and release on disconnect. [Wire format and limits](docs/onesync-wire.md#synchronized-arrays)
- [ ] Expand the OneSync RPC bridge beyond entity transforms and `CreateVehicle`. [Transform payload and owner tests](docs/onesync-transform-rpc.md) Use the 78 inventoried RPC definitions and verify each family with connected clients. Cover target selection, missing or changing owners, pending creations, result types, and observable client effects. [Native inventory](docs/server-native-inventory.csv) · [Server RPC implementation][upstream-onesync-rpc]

### Network events and voice

- [ ] Expand stock OneSync game-event coverage beyond vehicle component control request and reply. Compare additional callback families, request-control policy and blocking options with stock clients. [Local cancellable event verification](docs/onesync-game-events.md)
- [ ] Compare built-in Mumble voice against FXServer 38781 with two GTA V Legacy 3889 clients. Verify UDP media, proximity, whispers, listeners, and external voice-server coexistence. [Voice server natives][upstream-voice]

## Script HTTP, public status, and diagnostics

- [ ] Complete supported Cfx registration and verify normal listing visibility with an authorized, publicly reachable test server. [Private HTTP heartbeat comparison](docs/native-compatibility.md#server-listing-heartbeat)

## Release gates

- [ ] Bind every canonical name and all four aliases in the pinned inventory. Audit the full Lua surface.
- [ ] Maintain a live comparison case for every implemented native. Cover ordinary input, edge input, and state transitions or client effects where applicable.
- [ ] Pass the full reference comparison with equivalent configuration, resource registry, and client scenarios. Record the exact FXServer build, Rust revision, platform, and comparison output.
- [ ] Keep a repeatable two-client test session for the shipped protocol and OneSync modes. Record the client build, fixtures, settings, and which normal and failure scenarios passed against stock. Stock 38781 loaded 3258 content with a 3889 executable in the peer-hosted test. [Executable selection evidence](docs/local-fivem-session.md#fxserver-38781-executable-selection)
- [ ] Assign each native family to an isolated development branch, review its evidence, and commit and push each verified change.

### Local verification commands

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
python -B -m unittest discover -s tests -p test_native_parity.py
python -B tools/native_inventory.py
```

## Native-by-native checklist

The mount, commerce, player token, listing privacy, and temporary ban
follow-ups require an internet-connected production server for final
validation with authorized test accounts.

`GetMount` and `IsPedOnMount` require RedM admission and replicated
mount state. [Stock mode comparison](docs/native-compatibility.md#ped-mount-queries)

`LoadPlayerCommerceDataExt`, `IsPlayerCommerceInfoLoadedExt`, and
`DoesPlayerOwnSkuExt` require authenticated Cfx.re admission and a
private Tebex FiveM test store to verify package loading and ownership.
[Stock no-store behavior and prerequisites](docs/native-compatibility.md#tebex-backed-commerce-natives)

`GetNumPlayerTokens` and `GetPlayerToken` require authenticated Cfx.re
entitlement tokens and session-scoped storage in Rust. The stock signed
localhost probe observed a nonempty token list.
[Stock observations](docs/native-compatibility.md#authenticated-player-tokens)

`FlagServerAsPrivate` requires a stock comparison of the heartbeat privacy field and local status. Use an authorized listing session or a loopback receiver with default-ingress egress blocked. [Stock heartbeat prerequisite](docs/native-compatibility.md#server-listing-privacy)

`TempBanPlayer` requires a signed test client to verify the ban and subsequent admission. [Stock LAN observation](docs/native-compatibility.md#unverified-listing-and-ban-effects)

- [ ] Compare the live type-8 pickup placement `DoesEntityExist` return
  type against Windows FXServer 38781. The observed value was numeric 1 on
  stock and boolean true on Rust. [Placement comparison](docs/onesync-lua-gameplay.md#type-8-pickup-placement)

Pending named Lua bindings. Available bindings are in [DONE.md](DONE.md#native-by-native-checklist).
See the [canonical inventory](docs/server-native-inventory.csv) for hashes and RPC mappings.

<details>
<summary>A–F</summary>

- [ ] `DoesPlayerOwnSkuExt`
- [ ] `FlagServerAsPrivate`

</details>

<details>
<summary>G</summary>

- [ ] `GetMount`
- [ ] `GetNumPlayerTokens`
- [ ] `GetPlayerToken`

</details>

<details>
<summary>H–R</summary>

- [ ] `IsPedOnMount`
- [ ] `IsPlayerCommerceInfoLoadedExt`
- [ ] `LoadPlayerCommerceDataExt`

</details>

<details>
<summary>S–Z</summary>

- [ ] `TempBanPlayer`

</details>

[upstream]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08
[upstream-resources]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp
[upstream-scheduler]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua
[upstream-connect]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp
[upstream-deferrals]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientDeferral.cpp
[upstream-player-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp
[upstream-game-server]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp
[upstream-onesync]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp
[upstream-onesync-rpc]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp
[upstream-onesync-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp
[upstream-voice]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/ServerMumbleVoice.cpp
[stock-components]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/server_windows/components.json
[stock-vfs]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/vfs-impl-server/src
[stock-net]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-net/src
[stock-files]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/FilesHttpHandler.cpp
[stock-fxdk]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-fxdk/src
[stock-gui]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-gui/src
