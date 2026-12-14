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
