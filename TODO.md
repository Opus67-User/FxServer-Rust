# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Server and scripting

- [ ] Extend [C# support](docs/guide.md#script-runtimes) beyond trusted classic assemblies. Run vMenu.Enhanced and verify events, native calls and asynchronous tasks.
- [ ] Verify [Node.js](docs/guide.md#nodejs-verification) exports and network events with signed FiveM clients. Check in-game chat input and rendering after refresh.
- [ ] Verify persistent moderation, authenticated menus and scheduled shutdown in [txAdmin](docs/txadmin.md) with two signed players.
- [ ] Test [Escrow](docs/asset-escrow.md) entitlement denial with a valid unentitled account and live player events in protected Lua. Verify Adhesive gameplay enforcement separately.
- [ ] Extend the [native call comparisons](docs/native-compatibility.md#lua-coordinates-and-output-pointers) to other signatures, missing arguments, coercion and errors. Check exact spawn rotations, nondefault vehicle outputs and live effects with connected players.

## Two-client checks

- [ ] OneSync — compare slot reuse, concurrent migrations, late owner updates under packet loss, asynchronous callbacks, deletion timing, train control and distance transitions in big mode.
- [ ] Verify network arrays in GTA and simultaneous state bag writes at the rate limit, including initial player bag replacement.
- [ ] Check RPC effects during ownership changes, tied positions, pending creation, disconnect and ID reuse. Recheck variable NPC, appearance and moving vehicle outcomes.
- [ ] Compare legacy game events, optional fields and in-game effects across the installed builds.
- [ ] Match latent event payload limits, pacing and cleanup for both versions. Measure reliable event refill under simultaneous load.
- [ ] Compare Mumble playback at different distances, whispers, listeners, fallback under loss and external voice coexistence.
- [ ] Check pool allocation and title changes during failed downloads. Test pure mode, enhanced host, ScriptHook, incompatible builds and interrupted joins and cleanup.

## Tools and services

- [ ] Compare Cfx relay URLs. Test metrics through a remote proxy, cooldown and recovery.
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
- [ ] Verify [Windows mDNS discovery](docs/txadmin.md#lan-discovery), UDP responses, downloads, join and reconnect from a second LAN computer before testing internet play.
- [ ] Complete Cfx registration, verify the callback and confirm public directory visibility.
