# FiveM client testing

These checks need a FiveM client. Compare stock **38790** (38781 for older captures) with this server, same resources and settings, GTA V Legacy **3889**.

Use fresh logs, one test resource at a time (fixtures are in `tests/fixtures`), and two signed accounts for permission checks. Join A, wait for spawn, then join B. Remove keys and identifiers from saved logs.

## Single-client checks

- [ ] Disconnect position: `drop_position`, `playerDropped` reports the last ped position.
- [ ] Connection metrics: `drop_position`, temporary and assigned ID values.
- [ ] Ped health and death: `audit_38781_events`, order, attacker and weapon.
- [ ] Raw Node events: `raw_event_wire`, run `raw_wire` in F8.
- [ ] Latent queue: `latent_queue_probe` with 17, 1024 and 1025 events.
- [ ] Join interruption: cancel a download, rejoin, try an incompatible build.
- [ ] Signed vehicle: `signed_vehicle`, owner edits and delete time.
- [ ] Large resource lists: 256+ client packages, cold and warm cache.

## Two clients and a late join

- [ ] Kill and shot sync: kills, `IsPedShooting`, bullet impacts.
- [ ] Player visibility: `SetCanSeePlayer` with `false` and with the bypass, and the `bypassFOW` ACE with a wall between the players, on foot and in a vehicle ([setup](docs/fog-of-war.md)).
- [ ] Routing buckets: `onesync_culling_live`, stale clones and state bags.
- [ ] Leaving scope: `drop_position`, scope and drop events.
- [ ] Ownership: `onesync_handoff_live`, A to B to A while moving.
- [ ] Removal and reorder: deleted vehicles stay gone under packet loss.
- [ ] Orphans: `onesync_orphan_live`, objects after owner disconnect.
- [ ] Population, trains, seats: `onesync_population_live`.
- [ ] State bags: `onesync-state-bags`, `onesync_bag_scope`, and a 2 MB value set on the server.
- [ ] RPC and blips: `onesync_rpc_focus`, `onesync_rpc_outcomes`, `onesync_blip_cycles`.
- [ ] Events: `onesync_network_events`, then `network_probe_rate`.
- [ ] Voice: `onesync_voice_transport`, near, far, whisper, pma-voice.
- [ ] Props: map resource cover after a resource restart ([steps](docs/fog-of-war.md#props)).

## RedM

Use two RedM clients on build 1491 and [this setup](docs/native-compatibility.md#redm).

- [ ] Join: both players see each other, late join and reconnect included.
- [ ] Horses: mount, ride, dismount and second rider, seen by the other player.
- [ ] Wagons, boats and trains: enter, drive, change seats, leave.
- [ ] Ownership: animals and wagons continue after their owner leaves.
- [ ] Natives: `GetMount`, `IsPedOnMount`, `GetSeatPedIsUsing` and `GetEntityCoords` while riding.
- [ ] Events: gunshots, explosions, lassos and looting reach the other player.
- [ ] Script events: `weaponDamageEvent`, `explosionEvent` and `pickupCarriableEvent` carry the right entities, and `CancelEvent()` stops them.

## Signed accounts and external services

- [ ] 38790 upgrade: fresh and upgraded profile, `/tx`, restart.
- [ ] [txAdmin](docs/txadmin.md): admin and regular isolation, warnings, scheduled restart.
- [ ] Admission and temporary bans across reconnects.
- [ ] Frameworks: ESX, QBCore, Qbox, ox persistence with `framework_characters`.
- [ ] [vMenu](docs/csharp.md): menu actions.
- [ ] [Escrow](docs/asset-escrow.md) and Tebex with entitled resources and a test store.
- [ ] [LAN and listing](docs/txadmin.md#lan-discovery) from a second PC.

## Report

Record commit, build, OneSync mode, steps, stock result, this server's result, and matched, differed or blocked.
