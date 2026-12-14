# Compatibility

[Windows FXServer 38781](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) · [Native inventory](server-native-inventory.csv) · [Open work](../TODO.md)

| Area | Verified scope and limits |
| --- | --- |
| [Lua](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#port-status) | 376 of 385 names, 376 hashes and 4 aliases registered. [Nine names are missing](../TODO.md#missing-lua-natives). |
| [OneSync](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-control.md) | Two GTA V Legacy 3889 clients on loopback. Ownership and [state bags](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-lua-gameplay.md) have live tests. Timing can differ. |
| [RPCs](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-transform-rpc.md) | 154 of 156 calls matched per ID width. Rust intentionally removes blips in both `RemoveBlip` cases. |
| [Game events](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-game-events.md) | V2 checks cover build 3889. Legacy packets and [latent event limits](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/latent-resource-events.md) need further comparisons. |
| [Mumble](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/local-mumble-voice.md) | Both clients negotiated UDP. Synthetic audio decoded over UDP and TLS. Live spatial playback remains unverified. |
| [Server access](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/server-audit-comparisons.md) | Local gameplay only. Public listing and internet play are pending. |

## Network event delivery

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
