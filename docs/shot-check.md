# Shot check

Tells you when a player hits another player through a solid wall. It only reports. Damage is never changed or blocked.

```cfg
set onesync on
set sv_shotCheck true
```

- Needs OneSync, GTA V and the [Fog of War map files](fog-of-war.md#set-up-the-collision-file). A missing file is downloaded at the start. Restart once afterwards.
- Fog of War can stay off. The shot check hides nobody.
- `set sv_shotCheck false` or `true` in the console works at once, if the server started with the map loaded.

> A report is a hint, not proof. Never ban automatically because of it.

## What you get

A line in the server console, at most one every 10 seconds per attacker:

```
Shot check: Alex (12) hit Sam (7) through a wall from 48.3 m, hit number 3 this session.
```

And a server event for every report:

```lua
AddEventHandler('playerShotThroughWall', function(attacker, victim, hit)
    print(GetPlayerName(attacker), GetPlayerName(victim), hit.weapon, hit.distance, hit.count)
end)
```

| Argument | Meaning |
| --- | --- |
| `attacker`, `victim` | Player IDs as strings |
| `hit.weapon` | Weapon hash, the same number as `weaponType` in `weaponDamageEvent` |
| `hit.distance` | Meters between both players |
| `hit.count` | Reported hits of this attacker since joining |

The event runs just before the `weaponDamageEvent` of the same hit. Clients cannot trigger it.

## How it decides

1. The server remembers where every player on foot was during the last 1.5 seconds.
2. On a hit it goes back 300 ms plus the ping: for the victim the ping of both players, for the attacker their own.
3. It draws lines from every place of the attacker to every place of the victim in that time. They start at the eyes, above the head, 0.8 m to each side and at the known camera. They end at the head, chest, hips, feet and 0.5 m to each side.
4. It reports the hit only if a solid wall blocks every line. One open line is enough for no report.

A wall is solid if the line meets a second surface of the map at least 0.3 m before or behind the first one. A thin wall or a single surface alone does not count, because bullets can go through it. Several thin walls behind each other do count.

## What is not checked

- Weapons that are not on the [list of game guns](../src/server/onesync/events/bullet_weapons.txt). Melee, explosions, fire, thrown weapons, launchers, vehicles and falls are left out. So are guns with explosive rounds and **all add-on weapons**, because the server cannot see whether an unknown weapon fires bullets.
- Players in a vehicle, and hits within 300 ms to 1 second, depending on the ping, after a teleport, a bucket change, a fast fall or leaving a vehicle.
- Hits with more than 700 ms ping of both players together, or when nothing arrived from the victim for half a second.
- More than 4 hits per attacker and second, and hits beyond the [time limit](#cost). `hit.count` is therefore lower than the real number of hits.
- Game props and the walls of the game's own interiors. Only the walls of the game map and of `.ybn` files in started resources count.

## When it can be wrong

- A resource removes or replaces a game wall, for example an opened building. The map still has the old wall. Rebuild it as described in [Fog of War](fog-of-war.md#resource-maps-and-interiors).
- A script hides a wall, or a map or interior in a started resource is not loaded at that moment.
- Doors that belong to the map collision and are open in the game.
- Surfaces that block sight but let bullets through. The map files do not tell them apart.
- Sudden lag, or a player whose body lies far from its center.
- A changed client can also avoid a report, for example with a false position.

Look at the count, the places and other evidence before you act.

## Cost

Nothing is stored or checked while the setting is off. While it is on, the server stores up to 16 positions per player and does the work above only on a hit. A line that is open ends the check at once. The most work, two running players with 700 ms ping behind a wall, is about 2,500 lines. On the real map one check took 0.25 ms in the median and 10 ms at most (release build, AMD Ryzen 5 5500). There are at most 4 checks per attacker and second, and none for the rest of a second once all of them together took 20 ms, so a cheater cannot slow the server down with many hits.

```sh
cargo test --locked --bin fxserver-rust shot
```
