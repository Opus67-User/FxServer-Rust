# Decoy player

A test for one player who may see through walls. Only that player's game receives a player who does not exist, always behind a solid wall. An honest player cannot see it. If the tested player keeps aiming at it, they probably see through walls.

The test only reports. It never kicks, bans or changes anything for the player.

## Requirements

```cfg
set onesync on
set sv_enableFogOfWar true
add_ace group.admin command.rustdecoy allow
```

It uses the player slots of OneSync `on` and the [Fog of War](fog-of-war.md) map to know where walls are. If one is missing, the command says what to set.

## Run a test

| Command | What it does |
| --- | --- |
| `rustdecoy start 12` | Tests player 12 for 10 minutes. `rustdecoy start 12 30` sets the minutes, from 1 to 60. |
| `rustdecoy stop 12` | Ends the test early. |
| `rustdecoy` | Lists the running tests and the last 16 results. |

The commands work in the server console, for resources with the right and for players with the `command.rustdecoy` ACE. Players without it only get "Access denied", also when a test runs. Up to 8 tests can run at once. Without a test nothing is recorded.

The tested player has to walk around in a place where players have stood on both sides of walls. In an empty field no round starts.

## How it works

- The server remembers places where players on foot stood on solid ground during the test. The decoy only appears at such a place, 15 to 60 m away, at least 20 degrees beside the current view and with no real player within 5 m.
- A round takes 12 to 20 seconds, with a pause of 3 to 10 seconds. In about half of the rounds the decoy is not sent, and everything else stays the same. These control rounds show how often the camera lands on such a place by chance.
- The choice is random. When one kind of round is two ahead, the other kind follows.
- The decoy wears the look of another player on foot in the same bucket, or of the tested player if nobody else is there. Its name is made up.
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
