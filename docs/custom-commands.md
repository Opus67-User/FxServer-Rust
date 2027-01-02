# Custom commands and settings

Commands and settings that FxServer-Rust adds. The original FXServer does not have them.

## server.cfg

```cfg
set onesync on
set sv_enableFogOfWar true

add_ace group.admin bypassFOW allow

add_unsafe_csharp_permission vMenu.Enhanced
ensure vMenu.Enhanced
```

| Command | What it does | Default |
| --- | --- | --- |
| `set sv_enableFogOfWar true` | Turns on [Fog of War](fog-of-war.md). Needs OneSync. The first start downloads the map files, then restart once. | `false` |
| `set sv_fogOfWarPadding 1.2` | How far behind a corner, in meters, Fog of War already shows a player. A higher value shows players earlier when they step out, but also shows more to a cheater. `0` turns the margin off. Can be changed while the server runs. | `1.2`, from `0` to `5` |
| `set sv_shotCheck true` | Reports hits through solid walls in the console and with the server event `playerShotThroughWall`. Needs OneSync and the map files of Fog of War. [Details](shot-check.md). | `false` |
| `set sv_mapNatives true` | Loads the map files of Fog of War for [`HasLineOfSight`](#players-walls-and-ground) and `GetGroundZ`, also when Fog of War is off. Needs OneSync. A missing file is downloaded at the start, then restart once. | `false` |
| `set sv_randomWhTest true` | Tests random players for seeing through walls with a [decoy player](decoy.md#test-random-players) and turns its learning on. Needs OneSync `on` and Fog of War. Can be changed while the server runs. | `false` |
| `set sv_decoyLearning true` | The [decoy player](decoy.md#how-it-moves) learns from the movement of all players on foot all the time, not only during a test. Needs OneSync `on` and Fog of War. Can be changed while the server runs. | `false` |
| `set sv_syncThreads 4` | The most processor cores that prepare player updates. A small server uses one, more join only when the work needs them. Can be changed while the server runs. | `4`, at most the number of cores |
| `set sv_monitorEditWarning false` | Hides the warning that the [bundled txAdmin files](txadmin.md#edit-the-bundled-txadmin) were edited. | `true` |
| `set sv_performancePage true` | Turns on the [performance page](performance.md) at start and prints its secret link. | `false` |
| `set sv_remoteRcon true` | Lets other computers use RCON with `rcon_password`, as on FXServer. The password is sent unencrypted, so use a long one and a firewall rule. Without it only programs on the same computer can. Can be changed while the server runs. | `false` |
| `set sv_updateNotice false` | Hides the message at every start that a newer FxServer-Rust is out. The server asks GitHub in the background and never updates itself. | `true` |
| `set sv_websitePing false` | Stops the [ping](website-ping.md) that sends the join code of a publicly listed server to the FxServer-Rust website once a minute. Can be changed while the server runs. | `true` |
| `add_ace group.admin bypassFOW allow` | The group sees players through cover. | Nobody |
| `add_unsafe_csharp_permission RESOURCE` | Lets a [C# resource](csharp.md) run. | Not allowed |

### Block things

Nothing is blocked by default. All four can be changed while the server runs.

```cfg
set sv_allowExplosions false
set sv_allowParticles false
set sv_blockedWeapons "weapon_rpg, weapon_grenadelauncher"
set sv_blockedModels "rhino, hydra"
```

| Setting | What it blocks |
| --- | --- |
| `sv_allowExplosions false` | Explosions that a player sends to the others, also when a car blows up. |
| `sv_allowParticles false` | Particle effects that a player sends to the others. Looped effects can still arrive, because the game sends them in another way. |
| `sv_blockedWeapons "NAMES"` | Hits, projectiles and fire of these weapons, and giving them to another player. Explosions are blocked while the player holds such a weapon and for 30 seconds after a blocked projectile. |
| `sv_blockedModels "NAMES"` | Vehicles, peds and objects with these models when a client creates them. They are removed at once. Player models are not checked. |

- Separate names with commas or spaces. Hashes such as `0xB1CA77B1` work too.
- Blocked things do not reach scripts either, so `explosionEvent`, `ptFxEvent`, `weaponDamageEvent` and `entityCreating` do not run for them.
- The player who did it still sees it on their own screen. Nobody is kicked and nothing is printed.
- `sv_blockedModels` also stops client scripts, such as a garage that spawns the vehicle on the client. Vehicles from server scripts are allowed.

> C# code has full access to the computer. Allow only resources you trust.

Put `add_unsafe_csharp_permission` in `server.cfg`. It cannot be added from the console of a running server.

## Console

| Command | What it does |
| --- | --- |
| `set sv_enableFogOfWar false` | Turns Fog of War off while the server runs. `true` turns it back on if the server started with it. |
| `set sv_shotCheck false` | Turns the [shot check](shot-check.md) off while the server runs. `true` turns it on if the map files were loaded at the start. |
| `remove_ace group.admin bypassFOW allow` | Takes the right away at once. |
| `rustperf` | Lists the players, their ping and the Lua memory of every resource. |
| `rustperf on` | Also shows every 5 seconds how much CPU time each Lua resource used and its longest tick. `rustperf off` stops it. |
| `rustperf page` | Turns on the [performance page](performance.md) and prints its secret link. `rustperf page off` stops it. Only from the server console. |

## Server natives

| Native | What it does |
| --- | --- |
| `SetCanSeePlayer(player, visible, bypassFOW)` | Hides a player from everyone, or lets that player see through cover. [Details](fog-of-war.md#control-who-is-visible). |
| `SetPlayerDecoy(player, duration, x, y, z, hideWhenSeen, ai, control)` | Shows `player` a made-up [decoy player](decoy.md#test-one-player) that nobody else gets, to test whether they see through walls. It starts at the given place, or the server picks places. You choose whether it goes away when seen and moves by itself, and can [control it with a function](decoy.md#control-the-decoy). `duration` is in milliseconds, `0` stops it. Needs OneSync `on` and Fog of War. |
| `GetPlayersInRadius(x, y, z, radius)` | List of the players within `radius` meters, the nearest first. [Details](#players-walls-and-ground). |
| `GetPlayersInBucket(bucket)` | List of the players in a routing bucket. |
| `TriggerClientEventInRadius(event, x, y, z, radius, ...)` | Sends an event only to the players within `radius` meters. Returns how many got it. |
| `HasLineOfSight(x1, y1, z1, x2, y2, z2)` | True when no wall is between two points. Needs `sv_mapNatives`, Fog of War or the shot check. |
| `GetGroundZ(x, y, z)` | Height of the first surface below the point, or `nil` when there is none. Needs the same settings. |

### Players, walls and ground

```lua
local coords = GetEntityCoords(GetPlayerPed(source))

for _, player in ipairs(GetPlayersInRadius(coords, 20.0)) do
    print(GetPlayerName(player))
end

TriggerClientEventInRadius('alarm:start', coords, 50.0, 'bank')

if HasLineOfSight(coords, vector3(150.0, -1040.0, 29.4)) then
    print('The player can see the counter')
end

local ground = GetGroundZ(195.0, -934.0, 1000.0)
if ground then
    SetEntityCoords(GetPlayerPed(source), 195.0, -934.0, ground, false, false, false, false)
end
```

- In Lua a `vector3` can stand in for three numbers. In JavaScript write `...coords`.
- A player in a vehicle counts at the place of the vehicle. Players without a ped and, without OneSync, all players are left out.
- Routing buckets are not checked. If a place exists in several buckets, compare `GetPlayerRoutingBucket(player)` or use `GetPlayersInBucket`, and send with `TriggerClientEvent`.
- `HasLineOfSight` uses the walls of the game, its props and the maps of started resources, with the same [limits](fog-of-war.md#coverage-and-limits) as Fog of War. Glass and fences let the view through. Doors, vehicles and players never block it.
- The points count exactly as given. A ped has its coordinates at the hip, so add about `0.6` to `z` for the eyes.
- `GetGroundZ` finds roofs, bridges and props too. From a high `z`, such as `1000.0`, it returns the topmost surface.
- **Inside the buildings of the game `GetGroundZ` finds no floor**, because the map files only have their walls. It then returns `nil` or something below the building. Floors of maps in started resources are found. Water does not count.

## Server events

| Event | What it does |
| --- | --- |
| `playerShotThroughWall` | Arguments `attacker`, `victim`, `{weapon, distance, count}`. Runs when the [shot check](shot-check.md) reports a hit. |
| `playerShotDecoy` | Arguments `player`, `{hit, distance, random}`. Runs at once when a player shoots at a hidden [decoy](decoy.md#read-the-result). |
| `playerDecoyResult` | Arguments `player`, `{rounds, looked, prefired, controlRounds, controlLooked, controlPrefired, shots, suspicious, random, finished}`. Runs when a [decoy test](decoy.md#read-the-result) ends. |

## Starting FXServer.exe

| Command | What it does |
| --- | --- |
| `FXServer.exe --network-setup` | Asks again for Local or Online mode, then exits. |
| `FXServer.exe --escrow` | Starts without txAdmin, with [protected resources](asset-escrow.md) and the [Cfx Portal profile](guide.md#server-name-and-logo). |
| `FXServer.exe --setup` | Only creates the starter files. |
| `FXServer.exe --txadmin-cfx` | Runs txAdmin in the original Cfx host. |
| `FXServer.exe --install-wmic` | Installs the Windows tool txAdmin uses for process statistics. |
| `FXServer.exe --pack-fog-of-war INPUT OUTPUT` | Packs a [custom Fog of War map](fog-of-war.md#build-a-custom-collision-file). |

## server.toml

Optional. Most servers never need to change these.

| Setting | What it does |
| --- | --- |
| `escrow_lua_resources = ["tuff-hud"]` | Lists the protected resources whose [server scripts](asset-escrow.md#server-scripts) may run. |
| `[node_versions]` | Picks the [Node.js](guide.md#script-runtimes) executable for a `node_version` in a manifest. |
| `[watchdog]` | `warn_after_ms` (45000) warns about a frozen server, `shutdown_after_ms` (300000) stops it. Set the second to `0` to never stop it. |

## Environment variables

| Variable | What it does |
| --- | --- |
| `FXSERVER_STARTUP_PROFILE=1` | Shows how long each startup step takes. |
| `FXSERVER_OXMYSQL_URL` | [Database](local-mysql.md) connection. Used before `mysql_connection_string`. |

## Not custom

These work here and are also original FXServer commands and settings: `add_unsafe_worker_permission`, `add_unsafe_child_process_permission`, `add_filesystem_permission` and the `onesync_` commands. See [Node.js permissions](guide.md#nodejs-verification).

| Command or setting | What it does | Default |
| --- | --- | --- |
| `con_addChannelFilter "script:NAME" noprint` | Hides a console channel. `*` matches any text. `noprint` still passes the text to scripts, `drop` does not. | |
| `con_removeChannelFilter "script:NAME" noprint` | Shows the channel again. Needs the same two values. | |
| `con_channelFilters` | Lists the filters. | |
| `force_enet_disconnect ID` | Closes the network connection of a player, to test a lost connection. | |
| `set mumble_maxClientsPerIP 32` | The most voice connections from one address. | `32` |
| `set mumble_allowExternalConnections true` | Lets a normal Mumble program join the voice server. | `false` |
| `set mumble_adminPass "PASSWORD"` | A Mumble program that sends this password as an access token can move, mute, kick and ban voice users. Put it in a private CFG. | Off |
| `set mumble_logLevel 2` | Logs the voice server: `1` warnings, `2` connections, `3` details. | `0` |
| `set onesync_logFile "onesync.log"` | Writes OneSync events to this file in the server data folder. It grows fast. | Off |
| `set sv_debugLatentEventAcks true` | Logs players who send too many wrong acknowledgements for latent events. | `false` |
