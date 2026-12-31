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
| `onesync_fog_live` | `fogprops`, `fogtest` and `fogchase` end with `FOG\|done` |
| `onesync_voice_transport`, `raw_event_wire` | Both clients in the channel, the bytes arrive unchanged in JavaScript |
| Latent events | 2,000 at once, all delivered |

## Single-client checks

- [ ] Disconnect position: `player-sync-positions`, `playerDropped` reports the last ped position.
- [ ] Connection metrics: `player-sync-positions`, temporary and assigned ID values.
- [ ] Ped health and death: `audit_38781_events`, order, attacker and weapon.
- [ ] Long join: a first join with a download of more than two minutes, and a queue script that holds the player for five minutes.
- [ ] Join interruption: cancel a download, rejoin, try an incompatible build.
- [ ] Signed vehicle: `signed_vehicle`, owner edits and delete time.
- [ ] Objects and pickups: rotation, speed and `GetEntityAttachedTo` of a moving and an attached object, compared with the client.
- [ ] Entity lockdown: with `sv_entityLockdown` `no_dummy`, `relaxed` and `strict`, explode a gas pump, open a parachute and break a map object. Destroyed objects stay destroyed.
- [ ] Large resource lists: 256+ client packages, cold and warm cache.
- [ ] Large clothing packs: join with 1 GB or more of stream files, then run `restart` on the pack in the console while connected. The clothes load, and nobody freezes during the restart. Then replace one file with a different size and join with a second client. It gets the new file.

## Two clients and a late join

- [ ] Shot sync: `IsPedShooting`, bullet impacts.
- [ ] Player visibility: `SetCanSeePlayer` with `false` and with the bypass, and the `bypassFOW` ACE with a wall between the players, on foot and in a vehicle ([setup](docs/fog-of-war.md)).
- [ ] Fog of War corners: B watches a corner while A sprints, walks and drives around it, then steps back and forth. A must not pop in or blink. Repeat with 100 ms ping, and with A starting to sprint from a standstill behind a door and a corner. Then let A hide for one second and step out again several times, and let B stand still and only turn the camera around a corner. A must appear at once each time, with clothes and weapon.
- [ ] Fog of War interiors: A stands in the hall of Rogers Salvage (-598, -1610, 27), B outside behind the metal wall. B must not receive A, and both must see each other through the two open doorways and inside. Repeat behind the painted windows of the building.
- [ ] Fog of War script-loaded interiors: load an office, an apartment and the heist yacht with an IPL script. A inside must be hidden from B outside, and two players in the same room must always see each other, in every style.
- [ ] Fog of War after a teleport: script teleport, elevator, garage, warp into a vehicle and leaving a vehicle. Others appear within half a second, and nobody blinks when leaving a vehicle.
- [ ] Attacker behind cover: with Fog of War on, let A shoot B from behind cover that hides A. B must lose armour and health on both screens.
- [ ] Hidden driver: hide A with `SetCanSeePlayer(A, false)`, let A enter and drive a car that B used last. A must get in and drive normally.
- [ ] Strict lockdown: turn `SetRoutingBucketEntityLockdownMode(0, 'strict')` on and off with both players connected. No client-created entity may appear while it is on.
- [ ] Routing buckets: stale clones and state bags.
- [ ] Leaving scope: `player-sync-positions`, scope and drop events.
- [ ] Removal and reorder: deleted vehicles stay gone under packet loss.
- [ ] Trains and seats.
- [ ] State bags: a 2 MB value set on the server.
- [ ] RPC: `onesync_rpc_outcomes`.
- [ ] Voice: near, far, whisper, pma-voice with player IDs above 256.
- [ ] Props: map resource cover after a resource restart ([steps](docs/fog-of-war.md#live-client-checks)).
- [ ] Host vote without OneSync: three players, end the host's process, another player becomes host.
- [ ] Mumble program with `mumble_allowExternalConnections` and `mumble_adminPass`: talk, mute, kick.

## Signed accounts and external services

- [ ] 38790 upgrade: fresh and upgraded profile, `/tx`, restart.
- [ ] [txAdmin](docs/txadmin.md): admin and regular isolation, warnings, scheduled restart.
- [ ] Admission and temporary bans across reconnects.
- [ ] Frameworks: ESX, QBCore, Qbox, ox persistence with `framework_characters`.
- [ ] [vMenu](docs/csharp.md): menu actions.
- [ ] [Escrow](docs/asset-escrow.md) and Tebex with entitled resources and a test store. Include one with protected server scripts and a menu that calls the server.
- [ ] [LAN and listing](docs/txadmin.md#lan-discovery) from a second PC.

## Report

Record commit, build, OneSync mode, steps, stock result, this server's result, and matched, differed or blocked.
