# FxServer-Rust TODO

The reference is the official Windows
FXServer build **38781** and its [pinned CitizenFX source][upstream]. The [native inventory](docs/server-native-inventory.csv)
contains **385 canonical server-side Lua natives** and **4 aliases**. Of those
385 natives, 78 have direct OneSync RPC entries.

**The Lua runtime exposes 376 of 385 named bindings. The other 9 are pending.** Completed work and available bindings are recorded in [DONE.md](DONE.md). Full behavioral parity is
tracked by the release gates below. See the
[compatibility findings](docs/native-compatibility.md) and the
[measured performance](README.md#performance-benchmark).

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

See the [completed comparisons](DONE.md#additional-server-contracts-from-the-source-audit) and [local regressions](DONE.md#server-contract-regressions). The remaining live checks require provider access.

- [ ] Complete signed admission and verify provider decisions with authorized linked and unlinked accounts. The [pinned-key verifier and signed process tests](docs/server-audit-comparisons.md#signed-providers-and-registration) cover both policies locally. Stock observed one linked account. Verify a provider-issued Rust server identity and key rotation. [Stock provider handling][upstream-connect] · [Rust admission](src/server/client.rs)
- [ ] With issued registration credentials, compare the structured success trace, Lua event, host convar and matching notices with a registered stock server. Track public directory visibility separately in the listing task. [Stock registration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerNucleusMock.cpp) · [Rust registration](src/server/registration.rs) · [Registered stock callback and local Rust notice checks](docs/server-audit-comparisons.md#signed-providers-and-registration)

### Resource hosts, built-ins and persistence

- [ ] Run complete ESX, QBCore, Qbox, ox and pma-voice resources on both servers with their real dependencies and clients. Verify signed character admission and simultaneous players after the [single-client checks](docs/runtime-verification.md#package-and-character-checks-on-2026-12-12). See the [integrated startup checks](docs/runtime-verification.md#integrated-runtime-follow-up). The [manifest and isolated startup probes](docs/framework-tests.md) cover selected Lua contracts only.
- [ ] Extend the [opt-in Node host](docs/node-runtime.md) beyond the [stock fixtures](docs/node-runtime.md#stock-windows-38781-comparison) for conditional resolution, ESM, binary values, native dispatch and asynchronous callbacks. Extend the [local SQL checks](docs/local-mysql.md) to transaction timeout and cancellation, binary values, database restarts, and compare event and export behavior with 38781. [Host checks](docs/runtime-verification.md#integrated-runtime-follow-up)
- [ ] Extend the [classic managed starter](docs/mono-runtime.md) to support dependency resolution, tick cadence under load, event arguments, native results and cleanup across pending callbacks. Compare supported Mono and v2 behavior with 38781. [Host checks](docs/runtime-verification.md#host-execution)
- [ ] Close the remaining script-visible CfxLua library gaps. Extend JSON parity to the remaining module options and malformed inputs. Compare the [MessagePack options, extensions and buffered packers](docs/server-msgpack.md) against stock after the [default pack/unpack comparison](docs/native-compatibility.md#resource-messagepack). Check [vector constructors, iteration, concatenation and metamethods](docs/server-vectors.md) in the embedded server VM, including table-key identity and diagnostics. Compare `load` reader callbacks, error annotations and full traceback formatting with stock after the [23 host records](docs/native-compatibility.md#cfxlua-host-probe). Preserve VM limits and record intentional sandbox differences. [JSON module defaults](docs/native-compatibility.md#json-module-defaults) · [Host fixture](tests/fixtures/cfxlua_host_probe/) · [VM setup](src/scripting/mod.rs) · [Vector implementation](src/scripting/natives/vectors.rs)
- [ ] Run the stock `yarn` and `webpack` resources end to end once JS hosting is available. Compare first build, up-to-date restart, failed build and the client package produced after a successful rebuild. Verify chat selection, rendering and keyboard input after refresh following the [initial delivery check](docs/runtime-verification.md#node-and-chat-checks). [Built-in resource evidence](docs/native-compatibility.md#bundled-system-resources)
- [ ] Extend the [portable txAdmin integration](docs/txadmin.md#portable-windows-preview) beyond [verified child controls, resource reports, heartbeat and client delivery](docs/txadmin.md#preview-6-verification). Verify persistent moderation, authenticated menus, scheduled shutdown and more than one signed player. Compare native startup without a CFG against the dedicated stock monitor. [Launcher and monitor sources](docs/native-compatibility.md#bundled-system-resources)
- [ ] Reconcile the stock resource filesystem with the port's canonical local roots. Compare supported mount names, explicit references, live remount after refresh, and read/write visibility across resources. Reuse the verified file grants and document intentionally restricted paths. [Stock VFS][stock-vfs] · [Rust file bindings](src/scripting/natives/resource_files.rs)

### Listener, admission and resource delivery

- [ ] Support non-loopback gameplay and discovery. Rust requires loopback binds for `local_game`; a working public status listener alone cannot admit a remote player. Compare discovery, configuration download, ENet join, session cleanup and reconnect from a second host. Verify stock multicast DNS advertisement separately from UDP `getinfo`. [Rust configuration](src/config.rs) · [Discovery](src/server/discovery.rs) · [Stock game server][upstream-game-server]
- [ ] Compare the local UDP `getstatus` reply against stock and add authenticated RCON alongside `getinfo`. Compare returned player/status fields, disabled RCON, an authorized read-only command and its console output. [Local UDP status checks](docs/native-compatibility.md#loopback-udp-status) · [Stock game server][upstream-game-server]
- [ ] Match stock TCP listener policies and HTTP negotiation. Compare the implemented `net_tcpConnLimit` against stock, then verify connection timeout, trusted proxy ranges and HTTP/1.1 versus optional HTTP/2 over TLS on the advertised endpoint. Compare the negotiated protocol and observable close/reconnect behavior. [Local TCP limit evidence](docs/native-compatibility.md#per-address-tcp-connection-limit) · [Stock listener sources][stock-net]
- [ ] Compare the implemented `sv_httpFileServerProxyOnly` rule against stock. Run a direct client and a configured proxy against a stream file and `resource.rpf`, including the archive exception. [Local download policy checks](docs/native-compatibility.md#proxy-only-resource-downloads) · [Stock download handler][stock-files]
- [ ] Compare [pool increases](docs/server-pools.md) with stock for an allowed request, an unknown pool, an out-of-range value and the value a joining client sees. Check the client allocation and a title change during a failed limits download. [Stock registration][upstream-connect] · [Rust defaults](src/config.rs)
- [ ] Verify pure level, enhanced host support and ScriptHook behavior in a joining GTA client, and compare the remaining fixed admission flags. [Four matched admission replies](docs/native-compatibility.md#configured-local-admission-fields) Track signed account identifiers and provider availability alongside the existing registration and token tasks. [Rust admission reply](src/server/client.rs) · [Stock connection method][upstream-connect]

### Game state, events and scripting contracts

- [ ] Repeat the [two-client big mode check](docs/onesync-wire.md#live-rust-virtual-slot-check) alongside a fresh FXServer 38781 run and extend it to remote slot reuse, distance transitions, larger live populations and sustained script event delivery under load. [Local tests](docs/onesync-wire.md#local-virtual-player-slots) · [Mode evidence](docs/onesync-wire.md#live-protocol-and-acknowledgment-comparison) · [Admission reply](src/server/client.rs)
- [ ] Compare live creates, updates and removals with stock in [ARQ](docs/onesync-wire.md#local-arq-recovery) and NAK modes under the same loss schedule and verify the surviving client's entity state. [Acknowledgment evidence](docs/onesync-wire.md#local-nak-recovery)
- [ ] Add RedM server mode across manifest admission, client game negotiation, RDR3 sync trees, player and entity replication and resource startup. Validate two RedM sessions before checking the two mount natives. The current manifest admission checks for GTA V. [Stock game-state components][stock-components] · [Rust manifest admission](src/scripting/manifest/admission.rs)
- [ ] Compare [local fragment pacing and pending limits](docs/latent-resource-events.md#local-transfer-limits-and-pacing) with stock for both packet versions. Reconcile the larger stock payload boundary and legacy sends. Record delivered bytes, completion timing and disconnect cleanup under the same load. Current queue, payload and pacing bounds are documented. [Latent transport](docs/latent-resource-events.md)
- [ ] Instrument sender dispatch and investigate the [zero and ten callback results](docs/latent-resource-events.md#live-queue-retest) for the 540-event override. Repeat the [two-peer limiter and callback checks](docs/latent-resource-events.md#event-limits-and-lua-delivery) and [state bag override](docs/onesync-lua-gameplay.md#live-state-bag-limit-override) alongside fresh stock runs. Check the sender, an unaffected peer and Lua callback counts before and after the threshold. [Wire evidence](docs/onesync-wire.md) · [Rust state-bag ingress](src/server/onesync/state_bags/ingress.rs)
- [ ] Compare attachment-relative colshape positions and enter/leave events on moving attached entities, then repeat after detach and deletion. Current live colshape cases cover other movement and lifecycle paths. [Colshape observations](docs/native-compatibility.md#live-colshape-events)
- [ ] Verify remaining script-visible entity and RPC effects with a real game client. Use the existing per-family wire fixtures for ped tasks, inventory, animation and vehicle state, then compare the affected owner and observer after migration. Include older supported build layouts where the node fields differ. [RPC family evidence](docs/onesync-transform-rpc.md) · [Lua gameplay observations](docs/onesync-lua-gameplay.md)

### Administration, HTTP and diagnostics

- [ ] Implement Windows FxDK server mode and its SDK IPC lifecycle. Compare launch, ready notification, resource control and shutdown. Separately compare the stock `svgui` player list and network object viewer with a running instance. [FxDK sources][stock-fxdk] · [GUI sources][stock-gui]
- [ ] Finish script HTTP comparisons. For inbound requests compare mixed-case header keys, per-peer limits and monitor routing. For outbound requests check trusted TLS and Cfx.re relay URL handling, and compare the locally tested untrusted-certificate failure with stock. [Inbound evidence](docs/native-compatibility.md#resource-scoped-http-handlers) · [Outbound evidence](docs/native-compatibility.md#outbound-script-http-requests)
- [ ] Compare the metrics endpoint from a separate host and a trusted proxy, including socket cooldown and recovery. The existing private-interface comparison used a client on the server host. [Metrics evidence](docs/native-compatibility.md#live-server-metrics)
- [ ] Compare the locally tested watchdog lanes and warning sequence with stock Windows desktop termination behavior. Compare profiler resource timing and allocator counters beyond the captured Lua scheduler slices. Record platform-specific diagnostics and which stock capture fields a server run actually produces. [Watchdog scope](docs/native-compatibility.md#server-loop-watchdog) · [Profiler scope](docs/native-compatibility.md#script-profiler-recording-and-export)

The [dev integration](https://github.com/Pandatean/FxServer-Rust/commit/024582c) brings the two-client clone comparison, array wire observations, voice control observations and game-event policies into this branch. Real GTA array production and consumption, audible voice delivery and further game-event callbacks still need evidence.

## Native call bridge, console, and storage

- [ ] Compare the [seven new entity hashes](docs/native-compatibility.md#server-entity-hash-dispatch) on stock and verify additional pointer and vector results. Add hashes alongside the nine remaining named bindings. Evaluate the original client hashes associated with the pinned Lua aliases independently from the canonical server hashes. Seven object-returning hashes and the tested coordinate result forms have stock comparisons. [Object results](docs/native-compatibility.md#object-results-through-the-native-bridge) · [Entity coordinates](docs/onesync-lua-gameplay.md#entity-coordinates)
- [ ] Verify argument coercion, omitted arguments, result types and counts, output parameters, error text, and side effects against the same stock build.

## Client sessions and resource delivery

- [ ] Verify signed admission with a registered Cfx.re server and compare incompatible build or protocol responses and cleanup when a client cancels or loses the connection during setup. [Connection method][upstream-connect] · [Game server][upstream-game-server]

## Network events and OneSync

The current live baseline is loopback GTA V Legacy 3889 with non-big
OneSync. See
[WORKING.md](WORKING.md) for in-progress and reviewed branches before
claiming an item.

### Entity creation, ownership, and scope

- [ ] Compare [vehicle re-entry](docs/onesync-scope.md#vehicle-re-entry-and-ownership) under controlled packet loss, ARQ and three or more eligible owners. Check dependency frame selection and late previous-owner updates against 38781. The ordinary two-client NAK test covers both observed local positions.
- [ ] Track the two additional used object IDs on stock after the four lockdown attempts and bucket changes. Compare vehicle lifetimes before attributing the difference to ID accounting. [Rectangle and object counts](docs/server-audit-comparisons.md#rectangle-and-object-counts)
- [ ] Compare the timing, arguments, and visibility of `entityCreating`, `entityCreated`, `entityRemoved`, `playerEnteredScope`, `playerLeftScope`, and the player/entity bucket change events. Verify cancellation, late join, and scope reentry without duplicate notifications. [OneSync state][upstream-onesync] · [OneSync natives][upstream-onesync-natives]
- [ ] Compare GTA V network array updates with stock clients. Twelve admitted-peer wire records matched stock. Real GTA array production and consumption still need verification. [Wire and GTA client evidence](docs/onesync-wire.md#synchronized-arrays)
- [ ] Expand the OneSync RPC bridge beyond entity transforms and `CreateVehicle`. [Transform payload and owner tests](docs/onesync-transform-rpc.md) Use the 78 inventoried RPC definitions and verify each family with connected clients. Cover target selection, missing or changing owners, pending creations, result types, and observable client effects. [Native inventory](docs/server-native-inventory.csv) · [Server RPC implementation][upstream-onesync-rpc]

### Network events and voice

- [ ] Expand stock OneSync game-event coverage beyond vehicle component control request and reply. V2 forwarding matched the tested convars, administrative blocking and per-entity request-control scenarios with admitted peers. The clear-ped-tasks event matched Lua arguments, forwarding and cancellation. Verify further callbacks and real GTA client effects. [Game-event verification](docs/onesync-game-events.md)
- [ ] Extend the [local Mumble listener and radio checks](docs/voice-parity.md). Compare built-in Mumble voice against FXServer 38781 with two GTA V Legacy 3889 clients. Both Rust clients negotiated UDP. All five stored transport observations matched. Compare audible proximity, whisper and listener playback, fallback timing under loss and external voice-server coexistence. [Two-client voice evidence](docs/local-mumble-voice.md#embedded-client-transport) · [Voice server natives][upstream-voice]

## Script HTTP, public status, and diagnostics

- [ ] Complete supported Cfx registration and verify normal listing visibility with an authorized, publicly reachable test server. [Private HTTP heartbeat comparison](docs/native-compatibility.md#server-listing-heartbeat)

## Release gates

- [ ] Bind the nine remaining canonical names in the pinned inventory. The startup audit covers 376 canonical functions and all four aliases. [Named Lua coverage](docs/native-compatibility.md#port-status)
- [ ] Maintain a live comparison case for every implemented native. Cover ordinary input, edge input, and state transitions or client effects where applicable.
- [ ] Pass the full reference comparison with equivalent configuration, resource registry, and client scenarios. Record the exact FXServer build, Rust revision, platform, and comparison output.
- [ ] Keep a repeatable two-client test session for the shipped protocol and OneSync modes. Record the client build, fixtures, settings, and which normal and failure scenarios passed against stock. Stock 38781 loaded 3258 content with a 3889 executable in the peer-hosted test. [Executable selection evidence](docs/local-fivem-session.md#fxserver-38781-executable-selection)
- [ ] Assign each native family to an isolated development branch, review its evidence, and commit and push each verified change.

### Local verification commands

The [OneSync replay](docs/onesync-wire.md#local-replay-without-a-game-client) runs both ID widths with loopback ENet peers. Use it before scheduling the remaining GTA client comparisons.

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

- [ ] Repeat the two-client type-8 pickup placement comparison against
  Windows FXServer 38781 after the `DoesEntityExist` result fix. Check the
  live and deleted handle through the named and hash paths. [Placement comparison](docs/onesync-lua-gameplay.md#type-8-pickup-placement)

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
