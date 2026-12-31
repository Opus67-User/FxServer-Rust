# Decoy player

A test for one player who may see through walls. Only that player's game receives a player who does not exist. When the server picks the places, it always stands behind a solid wall and an honest player cannot see it. If the tested player keeps aiming at it, they probably see through walls.

The test only reports. It never kicks, bans or changes anything for the player.

## Requirements

```cfg
set onesync on
set sv_enableFogOfWar true
```

It uses the player slots of OneSync `on` and the [Fog of War](fog-of-war.md) map to know where walls are. If one is missing, the console says what to set.

## Run a test

```lua
SetPlayerDecoy(player, duration, x, y, z)
```

| Argument | What it does |
| --- | --- |
| `player` | Server ID of the player to test. |
| `duration` | How long the test runs in milliseconds, a whole number up to `3600000` (one hour). `0` stops a running test. |
| `x, y, z` | The decoy stands exactly there at once and for the whole duration. Without them, or with three zeros, the server picks the places itself and runs a full test. |

```lua
SetPlayerDecoy(12, 600000)

local spot = GetEntityCoords(GetPlayerPed(source))
SetPlayerDecoy(12, 600000, spot.x, spot.y, spot.z)

SetPlayerDecoy(12, 0)
```

Without a place use at least `600000` (10 minutes). A result needs 8 rounds with and 8 without the decoy, which takes about 6 minutes or more.

It returns whether the test was started or stopped. When a test cannot start, the console says why. Up to 8 tests can run at once, one per player. To change the place, stop the test, wait for `playerDecoyResult` and start a new one.

Server only. It works in Lua and JavaScript, and by hash `0xD1A8989D`. Every server script can call it, so check the rights of the player in your own command.

**With your own place:** the decoy appears in the next moment, also in plain sight, and turns every 2 to 6 seconds. No wall, distance or pause is needed. Use the position of a standing player, about 1 m above the ground. It is only hidden while the tested player is more than 300 m away or in another routing bucket. Anyone can see it there, so put it behind a wall if it should catch a cheater. At the end the console says whether the player aimed at it through a wall for 0.4 seconds or longer:

```text
Decoy for Alex (12) ended. Looked at it through a wall: yes. Hits on the decoy: 0.
```

In `playerDecoyResult` this is `rounds = 1` and `looked = 1`. `suspicious` stays `false`, because one look proves nothing.

**Without a place:** the tested player has to walk around where players have stood on both sides of walls. In an empty field no round starts. Prefer this when it matters that the decoy moves like a real player.

## How the test without a place works

- **Without a given place** the server records how players on foot walk, turn and stand during the test. The decoy repeats 12 to 20 seconds of such a recording, only where all of it stays behind walls. The first round can start after 20 seconds of recording.
- The decoy only appears 15 to 60 m away, at least 20 degrees beside the current view and with no real player within 5 m.
- A round takes 12 to 20 seconds, with a pause of 3 to 10 seconds. In about half of the rounds the decoy is not sent, and everything else stays the same. These control rounds show how often the camera lands on such a place by chance.
- The choice is random. When one kind of round is two ahead, the other kind follows.
- The decoy wears the look of another player on foot in the same bucket, or of the tested player if nobody else is there. That includes clothes, health and weapon. Its name is made up. It never shoots, aims, jumps, talks or uses animations, and state bags of a framework are missing.
- Every server tick checks the wall again, with a wider margin than Fog of War, also from 3 m around the player and from the predicted next position. When the decoy could come into view, it is removed and the round does not count. The same happens when the player comes within 10 m, enters a vehicle, dies, teleports, uses a free camera or changes the bucket.
- A round counts as looked at when the camera points at the body for 0.4 seconds in total. The tolerance is 2 degrees.

## Read the result

The console prints one line when the test ends:

```text
Decoy test of Alex (12): SUSPICIOUS, probably sees through walls. Looked at the decoy in 9 of 12 rounds, at the same kind of empty place in 1 of 11. Hits on the decoy: 0.
```

| Result | Meaning |
| --- | --- |
| `not enough data` | Fewer than 8 rounds with or without the decoy. Run a longer test. |
| `no sign` | No clear difference. The player may still cheat. |
| `SUSPICIOUS` | The difference has a chance below 1% without a reason (one-sided Fisher exact test). |

A hit on the decoy is counted separately. Normal bullets stop at the wall, so a hit is a strong sign of a cheat. Scripts do not get a `weaponDamageEvent` for a hit on the decoy alone.

Scripts can listen to the result. Clients cannot trigger this event.

```lua
AddEventHandler('playerDecoyResult', function(player, result)
    print(player, result.rounds, result.looked, result.controlRounds, result.controlLooked,
        result.shots, result.suspicious, result.finished)
end)
```

`player` is the server ID as text. `finished` is `false` when the test was stopped or the player left.

## Limits

- It is a hint, not proof. Watch the player before you act. With many tested players some honest ones will be marked by chance.
- Client scripts of the tested player see the decoy like any other player. Name tags, blips, player lists or "closest player" menus can show it, and an honest player could then look there. Turn such scripts off for the test or do not trust the result.
- A client script can send the server ID of the decoy to the server. Server functions answer as for a player who is not connected.
- Doors, script-hidden walls and other [differences of the map](fog-of-war.md#coverage-and-limits) also apply here.
- The camera direction comes from the player's game. A cheat can send a false one.
- A cheat that only marks players near the crosshair may never show the decoy to its user.
- It has not been tried with a real FiveM client yet. The test is in [testing.md](../testing.md).
