# Decoy player

A test for players who may see through walls. Only the tested player's game receives a made-up player, and by default only while a wall hides it. An honest player should never see it. Someone who keeps aiming or shooting at it probably sees through walls.

The test only reports. It never kicks, bans or changes anything for the player.

A decoy takes no place on the server: it does not count towards `sv_maxclients` and is not in `GetPlayers()` or the player count. It only uses one of the 128 player slots in the tested player's own game, and one server ID that no real player gets meanwhile.

## Requirements

```cfg
set onesync on
set sv_enableFogOfWar true
```

It uses the player slots of OneSync `on` and the [Fog of War](fog-of-war.md) map to know where walls are. If one is missing, the console says what to set.

## Test one player

```lua
SetPlayerDecoy(player, duration, x, y, z, hideWhenSeen, ai, actions)
```

| Argument | What it does |
| --- | --- |
| `player` | Server ID of the player to test. |
| `duration` | How long the test runs in milliseconds, a whole number up to `3600000` (one hour). `0` stops a running test. |
| `x, y, z` | Where the decoy starts. Without them, or with three zeros, the server picks the places itself and runs a full test. |
| `hideWhenSeen` | `true` or left out: the decoy goes away before the player could see it. `false`: it stays in plain sight for the whole duration. Needs a place. |
| `ai` | `true` or left out: the decoy [decides itself](#how-it-moves) where it goes and what it does. `false`: it only does the `actions`, in the given order, again and again. Without actions it stands still. |
| `actions` | Text with [actions](#actions), separated by commas or spaces. With `ai` it is the list of what the decoy may do. Left out, it may do everything. |

```lua
SetPlayerDecoy(12, 600000)
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7)
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7, false)
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7, false, false, 'walk, walk, rollLeft, rollRight, stand')
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7, true, true, 'walk, run')
SetPlayerDecoy(12, 0)
```

It returns whether the test was started or stopped. When a test cannot start, the console says why. Up to 8 tests can run at once, one per player.

Server only. It works in Lua and JavaScript, and by hash `0xD1A8989D`. Every server script can call it, so check the rights of the player in your own command.

**Without a place:** use at least `600000` (10 minutes). A result needs 8 rounds with and 8 without the decoy, which takes about 6 minutes or more. Nobody has to have been in the area before: the server first tries places where players have stood, then looks within 60 m for hidden places that can be reached on foot from the tested player. In an open area without solid walls there are none.

**With a place:** use the position of a standing player, about 1 m above the ground. The decoy starts there as soon as a wall has hidden the place for half a second from the tested player, who must be on foot and 5 to 150 m away. It stays within 12 m of the place, goes away when it could come into view, and starts again when the place is hidden. The console says for how long the player aimed at it and how often they shot at it. To try it, stand behind a wall from the place. If it was never shown, the console says so at the end.

**In plain sight:** with `hideWhenSeen` set to `false` the player may also sit in a vehicle and come as near as they like. The decoy stays within 12 m of the place and is there while the player is within 480 m and in the same routing bucket. It takes no damage. Only looks and shots through a wall are counted, and hits as always.

### Actions

| Action | What the decoy does |
| --- | --- |
| `stand` | Stands still. |
| `turnLeft`, `turnRight` | Turns by 90 degrees on the spot. |
| `walk`, `run` | Goes straight on. It turns away from walls, edges and the end of its 12 m. |
| `walkLeft`, `walkRight` | Walks in a curve of 90 degrees. |
| `roll` | Does a combat roll in any direction. |
| `rollLeft`, `rollRight` | Does a combat roll to that side, as seen from where the decoy looks. |

- Each action takes about a second, a roll up to 2.5. Write an action several times to do it longer.
- Walking, running and rolling must first be [learned](#how-it-moves) from real players. If something is missing, the decoy stands instead and the console says what. A roll also needs one to that side.
- If a wall is in the way, or the decoy would come into view and `hideWhenSeen` is on, it skips the action and turns.
- With `ai` the decoy may always stand, and turns and sides of walking do not matter.

## Test random players

With `set sv_randomWhTest true` the server tests random players on foot by itself, those tested least first, up to 3 at once for 15 minutes each. The decoy stays for 25 seconds, or until the player would see it. It skips players with `bypassFOW`. The console only shows suspicious results and hits on the decoy. The event below runs for every test, with `random = true`.

The tests start when the server has learned 20 minutes of movement, and the console says when that is. A random test ends early if no round is possible for 2 minutes. A test you start yourself replaces a random one.

## How it moves

The server learns from players on foot: how walking, turning, stopping and looking around follow each other, and places where they stood. The decoy does not play back recordings. For every tenth of a second it looks for moments in which real players moved in a similar way, and mixes what two of them did next into a new movement. So it can move like a player in places where nobody has been yet. Combat rolls are learned as a whole, because the game plays one fixed animation for them. The decoy decides when and where to roll. With `ai` it wanders, walks towards the edge of its cover, stops just before it as if to peek, and goes back.

With `set sv_decoyLearning true` or `sv_randomWhTest` the server learns all the time and saves every 5 minutes to `decoy-learning.bin` in the server data folder, without names or identifiers. With neither, it learns only while a test runs and does not save. It keeps up to 200 minutes of real movement. When that is full, new movement replaces that of the player with the most. Standing still counts very little. Players who are invisible, fly, move too fast, were found suspicious or got `bypassFOW` from a script are left out.

Until it has learned some movement, the decoy only stands and turns. Until a player on foot has done a combat roll, it does not roll. Files from before rolls were learned keep working. To start again, stop the server and delete the file.

## How a full test works

- A round takes 12 to 20 seconds, or 25 in a random test, with a pause of 3 to 10 seconds. In about half of the rounds the decoy is not sent. These control rounds show how often the player looks or shoots there by chance.
- The decoy starts 15 to 60 m away, at least 20 degrees beside the current view and with no real player within 5 m.
- The decoy exists only behind solid walls of the map. Props and the interiors of the game do not count as cover. Every server tick checks this again from all places the camera could reach, also half a second and a second ahead. If only its own way would lead it into view, it stops and looks for another way.
- The decoy goes away at once when it could come into view, or when the server cannot be sure: the player comes within 5 m, enters a vehicle, dies, falls or moves fast, has no ground below, teleports, uses a free camera, changes the bucket, has a ping above 300 ms, or a map was loaded in the last 30 seconds. The round counts if it took at least 3 seconds.
- **Looked:** the camera points at the hidden body for 0.4 seconds in total.
- **Prefired:** the player shot towards the hidden decoy, or towards the corner while the decoy was about to come out there.
- The decoy wears the look of another player on foot in the same bucket, or of the tested player if nobody else is there. It never shoots or aims, takes no damage and cannot die.

## Read the result

The console prints one line when the test ends:

```text
Decoy test of Alex (12): SUSPICIOUS, probably sees through walls. With the decoy: looked at it in 9 and shot at it in 4 of 12 rounds. Without it, at the same kind of place: 1 and 0 of 11. Hits on the decoy: 0.
```

| Result | Meaning |
| --- | --- |
| `not enough data` | Fewer than 8 rounds with or without the decoy. Run a longer test. |
| `no sign` | No clear difference. The player may still cheat. |
| `SUSPICIOUS` | The difference in looking or in shooting has a chance below 0.5% without a reason, below 0.05% in a random test (one-sided Fisher exact test). |

Hits on the decoy are counted separately. Normal bullets stop at the wall, so a hit is a strong sign of a cheat. Scripts do not get a `weaponDamageEvent` for a hit on the decoy alone.

Scripts can listen to every shot and to the result. Clients cannot trigger these events.

```lua
AddEventHandler('playerShotDecoy', function(player, shot)
    print(('%s shot at a decoy, %.0f m away'):format(GetPlayerName(player), shot.distance), shot.hit)
end)
```

`playerShotDecoy` runs at once, at most every 200 ms. `hit` is `false` for a shot towards the hidden decoy or its corner, which can be chance, and `true` when a bullet hit it. `random` is `true` in a random test. Do not ban for a single shot.

```lua
AddEventHandler('playerDecoyResult', function(player, result)
    print(player, result.suspicious, result.shots, result.random, result.finished)
    print(result.rounds, result.looked, result.prefired)
    print(result.controlRounds, result.controlLooked, result.controlPrefired)
end)
```

`player` is the server ID as text, `shots` the hits on the decoy. `finished` is `false` when the test was stopped or the player left. With a place there are no control rounds: `rounds`, `looked` and `prefired` are `0` or `1`, and `suspicious` stays `false`.

## Limits

- A very sudden lag or a client-side teleport can leave the decoy on the screen for a moment, because the server learns of it late.
- With Fog of War a cheat normally gets players only shortly before they come into view. A clever cheat can tell a decoy by that.
- The server does not know where water is. Near a lake or the sea the decoy can walk on the ground below the water.
- It is a hint, not proof. With many tests some honest players will be marked by chance, so watch the player before you act.
- In a real client the decoy has only been seen once, standing still. The movement, actions, staying in plain sight, combat rolls, fake peeks, shot counting and random tests have not been tried there yet. The test is in [testing.md](../testing.md).
- Shots are counted from the ammo in the clip. Weapons with an endless clip are not seen, and a cheat can hide shots or send false ones.
- The camera direction comes from the player's game. A cheat can send a false one.
- Client scripts of the tested player see the decoy like any other player. If name tags, blips or player lists show it, an honest player could look there. Turn such scripts off for the test or do not trust the result.
- A client script can send the server ID of the decoy to the server. Server functions answer as for a player who is not connected.
- Doors, script-hidden walls and other [differences of the map](fog-of-war.md#coverage-and-limits) also apply here.
- A cheat that only marks players near the crosshair may never show the decoy to its user.
