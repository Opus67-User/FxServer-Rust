# Compatibility

[Windows FXServer 38781](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) · [Native inventory](server-native-inventory.csv) · [Open work](../TODO.md)

| Area | Verified scope and limits |
| --- | --- |
| [Lua](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#port-status) | 378 of 385 names, 378 hashes and 4 aliases registered. [Seven names are missing](../TODO.md#missing-lua-natives). |
| [OneSync](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-control.md) | Two GTA V Legacy 3889 clients on loopback. Ownership and [state bags](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-lua-gameplay.md) have live tests. Timing can differ. |
| [RPCs](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-transform-rpc.md) | 154 of 156 calls matched per ID width. Rust intentionally removes blips in both `RemoveBlip` cases. |
| [Game events](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-game-events.md) | V2 checks cover build 3889. Legacy packets and [latent event limits](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/latent-resource-events.md) need further comparisons. |
| [Mumble](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/local-mumble-voice.md) | Both clients negotiated UDP. Synthetic audio decoded over UDP and TLS. Live spatial playback remains unverified. |
| [Server access](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/server-audit-comparisons.md) | Local gameplay only. Public listing and internet play are pending. |

## Network event delivery

The sustained Windows loopback comparison matched all 224 per-peer sequence reports and 53,760 events per host. Each row represents a separate run. These figures measure delivery under a fixed workload, not maximum capacity.

| Concurrent ENet sessions | Mode | Windows FXServer 38781 | Rust |
| ---: | --- | ---: | ---: |
| 32 | Legacy host without OneSync | 7,680 / 7,680 | 7,680 / 7,680 |
| 64 | OneSync big | 15,360 / 15,360 | 15,360 / 15,360 |
| 128 | OneSync big | 30,720 / 30,720 | 30,720 / 30,720 |

For the sustained test set `FX_ONESYNC_DICTIONARY` to an installed `onesync-dictionary.bin` and run `cargo test --locked --test server_administration -- --ignored --exact sustained_population_load --nocapture`. The driver admits separate loopback ENet sessions and services all peers while waiting for the Lua reports. Each peer sends one numbered event every 125 ms for 240 rounds. The run checks ID uniqueness, reply routing and every sequence in order. Connection setup is outside the 30-second event window.

For stock use the isolated LAN setup below with only `ensure refill`, default rate limits, matching `sv_maxclients` and `FX_REFILL_PLAYERS` set to 32, 64 or 128. Use OneSync on for 64 and 128. Set `FX_REFILL_ADDRESS` to the loopback endpoint and run `cargo test --locked --test server_administration -- --ignored --exact drives_sustained_population_load --nocapture`. These sessions do not render GTA, spawn a populated world or run framework scripts.

The 16-peer loopback comparison used 32 rounds of four reliable events per connection, spaced 125 ms apart with default limits. Each final event requests its own sequence report inside the Lua handler. A separate command could report before the last event was handled on either host. All 48 per-peer sequences matched across three runs per host, with 6,144 of 6,144 inputs in order on each host. These ENet sessions exercise the event path without rendering or signed players.

Run `cargo test --locked --test server_administration simultaneous_population_load_preserves_all_sequences`. For stock use the loopback configuration below with 16 slots and only `ensure refill` in place of the fixture CFG. Leave the event limits at defaults and run `cargo test --locked --test server_administration drives_population_load -- --ignored` with `FX_REFILL_ADDRESS` set to the stock endpoint.

On Windows, two loopback ENet peers sent six reliable events each at 0, 200, 750, 1250, 3500 and 3750 ms. The [fixture](../tests/fixtures/event-refill) sets a burst of four and a refill rate of two events per second. Lua recorded the following accepted events for each peer.

| Target time (ms) | 0 | 200 | 750 | 1250 | 3500 | 3750 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Windows FXServer 38781 | 4 | 0 | 1 | 1 | 4 | 0 |
| Rust | 4 | 0 | 1 | 1 | 4 | 0 |

Across three trials per host all six per-player sequences matched, including the first accepted event after each wait. Each host delivered 60 of 216 attempts. These are acceptance counts for a custom event rate. The test allows scheduling margin around refill boundaries and uses LAN peers without a GTA client.

Run `cargo test --locked --test server_administration reliable_event_refill_under_simultaneous_load -- --nocapture`. For stock, copy the fixture into an isolated server profile. Use a private CFG with a valid license, loopback TCP and UDP on the same port, `sv_lan true`, `sv_maxclients 2`, `sv_enforceGameBuild 3889` and `exec server.cfg`. Set `FX_REFILL_ADDRESS` to that loopback endpoint and run `cargo test --locked --test server_administration drives_reliable_event_refill -- --ignored --nocapture`. Repeat each run three times.

Rust now expires inactive transfers before distributing the outbound fragment budget, even with `sv_enableNetEventReassembly` disabled. Run `cargo test --locked server::latent_events`. A simulated clock verified that incomplete legacy and V2 uploads, a completed transfer ID and a queued default-rate send remained at 119 seconds and expired at 120 seconds. Re-enabling delivery left no stale send. The timeout comparison with stock remains open.

## Lua coordinates and output pointers

The [coordinate probe](../tests/native_invoke/coordinate_probe/probe.lua) matched all 53 [Windows FXServer 38781 records](../tests/native_invoke/coordinate_probe/stock-38781.txt) at resource startup with OneSync on and no players connected. The probe checks the following cases.

| Records | What the scripts observed |
| --- | --- |
| 22 | Colshape geometry and containment with vectors, quaternions, omitted coordinates, raw `__data` fields, metatable calls, extra arguments and three errors |
| 6 | Float, signed integer and vector outputs for sphere data, including repeated markers, initialized pointers, a spare output and a missing shape |
| 13 | Named and hash-based entity creation, model hashes, coordinate reads, default arguments, zero results without a player, a pending ped and a position passed from `GetEntityCoords` to `IsPointInsideColshape` |
| 12 | Typed outputs for vehicle lights and colours, including unchanged initial values when no vehicle exists |

Install `tests/native_invoke/coordinate_probe` as a server resource on both servers. Start it with an empty world and compare the ordered `COORD|` lines. Run `cargo test --locked --bin fxserver-rust matches_stock_coordinate_arguments_and_outputs` to replay the comparison in Rust. The ENet test `routes_lua_transform_alias_and_vehicle_rpcs_over_enet` checks the outgoing model hash, four transform values and both flags with simulated peers.

The fixture checks the type and validity of handles, rounds headings to whole degrees modulo 360 and tests NaN values by comparison. For a requested 60° heading the stock vehicle reported about 59.9795° and Rust reported 60°. The test covers server state before replication. It does not measure client rendering, ownership changes or synchronized custom colours.

## Lua HTTP request headers

The Windows [38781 HTTP/1.1 capture](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#resource-scoped-http-handlers) recorded four spellings of a request header. The Rust [Lua handler](../tests/fixtures/resource-http/probe.lua) matched all four recorded cases on a single pipelined connection. Each reply kept `Content-Type` and the supplied spelling of `X-MixTest`, `X-MIXTEST`, `x-mixtest` or `x-MixTEST`. Run `cargo test --locked --test native_startup serves_resource_http_through_the_script_vm` to repeat the Rust check.

Hyper normalizes field names. The HTTP/1 listener tracks the spelling separately for each connection. Only fields and values accepted by Hyper reach Lua. If the spelling tracker loses alignment or exceeds its 512 KiB buffer limit, the connection falls back to normalized names. HTTP/2 keeps its lowercase names. Fragmented bodies, chunk extensions, trailers and repeated fields have Rust unit coverage in `cargo test --locked server::resource_http`. Those cases still lack a stock comparison.

## Local checks

```sh
python -B tools/native_inventory.py
cargo test --locked startup_native_bindings_match_the_canonical_checklist
cargo run --locked -- tests/native-parity.toml
cargo test --locked server::onesync::replication
cargo test --locked --bin fxserver-rust server::voice
```

For a stock comparison, follow the [fixture setup](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#reproduce-the-native-parity-probe), capture separate logs and run `python -B tools/native_parity.py stock.log rust.log`. [OneSync replay](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-wire.md#local-replay-without-a-game-client) uses simulated peers.

[Loopback RCON](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#loopback-udp-status) · [Local HTTP/2](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#per-address-tcp-connection-limit)

## GTA V entity queries

On Windows 38781 with OneSync on, create a ped with `CreatePed` and an automobile with `CreateVehicleServerSetter`. Call `GetMount` and `IsPedOnMount` on each handle, zero and 999999 in a fresh session. The first three return integer zero and boolean false respectively. The invalid handle raises an invalid-entity error for each call. The GTA V replication model has no horse relationship. The Rust queries use the normal entity argument and handle validation before returning the GTA V unmounted values. RedM still needs actual horse state and object resolution.

Run `cargo test --locked exposes_replicated_peds_and_vehicles_through_lua_entity_pools` for named calls, integer hash results and invalid handles. The Rust fixture uses a replicated player in a vehicle. Stock used a server-created pedestrian. These checks cover eight named outcomes across equivalent entity categories. The hash assertions are Rust-only.

## Local integration checks

- On a fresh Windows 38781 OneSync server, start [native_bridge_aliases](../tests/fixtures/native_bridge_aliases) and [native_bridge_entities](../tests/fixtures/native_bridge_entities). The new capture matched all 40 alias and pointer cases, the completion marker and 11 entity records in the two reference files. Run `cargo test --locked --bin fxserver-rust scripting::natives::invoke::tests` to compare Rust with the same files, including failure text, type tags, multi-value returns and entity side effects.
- Run `cargo test --locked reused_vehicle_id_does_not_restore_a_deleted_seat_on_partial_player_sync`. A player occupies a vehicle which is removed and recreated with a new generation. The Rust test checks focus, the transmitted seat node, preservation of trailing bits, a partial update without a seat and a later explicit seat assignment. This is a simulated replication test. Live ownership migration still needs a client comparison.

- `deletion_supersedes_an_unacknowledged_vehicle_cull` checks that deletion replaces an outstanding out-of-scope removal in both acknowledgement modes and survives retransmission.
- `mumble_udp_shares_the_game_port_and_routes_in_both_directions` tests encrypted loopback audio after two expired UDP routes swap endpoints. It does not measure in-game playback.
- `cargo test --locked txadmin::` covers deferred kicks after player ID reuse, warning broadcasts, admission during shutdown and separate menu sessions. Persistent moderation and a full restart with signed players still need a live run.
- Rebuild both classic host assemblies. Set `FX_CLASSIC_REFERENCE` to the 38781 classic server reference DLL and run `cargo test --locked managed_resource_lifecycle -- --ignored`. The [attribute fixture](../tests/fixtures/mono_events/Attributes.cs) covers public instance ticks, two event names on one asynchronous handler, delayed native calls and shutdown. Up to 256 incomplete event tasks are tracked. vMenu.Enhanced remains unverified.
- Run `cargo test --locked escrow::assets` for staged Lua imports. Exact active names take priority over a single matching provider. Multiple providers without an exact name fail. Imported sources must fit the Lua source limit. This test does not exercise license entitlement.
- Copy [framework_characters](../tests/fixtures/framework_characters) into the test profile and start it after the framework. After two distinct accounts have loaded their characters, run `audit_characters es_extended 12 34 ox_inventory` in the server console with the actual player IDs. Substitute `qb-core` or `qbx_core` as appropriate. Omit the final argument to skip checking inventory ownership. The command reads the framework state and prints a pass or fail without logging identifiers. `tests/test_framework_startup.py` tests the command with simulated players and exports. Ox Core and signed admission remain open.
