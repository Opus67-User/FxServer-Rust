# FiveM client testing

These checks need a FiveM client. Compare stock **38790** (38781 for older captures) with this server, same resources and settings, GTA V Legacy **3889**.

Use fresh logs, one test resource at a time (fixtures are in `tests/fixtures`), and two signed accounts for permission checks. Join A, wait for spawn, then join B. Remove keys and identifiers from saved logs.

## Single-client checks

- [ ] Disconnect position: `drop_position`, `playerDropped` reports the last ped position.
- [ ] Connection metrics: `drop_position`, temporary and assigned ID values.
- [ ] Ped health and death: `audit_38781_events`, order, attacker and weapon.
- [ ] Raw Node events: `raw_event_wire`, run `raw_wire` in F8.
- [ ] Latent queue: `latent_queue_probe` with 17, 1024 and 1025 events.
- [ ] Long join: a first join with a download of more than two minutes, and a queue script that holds the player for five minutes.
- [ ] Join interruption: cancel a download, rejoin, try an incompatible build.
- [ ] Signed vehicle: `signed_vehicle`, owner edits and delete time.
- [ ] Objects and pickups: rotation, speed and `GetEntityAttachedTo` of a moving and an attached object, compared with the client.
- [ ] Entity lockdown: with `sv_entityLockdown` `no_dummy`, `relaxed` and `strict`, explode a gas pump, open a parachute and break a map object. Destroyed objects stay destroyed.
- [ ] Large resource lists: 256+ client packages, cold and warm cache.
- [ ] Large clothing packs: join with 1 GB or more of stream files, then run `restart` on the pack in the console while connected. The clothes load, and nobody freezes during the restart. Then replace one file with a different size and join with a second client. It gets the new file.

## Two clients and a late join

- [ ] Kill and shot sync: kills, `IsPedShooting`, bullet impacts.
- [ ] Player visibility: `SetCanSeePlayer` with `false` and with the bypass, and the `bypassFOW` ACE with a wall between the players, on foot and in a vehicle ([setup](docs/fog-of-war.md)).
- [ ] Fog of War corners: B watches a corner while A sprints, walks and drives around it, then steps back and forth. A must not pop in or blink. Repeat with 100 ms ping, and with A starting to sprint from a standstill behind a door and a corner.
- [ ] Fog of War interiors: A stands in the hall of Rogers Salvage (-598, -1610, 27), B outside behind the metal wall. B must not receive A, and both must see each other through the open gate and inside.
- [ ] Fog of War after a teleport: script teleport, elevator, garage, warp into a vehicle and leaving a vehicle. Others appear within half a second, and nobody blinks when leaving a vehicle.
- [ ] Attacker behind cover: with Fog of War on, let A shoot B from behind cover that hides A. B must lose armour and health on both screens.
- [ ] Hidden driver: hide A with `SetCanSeePlayer(A, false)`, let A enter and drive a car that B used last. A must get in and drive normally.
- [ ] Strict lockdown: turn `SetRoutingBucketEntityLockdownMode(0, 'strict')` on and off with both players connected. No client-created entity may appear while it is on.
- [ ] Routing buckets: `onesync_culling_live`, stale clones and state bags.
- [ ] Leaving scope: `drop_position`, scope and drop events.
- [ ] Ownership: `onesync_handoff_live`, A to B to A while moving.
- [ ] Removal and reorder: deleted vehicles stay gone under packet loss.
- [ ] Orphans: `onesync_orphan_live`, objects after owner disconnect.
- [ ] Population, trains, seats: `onesync_population_live`.
- [ ] State bags: `onesync-state-bags`, `onesync_bag_scope`, and a 2 MB value set on the server.
- [ ] RPC and blips: `onesync_rpc_focus`, `onesync_rpc_outcomes`, `onesync_blip_cycles`.
- [ ] Events: `onesync_network_events`, then `network_probe_rate`.
- [ ] Voice: `onesync_voice_transport`, near, far, whisper, pma-voice with player IDs above 256.
- [ ] Props: map resource cover after a resource restart ([steps](docs/fog-of-war.md#props)).

- [ ] Host vote without OneSync: three players, end the host's process, another player becomes host.
- [ ] Mumble program with `mumble_allowExternalConnections` and `mumble_adminPass`: talk, mute, kick.

## RedM

- [ ] Two RedM clients on build 1491 with `gamename rdr3` and `onesync on`: both see each other walk, ride a horse, drive a wagon and shoot. Leave and return to the area, then reconnect.
- [ ] `GetMount` and `GetVehiclePedIsIn` while riding and driving. A horse and a wagon stay when their owner leaves.

## Signed accounts and external services

- [ ] 38790 upgrade: fresh and upgraded profile, `/tx`, restart.
- [ ] [txAdmin](docs/txadmin.md): admin and regular isolation, warnings, scheduled restart.
- [ ] Admission and temporary bans across reconnects.
- [ ] Frameworks: ESX, QBCore, Qbox, ox persistence with `framework_characters`.
- [ ] [vMenu](docs/csharp.md): menu actions.
- [ ] [Escrow](docs/asset-escrow.md) and Tebex with entitled resources and a test store. Include one with protected server scripts and a menu that calls the server.
- [ ] [LAN and listing](docs/txadmin.md#lan-discovery) from a second PC.

## Linux

These need the [Linux package](docs/linux.md) and a real `sv_licenseKey`.

- [ ] Online start: `./start.sh --network-setup`, choose Online. The console shows `Cfx license authentication succeeded`.
- [ ] Sign-in: a FiveM client joins, spawns, leaves and joins again. Its identifiers are the same as on Windows.
- [ ] Protected scripts: `tests/test_protected_scripts.py` with `FXSERVER_ESCROW_BINARY` set to `fxserver-rust` of a package in Local mode.
- [ ] Escrow: an entitled resource with stream files loads in the client.

## Report

Record commit, build, OneSync mode, steps, stock result, this server's result, and matched, differed or blocked.
