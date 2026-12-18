# OneSync fog of war

The Rust server can hide a remote player from an individual observer behind opaque static geometry. This is an optional extension for GTA V Legacy. It requires OneSync and a server-side collision file. Clients use the existing OneSync protocol.

## Set up the collision file

Run the [Windows builder](../tools/onesync/build_fog_of_war.ps1) from the repository root with a local GTA V Legacy installation and a trusted [CodeWalker](https://github.com/dexyfex/CodeWalker) installation. Set `-ServerRoot` to the active server data directory. For an explicit TOML profile use the directory containing the TOML file.

```powershell
powershell.exe -NoProfile -File tools/onesync/build_fog_of_war.ps1 -CodeWalker 'C:\Tools\CodeWalker' -Game 'D:\Games\GTAV' -ServerRoot 'D:\Server\server-data'
```

The builder creates or replaces `fog-of-war.bin` after a successful export. Keep it private, outside resources, HTTP file mirrors and source control. The server only needs this file at runtime. Use the same map version as the clients and rebuild after map changes.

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

Check the startup line for the number of opaque triangles. A missing or malformed collision file stops an enabled startup. A disabled startup skips the file entirely.

After an enabled startup, use `set sv_enableFogOfWar false` and `set sv_enableFogOfWar true` in the server console to switch live. The server keeps the loaded map until shutdown. Enabling without a loaded map reports an error and resets the convar to false. Restart with the setting enabled to load a new file.

## What the observer receives

The filter runs after routing bucket and distance checks. It waits for the observer and target positions. It casts segments from 0.65 m above the synchronized observer focus to five samples near the remote player's head, torso, shoulders and feet. A clear path to any sample keeps the player in scope. Turning away alone does not remove a player. Free-camera orientation does not grant sight through a wall.

For a fully covered player the server withholds the player clone and its updates. A client that previously saw the player receives a scope removal. The normal removal acknowledgements and retries still apply. Returning to scope sends a fresh create. Big mode also releases and reassigns the local slot and emits the usual scope events. Player and ped state bag delivery, routed game events and the built-in pistol impact relay follow scope.

The server retains the player, their position and ownership. Connected-player lists, voice, global state, independently streamed vehicles and objects, custom blips, resource messages and script RPCs can still reveal information. A client can retain earlier data. Avoid broadcasting hidden positions from scripts. This feature alone cannot prevent every form of tracking.

## Coverage and limits

- The [exporter](../tools/onesync/CollisionExport.cs) uses CodeWalker's [exterior bounds store](https://github.com/dexyfex/CodeWalker/blob/89e335c194a262cca43874a2ebbead6e1c7835f2/CodeWalker.Core/World/Space.cs) layers 0 and 1. It converts triangle and box polygons into world-space triangles and excludes collision groups restricted to other uses. The builder reports unsupported primitives.
- The [reader](../src/server/onesync/replication/collision.rs) honors [`FLAG_SEE_THROUGH`](https://github.com/dexyfex/CodeWalker/blob/89e335c194a262cca43874a2ebbead6e1c7835f2/CodeWalker.Core/GameFiles/Resources/Bounds.cs) and filters by [collision material](https://github.com/Sollumz/Sollumz/blob/main/ybn/collision_materials.py). Transparent glass, bulletproof glass, clear plastic, chain link, grilles and unknown materials let sight through. Opaque glass blocks sight. A shoot-through flag alone does not make a surface transparent.
- Each record contains a material byte, a zero byte, little-endian 16-bit flags and nine little-endian floats for the three vertices. The file starts with `FXLOS001` and a little-endian 32-bit triangle count. The loader accepts up to 100 million records and builds a bounding volume hierarchy before accepting connections.
- Coverage follows the exported collision surfaces. Dynamic doors, moving props, placed interiors, script-controlled map variants, broken objects and visual-only surfaces can disagree with the snapshot. All routing buckets use the same geometry. Body samples approximate a standing player and can disagree with crouching, vehicle seats or third-person cameras. Uncovered areas have no additional occlusion.

## Verification

Run `cargo test --locked --bin fxserver-rust fog_of_war` for configuration, file validation, partial cover, transparent surfaces, per-observer scope, clone packets, state bags, events and removal acknowledgements. The packet tests use scripted peers with automatic resend both off and on.

For the live test use a disposable loopback profile with the built-in Legion Square spawn, the game export above and [onesync_fog_live](../tests/fixtures/onesync_fog_live) as a started resource. Join two FiveM Legacy 3889 clients. After both can see each other, run `fogtest` in the server console. The fixture temporarily freezes and moves both players and switches the convar. Check both client logs and the server's `FOG|done` marker.

On Windows with CodeWalker build `89e335c`, the full game export processed 9,374 exterior YBN files, produced 82,471,104 triangles and skipped 205,482 unsupported primitives. The file used 3,298,844,172 bytes. The release server indexed 77,660,986 opaque triangles. Allow several GiB of RAM and startup time for this snapshot. The first local run took about 32 seconds from process launch to the listener and used about 3.6 GiB of working memory. A second launch during concurrent compilation took about 91 seconds. Large moving populations and packet loss remain unmeasured.

The loose-file export of 12 YBN files produced 89,253 triangles and skipped 195 unsupported primitives. Windows PowerShell and PowerShell 7 produced byte-identical exports. Separate loopback starts verified the TOML and command-line settings, a disabled start, and rejection of an enabled start with a missing file or with OneSync off.

Two FiveM Legacy 3889 clients passed all six stages in both directions in OneSync big mode and fixed-slot mode. Each client sampled the remote player ped and network object ten times per stage, starting 3.5 seconds after each move. The first fixed-slot connection timed out loading the spawn model. The fixed-slot run was repeated after reconnection with both spawns and mutual player observations confirmed. These are presence checks, independent of how the game renders the surface.

| Stage | Player positions | Ped and object present per client |
| --- | --- | --- |
| Open | (195, −934, 31) and (203, −934, 31) | 10/10 |
| Concrete | (301, −980, 36.8) and (308, −980, 36.8) | 0/10 |
| Filter off | Same concrete wall | 10/10 |
| Filter back on | Same concrete wall | 0/10 |
| Glass | (306, −961, 36.8) and (306, −966, 36.8) | 10/10 |
| Return | Original open positions | 10/10 |

A separate intersection check on the exported geometry traced the first player's eye to the second player's torso at each pair of coordinates. It found two concrete triangles (material 1, flags 0), two glass triangles (material 113, flags 4) and no intersections at the open positions.
