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
| Server access | Local gameplay | Public listing and internet play pending |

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
| Workers and forked scripts | Cannot read outside the resource. Stock can. |
| Host environment | Not passed to scripts. Stock passes it. |
| `toggle`, `vstr` | Refuse credentials such as `sv_licenseKey`. A self-running variable stops after 1,024 rounds in RCON. |
| `version` | Read-only and reads `FXServer-master SERVER v1.0.0.38781 win32`. `server.toml` can override it, a CFG line cannot. `info.json` says FxServer-Rust. |
| `gamename` | Defined by default. |
| `cmdlist` | Shows secrets such as `sv_licenseKey` as `<hidden>`. Stock prints them. |
| `wait` | Accepts up to 2,147,483,647 ms. Stock stops responding on a larger number. RCON commands do not queue behind a console `wait`. |
| `sv_threadedClientHttp`, `sv_useAccurateSends` | Keep their value only. HTTP always runs on its own threads. |
| `__gc` of a table | Runs when a script or `collectgarbage` triggers the collector, not when the resource stops. |
| `os.remove`, `os.rename`, `os.createdir` | Work in the own resource and in resources with a write grant. Stock also lets `os.createdir` use other resources and the server folder. |
| `os.microtime`, `os.nanotime` | Count from the server start. Stock counts from the computer start. |
| `rawequal` of two equal matrices | False. Stock compares the values. |
| JavaScript `print`, `read`, `readbuffer` | Missing. On stock `print` ends the server. |
| `Citizen.startProfiling`, `stopProfiling`, `snap` in JavaScript | `snap` writes `snap.heapsnapshot` into the resource, stock writes it into the server folder. The two profiling functions do nothing. |
| `Citizen` in JavaScript with a worker permission alone, or with a Node.js version without `process.permission.drop` | The functions are ordinary JavaScript and not native. |
| `Citizen.LoadNative` | Returns the wrapper on the same lines with the same calls, but with empty lines in place of the documentation and `p0`, `p1` as argument names. |
| Empty `SetStateBagValue` payload | Ignored. Stock stores a key that reads as `nil`. |
| Whole numbers as JavaScript coordinates | Exact. Stock adds 0.0000001. |
| `GetEntityCoords` of a missing entity | Zeros. Stock returns arbitrary numbers. |
| An empty `POST /client` | Answers with `missing method`. Stock never answers. |
| Error text | Some bitwise and arithmetic errors omit the constant or variable name. The `msgpack` option and packer functions omit the file, the line or the expected type. |
| Function references sent by a client | Arrive as in stock, but calling one always fails. Stock would call a server function if the client guessed its number. |
| Node listener order | Runs the promise continuation before the immediate callback, as Node.js does. Stock does the reverse. |
| Commerce natives with `use_experimental_fxv2_oal` for a player who is not there | Return `false`. Stock returns `true` for any text. |
| JavaScript `process` | Reports its own identity: `pid` and `ppid` are 0, `title` is `node`, `argv` is empty, and the version is that of the bundled Node.js. `binding`, `getBuiltinModule` and `exit` are not available, `kill` and `dlopen` throw `ERR_ACCESS_DENIED`. |
| JavaScript error stacks | Leave out the server's own frames. Stock lists its `main.js` and `timer.js`. |
| A script that stops or restarts its own resource with `ExecuteCommand` | Happens after the call returns. Stock crashes. |
| `PerformHttpRequestInternal` with invalid JSON | Raises an error with other words. |
| `TriggerClientEventInternal`, `TriggerLatentClientEventInternal` for a player who is not there | Return a number in place of `false` and do not check that the player ID is a number. `TriggerClientEvent` hides the result. |
| Outgoing HTTPS with a bad certificate | Fails. Stock accepts expired certificates and wrong host names. |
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
- Up to 4,096 game events wait when the script queue is full. Drops are reported.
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

### Client settings check

