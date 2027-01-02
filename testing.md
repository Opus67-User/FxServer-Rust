# FiveM client testing

These checks need a FiveM client. Compare stock **38790** (38781 for older captures) with this server, same resources and settings, GTA V Legacy **3889**.

Use fresh logs, one test resource at a time (fixtures are in `tests/fixtures`), and two signed accounts for permission checks. Join A, wait for spawn, then join B. Remove keys and identifiers from saved logs.

Restart the clients after about ten joins. Later they stop with `CHandlingObject Pool Full`.

## Passed with two clients

December 31, 2026, build 3889, both clients on the server's computer:

| Fixture | Result |
| --- | --- |
| `onesync-state-bags`, `onesync_handoff_live`, `onesync_orphan_live` (empty and occupied), `onesync_population_live`, `onesync_rpc_focus`, `onesync_network_events` | Same lines as recorded |
| `onesync_culling_live`, `onesync_bag_scope` | Same lines as recorded. They need `local_onesync_big = false`, and the second client joins `onesync_bag_scope` after `OBS\|primary` |
| `onesync_blip_cycles` | Differs on purpose, `RemoveBlip` removes the blip |
| `onesync_live_regressions` | Kills, armour, blips, a reconnect and state bags without a timeout |
| `onesync_fog_live` | `fogprops`, `fogtest` and `fogchase` end with `FOG\|done`. `fogprops` needs `sv_fogOfWarPadding 0`, its cabin is narrower than the margin |
| `onesync_voice_transport`, `raw_event_wire` | Both clients in the channel, the bytes arrive unchanged in JavaScript |
| Latent events | 2,000 at once, all delivered |
| Coming back, 1 player in and out of range and of cover | 50 of 50 returns within 71 ms, nobody vanished again, clothes and weapon right in the first frame |
| Hidden driver | Enters and drives the car of another player who does not see them |
| Shots | Damage, armour and `IsPedShooting` on both screens, also from behind cover with Fog of War |
| ESX 1.16.3 with its add-ons, QBCore 1.3.0, Qbox 1.25.0 with ox_inventory, all on oxmysql 2.15.0 and MariaDB 13.1 | Create a character, move money and items, leave, come back: everything is kept. A test build gave the players a license identifier |
| Clothing pack of 1.1 GB | Join after a cancelled download 61 s, `restart` seen by both clients after 1.5 s, slowest server answer meanwhile 23 ms |
| Entity lockdown `strict`, `relaxed`, `inactive` | Client entities refused or allowed, server entities on both clients |
| Mission train | Both clients within 5 cm while it moves, gone on both after deletion |
| Disconnect | `playerDropped` reports the last position, orphan modes work for cars and peds |
| 100 ms ping, 10 ms jitter, 2% packet loss | Hidden driver and shots as without it |

January 1, 2027, build 3889, after the speed work on top of Beta 54:

| Check | Result |
| --- | --- |
| Positions, health, heading, clothes, weapon, voice connection, state bags, latent events, JavaScript events and exports, routing buckets | Same on the server and on both clients |
| Server vehicle with plate and colours, driven by A, then by B | Both clients within 5 cm of each other |
| `SetPedIntoVehicle` in the same moment in which the last driver leaves | Can fail, because the other client still sees the seat as taken: 11 of 20 with Beta 54, 3 of 20 now. Never after a wait of 1.5 s |

January 2, 2027, build 3889, a decoy in plain sight of B, controlled by a function:

| Check | Result |
| --- | --- |
| Animation with and without duration, twice in a row, and over the upper body while walking | `IsEntityPlayingAnim` on B |
| Scenario with its prop, hands up, cower, jump, stealth, reload | Seen by the matching natives on B |
| Weapons, aiming up and down, shooting | Weapon and gun direction right, `IsPedShooting` on B, B loses no health |
| Model, clothes, hat, look of another player | Same values on B |
| `walkTo`, `runTo`, `setCoords` | Arrives within 1.5 m, 3 m and exactly |

## Single-client checks

- [ ] Connection metrics: `player-sync-positions`, temporary and assigned ID values.
- [ ] Ped health and death: `audit_38781_events`, order, attacker and weapon.
- [ ] Long join: a first join with a download of more than two minutes, and a queue script that holds the player for five minutes.
- [ ] Join interruption: cancel a download, rejoin, try an incompatible build.
- [ ] Signed vehicle: `signed_vehicle`, owner edits and delete time.
- [ ] Objects and pickups: rotation, speed and `GetEntityAttachedTo` of a moving and an attached object, compared with the client.
- [ ] Entity lockdown: with `sv_entityLockdown` `no_dummy`, `relaxed` and `strict`, explode a gas pump, open a parachute and break a map object. Destroyed objects stay destroyed.
- [ ] Large resource lists: 256+ client packages, cold and warm cache.
- [ ] Large clothing packs: wear clothes from the pack before and after a `restart` of it. Then replace one file with a different size, join with a second client and wear it.

