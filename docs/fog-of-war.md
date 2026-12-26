# OneSync fog of war

The Rust server can hide a remote player and their occupied vehicle from an individual observer behind opaque static geometry. This is an optional extension for GTA V Legacy. It requires OneSync and a server-side collision file. The built-in `rust_client` resource reports the observer's camera offset over a FiveM network event.

## Set up the collision file

With OneSync and `sv_enableFogOfWar` enabled, startup looks for `fog-of-war.bin` in the active server data directory. In txAdmin use the profile's server data folder. For an explicit TOML profile use the directory containing the TOML file.

If the file is absent, the server warns once, resets the live convar to false and reads the [Fog of War release](https://github.com/Opus67-User/FxServer-Rust/releases/tag/fog-of-war). It downloads `fog-of-war.bin` in the background and checks its size and the SHA-256 listed by GitHub before installation. The server stays available **without Fog of War**. Wait for the verification message and restart once to activate it. The download uses a temporary file in the same directory and never replaces an existing file.

The server records a downloaded map in `fog-of-war.bin.sha256`. On later enabled starts it compares that record with the same release. A changed map is saved as `fog-of-war.bin.update` and replaces the old one at the next start. A map you installed or built yourself has no matching record and is never updated. To publish a new map, replace the file in this one release: `gh release upload fog-of-war fog-of-war.bin fog-of-war-props.bin --clobber`. Builds up to Beta 13 use the newest release that contains the file, so do not attach these files to other new releases.

A second file, `fog-of-war-props.bin`, holds the collision of the game's own props. Put it next to `fog-of-war.bin`. Without it the filter works, but players stay visible behind props. A missing prop file is reported and downloaded the same way, and a restart activates it. Its download record and updates follow the same rules.

For offline use or protection from the first connection, install both files before starting. If the download fails, check GitHub access, free disk space and write permissions. A missing file triggers another attempt on the next enabled startup. A corrupt or inaccessible file disables the filter without triggering a download. Repair or replace it before restarting.

To reproduce the Windows startup check, use a temporary profile bound to `127.0.0.1:0` with a valid OneSync dictionary. Start a Lua resource that prints `GetConvar('sv_enableFogOfWar', 'unset')` and load `set sv_enableFogOfWar true` through `+exec server.cfg`. With no map, the resource observed `false` and the HTTP status endpoint answered during the download. The server also stayed available when the HTTPS proxy was unreachable and when a malformed local file was present. The malformed file was unchanged. After the verified download, restarting offline in fixed-slot and Big modes returned `true` and indexed 77,660,986 opaque triangles. These checks use the standalone game host and do not test Cfx license authentication.

## Resource maps and interiors

With Fog of War active, the server also blocks sight through custom maps in started resources. It reads each resource's `stream` folder in the background at startup and again when resources start or stop. No export or restart is needed.

- **`.ybn` files** use their world position. Interior collision is placed with the position and rotation of the MLO in the `.ymap`. The `.ybn` should have the MLO archetype's name. With a different name, the server uses the only MLO defined by that resource.
- **Game props** placed by an active `.ymap` or MLO use the shapes in `fog-of-war-props.bin`. No model file is needed in the resource.
- **`.ydr` models** with embedded collision count when a `.ytyp` declares the archetype and an active `.ymap` or MLO places it. Models with door physics stay transparent to the filter.
- **Replaced game maps** drop the original props. If a resource streams a `.ymap` with the name of a game map, or a `.ytyp` that defines a game interior, only the props in the resource's version count.
- **Script-loaded `.ymap` files** are skipped because the server cannot tell whether they are active.

The console reports how many triangles and props were added and names files that could not be used. Up to 20 million triangles are supported. Players may be visible through a new map for a few seconds until its collision is loaded.

### Game props

`fog-of-war-props.bin` contains the shape of every game model with its own collision and the places where active game maps put them. The server keeps each shape once and tests a sight line in the local space of the prop. Props that the exterior map already covers are left out.

The exporter compares each collision face with the visible model and keeps it only if solid material is within 35 cm of at least three quarters of its sample points. Gaps between fence boards, chain link, leaves and glass therefore stay open even when the game uses a simple collision box. Models under 0.5 m high or 0.4 m wide are skipped.

A prop hides a player only if it covers all the [checked points](#what-the-observer-receives). A standing player's head shows above a dumpster, and streetlights, signs and thin trunks cannot cover a body. The corner margin also keeps a player visible behind a prop narrower than about 1.5 m when one of the two stands close to it and the other is far away.

Some props can be pushed or broken. When that happens the game turns the prop into a networked object that carries its original position. The server stops using the prop at that position until the object is removed. A modified client could forge such an object, which opens movable props only. Walls, containers and other fixed props are not affected. Props hidden by scripts, for example with `CreateModelHide`, still block sight, and props spawned by scripts do not.

### Escrowed maps

[Asset Escrow](https://docs.fivem.net/docs/server-manual/asset-escrow/) lists Lua, YFT, YDD and YDR as its supported file types. Readable `.ybn`, `.ymap` and `.ytyp` files in an escrowed resource therefore work like any other map. The server does not decrypt protected files. If a wall exists only as collision inside a protected `.ydr`, players stay visible through it and the console names the file. Ask the creator for a separate world-space `.ybn` and put it in `fog-of-war-maps` in the server data directory. The folder is read when resources start or stop, and its files are never sent to clients.

### Maps that open existing buildings

Resource maps can only add walls. If a map removes a wall from the original game, for example to open an entrance, `fog-of-war.bin` still contains it and can hide players who should be visible there. Rebuild the base file with the map's replacement `.ybn` files using `-YbnDirectory` below.

Run `cargo test --locked collision::maps` for the placement, escrow and damaged file checks. They use generated files. Real maps and live clients still need a check.

## Build a custom collision file

Run the [Windows builder](../tools/onesync/build_fog_of_war.ps1) from the repository root with a local GTA V Legacy installation and a trusted [CodeWalker](https://github.com/dexyfex/CodeWalker) installation. Set `-ServerRoot` to the active server data directory. For an explicit TOML profile use the directory containing the TOML file. Pass a current release build as `-ServerExe` to pack the map.

```powershell
cargo build --release --locked --bin fxserver-rust
powershell.exe -NoProfile -File tools/onesync/build_fog_of_war.ps1 -CodeWalker 'C:\Tools\CodeWalker' -Game 'D:\Games\GTAV' -ServerRoot 'D:\Server\server-data' -ServerExe '.\target\release\fxserver-rust.exe'
```

The builder also writes `fog-of-war-props.bin`. Add `-PropsOnly` to build just that file and keep the existing map. It took about 4 minutes on the game snapshot below.

The builder creates or replaces `fog-of-war.bin` after a successful export. During packing, allow disk space for the temporary raw export, the sorted triangles and the new file, about 7 GB together on the game snapshot below. Keep a map you build yourself outside resources, HTTP file mirrors and source control. The server only needs this file at runtime. Use the same map version as the clients and rebuild after map changes.

Existing raw and packed files work as they are. Omit `-ServerExe` to generate a raw file for an older server. To compact a raw file, or to sort a packed file from an earlier build for faster sight lines, choose a new output path in an existing directory. This needs no game export. Sorting needs about 3 GB of temporary disk space and took 69 seconds on the game snapshot below.

```powershell
.\target\release\fxserver-rust.exe --pack-fog-of-war 'D:\Maps\old\fog-of-war.bin' 'D:\Maps\compact\fog-of-war.bin'
```

The command refuses to overwrite an existing file. Keep the raw file if you need to roll back to an older server or change the material rules. Place the compact file in the server root as `fog-of-war.bin` before restarting with the new build.

For custom static maps, supply `-YbnDirectory 'D:\Maps\world-collision'` with a flat directory of unpacked, world-space YBN files. Matching filenames replace the corresponding game files. Omit `-Game` to cover only that directory. Local-space interior files need placement transforms and are unsuitable as loose world geometry.

For a portable build with OneSync, add these lines to the active `server.cfg` and restart the server.

```cfg
set onesync on
set sv_enableFogOfWar true
```

With an explicit TOML profile, enable OneSync in the profile and set the flag in the accompanying CFG or put `sv_enableFogOfWar = "true"` under `[convars]`. For example, with the source build and the generated `server-data` directory, put `fog-of-war.bin` in `server-data` and run the following from the repository root for a single session.

```powershell
Push-Location server-data
try { ..\target\release\fxserver-rust.exe server.toml +exec server.cfg +set sv_enableFogOfWar true }
finally { Pop-Location }
```

Check the startup line for the number of opaque triangles. An enabled startup checks the file format, lengths and block bounds. It also checks each raw record or the checksum of the entire packed file. A disabled startup skips the file and the download, and the client script starts no fog threads. Upgrading from a previous build only requires a server restart and client reconnect with the same map. If you mirror client packages externally, replace `rust_blips` and `rust_fog` with `rust_client`.

After an enabled startup, use `set sv_enableFogOfWar false` and `set sv_enableFogOfWar true` in the server console to switch live. Turning the filter off or dropping below two connected peers releases cached geometry and answers. The server retains the small spatial index and open map file until shutdown. Enabling without a loaded map reports an error and resets the convar to false. Restart with the setting enabled to load a new file.

## Let admins see through cover

Grant the `bypassFOW` ACE to an existing admin group in the active `server.cfg`.

```cfg
add_ace group.admin bypassFOW allow
```

Only observers with the permission receive players and their occupied vehicles through cover. Routing buckets, streaming distances and player slot limits still apply. The admin remains subject to other observers' Fog of War checks.

The server uses the same player and identifier principals as `IsPlayerAceAllowed(source, "bypassFOW")`. It evaluates the permission when a player joins and refreshes it after changes to this ACE or to principal inheritance. To revoke the group grant live, run `remove_ace group.admin bypassFOW allow` in the server console. Remove the corresponding line from the configuration to keep the change after a restart.

## What the observer receives

The filter runs after routing bucket and distance checks. It waits for the observer and target positions. The [client script](../src/server/client_resources/client.lua) samples `GetFinalRenderedCamCoord()` relative to the player's ped or networked vehicle with a 15 ms wait while enabled. A camera displacement of at least 25 cm can trigger a report after 33 ms. Smaller changes of at least 2 cm require 50 ms. The script reports vehicle changes immediately and refreshes an unchanged offset after 250 ms. Frame timing and network latency affect delivery. These events count against the peer's reliable event budget. Clients report only their own camera offset and vehicle ID. The server runs the ray tests and never sends the collision map to clients.

The [server](../src/server/onesync/replication/scope.rs) adds the offset to the current synchronized position. A report expires 600 ms after receipt and must match the observer's current vehicle or on-foot state. The server limits camera displacement to 8 m on foot or 20 m in a vehicle and checks that opaque geometry does not separate the camera from the eye position. If the report is unavailable or invalid, the server tries an explicit OneSync camera position or offset under the same limits, then falls back to 0.65 m above the synchronized focus. Normal rotation-only sync provides no third-person camera distance.

The server casts segments from that camera position to five samples around the remote player's body. A clear path to any sample keeps the player in scope. A camera above a ridge can see another player even when that player's camera cannot see back. Turning away alone does not remove a player.

For an on-foot target behind an edge, the server also checks sight from the observer's synchronized eye to the target's chest. This keeps rapid camera swings from repeatedly removing and recreating a player at a corner. An obstruction more than 3 m horizontally from both players on this line rules out the extra checks. Otherwise the server tries points 0.75 m to either side of each endpoint, moving one endpoint at a time. Each point needs a clear path back to its center and to the opposite endpoint. A player already in scope also gets a 1 m check so that small position changes near the boundary do not toggle visibility. Full cover still causes removal on the next scope evaluation. The margin is spatial and adds no timer or extra wait for high-ping peers.

When a player is seated, distance, spatial indexing and visibility use the synchronized vehicle position. The occupied vehicle uses the same visibility test as its occupants. For an occupied automobile with a synchronized heading, if the five body rays are blocked, the server checks four corners at +/-1.8 m lengthwise and +/-0.8 m sideways, 0.1 m above the vehicle origin. A corner needs clear segments to both the camera and the vehicle center at that height. This keeps the car and occupants together when an end is visible around a corner. The visibility cache distinguishes vehicle headings, camera and eye positions, and whether an on-foot target is already in scope. Occupants can see their own vehicle and each other. The server preserves entity owner updates and normal replication for empty vehicles.

While the filter is enabled, the client checks for newly streamed remote player peds when the player count changes and at 100 ms intervals. Each scan drops players that left scope so a returning player can reuse both the slot and the ped handle. While a new ped is loading, the client retries that entry individually. Disabling the filter clears the tracking state immediately.

For up to 500 ms after detection the client sets partial alpha to 255 on visible peds unless a network fade is active. It leaves local players, invisible entities, zero alpha and the initial screen fade alone. Resources that deliberately use partial alpha during this short interval can conflict. The display adjustment cannot make a missing clone appear before its network creation arrives.

For a fully covered player the server withholds the player clone and its updates. A client that previously saw the player receives a scope removal. The normal removal acknowledgements and retries still apply. Returning to scope sends a fresh create. Big mode also releases and reassigns the local slot and emits the usual scope events. Player and ped state bag delivery and routed game events follow scope.

The server retains the player, their position and ownership. Connected-player lists, voice, global state, other objects, custom blips, resource messages and script RPCs can still reveal information. A client can retain earlier data or misreport a camera within the allowed limits. Avoid broadcasting hidden positions from scripts. This feature alone cannot prevent every form of tracking.

## Coverage and limits

- The [exporter](../tools/onesync/CollisionExport.cs) uses CodeWalker's [exterior bounds store](https://github.com/dexyfex/CodeWalker/blob/89e335c194a262cca43874a2ebbead6e1c7835f2/CodeWalker.Core/World/Space.cs) layers 0 and 1. It converts triangle and box polygons into world-space triangles and excludes collision groups restricted to other uses. The builder reports unsupported primitives.
- The [reader and packer](../src/server/onesync/replication/collision/storage.rs) honor [`FLAG_SEE_THROUGH`](https://github.com/dexyfex/CodeWalker/blob/89e335c194a262cca43874a2ebbead6e1c7835f2/CodeWalker.Core/GameFiles/Resources/Bounds.cs) and filter by [collision material](https://github.com/Sollumz/Sollumz/blob/main/ybn/collision_materials.py). Transparent glass, bulletproof glass, clear plastic, chain link, grilles and unknown materials let sight through. Opaque glass blocks sight. A shoot-through flag alone does not make a surface transparent.
- Coverage follows the exported collision surfaces. Doors, props spawned or hidden by scripts, the shells of original game interiors, script-controlled map variants, broken objects and visual-only surfaces can disagree with the snapshot. All routing buckets use the same geometry. The body samples approximate a standing player or the center of an occupied vehicle. The additional automobile samples use a generic footprint and yaw only. They can miss crouching players, individual seat offsets and visible ends of long vehicles. Fast camera changes can lead replication by the sampling interval plus network delay. Uncovered areas have no additional occlusion.

## Memory and file format

The [collision map](../src/server/onesync/replication/collision.rs) indexes block bounds at startup. A sight line loads only intersected blocks. The [search trees](../src/server/onesync/replication/collision/tree.rs) have eight children per node, and a loaded block keeps its [triangles in packs of eight](../src/server/onesync/replication/collision/mesh.rs). Boxes and triangles are tested eight at a time with ordinary SSE2 instructions. A second-chance cache holds up to 1,572,864 triangles, about 60 MiB for their packs and tree nodes at capacity. The block index, scratch buffers, up to 16,384 exact position-pair answers, allocator overhead and other server components use additional memory. A change to either position requires a fresh visibility test. The server first tests the last eight walls that blocked a sight line and the wall that last covered the same pair of 2 m map cells. If none intersects the new segment, the full index search runs.

Both formats accept 1 to 100 million source triangles. Multibyte numbers are little-endian.

- `FXLOS001` starts with the magic and a 32-bit count. Each 40-byte record contains a material byte, a zero byte, 16-bit flags and nine 32-bit floats for the three vertices. The server groups up to 256 records per block and skips fully transparent blocks.
- `FXLOS002` stores the magic, 32-bit source and opaque counts and a CRC32 over the blocks followed by the two counts. The [packer](../src/server/onesync/replication/collision/pack.rs) sorts the opaque triangles by position. It splits the map into regions of 64 m columns with up to 262,144 triangles each and orders the blocks in a region by the surface area of their bounds. Each block contains up to 512 triangles, six 32-bit floats for minimum and maximum XYZ, a 16-bit payload length and an LZ4 block. The payload groups the 12 bytes of each distinct vertex and the two bytes of each vertex index into separate byte planes. The three indices per triangle reconstruct the original vertex bits without rounding.

`fog-of-war-props.bin` starts with the magic `FXPROPS1`, the 32-bit unpacked and packed sizes of the index and a SHA-256 over the rest of the file. The Deflate-compressed index lists each model with its name hash, a movable flag, the triangle count and the position of its shape. It then lists the placements by game map and interior. Each shape is a separate Deflate block of nine 32-bit floats per triangle. The [reader](../src/server/onesync/replication/collision/props.rs) checks the hash and loads only the shapes that a map uses.

On a cache miss the server rechecks the block checksum, decodes the data and validates vertex references and bounds. If a read or decode fails it withholds the affected player, reports the first error and retries on a later query. Use a trusted local file on fast storage. First visits and widely scattered players can incur synchronous reads. The OS may keep file data in its own reclaimable cache.

## Verification

### Camera and vehicle checks

Run `cargo test --locked --bin fxserver-rust -- fog_ ready_banner` for the targeted checks. The [Lua test](../src/server/client_resources.rs) runs the packaged script against simulated game natives. It checks sender validation, on-foot and vehicle offsets, the refresh interval and live suspension. The [loopback test](../src/server/transport/tests/replication.rs) admits two ENet peers, creates both player objects and raises one camera above cover. Only the observer that raised the camera received a remote create. Once the report expired the observer received a removal. Both clients received the live toggle.

The [replication tests](../src/server/onesync/replication/tests/fog_of_war.rs) exercise a low obstacle, lowering the camera without moving either player, a blocked camera offset, explicit OneSync camera offsets, invalid reports, vehicle movement with stale ped positions, a driver and passenger in the same car and a third observer in a 128-player indexed world. Tests cover create and removal records for the driver and car and the game event scope during a camera transition.

For the full exterior snapshot set `FX_FOG_ROOT` to a directory containing `fog-of-war.bin` and run the [mountain and street corner checks](../src/server/onesync/replication/tests/fog_of_war/profile.rs).

```powershell
$env:FX_FOG_ROOT = (Resolve-Path server-data).Path
cargo test --release --locked --bin fxserver-rust -- --ignored --nocapture camera_above_the_mountain passing_a_corner
```

At (420, 5532, 756.4), an observer 0.65 m above the upper position could not see the lower player at (420, 5520, 749.4). Raising the origin to 2.1 m above the upper position cleared the ledge. The lower player's camera at 1.2 m above their position still had no clear sample on the upper player. A separate search using the collision module found the same 158 directional examples in the raw and packed exports. It sampled a 2 m grid over X 420–542 and Y 5530–5600, with targets 8 or 12 m away along either horizontal axis. Positions were 1 m above the highest collision hit in Z 711–830 rounded to 0.1 m. The search kept drops of 2–10 m with a clear path for the camera rise and the visibility pattern above.

With a current executable installed in the Windows starter profile, run `python -B tools/verification/check_server_setup.py server-data --fog-of-war`. The [setup probe](../tools/verification/check_server_setup.py) enables the flag in a temporary copy. It checks HTTP status, UDP discovery, 32 admissions, rejection of a 33rd pending admission and resource archives on loopback. The probe expects every resource in `server.cfg` and `rust_client`, with or without the flag. A new starter profile serves three archives. The styled console showed the five-line FX logo and resource count at 80 columns with and without ANSI color, and a compact summary at 44 columns. These are command-line checks. Live GTA camera motion, seat changes and the exact viewpoint in any particular screenshot still need in-game verification.

The full-map query check reproduced the four recorded visibility hashes across 364,320 directed queries. The [moving peer driver](../tests/server_administration/active_load.rs) ran once with 64 peers for 10 seconds and once with 128 peers for 15 seconds. The two runs delivered 12,800 and 38,400 unique movement acknowledgements, 1,280 and 3,840 Lua replies and 640 and 1,920 damage events. All 96 and 192 selected scope checks passed respectively. Those simulated peers send movement without camera events, so the load runs exercise the fallback. The two-peer ENet test above exercises camera reporting.

### Map and scope checks

Run `cargo test --locked --bin fxserver-rust fog_of_war` for configuration, file validation, partial cover, transparent surfaces, per-observer scope, clone packets, state bags, events and removal acknowledgements. The packet tests use scripted peers with automatic resend both off and on. Both file formats exercise fixed and big slots. Run `cargo test --locked --bin fxserver-rust replication::collision` for packing, corrupt data, cache eviction and release.

On Windows with CodeWalker build `89e335c`, the full game export processed 9,374 exterior YBN files, produced 82,471,104 triangles and skipped 205,482 unsupported primitives. The raw file used 3,298,844,172 bytes. Packing the export and rebuilding directly from the game produced identical 686,469,948-byte files (79.2% smaller). An independent Python check used NumPy, LZ4 and zlib to compare the bounds, CRC and sorted 36-byte vertex records of every batch against the raw material and flag filter. All 77,660,986 opaque triangles matched, including repeated triangles.

The loose-file export of 12 YBN files produced 89,253 triangles and skipped 195 unsupported primitives. Windows PowerShell and PowerShell 7 produced byte-identical raw and packed exports across shells. The files used 3,570,132 and 775,787 bytes respectively. Separate loopback starts verified the TOML, CFG and command-line settings, a disabled start, and rejection of an enabled start with a missing file, a damaged payload or OneSync off.

Before the camera resource was added, an isolated copy of a 32-slot starter profile with system chat also passed the [setup probe](../tools/verification/check_server_setup.py) on fresh loopback ports. All four runs verified eight resource archives. Only the three enabled starts indexed the 151,682 packed blocks.

For a full cache test set `FX_FOG_ROOT` to the server root and run `cargo test --release --locked --bin fxserver-rust full_map_cache_sweep -- --ignored --nocapture`. Three fresh processes per format each read all 77,660,986 triangles through the cache, cleared it and rechecked the concrete and glass paths. The raw reader retained 6,144 of 319,403 nonempty blocks. The packed reader retained 3,072 of 151,682. Median peak test-process working sets were 99.9 and 87.4 MiB respectively. These peaks include the test harness and index.

### Prop checks

On the same game snapshot the prop export kept 8,100 of 17,294 models with collision, 4,821,244 triangles and 136,465 placements in a 47,859,733-byte file. Two separate exports were byte-identical. One file could not be read.

The full-map test picks the 27,530 placed props that are 1–15 m wide and 1.9–10 m high and puts two standing players on opposite sides, 1.5 m from the prop. The exterior map alone left 24,066 of these sight lines open. The prop file closed 8,910 of them. A check of the remaining models by placement count found mainly streetlights, signs, traffic lights, parasols, thin or branching plants and fences with gaps. Set `FX_FOG_ROOT` to a directory with both files.

```powershell
$env:FX_FOG_ROOT = (Resolve-Path server-data).Path
cargo test --release --locked --bin fxserver-rust game_props_close -- --ignored --nocapture
```

These are medians of three starts with an idle server and the packed map. The prop file is read in the background, so the last column for that case is the time until props are active.

| Build and files | Working set (MiB) | Private memory (MiB) | Peak working set (MiB) | Ready (ms) |
| --- | ---: | ---: | ---: | ---: |
| `ccf985c95`, map | 20.1 | 13.3 | 20.1 | 160 |
| With this change, map | 20.8 | 13.5 | 20.8 | 184 |
| With this change, map and props | 64.4 | 71.3 | 80.7 | 372 |

The query test ran three times in fresh processes and measures each scene without and then with props. Entries are the median of the three subsequent-frame medians.

| Scene | Pairs per frame | Map (ms) | Map and props (ms) |
| --- | ---: | ---: | ---: |
| 64 stationary, plaza | 4,032 | 0.175 | 0.221 |
| 64 moving, city | 4,032 | 8.569 | 9.359 |
| 12 groups of 16 moving | 2,880 | 8.147 | 9.404 |
| 2 groups of 25, long distances | 1,200 | 6.726 | 7.080 |

The standard HTTP and Lua pair benchmark ran once with the filter off. Keep-alive requests per second were 15,545 → 15,965, 8,677 → 8,836 and 14,528 → 15,278 with 1, 8 and 32 workers. Fresh TCP measured 324 → 282, 2,633 → 2,069 and 5,639 → 5,066, within the spread of the [identical-binary runs](#http-and-lua-controls) at eight workers. Named Lua native batches took 0.542 → 0.549 ms and hashed batches 0.650 → 0.644 ms.

### Faster sight lines and shared tick data

These measurements compare `f1d2c8d90` with this change on an Intel Core i7-13700H with the filter enabled. Each query value is the median over nine to twelve fresh processes of the subsequent-frame median in milliseconds. The last column uses the same map after [sorting it](#build-a-custom-collision-file). All visibility hashes matched.

| Scene | Before | After, same map | After, sorted map |
| --- | ---: | ---: | ---: |
| 64 stationary, plaza | 0.189 | 0.160 | 0.168 |
| 64 moving, city | 7.760 | 3.340 | 2.806 |
| 12 groups of 16 moving | 7.336 | 2.944 | 2.137 |
| 2 groups of 25, long distances | 6.163 | 1.544 | 1.236 |
| City with props | 8.480 | 3.884 | 3.205 |
| 12 groups with props | 8.852 | 3.897 | 2.920 |
| Long distances with props | 6.627 | 1.685 | 1.463 |

A second test timed whole OneSync ticks, including ownership and frame building, and compared every outgoing byte. All 14 scenes were identical in the three cases. This is one round of repeated ticks per case.

| Players in one crowded area | Before (ms) | After, same map (ms) | After, sorted map (ms) |
| --- | ---: | ---: | ---: |
| 64 standing | 1.75 | 1.11 | 1.13 |
| 64 on foot, moving | 16.37 | 7.49 | 5.89 |
| 64 driving | 15.18 | 6.98 | 5.89 |
| 128 on foot, moving | 74.61 | 36.55 | 29.84 |
| 128 driving | 67.76 | 32.98 | 27.65 |
| 128 spread out | 0.57 | 0.39 | 0.40 |

Startup does more work to build the better index. Median readiness over five starts rose from 206 to 275 ms and active props from 395 to 608 ms. The idle working set rose from 64.4 to 67.8 MiB, and peak working set fell from 80.6 to 77.1 MiB.

The standard HTTP and Lua pair benchmark ran once with the filter off. Keep-alive requests per second were 19,727 → 18,290, 16,661 → 18,090 and 16,340 → 16,495 with 1, 8 and 32 workers. Fresh TCP measured 93 → 107, 3,339 → 2,877 and 5,998 → 6,763. Named Lua native batches took 0.574 → 0.523 ms and hashed batches 0.891 → 0.624 ms. The differences point both ways, so no HTTP or Lua change is claimed. Lua checksums matched.

## Release measurements

These historical measurements cover the collision cache update before camera reporting and occupied vehicle filtering.

The Windows 11 Pro x64 host used an i7-13700H, 32 GiB of RAM, Rust 1.100.1, Python 3.12.10 and psutil 7.2.2. Both `b9d88c4e3` (control) and `e109967fa` (update) used `cargo build --release --locked --bin fxserver-rust` and include the same TCP and Lua changes. The system file cache was left enabled across trials. Working set includes shared memory charged to the process and excludes the separate OS file cache. Times on cold or remote storage can be longer. See the [individual trials and executable hashes](observations/2026-12-18/onesync-fog.json).

### Startup

These are medians of three starts per case with OneSync big mode, no players and no user resources. The packed file reduced median working set at readiness by 99.3% against the original reader. With the unchanged raw file the reduction was 99.0%. The disabled case used 0.13 MiB more working set and took 0.57 ms longer in these trials.

| Reader and file | Ready (ms) | Range (ms) | Working set (MiB) | Private memory (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Original, disabled | 17.45 | 17.05–17.48 | 14.95 | 8.16 |
| Updated, disabled | 18.02 | 17.12–18.59 | 15.08 | 8.30 |
| Original, raw | 26,175 | 25,574–27,237 | 3,705.40 | 3,871.07 |
| Updated, raw | 1,244 | 1,242–1,262 | 35.57 | 29.21 |
| Updated, packed | 182.6 | 181–184 | 24.68 | 18.40 |

### Sight lines

The [query test](../src/server/onesync/replication/tests/fog_of_war/profile.rs) checks open space, concrete and glass in both directions. It then measures every directed pair within each group for 30 frames. The first frame includes loading previously unused blocks. Each run reports the median and p95 of the remaining 29 frames. Ordered visibility hashes cover all 30 frames. The long-distance case uses 65 m grid spacing and bypasses network distance culling.

All four hashes and visible counts matched across all nine runs, with 364,320 directed queries per run. Each entry below gives first frame / subsequent median / subsequent p95 in milliseconds, taking each statistic's median across three runs. Median peak test-process working sets were 3,701.8, 44.3 and 35.3 MiB in column order. The first plaza frame took longer in both updated cases. The first long-distance frame took longer with the packed map.

| Scene | Pairs per frame | Original, raw | Updated, raw | Updated, packed |
| --- | ---: | ---: | ---: | ---: |
| 64 stationary, plaza | 4,032 | 4.691 / 4.744 / 5.642 | 7.645 / 0.125 / 0.141 | 5.182 / 0.129 / 0.136 |
| 64 moving, city | 4,032 | 19.373 / 18.495 / 20.331 | 8.687 / 7.951 / 8.480 | 6.548 / 6.148 / 7.089 |
| 12 groups of 16 moving | 2,880 | 11.942 / 12.144 / 13.246 | 10.280 / 7.523 / 8.186 | 9.906 / 6.455 / 6.785 |
| 2 groups of 25, long distances | 1,200 | 11.947 / 12.123 / 13.835 | 11.564 / 6.237 / 6.737 | 13.604 / 5.933 / 6.719 |

An additional standalone check used 384 sites drawn from the raw map and three sets of 19,200, 38,400 and 9,216 directed sight lines. It compared each result byte with the original collision module for three passes. Both readers matched the original for all 200,448 decisions per format. This check measured geometry alone.

The 9,216-query set measured the cost of visiting many new areas at once. After startup, the first pass took 39 ms with the original reader, 166 ms with the updated raw reader and 180 ms with the packed map. The p95 for 24 queries at one site was 260, 988 and 1,176 microseconds respectively. The original reader already held the map in memory. The updated readers loaded new blocks synchronously. An immediate second pass at identical coordinates took 40 ms with the original reader and a median under 1 ms with either updated reader because all 9,216 answers fit in the cache. Moving peers have fewer exact matches. These medians use three fresh processes per case on logical CPU 2 with the OS file cache warm.

To generate this input, use NumPy `default_rng(42)` to draw 384 raw record indices with replacement using `integers(count, size=384)`. Center each site 1 m above its triangle's mean vertex position. Add independent observer and target offsets from `rng.uniform(-1, 1, (384, 24, 2, 3)) * [40, 40, 1.5]`. Scale the first six pairs per site by 0.125 and the last four by 2.5 before adding the centers. Cast to float32 and query the pairs in order.

### Moving peers

Each loopback peer sent numbered movement at 20 Hz, two Lua inputs and one damage event per second in one routing bucket. The test assigned distinct lanes near the concrete and glass coordinates below. Each concrete observer had to receive a same-side partner and never receive a create or update from a designated opposite-side player. Each glass observer had to receive their partner through the glass. These are selected directional checks in a dense synthetic scene. The test permits two seconds to drain replies after sending stops.

The table uses the working set at the end of active movement, CPU time as a percentage of one logical CPU and the Lua reply latency measured by the driver. Live traffic counts received ENet payload bytes across peers during movement, excluding the drain and lower-layer headers.

| 64 peers, median of three 10 s runs | Working set (MiB) | CPU | Lua p95 (ms) | Lua p99 (ms) | Live updates | Live MB/s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Original, raw | 3,710 | 49.0% | 8.1 | 9.8 | 261,792 | 0.673 |
| Updated, raw | 42 | 39.9% | 7.2 | 8.9 | 394,385 | 1.048 |
| Updated, packed | 31 | 41.0% | 6.5 | 8.5 | 413,617 | 1.107 |

Across each reader/file combination, the driver received 38,400 unique movement acknowledgements, 3,840 ordered Lua replies and 1,920 damage events. Each run checked 32 opposite-side absences, 32 same-side presences and 32 through-glass presences. Traffic rose by 64% for the packed build while the driver counted 58% more live updates. The packed build used slightly more CPU than the updated raw reader in this scene. The repeated short paths exercise answer reuse. Density, paths, script load and storage can change the results.

Two additional packed scenarios ran three times each. All selected scope checks passed.

- With 128 peers over 15 s per run, the server used a median 33 MiB and 50.9% of one logical CPU. Lua p95 was 8.6 ms. All 115,200 movement acknowledgements, 11,520 Lua replies and 5,760 damage events arrived.
- With 64 peers over 20 s per run, simulated round trips of 24–124 ms, jitter and 0.05% loss in each direction, the driver dropped 307 datagrams. It received 76,714 of 76,800 movement acknowledgements (99.89%), all 7,680 ordered Lua replies and all 3,840 damage events. Median memory was 31 MiB and Lua p95 was 134.4 ms.

A separate geometry check enumerated all 21 horizontal offsets on the 32 lanes per side. In each of three passes through the packed reader, it blocked all 903,168 directed concrete-wall combinations and kept all 903,168 glass combinations and 874,944 same-side combinations between distinct lanes visible. These checks cover the test scene, including relative movement between players.

### HTTP and Lua controls

The standard pair benchmark ran without fog of war or game clients in both launch orders. The table gives median requests per second and the median trial p95 in milliseconds. There were 14 trials per cell for the standard Python driver, 32 for the Python driver reusing established connections and 24 for the Rust driver making fresh connections. The additional drivers use different connection patterns and sample sizes. Compare builds within each row.

| Driver | Workers | Original req/s | Updated req/s | Original p95 | Updated p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Standard keep-alive | 1 | 12,281 | 13,188 | 0.136 | 0.138 |
| Standard keep-alive | 8 | 16,763 | 16,213 | 0.943 | 0.975 |
| Standard keep-alive | 32 | 15,475 | 15,455 | 4.285 | 4.333 |
| Standard fresh TCP | 1 | 258 | 217 | 15.661 | 15.752 |
| Standard fresh TCP | 8 | 5,298 | 3,735 | 1.621 | 6.007 |
| Standard fresh TCP | 32 | 6,120 | 6,708 | 18.493 | 6.843 |
| Established | 1 | 16,636 | 16,476 | 0.091 | 0.090 |
| Established | 8 | 14,973 | 14,876 | 1.045 | 1.059 |
| Established | 32 | 14,071 | 14,082 | 4.430 | 4.255 |
| Rust fresh TCP | 1 | 10,256 | 9,960 | 0.130 | 0.131 |
| Rust fresh TCP | 8 | 34,698 | 34,010 | 0.294 | 0.306 |
| Rust fresh TCP | 32 | 38,110 | 38,276 | 1.146 | 1.128 |

Eight-worker throughput fell 3.3% on standard keep-alive, 29.5% on standard fresh TCP and 2.0% on Rust fresh TCP. The standard fresh TCP result varied substantially with launch order. Its eight-worker medians were 5,169 → 3,050 and 5,370 → 5,014 requests/s. The one-worker keep-alive change reversed direction. These local comparisons include scheduling and driver overhead.

A separate eight-worker Python repeat used 24 trials per build and workload across both orders. At 40 fresh connections per worker, the original and updated builds measured 3,427 and 3,803 requests/s (p95 13.220 and 1.852 ms). Two byte-identical copies of the original measured 4,637 and 3,330 requests/s (p95 1.987 and 12.252 ms). At 200 connections per worker, the original and updated builds measured 4,687 and 4,767 requests/s (p95 1.819 and 1.873 ms), and the identical copies measured 4,502 and 4,722 requests/s (p95 2.027 and 1.938 ms). The short-run slowdown did not repeat reliably.

All 13 Lua checksums matched across both builds and both launch orders. For 18 samples of 500 iterations each, the named native batch median fell from 0.566 to 0.542 ms and the hashed batch from 0.690 to 0.662 ms. The convar workload rose from 4.375 to 4.395 ms.

### Reproduction

Store the two builds as `before.exe` and `update.exe` and prepare separate directories containing the same map in the two formats. The [startup script](../tools/benchmarks/fog_of_war.py) needs Python with psutil. It creates private loopback profiles, warms both binaries with the setting off, reverses case order every other round, checks triangle counts and fetches `/dynamic.json`. Readiness includes launch through the first successful HTTP response. Use new output paths for repeat runs.

```powershell
$raw = 'D:\Maps\raw'
$packed = 'D:\Maps\compact'
$env:FX_ONESYNC_DICTIONARY = (Resolve-Path 'server-data\onesync-dictionary.bin').Path
python -B tools/benchmarks/fog_of_war.py startup.json before.exe update.exe --raw "$raw\fog-of-war.bin" --packed "$packed\fog-of-war.bin" --dictionary $env:FX_ONESYNC_DICTIONARY --rounds 3
python -B tools/benchmarks/rust_pair_benchmark.py pair.json before.exe update.exe
python -B tools/benchmarks/rust_pair_benchmark.py reverse.json update.exe before.exe
```

For the extra HTTP checks run the following in both orders with different output names. For the identical-binary check repeat the `--tcp-control` command with a copy of `before.exe` under a different name in place of `update.exe`.

```powershell
python -B tools/benchmarks/rust_pair_benchmark.py fresh.json before.exe update.exe --tcp-control
python -B tools/benchmarks/http_stability.py keep.json before.exe update.exe --established
python -B tools/benchmarks/tcp_phases.py tcp1.json before.exe update.exe --workers 1 --rounds 12 --count 192
python -B tools/benchmarks/tcp_phases.py tcp8.json before.exe update.exe --workers 8 --rounds 12 --count 100
python -B tools/benchmarks/tcp_phases.py tcp32.json before.exe update.exe --workers 32 --rounds 12 --count 24
```

For sight lines, use a fresh process for each trial. The control test build adds only the [same profile](../src/server/onesync/replication/tests/fog_of_war/profile.rs) and its `mod profile;` declaration to the original fog tests. Run each case three times using the raw map with both builds and the packed map with the update. The measured query processes ran on logical CPU 2.

```powershell
$env:FX_FOG_ROOT = $packed
cargo test --release --locked --bin fxserver-rust visibility_profile -- --ignored --nocapture --test-threads=1
```

The [active load test](../tests/server_administration/active_load.rs) runs a separate server process. Use the updated test driver with each executable. `LOAD_FOG_ROOT` selects the concrete and glass scene for groups of eight up to 128 simulated peers. Keep routing buckets, walking and vehicle replay disabled for this scene. The driver requires the full snapshot to contain the expected walls and glass.

```powershell
$env:LOAD_FOG_ROOT = $packed
$env:LOAD_EXECUTABLE = (Resolve-Path '.\update.exe').Path
$env:LOAD_NUMBERED = '1'
$env:LOAD_PLAYERS = $env:LOAD_GROUP = '64'
$env:LOAD_SECONDS = '10'
cargo test --release --locked --test server_administration active_onesync_load -- --ignored --nocapture --test-threads=1
```

For the larger run set both player and group counts to 128 and the duration to 15. For the impaired network use 64 for both counts and a duration of 20. Set `LOAD_WAN=1` and `LOAD_LOSS_BPS=5` for that run only.

## Live client checks

For the live test use a disposable loopback profile with the game export above and [live_spawn](../tests/fixtures/live_spawn) and [onesync_fog_live](../tests/fixtures/onesync_fog_live) as started resources. Join two FiveM Legacy 3889 clients. After both can see each other, run `fogtest` in the server console. The fixture temporarily freezes and moves both players and switches the convar. Check both client logs and the server's `FOG|done` marker.

Set `max_clients = 2` explicitly. Local game mode defaults to one client. From PowerShell 7 with both clients closed, use the installed FiveM executable and the test server's loopback address.

```powershell
./tools/live_fivem_pair.ps1 -LaunchFiveM 'C:\Games\FiveM\FiveM.exe' -ServerAddress 127.0.0.1:30291 -ExpectedGameBuild 3889 -ExpectedSlotMode Big
```

The launcher waits for each client's INIT_CORE completion, starts the secondary instance with only `-cl2`, then connects over DevCon in spawn order. Omit `-LaunchFiveM` if both clients are already at the menu. Avoid starting another executable with `+connect` during shutdown. In the failed run the shell launch error preceded a cross-thread `msgIQuit` diagnostic (1378659793). The diagnostic alone does not establish a server fault.

The glass stage turns both characters toward the pane and levels the gameplay cameras once. This keeps the third-person camera offsets and allows normal camera input. Avoid moving the cameras during the baseline. A steep overhead view can put opaque building geometry between the camera and the target. Check the logged `FOG|glass|camera` coordinates before interpreting a failed sample. The fixture restores the original position, heading and camera angles on completion or resource stop.

### Camera height and moving cars

Run `fogchase` in the same server console with both players on foot. The fixture uses scripted cameras and networked Adders. At each stationary pose the server checks the synchronized position and, for each car, the heading and driver seat. Each client reports ten samples of the other player's ped and network object. The observer separately checks the car's network ID and the remote driver's seat. The fixture sends test object IDs even during hidden stages so the client can query them. Use only a disposable profile.

| Stage | First client sees second | Second client sees first |
| --- | --- | --- |
| Upper camera 0.65 m above the ledge | 0/10 | 0/10 |
| Upper camera raised to 2.1 m | 10/10 | 0/10 |
| Car behind cover | 0/10 | 0/10 |
| Car end exposed | 10/10 | 0/10 |
| Car rotated 90 degrees at the same position | 0/10 | 0/10 |
| Car rotated back | 10/10 | 0/10 |
| Car clear of cover | 10/10 | 10/10 |
| Car back behind cover | 0/10 | 0/10 |
| Both cars on the runway | 10/10 | 10/10 |

The observer's camera is at (195, −949, 32.2). The car moves along X = 207 at Z = 31. At Y = −954.5 the exported map blocks all five player samples. At heading zero an end of the car is exposed. Turning the car sideways puts it fully behind cover. The map test also checks 36 positions in 0.1 m increments from the exposed corner to Y = −951.

After turning back the driver moves the car along that segment over one second using scripted coordinates. On the runway both cars start 20 m apart and travel 40 m in one second. Each observer checks the remote driver and vehicle every frame for two seconds. Each `FOG|moving` record requires at least ten frames, less than one metre of missed travel and zero missing frames for the ped, ped object, car or driver seat. The server verifies that the two network IDs for each driver and car are unchanged. These are scripted paths on loopback. Physics, traffic and high network latency can produce different results.

When a hidden player comes back into view with the filter enabled, `FOG|appearance` records alpha at the first positive, visible sample outside an active network fade and the time from that sample to 255. The check allows 150 ms for detection and frame timing. This interval excludes network creation, invisible frames, zero alpha and time before the initial sample. Check for `FOG|done` after the last stage. The fixture removes its cars and scripted cameras on completion, failure or resource stop.

### Props

Run `fogprops` in the server console with both players on foot and `fog-of-war-props.bin` installed. The fixture streams a small `.ymap` that puts a game container and a portable toilet on the runway. Two FiveM Legacy 3889 clients completed the command on a loopback Rust release build in big mode with extended IDs. `fogtest` passed in the same session.

| Stage | Ped and object present per client |
| --- | --- |
| Opposite sides of a prop placed by the game | 0/10 |
| Opposite sides of a container placed by the custom map | 0/10 |
| Same distance beside the container | 10/10 |
| Opposite sides of the portable toilet | 0/10 |
| Same positions after one client pushed the toilet away | 10/10 |

The pushed toilet became networked and moved 3.9 m. The server recognized its original position and opened the sight line.

Run `fogprops` before restarting any other resource. After a second script resource restarted, both clients no longer had the fixture's portable toilet, while the server still treated it as cover. The previous server build gave the same result, and stock has not been compared.

The new starter scripts were also checked with two clients. Both players spawned through `freeroam`, respawned after death and spawned again after the resource restarted. Coordinate and entity blips from `rust_client` appeared and were removed. A resource using npm packages through `import` answered both joins. `fogtest` passed all stages.

### Beta 7 live checks

Two FiveM Legacy 3889 clients completed both commands on a loopback Rust release build in each slot mode. The nine stationary chase stages matched the table above. Across both modes, all 16 measured reentries started at alpha 255 on the first eligible sample. The moving checks counted frames separately on each observer.

| Slot mode | Corner frames | Runway frames per observer | Missing frames |
| --- | ---: | --- | ---: |
| Fixed | 250 | 340 and 246 | 0 |
| Big with extended IDs | 253 | 323 and 240 | 0 |

The original glass site has a curtain texture. A separate visual check used the Strawberry supermarket window at X = 25.7, Y = −1351.5 and −1347.5, Z = 29.49. With both cameras 0.65 m above their players and aimed at each other, each client saw the remote character through the window and reported the ped and object in all ten samples. The static export cannot account for every visual obstruction.

For a separate driving run, start [local_onesync](../tests/fixtures/local_onesync) and pass `-VerifyDriving` to the pair tool. On fixed slots, both players used vehicle 2, the second player took over, and the target client reported damage to vehicle 66. A later reconnect put players 6 and 7 behind cover at the default spawn. Moving them into the open restored mutual visibility and the clothing probe passed. Both clients later stopped responding during a separate diagnostic. The cause was not established.

### Earlier observations

Before the cache change, two FiveM Legacy 3889 clients passed all six stages in both directions in OneSync big mode and fixed-slot mode. Each client sampled the remote player ped and network object ten times per stage, starting 3.5 seconds after each move. The first fixed-slot connection timed out loading the spawn model. The fixed-slot run was repeated after reconnection with both spawns and mutual player observations confirmed. These are presence checks, independent of how the game renders the surface. The optimized build was tested from the command line with simulated peers.

| Stage | Player positions | Ped and object present per client |
| --- | --- | --- |
| Open | (195, −934, 31) and (203, −934, 31) | 10/10 |
| Concrete | (301, −980, 36.8) and (308, −980, 36.8) | 0/10 |
| Filter off | Same concrete wall | 10/10 |
| Filter back on | Same concrete wall | 0/10 |
| Glass | (306, −961, 36.8) and (306, −966, 36.8) | 10/10 |
| Return | Original open positions | 10/10 |

A separate intersection check on the exported geometry traced the first player's eye to the second player's torso at each pair of coordinates. It found two concrete triangles (material 1, flags 0), two glass triangles (material 113, flags 4) and no intersections at the open positions.

The Beta 6 retest used two fresh FiveM Legacy 3889 pairs in big mode, one against the standalone Rust build and one against the packaged Windows executable. Both runs reached `FOG|done` with the counts above. The rendered gameplay cameras at the glass were approximately (305.60, −955.14, 37.41) and (306.40, −971.86, 37.41). Each client detected the other ped and network object in all ten samples per run. These results cover the measured sightlines. They do not establish visibility from arbitrary positions above the window.

After Beta 6, two Legacy 3889 clients completed the six stages twice on the same pair with the automobile corner and appearance changes. For an alpha trace, record changes to `GetEntityAlpha(GetPlayerPed(player))` every frame for active remote players. The glass transition on the earlier build took about 300 ms from the first partial value to 255. In the two final runs one client reported 16 ms both times, and the other reported no partial values for those transitions. These are native samples, not display timings. The raw and packed collision tests use a 1.2 m wide obstruction to distinguish a visible car end from a fully covered center and verify that a corner beyond a solid wall cannot expose the car.
