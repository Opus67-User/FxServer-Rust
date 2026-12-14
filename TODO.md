# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Server and scripting

- [ ] Extend [C# support](docs/mono-runtime.md) beyond trusted classic assemblies. Run vMenu.Enhanced and verify events, native calls and asynchronous tasks.
- [ ] Check [Node.js](docs/node-runtime.md) exports and events with live clients, then verify chat input and rendering after refresh.
- [ ] Verify persistent moderation, authenticated menus and scheduled shutdown in [txAdmin](docs/txadmin.md) with two signed players.
- [ ] Test [Escrow](docs/asset-escrow.md) entitlement denial with a valid unentitled account and live player events in protected Lua. Verify Adhesive gameplay enforcement separately.
- [ ] Compare [native calls](docs/native-compatibility.md) with stock for missing arguments, coercion, pointer and vector results, errors and live effects.

## Two-client checks

- [ ] [OneSync](docs/onesync-control.md) — compare slot reuse, concurrent migrations, late owner updates under packet loss, asynchronous callbacks, deletion timing, train control and distance transitions in big mode.
- [ ] Verify [network arrays](docs/onesync-wire.md#synchronized-arrays) in GTA and simultaneous [state bag](docs/onesync-lua-gameplay.md) writes at the rate limit, including initial player bag replacement.
- [ ] Check [RPC effects](docs/onesync-transform-rpc.md) during ownership changes, tied positions, pending creation, disconnect and ID reuse. Recheck variable NPC, appearance and moving vehicle outcomes.
- [ ] Compare [legacy game events](docs/onesync-game-events.md), optional fields and in-game effects across the installed builds.
- [ ] Match [latent event](docs/latent-resource-events.md) payload limits, pacing and cleanup for both versions. Measure reliable event refill under simultaneous load.
- [ ] Compare [Mumble](docs/local-mumble-voice.md) playback at different distances, whispers, listeners, fallback under loss and external voice coexistence.
- [ ] Check [pool allocation](docs/server-pools.md) and title changes during failed downloads. Test pure mode, enhanced host, ScriptHook, incompatible builds and interrupted joins and cleanup.

## Tools and services

- [ ] Complete [FxDK](docs/fxdk.md) mounts, reload, console streams and shutdown. Compare the stock player list and network object viewer.
- [ ] Preserve HTTP/1.1 header case and compare Cfx relay URLs. Test metrics through a remote proxy, cooldown and recovery.
- [ ] Compare watchdog termination, profiler frame timings and allocation counters on Windows.
- [ ] Add RedM manifest and session support, RDR3 replication and mount state.
- [ ] Verify Tebex ownership, authenticated player tokens, listing privacy and temporary bans with authorized accounts.

## Deferred comparisons

- [ ] Check signed character admission with two players across ESX, QBCore, Qbox and ox. Verify pma-voice with its client scripts.
- [ ] Compare sustained script event load and large populations. Late joins with multiple eligible owners need more than two clients.
- [ ] Complete the stock comparison suite using equivalent settings, resources and client scenarios.

## Missing Lua natives

- [ ] `DoesPlayerOwnSkuExt`
- [ ] `FlagServerAsPrivate`
- [ ] `GetMount`
- [ ] `GetNumPlayerTokens`
- [ ] `GetPlayerToken`
- [ ] `IsPedOnMount`
- [ ] `IsPlayerCommerceInfoLoadedExt`
- [ ] `LoadPlayerCommerceDataExt`
- [ ] `TempBanPlayer`

## LAN and public hosting

- [ ] Verify signed admission with linked and unlinked accounts, key rotation and provider-issued server identity.
- [ ] Support off-host discovery, mDNS, downloads, join and reconnect. Verify LAN before internet play.
- [ ] Complete [Cfx registration](docs/server-audit-comparisons.md#signed-providers-and-registration), verify the callback and confirm public directory visibility.