## Two clients and a late join

- [ ] Player visibility: `SetCanSeePlayer` with `false` and with the bypass, and the `bypassFOW` ACE with a wall between the players, on foot and in a vehicle ([setup](docs/fog-of-war.md)).
- [ ] Fog of War corners: B watches a corner while A sprints, walks and drives around it, then steps back and forth. A must not pop in or blink. Repeat with 100 ms ping, and with A starting to sprint from a standstill behind a door and a corner. Then let A hide for one second and step out again several times, and let B stand still and only turn the camera around a corner. A must appear at once each time, with clothes and weapon.
- [ ] Fog of War interiors: A stands in the hall of Rogers Salvage (-598, -1610, 27), B outside behind the metal wall. B must not receive A, and both must see each other through the two open doorways and inside. Repeat behind the painted windows of the building.
- [ ] Fog of War script-loaded interiors: load an office, an apartment and the heist yacht with an IPL script. A inside must be hidden from B outside, and two players in the same room must always see each other, in every style.
- [ ] Fog of War after a teleport: script teleport, elevator, garage, warp into a vehicle and leaving a vehicle. Others appear within half a second, and nobody blinks when leaving a vehicle.
- [ ] Shot check: `sv_shotCheck true`, Fog of War off, both on foot with a game pistol. Shoot around corners, over low walls, out of cover, through fences, glass, doors and thin walls, and while both run, also with 100 ms ping: no report. Then let a test script move the shooter's bullets through a building: one report before each `weaponDamageEvent` ([details](docs/shot-check.md)). Repeat with a victim who has not moved for a minute.
- [ ] Decoy player ([steps](docs/decoy.md)), with `sv_decoyLearning true`: A walks, turns and stops around a building for a few minutes, then stays 100 m away. B stays on foot on one side of the wall.
  - Never visible: `SetPlayerDecoy(B, 600000)`. B must never see the decoy, also when running around a corner, with 100 ms ping and in first person. Repeat with a place behind the wall, then with one in plain sight: that one must not appear, and the console says so at the end.
  - New places: B goes to a part of the map where nobody has been since the learning file was made. `SetPlayerDecoy(B, 600000)` still shows decoys there, on ground a player can reach.
  - Combat rolls: A aims and rolls in several directions, about ten times. On B, `GetIsTaskActive(ped, 3)` becomes true for the decoy now and then, and the roll looks like a real one: no sliding, no frozen pose after it.
  - Movement: on B, a test script lists `GetActivePlayers()` and draws a marker at each position. The decoy exists in about half of the rounds, dressed, on the ground, walking, turning and stopping like a player, not sliding, falling or going through walls. It disappears after each round without a crash. A and the server's `GetPlayers()` never show it.
  - Control: `self:rollLeft()` and `self:rollRight()` go to the right side.
  - Fake peeks: it walks towards the edge of cover, stops before it and goes back, and never comes into view.
  - Looking and prefire: B aims at the marker in some rounds and shoots at it or at the corner it walks to in others. Both counts rise, and enough such rounds give a suspicious result. Without the script, normal play and shooting must not.
  - Random tests: with `sv_randomWhTest true`, A and B are tested without a command, a player with `bypassFOW` is not. The event runs with `random = true`, and the console stays quiet unless the result is suspicious or the decoy was hit.
- [ ] Routing buckets: stale clones and state bags.
- [ ] Leaving scope: `player-sync-positions`, scope and drop events.
- [ ] Removal and reorder: deleted vehicles stay gone under packet loss.
- [ ] RPC: `onesync_rpc_outcomes`.
- [ ] Voice: near, far, whisper, pma-voice with player IDs above 256.
- [ ] Props: map resource cover after a resource restart ([steps](docs/fog-of-war.md#live-client-checks)).
- [ ] Host vote without OneSync: three players, end the host's process, another player becomes host.
- [ ] Mumble program with `mumble_allowExternalConnections` and `mumble_adminPass`: talk, mute, kick.

## Signed accounts and external services

- [ ] 38790 upgrade: fresh and upgraded profile, `/tx`, restart.
- [ ] [txAdmin](docs/txadmin.md): admin and regular isolation, warnings, scheduled restart.
- [ ] Admission and temporary bans across reconnects.
- [ ] Frameworks with signed accounts: `framework_characters`, and QBCore with qb-inventory and qb-apartments.
- [ ] [vMenu](docs/csharp.md): menu actions.
- [ ] [Escrow](docs/asset-escrow.md) and Tebex with entitled resources and a test store. Include one with protected server scripts and a menu that calls the server.
- [ ] [LAN and listing](docs/txadmin.md#lan-discovery) from a second PC.

## Report

Record commit, build, OneSync mode, steps, stock result, this server's result, and matched, differed or blocked.
