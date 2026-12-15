# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Server and scripting

- [ ] Fix UDP receive drops, full `TriggerClientEvent` queues and disconnects under active OneSync load. On `def4e07`, events went missing at 288 simulated players or at 256 in groups of 64. Disconnects started at 352. Profile packet processing and replication with both clustered and spread-out players.
- [ ] Verify 1,000 active ENet peers for at least 60 seconds with 20 movement updates, two Lua event round trips and one damage event per player per second. Check for zero disconnects, missing replies or missing damage forwards. Record UDP drops, movement acknowledgements, CPU usage and p95/p99 latency.
- [ ] Extend [C# support](docs/guide.md#script-runtimes) beyond trusted classic assemblies. Run vMenu.Enhanced and verify events, native calls and asynchronous tasks.
- [ ] Verify persistent moderation, authenticated menus and scheduled shutdown in [txAdmin](docs/txadmin.md) with two signed players.
- [ ] Test [Escrow](docs/asset-escrow.md) entitlement denial with a valid unentitled account and live player events in protected Lua. Verify Adhesive gameplay enforcement separately.
- [ ] Extend the [native call comparisons](docs/native-compatibility.md#lua-coordinates-and-output-pointers) to other signatures, missing arguments, coercion and errors. Check exact spawn rotations, nondefault vehicle outputs and live effects with connected players.

## Two-client checks

- [ ] OneSync — compare slot reuse, concurrent migrations, late owner updates under packet loss, asynchronous callbacks, deletion timing, train control and distance transitions in big mode.
- [ ] Verify network arrays in GTA and simultaneous state bag writes at the rate limit, including initial player bag replacement.
- [ ] Check RPC effects during ownership changes, tied positions, pending creation, disconnect and ID reuse. Recheck variable NPC, appearance and moving vehicle outcomes.
- [ ] Compare legacy game events, optional fields and in-game effects across the installed builds.
- [ ] Compare latent event payload limits, pacing and [cleanup](docs/native-compatibility.md#network-event-delivery) with stock for both versions.
- [ ] Compare Mumble playback at different distances, whispers, listeners, fallback under loss and external voice coexistence.
- [ ] Check pool allocation and title changes during failed downloads. Test pure mode, enhanced host, ScriptHook, incompatible builds and interrupted joins and cleanup.

## Tools and services

- [ ] Compare [relay rewriting and metrics](docs/native-compatibility.md#relay-urls-and-metrics) with Windows 38781 through a remote proxy, including cooldown and recovery.
- [ ] Compare watchdog termination, profiler frame timings and allocation counters on Windows.
- [ ] Verify [RedM admission](docs/native-compatibility.md#redm-admission) with a signed client. Add RDR3 replication and mount state.
- [ ] Verify Tebex ownership, authenticated player tokens, listing privacy and temporary bans with authorized accounts.

## Deferred comparisons

- [ ] Check signed character admission with two players across ESX, QBCore, Qbox and ox. Verify pma-voice with its client scripts.
- [ ] Check late joins with multiple eligible owners in a populated OneSync world. Extend the [128-peer event comparison](docs/native-compatibility.md#network-event-delivery) to mixed replication and script traffic during disconnects.
- [ ] Complete the stock comparison suite using equivalent settings, resources and client scenarios.

## Missing Lua natives

- [ ] `FlagServerAsPrivate`
- [ ] `TempBanPlayer`

## LAN and public hosting

- [ ] Verify signed admission with linked and unlinked accounts, key rotation and provider-issued server identity.
- [ ] Verify [Windows mDNS discovery](docs/txadmin.md#lan-discovery), UDP responses, downloads, join and reconnect from a second LAN computer before testing internet play.
- [ ] Verify [licensed registration](docs/txadmin.md#optional-licensed-directory-registration) with provider-issued credentials, a live callback and public directory visibility.