`sv_pure_verify_client_settings` and its timeout can be set and read, but do nothing. In the original server, the setting opens a connection between the closed `adhesive` client component and the `svadhesive` server component, which checks `sv_pureLevel`, script hook and other settings ([Cfx docs](https://docs.fivem.net/docs/developers/server-security/)). The messages are not public, so this server does not imitate them. A guess could kick regular players.

### Resource restarts

Connected clients receive stop and start messages, so they get new client files without reconnecting. Not checked with a FiveM client.

## RedM

```toml
local_game = true
local_onesync = true
local_onesync_big = true
onesync_dictionary = "onesync-dictionary.bin"

[convars]
gamename = "rdr3"
```

With the portable server, `set gamename rdr3` in `server.cfg` is enough.

- The default build is 1491. Bundled GTA V resources are excluded.
- Resources declaring `rdr3` need FXv2 manifests and the exact `rdr3_warning` first.
- All 30 RDR3 entity types are synchronized, including horses, animals and wagons. Object IDs stay below 8192, so `local_onesync_extended_ids` must be off.
- Each player sees at most 30 other players at once.
- `GetMount`, `IsPedOnMount` and `GetSeatPedIsUsing` follow the ridden horse. `GetNetTypeFromEntity` returns RDR3 type numbers.
- Scripts receive these game events and can stop them with `CancelEvent()`: `weaponDamageEvent`, `explosionEvent`, `startProjectileEvent`, `lightningEvent`, `respawnPlayerPedEvent`, `clearPedTasksEvent`, `endLootEvent`, `pickupCarriableEvent`, `placeCarriableOntoParentEvent`, `sendCarriableUpdateCarryStateEvent`, `carriableVehicleStowStartEvent` and `carriableVehicleStowCompleteEvent`. `weaponDamageReply` and `respawnPlayerPedReply` carry the answers. Fields such as `f240` have no known meaning.
- Other game events, such as lassos and fire, only reach players. `block_net_game_event` works for all of them.

Same as the public Cfx source for RedM:

- Health, armour, weapons, attachments and vehicle appearance reach other players, but server natives return default values, because the original does not decode them.
- The original leaves out server-side creation. Here `CreateVehicleServerSetter` and similar natives return 0 with a message. Create entities from a client script.

Known gaps:

- Tested with simulated clients only. The layouts come from the public Cfx source, not from a stock comparison or a real RedM client.
- A prop set attached to a missing entity or to another prop set reads as `0, 0, -1700`, as in the public Cfx source.
- Most natives that the server forwards to a client do nothing on RedM. The original has the same limit: its RedM client accepts only the GTA V list. See [forwarded natives](#forwarded-natives-on-redm).
- Fog of War and the Cfx bridge only support GTA V. Fog of War turns itself off with a message.

Check with `cargo test --locked redm_`.

### Forwarded natives on RedM

The GTA V list in the public Cfx source was compared with the public [RDR3 native database](https://github.com/alloc8or/rdr3-nativedb-data). None of this was tried on a RedM client.

- **Same hash and parameters:** `SetEntityCoords`, `SetEntityVelocity`, `SetPedIntoVehicle`, `SetPedRandomComponentVariation`, `SetPedCanRagdoll`, `SetPedConfigFlag`, `SetPedResetFlag`, `SetPedToRagdollWithFall`, `SetPedAmmo`, `TaskCombatPed`, `TaskDriveBy`, `TaskEnterVehicle`, `TaskWarpPedIntoVehicle`, `TaskHandsUp`, `ClearPedSecondaryTask`, `TaskLeaveAnyVehicle`, `TaskGoToCoordAnyMeans` and `TaskGoToEntity`.
- **Same hash, other parameters, result unknown:** `RemoveWeaponFromPed`, `RemoveAllPedWeapons`, `SetCurrentPedWeapon`, `SetPedToRagdoll`, `TaskShootAtCoord`, `TaskShootAtEntity`, `TaskPlayAnim`, `TaskPlayAnimAdvanced`, `ClearPedTasks`, `ClearPedTasksImmediately`, `TaskLeaveVehicle` and `TaskGoStraightToCoord`.
- **Other hash or missing in RDR3:** the rest, including `SetPlayerModel`, `SetEntityHeading`, `FreezeEntityPosition`, `GiveWeaponToPed` and all blip natives. Call them from a client script.

## Checks

```sh
python -B tools/native_inventory.py
cargo test --locked startup_native_bindings_match_the_canonical_checklist
cargo run --locked -- tests/native-parity.toml
cargo test --locked server::onesync::replication
cargo test --locked --bin fxserver-rust server::voice
```

For a stock comparison, capture one log from each server and run `python -B tools/native_parity.py stock.log rust.log`.
