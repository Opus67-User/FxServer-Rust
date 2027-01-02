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
SetPlayerDecoy(player, duration, x, y, z, hideWhenSeen, ai, control)
```

| Argument | What it does |
| --- | --- |
| `player` | Server ID of the player to test. |
| `duration` | How long the test runs in milliseconds, a whole number up to `3600000` (one hour). `0` stops a running test. |
| `x, y, z` | Where the decoy starts. Without them, or with three zeros, the server picks the places itself and runs a full test. |
| `hideWhenSeen` | `true` or left out: the decoy goes away before the player could see it. `false`: it stays in plain sight for the whole duration. Needs a place. |
| `ai` | `true` or left out: the decoy [moves by itself](#how-it-moves). `false`: it stands still and only does what `control` tells it. |
| `control` | A function that gets the decoy and [controls it](#control-the-decoy). Can be left out. |

```lua
SetPlayerDecoy(12, 600000)
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7)
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7, false)
SetPlayerDecoy(12, 0)
```

It returns whether the test was started or stopped. When a test cannot start, the console says why. Up to 8 tests can run at once, one per player.

Server only. It works in Lua and JavaScript, and by hash `0xD1A8989D`. Every server script can call it, so check the rights of the player in your own command.

**Without a place:** use at least `600000` (10 minutes). A result needs 8 rounds with and 8 without the decoy, which takes about 6 minutes or more. Nobody has to have been in the area before: the server first tries places where players have stood, then looks within 60 m for hidden places that can be reached on foot from the tested player. In an open area without solid walls there are none.

**With a place:** use the position of a standing player, about 1 m above the ground. The decoy starts there as soon as a wall has hidden the place for half a second from the tested player, who must be on foot and 5 to 150 m away. It stays within 12 m of the place, goes away when it could come into view, and starts again when the place is hidden. The console says for how long the player aimed at it and how often they shot at it. To try it, stand behind a wall from the place. If it was never shown, the console says so at the end.

**In plain sight:** with `hideWhenSeen` set to `false` the player may also sit in a vehicle and come as near as they like. The decoy stays within 12 m of the place and is there while the player is within 480 m and in the same routing bucket. It takes no damage. Only looks and shots through a wall are counted, and hits as always.

### Control the decoy

```lua
SetPlayerDecoy(12, 60000, 215.0, -810.0, 30.7, false, false, function(self)
    while true do
        self:walk()
        self:rollLeft()
        self:rollRight()
        if not self:run() then
            self:turnLeft()
        end
        Wait(2000)
    end
end)
```

A place is `x, y, z` or a `vector3`. Durations are in milliseconds.

| Move | What the decoy does |
| --- | --- |
| `self:walkTo(place)`, `self:runTo(place)` | Goes there and around small obstacles. It does not know paths, so send it around corners in steps. |
| `self:walk()`, `self:run()` | Goes straight on for a second. In front of a wall, an edge or the end of its 12 m it turns to where there is room. |
| `self:walkLeft()`, `self:walkRight()` | Walks in a curve of 90 degrees. |
| `self:turnLeft()`, `self:turnRight()` | Turns by 90 degrees on the spot. |
| `self:faceTo(place)`, `self:setHeading(degrees)` | Turns to a place or direction. |
| `self:roll()`, `self:rollLeft()`, `self:rollRight()` | Does a combat roll, to the side as seen from where the decoy looks. |
| `self:jump()` | Jumps on the spot. |
| `self:stand()` | Stands still for a second. |
| `self:setCoords(place)` | Is there at once. |

| Act | What the decoy does |
| --- | --- |
| `self:playAnim(dict, name, duration, flags, blendIn, blendOut, start)` | Plays an animation. The values after `name` can be left out, `flags` is then `1` (repeat). |
| `self:playScenario(name, duration)` | Plays a `WORLD_HUMAN_` scenario with its props, such as `WORLD_HUMAN_SMOKING`. |
| `self:handsUp(duration)`, `self:cower(duration)` | Surrenders or cowers. |
| `self:aimAt(place, duration)` | Aims with the gun in its hand. |
| `self:shootAt(place, duration)` | Shoots, one second if no duration is given. The shots hurt nobody. |
| `self:reload()` | Reloads. |
| `self:stop()` | Ends an animation or pose that has no duration. |

| Look | What it changes |
| --- | --- |
| `self:setWeapon(weapon)` | The weapon in its hand, by name or hash. `WEAPON_UNARMED` takes it away. |
| `self:setStealth(true)` | Sneaks, `false` ends it. |
| `self:copyLook(player)` | Looks like this player. |
| `self:setModel(model)` | Another ped model, by name or hash. Takes off all clothes set before. |
| `self:setClothes(component, drawable, texture, collection)` | Like `SetPedCollectionComponentVariation`. Without `collection` it is the base game. |
| `self:setProp(prop, drawable, texture, collection)` | Hats, glasses and so on. `-1` as drawable takes it off. |

| Ask | What you get |
| --- | --- |
| `self:getCoords()` | Where the decoy is, or `nil` while it is not shown. |
| `self.id`, `self.player` | Server ID of the decoy and of the tested player. |

- A movement or an act with a duration waits until it is almost done, so the next one follows without a pause. It returns `true`, or `false` when it was not possible: no room, it would come into view, or not learned yet.
- Without a duration an animation, scenario, aim or pose goes on until the next call, and the function continues at once.
- An animation with flag `32`, such as `49` (upper body, repeat), runs beside the movement: start it, then let the decoy walk.
- A wrong argument, such as an unknown weapon, stops the function with an error.
- Walking, running and rolling must first be [learned](#how-it-moves) from real players. The console says what is missing.
- While the decoy is not shown, a call waits. When the test ends, the next `self:` call ends the function. A loop without such a call goes on.
- With `ai` the decoy moves by itself between the calls, and the first one can take 3 seconds to begin.
- In JavaScript the calls are promises: `async decoy => { await decoy.walkTo(1, 2, 3); }`. C# can start a decoy by hash, but not control it.
- It cannot drive or sit in vehicles, fight by hand, climb, die or talk.

**There is no ped on the server.** The decoy only exists in the game of the tested player, so server natives with a ped cannot be used on it. A client script of that player gets the real ped with `self.id`:

```lua
TriggerClientEvent('my:decoy', self.player, self.id)
```

```lua
RegisterNetEvent('my:decoy', function(id)
    local ped = GetPlayerPed(GetPlayerFromServerId(id))
end)
```

Call it after the first movement, when the decoy is shown. A cheat can read this event and learn who the decoy is.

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
- The decoy wears the look of another player on foot in the same bucket, or of the tested player if nobody else is there. It takes no damage and cannot die, and it only shoots or aims when a function tells it to.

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
- Tried in a real client on build 3889: everything under [Control the decoy](#control-the-decoy) except combat rolls, in plain sight. The fake peeks, the full test and random tests have not been tried there yet. The test is in [testing.md](../testing.md). Other game builds were not tried.
- Shots are counted from the ammo in the clip. Weapons with an endless clip are not seen, and a cheat can hide shots or send false ones.
- The camera direction comes from the player's game. A cheat can send a false one.
- Client scripts of the tested player see the decoy like any other player. If name tags, blips or player lists show it, an honest player could look there. Turn such scripts off for the test or do not trust the result.
- A client script can send the server ID of the decoy to the server. Server functions answer as for a player who is not connected.
- Doors, script-hidden walls and other [differences of the map](fog-of-war.md#coverage-and-limits) also apply here.
- A cheat that only marks players near the crosshair may never show the decoy to its user.
