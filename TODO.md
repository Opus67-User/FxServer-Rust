# FxServer-Rust roadmap

Target Windows FXServer 38781. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Windows startup and performance

### First priority — portable setup

- [ ] Measure [portable setup](src/portable/setup.rs) from launch to the first successful txAdmin HTTP response, then separately to game readiness. Exclude time waiting for user choices. Record per-download bytes, retries, verification, extraction, dashboard preparation and host installation. Compare fresh installs, restarts and upgrades on the same Windows machine. Use `FXSERVER_STARTUP_PROFILE=1` for the game process.
- [ ] Replace the generic installation message with per-component progress, transfer rate, elapsed time and retry status. Show extraction and verification progress even when download size is unknown. Keep credentials and signed URLs out of logs.
- [ ] Resume interrupted downloads when the server supports ranges and a stable validator. Restart safely on changed content or ignored ranges. Test disconnects halfway through, corrupt partial files and offline restarts. Verify the complete SHA-256 before use.
- [ ] Benchmark fetching the OneSync dictionary and Node independently alongside the existing runtime installer. Compare total time and peak CPU, disk and network use on slow and fast connections. Keep concurrency bounded.
- [ ] Avoid reading the same newly verified Node executable twice during installation. Test both local copy and download paths. Retain integrity checks for existing installations and reject tampered binaries.
- [ ] Evaluate a size-limited cache of verified runtime archives shared by txAdmin and standalone Escrow setup. Test reuse after failed extraction, stale versions, low disk space and repair without overwriting user configuration.

### Next — restarts and sustained load

- [ ] Rank the slowest resources by discovery, manifest loading, script initialization and stream preparation. Compare clean and reused caches with the [large clothing pack](docs/benchmarks.md#large-streaming-resources). Verify changed and deleted assets are reflected after restart.
- [ ] Investigate the [resource registry slowdown](docs/benchmarks.md#udp-isolation-during-download-bursts) and lower shared-CPU download throughput. Repeat both launch orders and preserve the movement ACK, ordered event and file integrity checks.
- [ ] Run a one-hour mixed OneSync test with staggered joins, reconnects, crowded areas and repeated asset downloads. Track memory growth, open handles, tick times, UDP drops and p95/p99 event latency in five-minute windows. Compare with the [simulated network baseline](docs/benchmarks.md#simulated-network-conditions).

## Server and scripting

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
