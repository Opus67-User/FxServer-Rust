# Compatibility

[Windows FXServer 38781](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) · [Native inventory](server-native-inventory.csv) · [Open work](../TODO.md)

The portable runtime and manifest `/server` requirement now use Windows Legacy 38790. Running `python -B tools/native_inventory.py --archive PATH_TO_SERVER_7Z` on both Windows 38781 and 38790 reproduced the checked-in CSV exactly, with 385 hashes, four aliases and 78 RPC entries. Use a libarchive tar with 7z support. Historical behavior captures below still refer to the indicated builds. A matching inventory does not establish runtime parity.

| Area | Verified scope and limits |
| --- | --- |
| [Lua](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/native-compatibility.md#port-status) | 385 of 385 names, 385 hashes and 4 aliases registered. Behavioral comparisons cover the scenarios below. |
| [OneSync](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-control.md) | Two GTA V Legacy 3889 clients on loopback. Ownership and [state bags](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-lua-gameplay.md) have live tests. Timing can differ. |
| [RPCs](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-transform-rpc.md) | 154 of 156 calls matched per ID width. Rust intentionally removes blips in both `RemoveBlip` cases. The [FiveM client](https://github.com/citizenfx/fivem/blob/master/code/components/gta-net-five/src/ClientRPC.cpp) resolves the blip to delete only once, so later native removals miss their blip. The `rust_client` script therefore keeps its own handles. |
| [Game events](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/onesync-game-events.md) | V2 checks cover build 3889. Legacy packets and [latent event limits](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/latent-resource-events.md) need further comparisons. |
| [Mumble](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/local-mumble-voice.md) | Both clients negotiated UDP. Synthetic audio decoded over UDP and TLS. Live spatial playback remains unverified. |
| [Server access](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/server-audit-comparisons.md) | Local gameplay only. Public listing and internet play are pending. |

## Node event bytes and callback lifetime

Local Linux checks used Node 24.22.3. Run `node tests/node_events.cjs` for raw listener order, removal, re-registration and warnings. Run `python -B tests/node_raw_across.py target/debug/fxserver-rust` for the cross-resource case. Two encodings of the same arguments (6 and 11 bytes) now arrive unchanged at both raw listeners. The earlier run shortened the second to six bytes. The decoded listener received 7 and a string containing a NUL in both cases.

Set `NODE_EXECUTABLE` to an absolute Node path and run `cargo test --locked --test server_administration node_raw_events_keep_network_bytes_and_source -- --ignored`. One loopback ENet sender delivered the original 11-byte array to the raw callback before JS decoded the number 7 and binary bytes 0, 255, 65. The sender argument and global source matched the peer. Lua saw two arguments. The unregistered network event stayed private. The [FiveM procedure](../testing.md#single-client-checks) uses the same payload. Stock and live-client results remain open.

For the [export callback probe](../tests/fixtures/node_callback_lifetime), copy both resource directories into the test profile and execute the supplied `server.cfg` with Node enabled. Start from a clean process for each log. Wait for both initial batches, restart `lifetime_js` for the first log and `lifetime_lua` for the second, and wait for the restarted batch before quitting. Repeat on 38781. Compare with the following command.

```sh
python -B tests/node_callback_lifetime.py rust-js.log rust-lua.log --stock stock-js.log stock-lua.log
```

On Windows with Node 26.14.0 for Rust, all 18 observations matched stock 38781. The first callback still works after 512 newer ones, and the previous owner's handle fails after each restart. The comparator checks success and returned values independently of runtime error wording.

Each side keeps a callback until the other side garbage collects its last reference. Released IDs are sent back in batches of at least 128. A full collection runs after every 8,192 received callbacks. At most 16,384 callbacks stay registered per direction, after which the oldest is dropped. In a test that issued about 100,000 in each direction while one stayed in use, the peak was 5,405. Run `cargo test --locked node_callbacks -- --ignored` with `NODE_EXECUTABLE` set.

## Qbox resource startup

The reference was the original Windows FXServer 38781 on loopback. A multiline JSON array in a CFG retained its CRLFs, including string data containing comment markers and semicolons. Invalid single-quoted lists still split into commands. In the Rust replay, both seven-item loot lists from the [Qbox recipe](https://github.com/Qbox-project/txAdminRecipe/tree/0a12aa7) decoded in the consuming resource. The three warnings for networked sounds, networked script entity states and request control filtering also occur with the stock defaults of true, true and 0.

The reference allowed an immediate startup script to run `add_ace` with console authority and refused the same operation after a yield. Rust requires the resource's own permission. During initial CFG replay, up to 1,024 direct requests of at most 1,024 bytes each can wait for a later explicit grant. The permission check runs before replay and again during dispatch. Explicit denials, stopped resources and matching removals prevent stale entries. Runtime commands still require permission immediately.

The Lua lexer accepts C-style block comments inside scripts and dynamically loaded text. Seven stock probes exercised arithmetic around a comment, floor division, an unfinished comment, the first closing delimiter, CRLFs, a global variable as divisor and a syntax error after a comment. As in 38781, embedded line breaks inside a block comment do not advance the reported line number. Strings are unaffected.

Run `cargo test --locked matches_stock_glm_zones_probe` to replay the [GLM fixture](../src/scripting/natives/vectors/glm_probe.lua). All 28 assertions passed on both hosts. Using ox_lib at `c9b7c375` and qbx_vehicleshop at `9502c64`, four additional comparisons matched. The pdm, boats and air polygons agreed on vertex count, centroid to six decimal places and inside/outside checks at the centroid and nine units above it with thickness 5. A rotated box also matched. This covers the zone subset of GLM. Arbitrary Lua package loading remains unavailable.

## Server signatures and spawn rotations

On a disposable loopback Windows 38781 instance with OneSync on, LAN admission and an empty master, start [server_probe](../tests/native_invoke/server_probe) alone. Capture the SERVERTEST records through SERVERTEST-END. Run `cargo test --locked matches_stock_server_signature_and_spawn_outputs` to replay the same Lua against Rust and compare each line with the saved stock output.

All 204 records matched. Seven server calls by name and hash with nine input lists produced 126 records covering omitted arguments, booleans, numbers, strings, embedded NUL, extra arguments, __data and invalid tables. These are calls without a connected player or store. The other 78 records cover six observations at each of 13 headings for a server-created Blista. They compare rotation, heading, lights, colours, plate and door lock. The initial script rotation now uses the same compressed quaternion as the network tree. A 60 degree heading produces `vec3(-0.054075, -0.014500, 59.979519)` before an owner updates the entity.

Windows compares all 204 records exactly. On Ubuntu 24.04, 199 matched exactly and five differed by one adjacent single-precision value in vehicle yaw (rotation 8–10 and heading 8 and 10). The Linux test accepts that one-step difference only in the final yaw component or heading. Other fields, including the first two rotation components, still require identical text.

### Signed vehicle and token comparison

Use a disposable Windows profile with OneSync on, game build 3889, signed admission and spawnmanager followed by [signed_vehicle](../tests/fixtures/signed_vehicle). Connect one FiveM client to the game port, then repeat against the other host using the same profile resources, registration and account. The test spawns one Blista, waits for client control, changes the vehicle on the owning client and reads the replicated state 2.5 seconds after its report.

All six records matched byte for byte between Windows 38781 and Rust with the Cfx bridge. The ready record checks slot, token count, availability at index zero and absence at the first out-of-range index. It does not record token values. The outputs record contains owner, primary and secondary paint, padded plate text, lock status and three light results. The final false means the entity still existed immediately after DeleteEntity on both hosts. This does not measure final deletion latency.

```text
LIVE|connecting|6
LIVE|ready|1|6|true|true
LIVE|vehicle|vec3(-0.054075, -0.014500, 59.979519)
LIVE|changed|true
LIVE|outputs|1|27|42| FXTEST |2|1|1|1
LIVE|deleted|false
```

## Listing privacy and temporary bans

On Windows 38781 with LAN mode enabled, `FlagServerAsPrivate` and `TempBanPlayer` each returned one boolean false for six calls with no arguments, false, true, zero, a missing player string and the same string with a reason. Run `cargo test --locked listing_and_ban_calls_match_stock_result_counts` for the 12 matching results and the Rust privacy toggle by name and hash. A change requests a new HTTP heartbeat. Removing the flag preserves any privacy required by the configured listing destination. A signed Windows 38781 run on a non-loopback listener toggled the flag on and off and requested heartbeats. The server reported heartbeat errors, so directory visibility remains unverified. The Rust directory path requires separate provider registration credentials. Legacy UDP behavior also needs comparison.

Run `cargo test --locked --test server_administration temporary_ban`. The two-peer [LAN probe](../tests/fixtures/temporary-player-ban/temp_ban_probe/probe.lua) matched all five stock fields in order (`false|false|1|1|1`). The named and hash calls left the player connected over the 2.7 second observation. The synthetic signed ticket test verifies denial during playerConnecting and the absence of an admission token.

Rust keeps bans in memory by verified license and checks them before and after admission callbacks. No IP-only ban is applied. Reasons end at NUL and are limited to 512 characters. The one-hour lifetime is a local choice. The [pinned declaration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/native-decls/TempBanPlayer.md) gives no duration. Run `cargo test --locked temporary_bans_follow_verified_licenses_and_expire` for the expiry boundary. Signed reconnect behavior and duration on stock remain unverified.

## Player tokens and commerce

Run `cargo test --locked --test server_administration compares_lan_tokens_and_commerce_with_stock`. This starts isolated Rust servers on ephemeral loopback ports and runs the same ENet drivers as the recorded Windows probes. All 29 [token calls](../tests/fixtures/player-token-availability/stock.log) and 20 [commerce calls](../tests/fixtures/extended-commerce/stock.log) matched in order, along with the admission and completion markers.

- The token probe checks named and hash calls for missing and connected players, numeric and null sources, omitted and nil indices, and negative and out-of-range indices. LAN sessions have no hardware tokens. Signed admission reads the verified ticket's `hw` array separately from `tk` identifiers. The Windows bridge passes the approved client's token list separately from the connection reply. Rebuild the bridge and host together. [Identity provider](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/LicenseIdentityProvider.cpp)
- All three commerce natives returned one boolean false for missing and LAN players without a linked identity. Set `sv_tebexSecret` in a private startup CFG using `set`, or under `[convars]` in a private TOML file. The server removes the value from public and script convars. With a configured store and a verified `fivem:` identifier, the loader queues a package lookup. The server coalesces pending requests per session and reuses a successful result for ten seconds. A failed refresh leaves the previous SKU set available while the loaded flag stays false. [Package handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerExtCommerce.cpp#L482-L530)

Run `cargo test --locked reads_synthetic_tokens_and_packages` for positive named and hash results, token order, bounds, missing SKU and table coercion. Run `cargo test --locked commerce_fetches_packages` for the HTTP path, synthetic secret header and cache replacement on a local fixture. No player tokens or real store credentials are needed. The signed Windows checks below cover hardware token availability. No live Tebex store was used.

## RedM admission

Set `local_game = true` and `local_onesync = false` before the TOML `[convars]` table, then set `gamename = "rdr3"` in that table. The title is selected at startup. The default build is 1491. The server excludes the bundled GTA V resources. RedM requires an FXv2 manifest and an exact first `rdr3_warning` for resources declaring `rdr3`. Common-only resources need no warning. See the [example manifest](../tests/fixtures/ped-mount-availability/ped_mount_probe/fxmanifest.lua) and [stock checks](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp#L510-L565).

Run `cargo test --locked redm_` for manifest errors, HTTP status, explicit title matching, session creation and resource selection. The tests use loopback requests. The Windows Cfx bridge and OneSync replication currently require GTA V. No RedM gameplay was tested.

## Relay URLs and metrics

Run `cargo test --locked relay_` to check the [relay suffix rule](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/HttpScriptFunctions.cpp#L26-L67) and a Lua request to the server's own health endpoint. HTTP and HTTPS requests to a nonempty subdomain of `.users.cfx.re` use HTTP on localhost and the bound primary TCP port. The path and query following the slash are preserved. Rust skips rewriting without a bound TCP port, for userinfo, and for unsupported schemes.

Run `cargo test --locked perf_closes` and `cargo test --locked metrics_cooldown`. The [stock handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PerfHttpHandler.cpp#L85-L102) checks the direct peer against `sv_proxyIPRanges`. Forwarded headers do not grant an exemption. Configured credentials still require authentication.

For a real-time Linux check, start a loopback listener with `sv_proxyIPRanges` set to `127.0.0.1/32`. Forward 14 immediate GET requests to `/perf` through a TCP proxy bound to source `127.0.0.2`. The Rust server returned five 200 responses and eight 429 responses, then closed the next connection without a response. After 15.2 seconds a new request succeeded. Changing the range to `127.0.0.2/32` allowed all 20 requests in the next burst. The proxy ran on the same host. The timing and thresholds still need a Windows stock comparison.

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

### Game events between players

The server chooses the recipients of a game event once, when it arrives. A recipient must share the sender's routing bucket and have the sender's ped in scope, as in the [stock handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp). Scope starts when the ped's create record is sent and does not wait for the acknowledgement. A bucket change while Lua handlers run no longer removes a hit.

Missing trailing bits in weapon, explosion, fire, projectile, respawn, particle, scripted task and vehicle component payloads read as zero. The Lua event still fires and the original bytes are relayed unless a handler cancels the event. Control requests and synchronized scenes still need complete payloads because the server uses them for permission checks.

When the 256-entry script queue is full, up to 4,096 game events wait in arrival order. The console reports any event dropped beyond that. Player departures wait for the events ahead of them.

### Vehicle seats across routing buckets

Seat queries return no occupant while a ped and its vehicle are in different buckets. The server keeps the client's reported seat and restores the occupant on the next ped update after both are in the same bucket. Run `cargo test --locked staggered_bucket_changes` for the regression.

## Exports and command permissions

On December 25, 2026 the same fixtures ran on the original Windows 38781 server and on Rust, both on loopback. All three export count records, five export replacement records and 15 command records matched.

- An export returning `1, nil, nil` delivers one value to another resource in both directions. The Lua scheduler packs results without trailing nils. See [export_nil_49](../tests/fixtures/export_nil_49).
- When a running resource replaces an export, a caller which already used it keeps the first function until the owner stops. A new caller gets the replacement. See [export_replacement](../tests/fixtures/export_replacement).
- Registering a command again with the same spelling replaces its handler, including from another resource. The first owner, spelling and access mode stay. A different letter case leaves the handler alone. If the second resource stops, the command remains registered but does nothing.
- Stopping the first owner removes the `builtin.everyone` allow entry for its commands, including one added by hand and for restricted commands. To keep a grant across restarts, assign it to a group or player principal.

Rust previously ignored another resource's handler, replaced a handler regardless of letter case and kept a manual grant on restricted commands. Run `cargo test --locked --test resource_lifecycle matches_stock_command` to compare with the [saved stock records](../tests/fixtures/command_ownership/stock.log). To capture them again, start `command_observer` on the original server and enter the lines of [commands.txt](../tests/fixtures/command_ownership/commands.txt) in its console.

## Node module paths, database parameters and C# cancellation

- `require('./a/')`, `./a/.` and a path ending in `..` load the folder even when `a.js` exists. Only a folder named exactly `node_modules` ends a package scope, so `app_node_modules` can hold its own `package.json` and dependencies. The same files gave the same results under plain Node 26.14.0. Set `NODE_EXECUTABLE` and run `cargo test --locked module_folders_and_package_boundaries -- --ignored`.
- `import()` works in server scripts and packages here. Stock 38781 rejects it with `ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING`. A server `.js` file containing `import` or `export` also runs as an ES module here. The [node_graph fixture](../tests/fixtures/node_graph) records this intended difference in its `dynamic` line, and its other lines match stock.
- `add_unsafe_worker_permission` and `add_unsafe_child_process_permission` matched stock 38781 on Windows in all 15 rows of the [node_permissions fixture](../tests/fixtures/node_permissions): denied calls, `exec`, `execSync`, `spawnSync`, `spawn`, `fork`, workers, messages, inherited output and grants placed after `ensure`. Both servers print the same message, apart from the stock `Warning:` prefix, when either command runs after startup. Stock loads native add-ons and `vm` without a permission. Here add-ons need the child process permission and `vm` needs either one. Stock workers and forked scripts can also read files outside the resource, which stays blocked here. Stock passes the host environment to scripts, while this server does not. Run the fixture with `cargo test --locked --test resource_lifecycle node_permissions -- --ignored` and `NODE_EXECUTABLE` set. For stock, use its `server.cfg` in an isolated profile.
- A Lua table used more than once in an oxmysql request has its invalid UTF-8 bytes converted at every use. The caller's table is unchanged. Run `cargo test --locked shared_binary_parameters -- --ignored` with `NODE_EXECUTABLE` set.
- The C# host accepts up to 65,536 bytes per batch. A request cancellation that does not fit is sent in the next batch. Run `python -B tests/managed_cancel_queue.py target/release/fxserver-rust.exe` on Windows with the .NET Framework 4 compiler.

The Windows release build passed 737 tests, and debug passed the same suite plus 31 optional Node tests. `rust_pair_benchmark.py` against `7566c3e2a` returned equal Lua checksums in every run. Established HTTP connections ran at 11,917–13,632 requests/s after the change and 10,811–13,244 before it. In the repeated Lua control, 5,000 named calls took 5.96 → 6.08 ms and 5.83 → 5.87 ms in the two launch orders, and hashed calls 7.30 → 7.48 ms and 7.16 → 7.14 ms. `GetConvarInt` measured 7% slower in both orders, but two copies of the same executable differed by 10% in that case. No speed change is claimed.

## Console variables, manifest JSON and vector errors

On December 25, 2026 the same resources and console lines ran on the original Windows 38781 server and on Rust with no players connected. Of 120 observed lines, 118 matched before the `version` fix below.

- `toggle NAME` switches between `1` and `0`, reading `true` as `1` and `false` as `0`. `toggle NAME A B` switches between the two given values. An undefined variable stays undefined.
- `vstr NAME` runs the value of a variable as console commands, separated by `;`. `+vstr DOWN UP` runs the first variable and `-vstr DOWN UP` the second.
- `json.decode` works in a manifest and returns nil for invalid input. The names in the manifest `json` table differ because stock also has LPeg and version fields.
- When A fails in an A → B → A dependency cycle, B stays started on both servers.

Rust does not let `toggle` or `vstr` use credentials such as `sv_licenseKey`. A variable that runs itself stops at the limit of 1,024 commands. Run `cargo test --locked --bin fxserver-rust -- toggle_and_vstr manifests_decode`.

All 100 vector constructor cases gave the same acceptance on both servers, so `vector3(nil)` and `vector3('1', 2, 3)` are errors on stock too. Rust now names the script line and the called function in constructor and arithmetic errors. In the full set of 120 cases six lines still differ. All six read `GetEntityCoords` of a missing entity, which returns arbitrary numbers on stock and zeros in Rust.

A second paired run covered null players, 504 vector expressions and protected variables. Of 548 lines, 516 matched.

- `GetPlayerPed` and `GetPlayerRoutingBucket` raise `Argument at index 0 was null` for nil, false and numeric zero, also through `Citizen.InvokeNative`. Text such as `'0'` or an unknown ID still returns 0.
- Failed vector arithmetic uses the stock message, for example `attempt to add a 'string' with a 'string'` or `attempt to perform arithmetic on a nil value`, with the script line.
- Thirty differing lines are bitwise operations with a string on the left, where stock adds the constant or variable name. Stock can add such names to other operand errors too. The other two are `gamename`, which Rust defines by default, and `citizen_dir`, which was passed only to the stock command line.
- `version` reads `FXServer-master SERVER v1.0.0.38781 win32`, so scripts that parse the server build find the reference version. Linux builds end in `linux`, which was not compared with stock. `info.json` still reports FxServer-Rust. Commands and script natives cannot change the variable and print the stock warning. Stock accepts a `set version` line from the startup CFG despite the warning, while Rust keeps its value. A `version` entry in `server.toml` does override it. A resource command named `version` runs in Rust and does not run on stock.

Run `cargo test --locked --bin fxserver-rust -- unsupported_arithmetic toggle_and_vstr invoke`.

## Client files after a resource restart

Connected clients receive `msgResStop` and `msgResStart` when a resource with a client side stops or starts, in the format of the pinned [ResourcePacket.h](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/ResourcePacket.h). Rust previously sent neither, so players kept the old files until they reconnected. The start message goes out after the new files are available for download. Resources marked `server_only` are not announced.

Run `cargo test --locked --bin fxserver-rust announces_restarts`. Two simulated ENet clients stay connected while a client script changes and `ensure` runs. Both receive the two messages in order. A FiveM client has not been checked.

The Windows debug and release builds each passed 741 tests, and debug passed 31 optional Node tests. `rust_pair_benchmark.py` against `3c875ca7d` returned equal Lua checksums. With the old build launched first, the median named native sample took 0.614 → 0.711 ms and the hashed one 0.750 → 0.842 ms. With the new build first they took 0.625 → 0.540 ms and 0.794 → 0.675 ms. Reused HTTP connections ran at 7,423–12,906 requests/s before and 7,455–12,694 after. The launch order changes the direction, so no speed change is claimed.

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

## Linux resource and admission probes

The Linux checks on `dev` through `091d80a` used the release binary with local HTTP clients. Run these from the checkout root.

```sh
python3 -B tests/rpf_if_range_probe.py target/release/fxserver-rust
python3 -B tests/stream_extensions_probe.py target/release/fxserver-rust
python3 -B tests/join_interruption_probe.py target/release/fxserver-rust
```

- All eight archive bodies matched the requested full or partial contents. The built-in archive omitted the ETag on all four responses and returned 200 for a matching If-Range. The custom archive returned 206 for a match and 200 for a stale validator. Built-in archives now use their advertised hash as the ETag, so both kinds resume the same way. `cargo test --locked built_in_archives_validate_if_range` checks this. A paired 38781 comparison remains open.
- Two runs verified sizes, SHA-1 hashes and bytes for 11 synthetic stream types and received 404 for two hidden files and one unsupported extension. Use `--particle` with an actual YPT sample for the asset comparison.
- The admission probe checked three combinations of pure mode, enhanced host and ScriptHook. After interrupting the transfer at 4,096 bytes, a second identity was denied the only slot immediately and could join at the next check 122 seconds later. The exact release time and [game client behavior](../testing.md#single-client-checks) remain unmeasured.

The combined workspace passed 652 tests in each of debug and release with 124 ignored per profile. Separate runs passed 25 optional Node tests, 38 Python tests and all 63 local Lua startup cases across six groups. The inventory verified 385 hashes, four aliases and 78 RPC mappings. These counts describe local coverage. No new stock comparisons were made in this run.

## Local integration checks

- On a fresh Windows 38781 OneSync server, start [native_bridge_aliases](../tests/fixtures/native_bridge_aliases) and [native_bridge_entities](../tests/fixtures/native_bridge_entities). The new capture matched all 40 alias and pointer cases, the completion marker and 11 entity records in the two reference files. Run `cargo test --locked --bin fxserver-rust scripting::natives::invoke::tests` to compare Rust with the same files, including failure text, type tags, multi-value returns and entity side effects.
- Run `cargo test --locked reused_vehicle_id_does_not_restore_a_deleted_seat_on_partial_player_sync`. A player occupies a vehicle which is removed and recreated with a new generation. The Rust test checks focus, the transmitted seat node, preservation of trailing bits, a partial update without a seat and a later explicit seat assignment. This is a simulated replication test. Live ownership migration still needs a client comparison.
- Run `cargo test --locked conflicting_driver_claims`. The [seat fixture](../src/server/onesync/replication/tests/seat_conflict.rs) sends player clone updates and reads the driver, A's vehicle and B's vehicle through Lua. After A enters, B takes the same seat and A exits, the three snapshots are `A/car/-`, `B/-/car` and `B/-/car`. At `7728530ef` the last two were `A/car/car` and `-/-/car`. A now keeps the last vehicle and loses the current seat in both the Lua and replication state. A position-only update cannot reclaim it. A claimant in another bucket cannot evict the driver. This ordering still needs a paired 38781 client run.
- Run `cargo test --locked --bin fxserver-rust -- arrays`. A loopback ENet observer received handler 4, index 49 from player 1 in bucket 0 (`61 00 62`), player 2 in bucket 7 (`42`) and player 1 again on return (`61 00 62`). The earlier server missed the third delivery. Each slot tracks the last successfully delivered revision per handler and index. A disconnected slot discards updates through its departure revision, including those from other buckets. Failed sends can retry. The [saved stock records](../tests/fixtures/onesync-array-wire/stock.log) cover ownership, isolation, late peers and slot recycling. They do not cover the round trip or failed sends.
- The [OneSync replay](../tools/onesync/onesync_replay.py) against the updated Rust server matched all 15 saved array records with each combination of 13-bit or 16-bit IDs and automatic resend off or on. Run `python -B tools/onesync/onesync_replay.py server-data/onesync-dictionary.bin` and repeat with `--arq`. Each pass matched 1,520 records across 18 fixtures at both widths. The comparator separately verified two known `RemoveBlip` differences per width. The totals exclude these differences. This replays existing records without launching a new stock server.

- Run `cargo test --locked --bin fxserver-rust server::onesync::replication::tests::reordering` for 11 simulated packet scenarios through the Rust OneSync router. These include removal before creation, duplicated creates, ID and session reuse, frame counter wraparound and loss of a player clone during migration.
- For example, a vehicle created in frame 10 can receive a transform in frame 12 and a removal in frame 13 after a different vehicle arrives in frame 15. The tests check the original Lua handle, observer removals in both ACK modes, reuse between the removal and frame 15, and rejection of older updates to the same vehicle. Records in one delayed frame retain their order. A delayed timestamp stays local to that packet.
- On transfer the server records the new owner's latest frame. A replay of that frame cannot move, delete or transfer the entity back. A newer frame from the new owner can still apply even when the previous owner's counter was much higher. Unnumbered packets have no frame ordering guarantee. Live comparisons against Windows 38781 under packet loss remain open.
- During vehicle handoff Rust accepts in-flight updates from the previous owner for up to one second, subject to the existing session, visibility and generation checks. The first valid update containing sync nodes from the new owner closes that window. An empty payload, an invalid tree or a creation acknowledgement by itself cannot close it. Other entity types retain their existing handling.
- Run `cargo test --locked --bin fxserver-rust -- previous_owner replication::tests::migration`. In the position regression the vehicle starts at X = 0. The incoming owner sends X = 54 at 10 ms and the previous owner sends X = 0 at 500 ms. At `7728530ef` the late update restored X = 0 while the owner remained unchanged. The regression checks position, revision, timestamp and last receipt time. The [vehicle replay](benchmarks.md#vehicle-replay) exercises the same ordering over ENet. Stock 38781 timing after the first new-owner update still needs a paired run.
- The [256-peer Windows mixed load](benchmarks.md#reproduce-the-mixed-load) ran for 100 seconds on the release build with these changes. All 256 simulated peers stayed connected and moved through seven additional join and leave cycles. The driver injected 1,937 datagram losses and received 511,508 of 512,000 movement acknowledgements, all 51,200 ordered Lua replies and all 25,600 forwarded game events. It verified 4,608 files. This driver sends unnumbered movement updates. The router tests above exercise numbered reordering directly.
- `bucket_migration_waits_for_a_live_player_clone_before_moving_the_train` checks a linked engine and carriage in the simulated script world. If the recipient loses its player clone, neither vehicle moves until a player clone exists again. The packet and train cases still need live Windows 38781 client comparisons.
- `cargo test --locked --bin fxserver-rust big_mode_thousand_player_replication -- --ignored` passed with 1,000 simulated player clones in 100 buckets. Each observer received the expected nine player creates, slot assignments and scope entries in its first frame. This checks replication in memory and does not measure network capacity.
- `deletion_supersedes_an_unacknowledged_vehicle_cull` checks that deletion replaces an outstanding out-of-scope removal in both acknowledgement modes and survives retransmission.
- `mumble_udp_shares_the_game_port_and_routes_in_both_directions` tests encrypted loopback audio after two expired UDP routes swap endpoints. It does not measure in-game playback.
- `cargo test --locked txadmin::` covers deferred kicks after player ID reuse, warning broadcasts, admission during shutdown and separate menu sessions. Persistent moderation and a full restart with signed players still need a live run.
- Rebuild both classic host assemblies. Set `FX_CLASSIC_REFERENCE` to the 38781 classic server reference DLL and run `cargo test --locked managed_resource_lifecycle -- --ignored`. The [attribute fixture](../tests/fixtures/mono_events/Attributes.cs) covers public instance ticks, two event names on one asynchronous handler, delayed native calls and shutdown. Up to 256 incomplete event tasks are tracked. See the [vMenu.Enhanced host probes](managed-vmenu.md) for the original DLL failure and the separate network tests.
- Run `cargo test --locked escrow::assets` for staged Lua imports. Exact active names take priority over a single matching provider. Multiple providers without an exact name fail. Imported sources must fit the Lua source limit. This test does not exercise license entitlement.
- Copy [framework_characters](../tests/fixtures/framework_characters) into the test profile and start it after the framework. After two distinct accounts have loaded their characters, run `audit_characters es_extended 12 34 ox_inventory` in the server console with the actual player IDs. Substitute `qb-core` or `qbx_core` as appropriate. Omit the final argument to skip checking inventory ownership. The command reads the framework state and prints a pass or fail without logging identifiers. `tests/test_framework_startup.py` tests the command with simulated players and exports. Ox Core and signed admission remain open.
