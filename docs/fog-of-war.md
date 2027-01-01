# OneSync fog of war

Hides a remote player and their occupied vehicle from an observer who only has solid geometry between them. Optional, for GTA V Legacy. It needs OneSync and a collision file on the server.

```cfg
set onesync on
set sv_enableFogOfWar true
```

## Set up the collision file

| File | Purpose |
| --- | --- |
| `fog-of-war.bin` | Map collision. Required. |
| `fog-of-war-props.bin` | Game props, the walls of the game's own interiors and walls the collision files of the game leave open. Without it players stay visible behind them. |

Put them in the server data folder (the txAdmin profile data folder, or the TOML file's folder).

- A missing file is downloaded from the [Fog of War release](https://github.com/Opus67-User/FxServer-Rust/releases/tag/fog-of-war), checked by size and SHA-256. The server stays up without the filter, and the convar is reset to false. **Restart once** to activate.
- Downloaded maps are recorded in `fog-of-war.bin.sha256`. A new version is saved as `.update` and applied at the next start.
- Maps you built or installed yourself are never updated.
- A corrupt or unreadable file disables the filter. Repair or replace it.
- For offline use, install both files before starting. If a download fails, check GitHub access, disk space and write permission.

The [shot check](shot-check.md) and [`HasLineOfSight` and `GetGroundZ`](custom-commands.md#players-walls-and-ground) use the same files.

**Publishing a new map:** replace the files in that one release. Beta 41 and older leave out the script-loaded interiors in the current props file.

```sh
gh release upload fog-of-war fog-of-war.bin fog-of-war-props.bin --clobber
```

## Switch it on and off

A working Fog of War prints nothing on the server. Only problems, downloads and skipped files are shown.

The FiveM client writes `rust_client` in its own F8 log, as it does for every resource. The server cannot turn that off.

After a start with the filter enabled, type `set sv_enableFogOfWar false` or `true` in the console. To load a new file, restart. With a TOML profile you can set `sv_enableFogOfWar = "true"` under `[convars]`.

## Change the margin at corners

`set sv_fogOfWarPadding 1.2` in `server.cfg` or the console sets how far behind a corner, in meters, a player on foot is already shown. It takes `0` to `5` and works at once.

- Players appear too late when they step out: raise it, for example to `2`.
- Cheaters see too much at corners: lower it, for example to `0.6`. `0` turns the margin off. The [prediction](#how-visibility-works) stays on.

## Let admins see through cover

```cfg
add_ace group.admin bypassFOW allow
```

This affects only what the admin sees. Buckets, streaming distance and slot limits still apply. Revoke live with `remove_ace group.admin bypassFOW allow`.

If an admin still cannot see through cover, compare `GetPlayerIdentifiers(source)` with the `add_principal identifier...` line. In Local mode (`sv_lan true`) players only have an `ip:` identifier, so a `license:` or `fivem:` principal never matches. `IsPlayerAceAllowed(source, 'bypassFOW')` shows the result.

## Control who is visible

```lua
SetCanSeePlayer(serverId, visible, bypassFOW)
```

- `visible = true`: normal. Fog of War, buckets and distance decide who sees the player.
- `visible = false`: nobody sees the player, not even someone with `bypassFOW`. The player still sees the others. This also works with Fog of War turned off.
- `bypassFOW = true`: Fog of War does not apply to what this player sees. Hidden players stay hidden.
- `bypassFOW = false` or left out: only the `bypassFOW` permission above counts.

Each call sets both values, and they end when the player leaves. A vehicle disappears with the hidden player unless a visible player sits in it or its network owner is someone else. Voice is not hidden. Bullet hits, explosions and fire from the hidden player still reach others, and the hidden player can still ask to use a vehicle that someone else owns. Other game events, such as sounds, do not arrive. With Fog of War the same applies to a player behind cover.

The game ignores a bullet hit when the ped of the attacker is missing on the victim's client. The server therefore sends such a hit to `rust_client`, which takes the armour and health. The victim's game does not know the attacker then, so `GetPedSourceOfDeath` names nobody. `weaponDamageEvent` still has the attacker and can be cancelled as usual.

Hits on a vehicle or a ped that the victim's client controls are lost in the same way, so `rust_client` applies them too. The body of a vehicle loses the damage times `fWeaponDamageMult`, half of that with a player at the wheel, the engine only within 0.8 m of the hit, and a hit tyre bursts. Windows do not break and nothing is dented. Explosions and fire need no conversion.

Server only. It works in Lua and JavaScript, and by hash `0x933EEA4F`.

## Resource maps and interiors

Custom maps in started resources block sight too. They load in the background at start and when resources change.

| Content | Behaviour |
| --- | --- |
| `.ybn` | World position. Interiors follow the MLO in the `.ymap`; name the `.ybn` after the MLO archetype. A `!`, `hi@` or `ma@` in front is fine. |
| Game props in an active `.ymap` or MLO | Use `fog-of-war-props.bin`. |
| `.ydr` with embedded collision | Needs a `.ytyp` declaration and an active placement. Door physics models stay transparent. |
| Replaced game `.ymap` or interior `.ybn` | Only the resource's walls and props count. With a replaced `.ytyp` alone, the game's walls stay and its props go. |
| `.ybn` of an interior without a `.ymap` in the resource | Placed where the game places that interior, for example the heist yacht. |
| `.ymap` that places a game interior | The game's walls are added there. |
| Script-loaded `.ymap` | The walls of its interiors always block sight, at every place they can appear. Its props are skipped. The server cannot see whether the script has loaded it. |

Up to 20 million triangles. The console lists files that could not be used.

- **Escrowed maps:** readable `.ybn`, `.ymap` and `.ytyp` work. Protected files are never decrypted. If a wall exists only inside a protected `.ydr`, ask the creator for a world-space `.ybn` and put it in `fog-of-war-maps` in the server data folder.
- **Maps that open buildings:** resource maps only add walls. To remove a game wall, rebuild the base file with `-YbnDirectory`.

### Game props

- Only solid surfaces block sight. Fence gaps, chain link, leaves and glass stay open.
- Models under 0.5 m high or 0.4 m wide are skipped. A prop must cover the whole player to hide them.
- A pushed or broken prop stops blocking. A modified client could forge this for movable props only.
- Props hidden by scripts still block. Props spawned by scripts do not.
- The walls of the game's own interiors are in the same file, also of those that a script loads, such as yachts, offices, garages and bunkers.
- The server needs about 20 MB for all props and interior walls. It reads a shape from the file when a line of sight first reaches it and keeps the last used ones, up to about 20 MB more on a normal server. Do not overwrite the file while the server runs.
- Some script-loaded interiors share one place, such as the styles of an office or apartment. Only the walls that every style has block sight there. If a resource replaces one of these styles, no interior walls block at that place.
- A `.ybn` of an interior that no `.ymap` places, or that no map file mentions, is left out without a message, because the game cannot show it either. If a protected map may place it, put an open `.ybn` with world positions in `fog-of-war-maps`.
- If a custom map puts its own interior where a script could load one of the game, such as a hospital or a car dealer, the walls of the game's interior are left out there.
- Painted windows and similar surfaces are solid to the eye but glass in the game's collision. They block sight where the game draws them opaque.

## Build a custom collision file

You need a local GTA V Legacy install and a trusted [CodeWalker](https://github.com/dexyfex/CodeWalker). Run from the repository root:

```powershell
cargo build --release --locked --bin fxserver-rust
powershell.exe -NoProfile -File tools/onesync/build_fog_of_war.ps1 -CodeWalker 'C:\Tools\CodeWalker' -Game 'D:\Games\GTAV' -ServerRoot 'D:\Server\server-data' -ServerExe '.\target\release\fxserver-rust.exe'
```

| Option | Use |
| --- | --- |
| `-ServerExe` | Pack the map. Without it the file stays raw and large. |
| `-PropsOnly` | Rebuild only the props file. |
| `-YbnDirectory` | Flat folder of unpacked world-space `.ybn` files. Same names replace game files. Omit `-Game` to use only this folder. |

- The builder replaces `fog-of-war.bin` after a successful export. Allow about 7 GB of temporary disk space.
- Match the clients' map version and rebuild after map changes. Keep the file out of resources, file mirrors and Git.

Pack or re-sort an existing file (no game export needed, about 3 GB temporary space, never overwrites):

```powershell
.\target\release\fxserver-rust.exe --pack-fog-of-war 'D:\Maps\old\fog-of-war.bin' 'D:\Maps\compact\fog-of-war.bin'
```

## How visibility works

- It runs after the routing bucket and distance checks.
- The client script reports its camera offset and vehicle. The server limits it (see [forged client data](#forged-client-data)) and rejects cameras behind walls. A camera that is farther away counts at the point where its line from the player leaves the limit. Reports expire after 600 ms.
- Without a valid report, a OneSync camera position is used, else a point 0.65 m above the player.
- Five points on the target body are tested, plus four extra points around occupied cars.
- On foot, a player who stands up to about 1.2 m behind a corner is already shown. The margin is 0.4 m larger for a player who is on screen. `sv_fogOfWarPadding` changes it, see [Change the margin at corners](#change-the-margin-at-corners).
- The server predicts where the observer and the target will be in 350 ms plus their own ping, at most 600 ms. If they would see each other there, the target is sent early. This works on foot and in vehicles.
- A player on foot who starts to move counts as sprinting for the first 300 ms, so a fast peek is predicted from the first position that changes.
- If a wall is in the way, the prediction follows it up to 60 degrees to the side, for example at a door frame.
- When the camera turns, the server also predicts where it will be in 250 ms plus ping, at most a quarter turn ahead. So a player also appears in time when the observer only looks around a corner.
- A prediction never goes through a wall. Teleports and jumps faster than 150 m/s are not predicted.
- A target that goes behind cover stays for up to 600 ms, so it does not blink at a corner. A teleport ends this at once.
- Hidden players are not sent. A returning player is created again in the next server tick, like on the original server. The collision map never leaves the server.

## Forged client data

Hooked natives, a changed `rust_client` or edited packets can send any value. The server therefore checks everything that moves the viewpoint. Nothing on the client has to be trusted for this.

| Forged value | What the server does |
| --- | --- |
| Camera position | On foot at most 6.5 m away and 6 m up. In a car or on a bike 14 m and 13 m, in one of the [97 large game vehicles](../src/server/onesync/replication/large_vehicles.txt) such as a bus or truck 30 m and 28 m. In a helicopter 36 m and 32 m, in a plane 75 m and 66 m, in other vehicles 24 m and 22 m. A camera outside this is moved along its line to the player until it is inside, so a forged one gains nothing beyond the limit. If a wall is in between, the player's own eyes count. The limits are a little above the farthest camera measured in the game. Large add-on vehicles count as cars. |
| Seat in a vehicle | Counts only for a vehicle that the server has already sent to this client or that the client owns. A hidden car with its driver cannot be claimed. |
| Position | After a jump the player sees no new players for 350 ms. A jump is faster than 40 m/s on foot or 150 m/s in a vehicle, or a step over 3 m (10 m in a vehicle) through a wall. A position that switches back and forth reveals nobody. |
| Speed and ping | The prediction counts at most 12 m/s on foot, 75 m/s in a vehicle and 600 ms, and never goes through a wall. |

A real teleport by a script causes the same 350 ms wait. Players who were already visible stay for up to 600 ms.

What the server cannot decide:

- A cheater who really teleports and stays there sees the players at the new place. Other players see the cheater there too. An anti-cheat has to catch this.
- The camera can turn around the player, so a cheater can combine all the views that a normal player could get by moving the mouse.

## Coverage and limits

> Fog of War is not complete anti-cheat.

- Connected-player lists, voice, global state, other objects, blips and script messages can still reveal positions. Do not broadcast hidden positions from scripts.
- Doors, script-hidden or spawned props, script-loaded interiors that are not loaded (such as a yacht at sea), broken objects and visual-only surfaces can differ from the map.
- All routing buckets share one geometry. Crouching players and long vehicles can be misjudged.
- With a camera beyond the limit, for example behind a large plane, a player who is only visible from the real camera position can still be missing.
- The view of a free, spectator or cinematic camera cannot be told apart from a forged one. A script that needs it calls `SetCanSeePlayer(serverId, true, true)` for that player and `SetCanSeePlayer(serverId, true)` afterwards.
- Fast camera changes lead replication by the sampling interval plus latency.
- The prediction and the 600 ms after cover are visible to a cheater too. Players who stand still away from corners stay hidden.
- A player who suddenly changes direction right at a corner can still appear late.
- Transparent glass, chain link, grilles and unknown materials let sight through. Opaque glass blocks it.

## File format

Numbers are little-endian. Both map formats take 1 to 100 million triangles.

| Magic | Contents |
| --- | --- |
| `FXLOS001` | Raw: count, then 40 bytes per triangle (material, zero, flags, nine floats). |
| `FXLOS002` | Packed: counts, CRC32, then bounded LZ4 blocks of up to 512 triangles. |
| `FXPROPS1` | Props: index sizes, SHA-256, Deflate index and shape blocks. |

A block that fails to read or decode hides the affected player and is retried. Use a trusted file on fast local storage.

## Verification

```sh
cargo test --locked --bin fxserver-rust fog_of_war
cargo test --locked --bin fxserver-rust replication::collision
python -B tools/verification/check_server_setup.py server-data --fog-of-war
```

On the real map, a server tick with Fog of War took this long (median, December 31, 2026, i7-13700H, simulated players, other programs were open). `sv_syncThreads` sets the number of cores, every number shows exactly the same players:

| Players | 1 core | 2 cores | 4 cores |
| --- | ---: | ---: | ---: |
| 32 sprinting | 1.7 ms | 1.5 ms | 1.5 ms |
| 128 standing | 1.1 ms | 0.9 ms | 0.9 ms |
| 128 sprinting | 5.7 ms | 3.0 ms | 1.9 ms |
| 256 standing | 26.9 ms | 14.7 ms | 8.6 ms |
| 256 sprinting | 34.3 ms | 16.0 ms | 9.5 ms |

How often a player came into view before the server had sent them, in simulated scenes with 80 ms ping (AMD Ryzen 5 5500, December 31, 2026):

| Case | Before | Now |
| --- | ---: | ---: |
| 32 players sprinting around, sent less than 100 ms early | 5.9% | 1.2% |
| 128 players sprinting around, sent less than 100 ms early | 5.4% | 1.7% |
| Steps out of cover again and again, late | 14% | 6% |
| The same, more than 100 ms late | 6.8% | 0.3% |
| The observer only turns the camera, late | 99% | 14% |
| First sprint out of cover from a standstill, late | 11% | 11% |
| The observer sprints out from a standstill, late | 14% | 16% |

"Before" is Beta 45. The numbers do not include the time the game needs to load the player. In return, sprinting players behind cover are sent 27% to 34% of the time instead of 24% to 30%. Standing players stay at 3%. Repeat it with `FX_FOG_ROOT` set to a folder with both map files:

```sh
cargo test --release --locked --bin fxserver-rust players_profile -- --ignored --nocapture
```

### Live client checks

Two FiveM Legacy 3889 clients passed these on loopback with scripted positions. Physics, traffic and high latency may differ. Use a disposable profile with `max_clients = 2`, both map files, and the `live_spawn` and `onesync_fog_live` fixtures from `tests/fixtures`.

| Console command | Checks |
| --- | --- |
| `fogtest` | Open, concrete, glass, filter off and on |
| `fogchase` | Camera height and moving cars |
| `fogprops` | Game, custom map and pushable props |

The run ends with `FOG|done` in the server log. Run `fogprops` before restarting other resources: in one earlier test both clients lost a prop of the fixture after a restart, while the server still used it as cover. The cause is not known.
