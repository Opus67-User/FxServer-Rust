# Compatibility

Reference: [Windows FXServer 38781](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z) · [Native inventory](server-native-inventory.csv) · [Open work](../TODO.md)

The portable runtime and the manifest `/server` requirement use build 38790. Older captures below used 38781. The full older text is [here](https://github.com/Opus67-User/FxServer-Rust/tree/b590a50f494b2740145ae578653d22d6e8b523dc/docs).

```sh
python -B tools/native_inventory.py
python -B tools/native_inventory.py --archive PATH_TO_SERVER_7Z
```

Both 38781 and 38790 reproduce the CSV: 385 hashes, 4 aliases, 78 RPC entries. A matching inventory does not prove matching behaviour.

## Status

| Area | Verified | Limits |
| --- | --- | --- |
| Lua | 385 names, 385 hashes, 4 aliases registered | Behaviour compared only in the cases below |
| OneSync | Two 3889 clients on loopback: ownership, state bags | Timing can differ |
| RPCs | 154 of 156 calls per ID width | `RemoveBlip` differs on purpose |
| Game events | V2 on build 3889, up to 24 MB to a client and 2 MB latent from one | Legacy packets not compared |
| Voice (Mumble) | UDP negotiated, synthetic audio over UDP and TLS | Live spatial playback unverified |
| Server access | Local gameplay, public listing | Internet play pending |

## Measured match

December 26, 2026. The same resources ran on Windows 38781 and on this server without players.

| Area | Same | Share |
| --- | --- | --- |
| Natives available in Lua | 385 of 385 | 100% |
| Results of native calls with valid, empty and wrong arguments | 1,507 of 1,551 | 97% |
| Natives available in JavaScript | 385 of 385 | 100% |
| HTTP answers | 25 of 26 | 96% |
| Console commands | 29 of 31 | 94% |
| Settings known to the server | 73 of 77 | 95% |
| Lua library functions | 386 of 397 | 97% |
| JavaScript globals and modules for scripts | 629 of 635 | 99% |
| Order of commands with `exec`, `vstr` and `wait` | 47 of 47 | 100% |
| Large data and long loops | 24 of 24 | 100% |

The plain average is 98%. It is a rough guide: the areas are not equally important, and gameplay with players is not part of it. Native calls ignore random handles. Open points are in the [roadmap](../TODO.md).

## Known differences from stock

| Area | This server |
| --- | --- |
| `RemoveBlip` | Removes the blip. Stock leaves it visible, so `rust_client` keeps its own handles. |
| `import()` and ES modules | Work in server scripts. Stock rejects `import()`. |
| Native add-ons, `vm` | Need a permission. Stock needs none. |
| JavaScript files of other resources | `fs` reads every resource folder that was there when the resource started, and writes where `add_filesystem_permission` allows it. `require` loads files only from the own resource. Links are not followed. |
| Workers and forked scripts | Cannot read outside the resource folders. Stock can. |
| Host environment | Not passed to scripts. Stock passes it. |
| `toggle`, `vstr` | Refuse credentials such as `sv_licenseKey`. A self-running variable stops after 1,024 rounds in RCON. |
| `version` | Read-only and reads `FXServer-master SERVER v1.0.0.38781 win32`. `server.toml` can override it, a CFG line cannot. `info.json` and the heartbeat say `FXServer-master SERVER v1.0.0.38435 win32`. |
| `gamename` | Defined by default. |
| `cmdlist` | Shows secrets such as `sv_licenseKey` as `<hidden>`. Stock prints them. |
| `wait` | Accepts up to 2,147,483,647 ms. Stock stops responding on a larger number. RCON commands do not queue behind a console `wait`. |
| `sv_threadedClientHttp`, `sv_useAccurateSends`, `onesync_workaround763185` | Keep their value only. HTTP always runs on its own threads. The source of stock does not use the third one. |
| `onesync_logFile` | Writes the main events only, and only inside the server data folder. |
| `mumble_adminPass` | Never visible with `GetConvar`. Stock shows it after a script has set it. The other `mumble_*` settings and `sv_debugLatentEventAcks` are hidden as in stock, but also when they are set to their default value. |
| `SET_RESOURCE_RAW_KVP`, `SET_RESOURCE_RAW_KVP_NO_SYNC` | Store the value. Stock fails with `string too long`. |
| `GET_RESOURCE_KVP_PROPERTY` | Knows only `rocksdb.estimate-num-keys`. The values are kept in SQLite, not in RocksDB. |
| `os.remove`, `os.rename`, `os.createdir` | Work in the own resource and in resources with a write grant. Stock also lets `os.createdir` use other resources and the server folder. |
| `os.microtime`, `os.nanotime` on Linux | Count from the server start. On Windows they count from the computer start, as in stock. |
| `rawequal` of two equal matrices | False. Stock compares the values. |
| JavaScript `print`, `read`, `readbuffer` | Missing. On stock `print` ends the server. |
| `Citizen.startProfiling`, `stopProfiling`, `snap` in JavaScript | `snap` writes `snap.heapsnapshot` into the resource, stock writes it into the server folder. The two profiling functions do nothing. |
| `Citizen` in JavaScript with a worker permission alone, or with a Node.js version without `process.permission.drop` | The functions are ordinary JavaScript and not native. |
| `Citizen.LoadNative` | Returns the wrapper on the same lines with the same calls, but with empty lines in place of the documentation and `p0`, `p1` as argument names. |
| State bag limits | 4,096 keys per bag and 256 MiB in total for keys, local values and replicated values. A full bag is reported once in the console. No limit was found in the source of stock. |
| Script HTTP bodies | Up to 8 MiB for a request and for a response. |
| Voice channels | Scripts can create any number. Clients can create up to 256 temporary ones. |
| Empty `SetStateBagValue` payload | Ignored. Stock does the same while a resource has a state bag change handler. Without one it stores a key that reads as `nil`. |
| Whole numbers as JavaScript coordinates | Exact. Stock adds 0.0000001. |
| `GetEntityCoords` of a missing entity | Zeros. Stock returns arbitrary numbers. |
| An empty `POST /client` | Answers with `missing method`. Stock never answers. |
| Error text | An operation with a vector on one side omits the constant or variable name of the other side. The `msgpack` option and packer functions omit the file, the line or the expected type. A stack trace inside `__gc` at a resource stop shows the function in place of `metamethod '__gc'`. |
| Function references sent by a client | Arrive as in stock, but calling one always fails. Stock would call a server function if the client guessed its number. |
| Node listener order | Runs the promise continuation before the immediate callback, as Node.js does. Stock does the reverse. |
| Commerce natives with `use_experimental_fxv2_oal` for a player who is not there | Return `false`. Stock returns `true` for any text. |
| JavaScript `process` | Reports its own identity: `pid` and `ppid` are 0, `title` is `node`, `argv` is empty, and the version is that of the bundled Node.js. `binding`, `getBuiltinModule` and `exit` are not available, `kill` and `dlopen` throw `ERR_ACCESS_DENIED`. |
| Relative SQLite paths in JavaScript, such as `ox.db` of ox_lib | Point into the resource folder. Stock uses the server folder. |
| `NaN` and `Infinity` from JavaScript | Reach Lua as in stock. As an argument of a native, or inside a `Float32Array` or `Float64Array`, they arrive as `nil` or 0. |
| JavaScript error stacks | Leave out the server's own frames. Stock lists its `main.js` and `timer.js`. |
| A script that stops or restarts its own resource with `ExecuteCommand` | Happens after the call returns. Stock crashes. |
| `PerformHttpRequestInternal` with invalid JSON | Raises an error with other words. |
| Outgoing HTTPS with a bad certificate | Fails. Stock accepts expired certificates and wrong host names. |
| RCON over UDP | Answered only on loopback. Stock answers any address that knows `rcon_password`. |
| Resource advisories | Downloaded only in Online mode. In Local mode the saved list is used, and `resource_advisories refresh` downloads it. Stock always downloads it. |
| Outgoing HTTP limits | A silent connection ends after five minutes and a redirect loop after ten steps. `HEAD` answers at once. Stock waited at least 48 seconds in the test, stops a loop after 12 seconds and never answered `HEAD`. |

## Matched with stock

Each row ran the same resources on Windows 38781 and on this server.

| Area | Result |
| --- | --- |
| Server signatures and spawn rotations | 204 of 204 records. Ubuntu 24.04: 199 exact, 5 off by one float step in yaw. |
| Signed vehicle | 6 of 6 records |
| Exports and commands | 3 export counts, 5 replacements, 15 command records |
| Node callback lifetime | 18 of 18 |
| Node permissions | 15 of 15 rows |
| Lua call stack | 176 of 176 lines of `debug.getinfo`, `debug.traceback` and `FormatStackTrace` in the main file, threads, timers, events, exports, callbacks and other coroutines |
| Lua runtime | 324 of 324 lines: every global, `Citizen`, `msgpack`, `json`, `promise`, `debug` and `coroutine` function with its source lines and upvalues, proxies, exports, function references, state bags, timers and error text |
| Rights while a resource loads | 9 of 9 records. Files and `onResourceStart` run with the rights of whoever started the resource, so `add_ace` works there after `ensure` in `server.cfg`. Threads, timers and `onServerResourceStart` have the resource's own rights. |
| `ensure`, `start`, `stop`, `restart` and `refresh` with `ExecuteCommand` | 19 of 19 records. The command is done when the call returns. |
| Script files | 7 of 7 steps. Lua and JavaScript files run in manifest order. A missing or broken file prints an error and the next one runs. |
| Outgoing HTTP | 32 of 32 requests are the same byte for byte, and 47 of 50 answers and errors are equal. The others differ in a measured time or in the invalid JSON text. |
| The same with `use_experimental_fxv2_oal` | 338 natives, 4,319 of 4,395 answers. Arguments are converted by their declared type and every error is `Native invocation failed.`, as in stock. The other 76 are resource names, values that stock leaves uninitialized and the commerce natives above. |
| Natives with unusual arguments | About 340 natives with 13 argument sets each: numbers, strings, tables, functions, vectors and too few arguments. Results and error text are equal except for memory addresses, random values and the rows above. Not compared: natives that create entities or blips, and calls that crash stock. |
| `debug` functions | 102 of 102 records: every option of `debug.getinfo`, its default fields, coroutines, levels, `debug.traceback`, `debug.getupvalue` and their errors |
| Natives outside the public list (stock 38790) | 40 of 40 records with `Citizen.InvokeNative`: `CREATE_AUTOMOBILE`, `SET_ENTITY_AS_NO_LONGER_NEEDED`, `SET_SYNC_ENTITY_LOCKDOWN_MODE` and the four KVP readers |
| Console channel filters and `force_enet_disconnect` (stock 38790) | Same answers for valid and wrong arguments |
| JavaScript files of other resources (stock 38790) | Same 11 allowed and refused operations |
| Scripts in the separate Cfx process (stock 38790) | [75 of 75 lines](asset-escrow.md#server-scripts) |
| Native functions in Lua | 1,368 of 1,368 records. Every function that `debug.getinfo` reports as `C` is one: `string.dump` rejects it, in both native modes. The `Citizen` markers are light userdata. |
| Lua files | 84 of 84 records: methods, metatable, results and error text of `io` handles |
| `Citizen` in JavaScript | Same 34 entries in the same order. All but `makeRefFunction` and `getRefFunction` are native functions, as in stock. |
| JavaScript globals | 611 of 616 names. The rest are `print`, `read`, `readbuffer` and what Node.js 26 changed. |
| Natives in `_G` | Added on first use by the original `natives_loader.lua`. |
| Native results with `use_experimental_fxv2_oal` (stock 38435) | `true` in place of `1`, and no value from natives without a result. The line counts with any value. `use_fxv2_oal` and `lua54` change nothing. |
| Coordinates and output pointers | 53 of 53 records (stock heading 59.9795, here 60) |
| Lua HTTP header spelling (HTTP/1) | 4 of 4 |
| Outgoing Lua HTTP (stock 38435) | HTTP/2 over TLS with lowercase header names, slow answers up to 48 seconds, request method and body, redirects and callback arguments |
| Listing and temp ban result counts | 12 of 12, ban probe 5 of 5 fields |
| Player tokens and commerce (LAN) | 29 token and 20 commerce calls |
| Event delivery, 32, 64 and 128 peers | All events delivered in order on both |
| Event rate limits | Same acceptance counts |
| GLM zones | 28 assertions and 4 zone comparisons |
| Mount queries on GTA V | 8 named outcomes |
| Manifest, console and vector cases | 118 of 120 lines before the `version` change, 516 of 548 in the second run |

```sh
cargo test --locked matches_stock
cargo test --locked listing_and_ban_calls_match_stock_result_counts
```

### Two live clients

Two FiveM Legacy clients ran the `onesync_live_regressions` fixture over loopback on Rust (builds 3889 and 3095) and stock (3889).

| Check | Result |
| --- | --- |
| Late join state bags, deleted bag keys | Same |
| Vehicle after its last owner disconnects | Same |
| Armour, health, scripted NPC kill | Same rows and order. One difference: the first NPC shot healed it to 200 on both, with attacker and weapon only in stock's row. |
| Pistol kill of a player | Same: zero health everywhere, one death event |
| 8,300 blips created and removed | Rust leaves none, stock left 1,697 ([`RemoveBlip`](#known-differences-from-stock)) |

Rifles, melee and vehicle damage were not repeated on 3095.

## Still unverified against stock

| Area | Open |
| --- | --- |
| KVP storage | Stock uses RocksDB, this server SQLite. [Import](guide.md#import-fxserver-kvp-data) a copy and check your data. |
| Raw Node events | Paired stock run |
| Temporary player ID | Ping and last-message values |
| Latent events | Incomplete transfer timeout |
| Profiler | File interchange |
| Commerce | No live Tebex store |
| OneSync, voice, listing | Ownership under packet loss, live playback, directory visibility |

## Checked against the source

December 27, 2026, against [7ed0acb0](https://github.com/citizenfx/fivem/tree/7ed0acb05ce13a581b6b244ccddee724dfe4a9ea). Read in the source and covered by tests here, but not run against the original server or a FiveM client.

| Area | Result |
| --- | --- |
| Unknown commands | `rconCommand` for everyone with the right to the command, `__cfx_internal:commandFallback` for players. The bundled chat shows unknown `/commands` through the second one. |
| Joining again after a crash | The old session ends at once with `Reconnecting` |
| `playerDropped` reason code | 4 reconnect, 5 timeout or lost connection, 7 shutdown, 8 state bags, 9 events, 10 latent events, 11 commands, 13 game events |
| `rateLimiter_NAME_rate` and `_burst` | Also for `netCommand`, `netCommandFlood`, `netCommandSize`, `netGameEvent`, `arrayUpdate`, `getinfo`, `getstatus`, `rcon` and `http_info` |
| `resource_advisories` | Warns about resources with known vulnerabilities. Critical ones are blocked 7 days and high ones 30 days after publication. |
| Records for txAdmin | `bind_error`, `hitch`, `watchdog_bark`, `watchdog_bite`, `large_event_warning` |
| Hitch warnings | Same limits and text. This server adds the callback that took most of the time. |
| `sv_httpHandlerConnectionTimeoutSeconds` | 300 seconds by default. Sending the response headers or a body chunk restarts the timer. |
| Connection queue | A deferral has no time limit. The player waits until the script finishes or the client leaves. |
| Joining with a large download | Each file and each part of a file keeps the session for another 120 seconds |
| State in `playerDropped` | `Player(source).state` and `GetPlayerRoutingBucket(source)` still return the last values |
| Entity lockdown | Clients are told at once when `strict` starts or ends in their routing bucket. `no_dummy` blocks new map objects. `strict` and `relaxed` allow destroyed map objects and parachutes. |
| Objects and pickups | Rotation, heading, speed, rotation speed and the entity they are attached to |
| Host vote without OneSync | A player becomes host with votes from 60% of the players |
| Voice settings | Who may join, the limit for each address and the rights of an admin |
| `mumble_disableServer` | Read at startup |
| Player state while spectating, in a tutorial session or locked on to a target | Read with the layout of builds above 3717 |
| Vehicle lights, locks and neon with attached vehicles or crew emblems | Read with the same field widths |

## Original Lua files

Every Lua resource runs the original `scheduler.lua`, `deferred.lua`, `natives_loader.lua` and `graph.lua` of build 38781. The server supplies what these files expect from the C++ runtime: threads and timers, events, function references, stack boundaries and native calls. So the call stack, the upvalues and the error text come from the original code.

The files belong to Cfx and are not part of this repository. The server checks their SHA-256 and takes them from the first place that has them:

1. `citizen/scripting/lua` beside the server or in `txRuntime`. `FXServer.exe` installs it on the first start.
2. The cache: `%LOCALAPPDATA%\FxServer-Rust\citizen-scripting-lua`, or `~/.cache/fxserver-rust/citizen-scripting-lua` on Linux.
3. The [citizenfx repository](https://github.com/citizenfx/fivem/tree/7ed0acb05ce13a581b6b244ccddee724dfe4a9ea/data/shared/citizen/scripting/lua), once, into the cache.

Without them Lua resources do not start, and the error names the missing file.

Things that follow from the original code:

- `ClearTimeout` cancels a timer only until the current event, tick or file ends. Later it returns `false` and the timer runs.
- After a `Wait`, `GetInvokingResource` no longer returns the caller.
- An event for clients that was not registered prints `event NAME was not safe for net`.
- Exports are events. A resource with `provide` does not answer exports under its other name by itself.

## Behaviour notes

### Exports and commands (same as stock)

- An export returning `1, nil, nil` delivers one value to another resource.
- A replaced export keeps the old function for callers that already used it.
- Registering a command again with the same spelling replaces the handler. The first owner and access mode stay.
- Stopping the owner removes `builtin.everyone` grants for its commands. To keep a grant, give it to a group or player.

### Node events and callbacks

- Raw listeners receive the original bytes. Unregistered network events stay private.
- Up to 16,384 callbacks are kept per direction. The oldest is dropped beyond that.

### Qbox resource startup

- Multiline JSON arrays in CFG files keep their line breaks.
- C-style block comments work in Lua. Arbitrary Lua package loading is not available.

### Network and game events

- Game events reach players in the sender's routing bucket with the sender's ped in scope.
- Player events wait in order while scripts are busy, 65,536 in the script queue and 4,096 behind it. The server reports discarded events and keeps `playerDropped` in order even when the queue is full.
- Each Mumble connection queues up to 4,096 packets, including up to 96 audio packets. Channel announcements count only toward the total.
- Event layouts follow the higher of `sv_enforceGameBuild` and 3889. A server that enforces 3095 reads weapon damage with 25-bit flags, checked with two captured headshots.
- Seat queries return nothing while ped and vehicle are in different buckets.
- Inactive latent transfers expire after 120 seconds.
- During vehicle handoff, the previous owner's updates are accepted for up to one second.

### Temporary bans

- Kept in memory by verified license for one hour. No IP-only ban. Reasons are cut at 512 characters.
- Stock duration and reconnect behaviour are unverified.

### Tebex

```cfg
set sv_tebexSecret "YOUR_SECRET"
```

Use a private startup CFG. The value is removed from script convars. Package lookups need a verified `fivem:` identifier. No live store was tested.

### Relay URLs and metrics

- Requests to a subdomain of `.users.cfx.re` go to localhost on the game port.
- `/perf` is rate limited per direct peer. `sv_proxyIPRanges` peers are exempt. Not compared with Windows stock.

### Resource restarts

Connected clients receive stop and start messages, so they get new client files without reconnecting. Not checked with a FiveM client.

### Player departure

`playerDropped` handlers can read the player's ped and coordinates. Read them before yielding. A player who never synchronized a ped has none. Loopback tests passed for disconnect, quit, shutdown, script kick and timeout. A live comparison is open: see [testing](../testing.md#single-client-checks).

```sh
cargo test --locked --bin fxserver-rust -- departing_ped exposes_player_sync_positions
```

### Server profile from the Cfx Portal

- Stock 38781 does not load the Portal profile itself. After a stock heartbeat, Cfx returns it at `https://frontend.cfx-services.net/api/servers/single/CODE`.
- This server does not use its own heartbeat to get the profile. It starts the installed original FXServer with the same key, no resources and a loopback port, reads the published profile and stops it.
- The original always reports itself to Cfx once its key is accepted. `sv_master1 ""` only marks the entry as private. The directory of Cfx then holds the name and slot count with `private-placeholder.cfx.re` as address.
- A profile loaded in the last ten minutes is used again, without starting the original.
- The key is written to a temporary file that is deleted within a few seconds, once the original has read it. If Cfx rate-limits the key check (HTTP 429), the original exits, the saved profile or `server.cfg` is used, and the server tries again after 1, 2, 4, 8 and then every 15 minutes.
- A profile was still available four minutes after the last stock heartbeat and gone after eight.
- December 26, 2026, with no published profile and no saved file: name and logo loaded 15 to 25 seconds after the start in three runs. No process or key file remained.

Setup steps: [server name and logo](guide.md#server-name-and-logo).

### Public server list

Since Beta 37 this server reports the program name `FXServer-master SERVER v1.0.0.38435 win32`, and Cfx lists it. Up to Beta 36 it reported `FxServer-Rust` and was refused.

Compared on December 29, 2026, before that change, with stock 38790 on loopback: same key, settings, resource and `private: true`.

- With server.cfg values and no Portal profile, the heartbeat has the same 34 fields, types, order and values. Only `info.server` differs, and `version` and `iv`, which are a hash of the same data. The `User-Agent` names each program.
- With a Portal profile, this server also sends the Portal texts and logo. The original sends its `server.cfg` values.
- `info.json`, `dynamic.json`, `players.json` and `getinfo` have the same form.
- Both heartbeats got `{"success":true}`. Cfx then showed the original by its Portal name, and this server as `Invalid server (internal validation failed)` with `valid: false`.
- The original in the background is not the cause: without it, the result was the same for over ten minutes.
- The original in the background also registers its own port at `cfx.re` with the same key. Up to Beta 35 that replaced the port of this server, and the address behind the join code led to a closed port. Now this server registers its port again as soon as the original has stopped, before it asks for the list.
- When both run with one key, they share one entry. Cfx can ignore the newcomer for about three minutes, so this server sends no heartbeat while the original loads the profile, and waits up to five minutes.
- In the Cfx directory of that day, all 33,002 servers had a name starting with `FXServer-`. 74 of them carried the same `Invalid server` text.

On December 30, 2026 a server with Beta 36 ran on a public address in Online mode. Cfx created a public entry for it (`private: false`) with its own data, but with `valid: false`, the name `Invalid server (internal validation failed)` and the address `127.0.0.1:4242`. That address is a placeholder of Cfx: 66 of the 73 refused servers in the directory had it. 72 of those 73 reported an `FXServer-` name, most of them development builds of special branches. None of the 32,179 accepted servers had another program name.

Heartbeats go out every three minutes and within 15 seconds after the player count changes. A `Retry-After` in seconds from Cfx is respected.

### Client settings check

`sv_pure_verify_client_settings` and its timeout can be set and read, but clients are not checked. The console says so when the server starts with the setting on. In the original server, the setting opens a connection between the closed `adhesive` client component and the `svadhesive` server component, which checks `sv_pureLevel`, script hook and other settings ([Cfx docs](https://docs.fivem.net/docs/developers/server-security/)). The messages are not public, so this server does not imitate them. A guess could kick regular players.

## RedM

```cfg
set gamename rdr3
set onesync on
```

- The default build is 1491. Bundled GTA V resources are excluded.
- Resources declaring `rdr3` need FXv2 manifests and the exact `rdr3_warning` first.
- OneSync synchronizes all 30 RDR3 entity types, such as players, horses, animals, wagons, prop sets and herds. The packet layouts are generated from the source of build 38790.
- OneSync is `on` or `off`. `legacy` becomes `on`. A player sees up to 30 others at once, as in stock, because the game has 32 player slots.
- `GetMount`, `IsPedOnMount`, `GetSeatPedIsUsing`, `GetVehiclePedIsIn` and the position, rotation, speed, model and script natives read RDR3 data. Health, weapons and vehicle appearance are not in the source and return defaults, as in stock.
- The RDR3 game events reach scripts with the names and fields of stock, such as `weaponDamageEvent`, `explosionEvent` and `pickupCarriableEvent`.
- `GetPedInVehicleSeat` also works for wagons. Stock always returns 0 for RDR3.
- `CreateVehicleServerSetter` returns 0. Stock does not have it for RedM.
- [Fog of War](fog-of-war.md) needs the GTA V map and stays off.

The layouts were checked with generated packets of every type. **No RedM client was available, so nothing here was tested in the game.** Online mode and Asset Escrow for RedM pass the game name to the Cfx components, also untested.

Check with `cargo test --locked redm_`.

## Checks

```sh
python -B tools/native_inventory.py
cargo test --locked startup_native_bindings_match_the_canonical_checklist
cargo run --locked -- tests/native-parity.toml
cargo test --locked server::onesync::replication
cargo test --locked --bin fxserver-rust server::voice
```

For a stock comparison, capture one log from each server and run `python -B tools/native_parity.py stock.log rust.log`.
