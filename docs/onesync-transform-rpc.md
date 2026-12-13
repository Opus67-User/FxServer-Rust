# Owner-targeted OneSync transform RPCs

The local OneSync preset supports the named Lua functions `SetEntityCoords`,
`SetEntityHeading`, `SetEntityRotation`, `SetEntityVelocity`, and
`FreezeEntityPosition`. Each queues a reliable `msgRpcNative` on channel 0.
The transport resolves the script handle against the current entity owner
when it sends the command. A player server ID resolves to its current ped.
The packet carries the pinned game native hash, the calling resource hash,
and the network object ID in that order. A pending `CreateVehicle` handle
supplies its creation token with the high bit set. The client waits until the
corresponding object exists.

The Lua bindings expand vectors into individual slots and use the standard
native argument coercion for scalars. Pass a Lua float such as `90.0` for a
coordinate or angle. The stock default wrapper forwards integer slots as
bits, so an integer `90` does not encode the float `90.0`. These calls return
the default boolean `false`. Unknown entities do not send a command. Non-finite
transform values are dropped. Calls on known ownerless entities are held in
a bounded transport queue until they have an admitted owner, and are dropped
if the handle no longer resolves.

The client executes the mutation. Lua reads of replicated entity state
continue to reflect the latest received sync tree. Hash invocation, the
experimental OAL calling convention, and the remaining RPC families are
tracked separately.

## Full RPC inventory comparison

On 2026-12-13 the [inventory fixture](../tests/fixtures/rpc_inventory/)
ran every one of the 78 inventory entries by Lua name and by server
hash. Each run admits one loopback ENet peer with a player ped and
a vehicle. Start the resource under the exact name `rpc_inventory` on
a fresh OneSync server with game build 3889. Set
`FX_RPC_INVENTORY_ADDRESS` to the loopback endpoint and run
`cargo test --locked drives_rpc_inventory_comparison -- --ignored --nocapture`.
Repeat with both ID widths. The stock capture uses Windows 38781.

Each row records invocation form, native, return count, result and
normalized packet bytes. The driver validates the channel, resource and
client hash, translates assigned entity IDs to 1 and 2, assigns blips
their creation index and checks distinct creation tokens within a pass.
The result distinguishes false, a temporary or blip handle and a live
entity. CreatePed and CreateObjectNoOffset create live server entities
without a creation RPC. The comparison groups by native and does not
test delivery order between different natives.

Both widths matched 77 named and 77 hash calls. The remaining two
rows intentionally keep working RemoveBlip behavior. In the stock
capture ffffffff denotes a token that matched no created blip. Raw
pointer-derived values are never stored. Rust sends the radius blip
token, normalized to 02000000. The replay checks both differences
explicitly and excludes them from match totals. See the
[HUD observations](onesync-lua-gameplay.md#two-client-minimap-probe).

One input per invocation form establishes coverage of the inventory.
Client effects, missing owners, migration, unusual arguments and other
builds require their own scenarios.

## RPC inventory by content build

On 2026-12-13 Windows 38781 and Rust each ran the inventory on fresh
loopback servers at both 13 and 16 bits for 1604, 2060, 2189, 2372,
2545, 2612, 2699, 2802, 2944, 3095, 3258, 3407, 3570, 3751, 3788 and
3889. These are the numeric targets in the manifest build alias table.
The advertised enforced build matched the request in all 32 pairs.
Both servers advertised default executable 3889 and replacement off.

Every stock run reproduced the [156 reference rows](../tests/fixtures/rpc_inventory/stock.log).
Each Rust run matched 154 and returned the two intentional RemoveBlip
tokens. The totals are 4,928 matches and 64 expected differences.
The probe uses a synthetic admitted ENet peer with matching gameBuild.
It measures Lua returns and packets independently of GTA rendering.

For a stock capture, set sv_enforceGameBuild on the server and
FX_RPC_INVENTORY_BUILD on the driver to the same decimal number.
Use the inventory procedure above for both widths. To replay two
builds against the common reference on Rust, run
`python -B tools/onesync_replay.py DICTIONARY --rpc-build 3258 --rpc-build 3751`.
Repeat the flag for other builds. The option selects the RPC case
alone and sets the build on both sides of the simulated connection.

## Two-client RPC effects

Start [the effects resource](../tests/fixtures/onesync_rpc_effects/) with
normal spawning on a fresh Infinity server with population disabled.
Join as IDs 1 and 2 on GTA V Legacy 3889. Compare the CHECK lines
with stock.log. The player columns are server ID, local armour,
invincibility, vehicle primary and secondary colours, plate, lock status
and marker presence.

On Windows 38781 and Rust player 1 reported 67 armour and invincibility.
Player 2 reported 0 and false. Both clients saw colours 27 and 38,
plate RPC3889, lock state 2 and a marker. A client-generated particle
effect reached the server's ptFxEvent handler, which called CancelEvent.
This confirms callback delivery. The packet probe separately checks
cancellation. Rendering was not measured.

The two processes joined stock first and then Rust. In this sequence
both clients still reported the marker handle two seconds after removal
on both servers. The [pinned client](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/gta-net-five/src/ClientRPC.cpp#L475-L481)
uses a function-local static for the object deletion argument. Its
initializer runs only once per process. Test first removal in a fresh
process separately from later removals after reconnecting.

The [dedicated HUD probe](../tests/fixtures/onesync-blip-hud/) on Rust
confirmed this distinction on 2026-12-13. Both reused processes still
showed one sprite 162 and a valid handle after removal. After quitting
both clients and starting two new processes against a fresh Rust server,
both reported zero matches and invalid handles. The server continues
to send the matching token in either case. Repeated removal in one
process remains a limitation of that native packet path.

## Repeated blip removal after reconnect

The server now supplies a small `rust_blips` client resource on OneSync
connections, including servers that disable the local demo packages.
It starts automatically. The name is reserved. The client announces
readiness once and receives reliable creation, sprite and deletion
events with a server token. Each token owns one local blip handle.
An identical creation replay keeps the existing handle. Deleting a
token removes only its handle and cancels any pending entity lookup.
The client cleans up its own handles when the resource stops. Peers
without the readiness event still receive the original native packets
and retain their client-side deletion limitation.

Run the [cycle fixture](../tests/fixtures/onesync_blip_cycles/) with two
GTA V Legacy 3889 processes and normal spawning. Use fresh Infinity
servers with population disabled. First join Windows 38781, then join
Rust without quitting either client. Disconnect both, restart just the
test resource and reconnect both to the same Rust process. Compare
the ten phase observations and final marker, excluding the armed line.

| Phase | Stock coordinate markers per client | Rust on both joins |
| --- | ---: | ---: |
| Two creations at one point | 2 | 2 |
| Named removal | 2 | 1 |
| Hash removal | 2 | 0 |
| New creation | 3 | 1 |
| Final removal | 3 | 0 |

On 2026-12-13 the same processes rejoined as IDs 3 and 4 and repeated
all 11 Rust rows. Both clients also observed the vehicle marker and
its removal. On stock only the second client initially saw the vehicle
marker and it persisted through the final sample.

The first two values after the player index are the coordinate count
and vehicle marker presence. Creation also samples both custom colours,
body health and dirt. Player 1 additionally samples heading proximity
on creation, then armour, control, config flag 184 and hands-up task
status throughout. Both Rust runs matched stock on these non-marker
fields. The hands-up task moved from status 7 to 1 and returned to 7
after clearing. This is a local two-player comparison.

## Motion and seat changes in GTA V

On 2026-12-13 two GTA V Legacy 3889 clients ran the
[motion fixture](../tests/fixtures/onesync_rpc_motion/) on Windows
38781 and Rust. Start a fresh Infinity server for each run with normal
spawning and population disabled. Join as IDs 1 and 2. Compare the
CHECK lines in [stock.log](../tests/fixtures/onesync_rpc_motion/stock.log)
and [rust.log](../tests/fixtures/onesync_rpc_motion/rust.log). The first
value comes from the actor and the second from the observer.

All nine paired observations matched. Both clients saw the player within
one unit on each horizontal axis after teleporting and walking, saw the
salute start and stop, and found the player in the driver seat after a
warp and then in seat 0 after a separate placement. Both exit checks
found the player outside all vehicles. At 1.8 seconds only the actor
reported ragdoll on either server. These samples do not establish frame
timing, other builds or behavior during an ownership change.

## Additional two-client effects on build 3889

The [extra fixture](../tests/fixtures/onesync_rpc_extra/) calls 56
inventory entries. Of these, 48 were absent from the effects, blip
cycles and motion scripts. Together the four server scripts now call
all 78 names. A call can have no visible effect on either runtime.

Run on fresh Windows 38781 and Rust Infinity servers with population
disabled and normal spawning. Load spawn.lua before client.lua. Join
with two GTA V Legacy 3889 processes. Compare CHECK lines by stage,
with player 1 first and the observer second. OBS rows contain dynamic
network and owner IDs and are diagnostic only.

| Stages | What the clients sample |
| --- | --- |
| model, base, style | Freemode model, default hair and blend completion, then drawable, hat, eyes, face feature, hair colours, overlay data, decoration count and reset flag |
| wanted, random | Cleared hat and wanted level, then validity of random hair and hat indices and wanted level after clearing |
| markers, removed | Presence of the area and radius sprites at separate coordinates |
| objects, velocity, force | Object type and presence, frozen position and rotation, then whether the second object exceeds Z 32 in each two-second window |
| actor, vehicle | Ped type and model, then colour combination, alarm, damaged door, matching passenger and ped presence |
| enter, everyone, approach, any | Driver identity, seat availability and proximity to the destination |
| advanced, secondary, immediate, fall | Salute animation after each operation and whether ragdoll was observed within two seconds |
| inventory, component, item, empty | Possession, selected item, reported count and component presence |
| combat, coord-task, entity-task, vehicle-task, flee | Combat and flee flags and three script task statuses |

On 2026-12-13 [stock](../tests/fixtures/onesync_rpc_extra/stock.log) and
[Rust](../tests/fixtures/onesync_rpc_extra/rust.log) matched 28 of 29
paired stage rows, excluding the completion line. The sole difference
was deliberate. After removal both area and radius sprites disappeared
on Rust and remained on stock. Both clients saw the correct actor
model after the [creation fix](onesync-wire.md). The Rust actor had
owner 1 at the first check and owner 2 at the vehicle check. Both
clients then saw the player approach the actor. These observations
come from one completed pair with the final fixture. An earlier
single-frame force sample and the passenger check varied across runs.

The wanted level was already zero before clearing. A valid random
variation does not establish a change. Task status 7 does not prove a
task ran. Head blend completion does not verify each face parameter.

## Observed task outcomes

On 2026-12-13 two real GTA V Legacy clients ran the
[outcome fixture](../tests/fixtures/onesync_rpc_outcomes/) on Windows
38781 and Rust. Use loopback Infinity with population off. Include the
normal spawn.lua before client.lua, join as IDs 1 and 2, and compare
the nine CHECK stages between the build report and completion marker.
For each stage the two columns are the clients in server ID order.
The clients sample every frame while both network entities exist.
These checks do not use GetScriptTaskStatus.

| Content build | Reference | Rust | Paired stages matched |
| --- | --- | --- | ---: |
| 3258 | [38781](../tests/fixtures/onesync_rpc_outcomes/stock-3258.log) | [First run](../tests/fixtures/onesync_rpc_outcomes/rust-3258.log) | 9/9 |
| 3751 | [38781](../tests/fixtures/onesync_rpc_outcomes/stock-3751.log) | [First run](../tests/fixtures/onesync_rpc_outcomes/rust-3751.log) | 8/9 |
| 3751 | Same reference | [Fresh clients](../tests/fixtures/onesync_rpc_outcomes/rust-3751-repeat.log) | 9/9 |
| 3889 | [38781](../tests/fixtures/onesync_rpc_outcomes/stock-3889.log) | [First run](../tests/fixtures/onesync_rpc_outcomes/rust-3889.log) | 8/9 |
| 3889 | Same reference | [Fresh clients](../tests/fixtures/onesync_rpc_outcomes/rust-3889-repeat.log) | 9/9 |

Both clients saw both hands rise above bone 0x9995 during TaskHandsUp
and return below the threshold after ClearPedTasksImmediately. The idle
control was negative. Both observed IsPedShooting during TaskShootAtCoord
and TaskShootAtEntity. Both confirmed the passenger seat. During the
5.5 second TaskDriveBy window the actor remained seated and neither
IsPedDoingDriveby nor IsPedShooting was observed on either server.
This is a matched negative result. A successful moving vehicle case
remains unverified.

The first 3751 and 3889 Rust runs differed at TaskCombatPed. Neither client saw
firing in 4.5 seconds. Both fresh pairs and the 3258 run agreed with
stock. To isolate the task after the normal sequence, replace the
temporary resource's server.lua with repeat.lua and restart it with
both clients still connected. The [three additional Rust trials](../tests/fixtures/onesync_rpc_outcomes/rust-3889-isolated.log)
record health, owner and position on the server as well as both clients'
observations. Target health fell from 200 to 191, 191 and 184. Both
clients observed firing in the first two trials only. A
[stock repeat](../tests/fixtures/onesync_rpc_outcomes/stock-3889-isolated.log)
used the same three trials on a fresh server, waiting for both
outcome:ready messages before starting. Both clients again observed
firing only in trials one and two. The three targets ended at 174,
191 and 156 health. The actor moved in all six trials. An idle sample
alone cannot determine whether the task ran. Health and position
are variable. No repeatable packet or dispatch fault was identified.

The game processes were named b3889. Start FiveM with -b3258,
-b3751 or -b3889, adding -cl2 on the second instance. Set the same
content build with sv_enforceGameBuild. Leave executable replacement
off. Both clients reported the selected content via GetGameBuildNumber.
These runs do not establish parity for separate older game executables.
For 3751 the first launcher needed to finish preparing its cached update
before starting the second instance. The other 13 builds have wire
evidence only.

## Evidence

`cargo test --locked routes_lua_transform_alias_and_vehicle_rpcs_over_enet`
starts the actual resource runtime and OneSync transport with two admitted
local ENet peers. It submits player and vehicle clones using the network
route, captures all five RPC packet layouts, checks that a second peer
receives no commands, checks a temporary-handle token, and verifies that the
next command is delivered to the new owner after a clone takeover. The Lua
fixture includes vector expansion and a table using `__data`. This is a local
transport and Lua test. It does not execute the game mutations in GTA V or
compare stock runtime observations.

Pinned references include the
[RPC registration list](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/rpc_spec_natives.lua),
[server sender](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp),
[client receiver](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/gta-net-five/src/ClientRPC.cpp),
and [default Lua slot marshalling](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptNatives.cpp).

On the integration branch, ordinary object-ID calls wait until a new
owner acknowledges creation or sends the first sync for the matching
entity. Pending creation-token calls can be sent immediately because
the GTA client waits for the token there. The ENet handover test covers
that distinction.

## Lua aliases

The four aliases in the native inventory share the Lua function objects of
their canonical names. [The pinned RPC definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/rpc_spec_natives.lua)
classify ped decoration and hair tint as contextual calls and area blips as
object creation.

- `ApplyPedOverlay` and `SetPedDecoration` call `AddPedDecorationFromHashes`.
  String collection and overlay names go through the resource's `GetHashKey`
  and numeric hashes retain their low 32 bits. The decoration and hair tint
  RPCs use the current ped owner, accept a player ID as the context, and
  return one Lua boolean `false`.
- `SetPedHairColor` calls `SetPedHairTint` and includes both color indices
  in the owner-targeted packet.
- `N_0xce5d0e5e315db238` calls `AddBlipForArea`. The call returns an
  integer script handle and broadcasts the five float slots to admitted
  OneSync peers. The transport replays saved area blips when it receives
  a newly created player ped. Rust allocates sequential handles in the
  stock script handle range and keeps up to 8,192 area blips per server run.
  A call returns zero if OneSync is disabled,
  the RPC queue is unavailable, or the area blip limit has been reached.

The ENet test above checks alias identity, the Lua result count and types,
numeric and string decoration hashes, owner routing, scalar and vector
blip arguments, the broadcast to two admitted peers, and replay to a third
peer after ped creation. It checks ten alias-related RPC deliveries using
local ENet peers. Windows FXServer 38781 and GTA V client effects remain
to be verified live. This change covers the named Lua surface.

## Vehicle setters

The [native inventory](server-native-inventory.csv) names ten vehicle setters
that dispatch through the entity-context RPC bridge. The named bindings and
the canonical server hashes return one Lua boolean `false`. A resolved
vehicle's current owner receives the packet on reliable channel 0. For a
pending `CreateVehicle` handle, the packet carries the creation token with
its high bit set. An unknown handle produces no packet.

Alarm and door break flags occupy one byte. Colour indices, RGB components,
door indices, and door lock state occupy signed 32-bit slots. Body health and
dirt occupy 32-bit float slots and use the default Lua number marshalling
described above. The plate packet carries a little-endian 16-bit byte length
and bytes through the first embedded NUL. For strings beyond the wire length,
Rust sends only the prefix the client would read with the truncated length.
The named wrapper applies `tostring`, including `__tostring`, while the raw
hash accepts a string or the usual `__data` conversion. A null plate argument
raises the native error when the entity context resolves.

Windows FXServer 38781 and the Rust server matched 47 ordered Lua result
cases with missing and pending vehicle handles. Each server admitted two ENet
peers and sent the same 23 ordered setter payloads for the pending vehicle
exclusively to the selected owner. These cases include the ten named calls,
the ten hash calls, embedded NUL truncation, named numeric coercion and
`__tostring`, and raw `__data`. The two servers also produced the same
null-string and non-pointer error messages in three related cases. The
normal Rust test checks packets for a replicated vehicle and verifies delivery
after a change of owner. Client-side GTA V effects remain open.

To reproduce the packet comparison, install the
[`native_vehicle_rpc` fixture](../tests/fixtures/onesync-vehicle-rpc/native_vehicle_rpc/) on
each server, enable OneSync, and bind TCP and UDP to the same loopback port.
Set the stock server to GTA V build 3889 and LAN mode. Configure Rust
according to the [local OneSync instructions](local-onesync.md).
Start the resource, point `FX_VEHICLE_RPC_ADDRESS` at each listener in
turn, and run the paired driver. Its checks normalize the creation token
against the vehicle creation packet. Compare the `VEHICLE-RPC|` lines
in the two server logs after stripping the script and console prefixes.
The stock error sample wrapped the named call with an omitted plate and the
raw call with integer `125` in `pcall`, using pending and missing handles.
The Rust test invokes the same error cases through the resource Lua VM.

```powershell
$env:FX_VEHICLE_RPC_ADDRESS = '127.0.0.1:41623'
cargo test --locked drives_vehicle_rpc_comparison_peers -- --ignored
cargo test --locked reports_stock_vehicle_plate_argument_errors
```

## Ped appearance setters

The [native inventory](server-native-inventory.csv) maps eleven named ped
appearance setters and their canonical server hashes to entity-context RPCs.
The setters cover clearing and assigning props, selecting default and random
components, setting eye colour and face features, and configuring head blend,
overlays, and overlay colours. The transport sends the mutation to the
current owner over reliable channel 0. The calling Lua VM receives one boolean
`false` by default, including for unknown entities.

Head blend uses eleven native argument slots. The context is followed by six
signed 32-bit shape and skin indices, three 32-bit float words, and one
parent flag byte. Face feature scale and overlay opacity also use 32-bit float
words. Pass Lua floats for numeric values and integers to send raw words.
The default component and random prop calls carry only the entity context.
The random component setting's second parameter is a signed 32-bit slot
according to the pinned `rpc_natives.json` in FXServer build 38781.

Windows FXServer 38781 and Rust returned the same 48 ordered Lua results
for missing and owned contexts. On each server the owner of the created
player clone alone received the same 24 packets, including both invocation
forms for each setter, head blend with a `__data` context and raw float
words, and a face feature call with omitted scale and an explicit integer
result marker. The probe request came from the other admitted peer. The
normal Rust transport test verifies the same calls with 13-bit clone IDs.
Effects on the ped in GTA V remain open.

To run the paired packet comparison, install the
[`native_ped_appearance` fixture](../tests/fixtures/onesync-ped-appearance/native_ped_appearance/)
on each server. Use the same OneSync, game build, and LAN settings as the
vehicle comparison and set `local_onesync_extended_ids = true` on Rust for
the tested 16-bit layout. The driver admits two loopback ENet peers, encodes
the object ID and creation leaf lengths using the advertised `onesync_lh`
width, and creates a player clone using an object ID granted to its owner.
It then triggers the probe from the other peer. Compare `PED-APPEARANCE|`
records after stripping the script and console prefixes.

```powershell
$env:FX_PED_RPC_ADDRESS = '127.0.0.1:41625'
cargo test --locked drives_ped_appearance_comparison_peers -- --ignored
```

## Ped inventory RPCs

Seven entity-context RPCs change a GTA V ped's inventory. The Lua entry points
are `GiveWeaponComponentToPed`, `GiveWeaponToPed`, `RemoveAllPedWeapons`,
`RemoveWeaponComponentFromPed`, `RemoveWeaponFromPed`, `SetCurrentPedWeapon`,
and `SetPedAmmo`. These calls route through the same owner-targeted reliable
channel as the appearance setters. The default Lua result is one boolean
`false`, including when the ped is missing.

The named wrappers hash strings in weapon and component hash arguments using
`GetHashKey`. `Citizen.InvokeNative` accepts the prepared native arguments.
Hashes and ammunition counts occupy 32-bit words. Each flag occupies a byte
and carries the low eight bits of its native argument slot. For example,
integer flags `256` and `2` produce bytes `0` and `2`.

Windows FXServer 38781 and Rust returned the same 32 ordered Lua results for
missing and owned ped contexts. With two admitted ENet peers on each server,
the player clone owner received the same 16 RPC payloads. The observer received
none. The comparison covered named string hashing, raw integer hashes,
negative ammunition, a table context, flag truncation, and omitted ammunition
with an integer result marker. The normal Rust suite covers the same packets
with 13-bit clone IDs. GTA V client inventory effects remain unverified.

Install the [`native_ped_weapon` fixture](../tests/fixtures/onesync-ped-weapon/native_ped_weapon/)
on both servers and use the same OneSync, GTA V build, and LAN settings as the
appearance comparison. The driver admits an owner and an observer, creates
an owned player clone, then triggers the Lua calls from the observer. Compare
`PED-WEAPON|` records in both server logs after stripping the console prefixes.

```powershell
$env:FX_PED_INVENTORY_ADDRESS = '127.0.0.1:41629'
cargo test --locked drives_ped_inventory_comparison_peers -- --ignored
```

## Ped task resets

`ClearPedTasks`, `ClearPedTasksImmediately`, and `ClearPedSecondaryTask`
use the owning peer's reliable entity-context RPC route. Stock
`rpc_natives.json` and the generated Lua wrappers declare a single entity
argument. The RPC body contains the client native hash, the resource hash,
and the translated entity ID. See the [native inventory](server-native-inventory.csv)
for each server and client hash.

Windows FXServer 38781 and Rust returned the same 16 Lua results and two
completion markers. The default result was one boolean `false` for both
live and missing contexts. An explicit integer result produced numeric
`0`. The named wrapper accepted a `__data` entity table and ignored an extra
argument.

Each server delivered eight byte-for-byte matching RPC bodies to the owner
during the live probe, including the three operations by name and hash and
the table and integer-result calls. The observer received none. Rust matched
stock using both 13-bit and 16-bit clone IDs. The probe did not measure
the effect on GTA V ped animations or task execution.
[Normalized stock results](../tests/fixtures/onesync-ped-task-reset/stock.log)

Install the [ped task reset fixture](../tests/fixtures/onesync-ped-task-reset/native_ped_task_reset/)
on both servers and use the same OneSync, GTA V build, and LAN settings as
the appearance comparison. The driver admits an owner and an observer,
creates a player clone, then triggers the Lua calls from the observer.
Compare the ordered suffixes starting at `PED-TASK-RESET|` in the server
logs. The final marker is `PED-TASK-RESET|owned.complete`.

```powershell
$env:FX_PED_TASK_RESET_ADDRESS = '127.0.0.1:46542'
cargo test --locked drives_ped_task_reset_comparison_peers -- --ignored
```

## Ped protection and flag setters

`SetPedArmour`, `SetPedCanRagdoll`, `SetPedConfigFlag`, and `SetPedResetFlag`
use the owning peer's reliable entity-context RPC route by Lua name and
server hash. The armour amount and flag indices use signed 32-bit words.
Each configuration, reset, and ragdoll flag carries the low eight bits of
its native argument slot.

Windows FXServer 38781 and Rust returned the same 20 Lua results and two
completion markers. Both runtimes returned one boolean `false` by default
for live and missing contexts. An explicit integer result produced numeric
`0` when the armour amount was omitted.

Each server delivered ten byte-for-byte matching RPC bodies to the owner.
The observer received none. The calls covered amounts 175 and -7,
omitted armour amount (0), signed flag indices, a `__data` entity table,
an ignored extra argument, and flag words 2, 256, 257, and -1 serialized as
2, 0, 1, and 255. Rust matched stock with both 13-bit and 16-bit clone IDs.
GTA V client armour, ragdoll, and flag effects remain unverified.
[Normalized stock results](../tests/fixtures/onesync-ped-protection/stock.log)

Install the [ped protection fixture](../tests/fixtures/onesync-ped-protection/native_ped_protection/)
on both servers and use the same OneSync, GTA V build, and LAN settings as
the appearance comparison. The driver admits an owner and an observer,
creates a player clone, then triggers the Lua calls from the observer.
Compare the ordered suffixes starting at `PED-PROTECTION|` in the server
logs. The final marker is `PED-PROTECTION|owned.complete`.

```powershell
$env:FX_PED_PROTECTION_ADDRESS = '127.0.0.1:46550'
cargo test --locked drives_ped_protection_comparison_peers -- --ignored
```

## Player control and wanted-level setters

`SetPlayerControl`, `SetPlayerInvincible`, `SetPlayerModel`,
`SetPlayerWantedLevel`, and `ClearPlayerWantedLevel` accept a player ID by
Lua name and hash. The target session receives the RPC before a ped clone
exists. The packet carries the native hash, resource hash, and 16-bit
player ID ahead of the operation arguments. Control flags, model hashes,
and wanted levels occupy 32-bit words. Boolean arguments carry the low
byte of the native scalar word, including noncanonical values.
The named model wrapper hashes a model string. The hash entry point takes
the numeric model word. A disconnected target yields no packet.
Default Lua calls return a single false value. An explicit integer hash
result returns zero.

The [fixture](../tests/fixtures/onesync-player-control/) matched 24 Lua
return rows, two lifecycle markers, and all 12 target-only RPC bodies
against Windows FXServer 38781 with two admitted ENet peers. Rust matched
at both clone ID settings. The observer received no RPC, and the fixture
compares the ID in the packet before comparing its remaining bytes. The
cases include a missing player, a prefixed string ID, a named model string,
signed values, and low-byte coercion. GTA V game-side behavior remains
unverified.

Start the fixture as `native_player_control` on loopback with two slots
and OneSync enabled. Set `FX_PLAYER_CONTROL_ADDRESS` to the server's
loopback address, then run
`cargo test --locked --bin fxserver-rust drives_player_control_comparison_peers -- --ignored`.
Use the OneSync dictionary on Rust and repeat for both values of
`local_onesync_extended_ids`. Compare the normalized `PLAYER-CONTROL|`
server log records with the checked-in capture.

## Vehicle entry and exit tasks

`SetPedIntoVehicle`, `TaskWarpPedIntoVehicle`, `TaskEnterVehicle`,
`TaskLeaveAnyVehicle`, and `TaskLeaveVehicle` send an entity-context RPC
to the ped owner. `TaskEveryoneLeaveVehicle` instead uses the vehicle
owner. Both entry points translate an auxiliary vehicle handle to its
network object ID. An unresolved auxiliary handle suppresses dispatch.
The `TaskEnterVehicle` timeout, seat, and flags are signed 32-bit words.
Speed is a 32-bit float. Its final `Any` argument is a raw 32-bit word
and is included in the RPC payload.

Windows FXServer 38781 and Rust returned the same 28 Lua results and
two completion markers. Return values were boolean `false`, or numeric `0`
with an explicit integer result. Both Rust clone ID widths reproduced
the exact 11 RPC bodies delivered to the ped owner and the two delivered
to the vehicle owner. Each owner received the expected native hashes and
payloads, and neither received additional RPCs. The driver checked
invalid auxiliary entity suppression, a wrapped handle, signed integer
arguments, fractional speeds, and the two final raw words 44 and -99.
GTA V client task execution remains unverified.
[Normalized stock results](../tests/fixtures/onesync-vehicle-access/stock.log)

Install the [vehicle access fixture](../tests/fixtures/onesync-vehicle-access/native_vehicle_access/)
on both servers and use the same OneSync, GTA V build, and LAN settings as
the appearance comparison. The driver admits separate ped and vehicle
owners, then triggers the Lua calls from the vehicle owner. Compare
ordered `VEHICLE-ACCESS|` records after stripping stock console prefixes.
The final marker is `VEHICLE-ACCESS|owned.complete`.

```powershell
$env:FX_VEHICLE_ACCESS_ADDRESS = '127.0.0.1:46558'
cargo test --locked drives_vehicle_access_comparison_peers -- --ignored
```

## Ped movement tasks

`TaskGoStraightToCoord`, `TaskGoToCoordAnyMeans`, `TaskGoToEntity`, and
`TaskHandsUp` send entity-context RPCs to the ped owner. The named bindings
and their server invocation hashes use the same routing and argument
encoding. The additional vehicle or target handle can be a script entity
handle or a connected player's server ID. The RPC carries its resolved
network object ID. An unresolved handle prevents dispatch on both runtimes,
including `TaskGoToCoordAnyMeans` with a zero vehicle and `TaskHandsUp` with
a facing ped of zero or minus one.

Windows FXServer 38781 and both Rust clone ID widths produced the same 22
Lua return rows and two completion markers. Default calls returned boolean
`false` and explicit integer result requests returned zero. Two admitted
ENet peers owned separate player clones. The ped owner received nine
byte-for-byte matching RPC bodies, and the other peer received none despite
owning the target clone and triggering the calls. The bodies include signed
durations and flags, fractional coordinates and speeds, omitted arguments
serialized as zero, a numeric float slot carrying raw bits, and boolean
words 258 and -1 serialized as bytes 2 and 255. GTA V client task execution
remains unverified.
[Normalized stock results](../tests/fixtures/onesync-ped-movement/stock.log)

Install the [ped movement fixture](../tests/fixtures/onesync-ped-movement/native_ped_movement/)
on both servers and use the same OneSync, GTA V build, and LAN settings as
the vehicle access comparison. Compare ordered log suffixes beginning at
`PED-MOVEMENT|`. The final marker is `PED-MOVEMENT|owned.complete`.

```powershell
$env:FX_PED_MOVEMENT_ADDRESS = '127.0.0.1:46573'
cargo test --locked drives_ped_movement_comparison_peers -- --ignored
```

## Ped animation tasks

`TaskPlayAnim` and `TaskPlayAnimAdvanced` are available by name and hash.
They dispatch to the animation target's OneSync owner. The two strings
are length-prefixed byte sequences truncated at the first NUL. The basic
call encodes each axis lock in one byte. The advanced call writes every
argument after the strings as a 32-bit word, retaining both trailing
words and the animation-time bit pattern.

With an admitted owner, its player clone, and a separate observer,
Windows FXServer 38781 and Rust matched seven Lua result rows, two
null-argument diagnostics, two completion markers, and five exact
RPC bodies. Neither server sent animation RPCs to the observer.
The tests cover empty strings, NUL truncation, non-UTF-8 bytes, defaults,
and both Rust clone ID widths. GTA V animation playback remains unverified.

Install the [probe resource](../tests/fixtures/onesync-ped-animation/native_ped_animation)
on each runtime. Enable OneSync and the local test profile, use game build
3889, and give the listener at least two player slots. Bind TCP and UDP to
the same loopback port and configure the pinned dictionary on Rust.
If the server uses the sample port, run:

```powershell
$env:FX_PED_ANIMATION_ADDRESS = '127.0.0.1:46579'
cargo test --locked drives_ped_animation_comparison_peers -- --ignored --nocapture
```

Compare ordered `PED-ANIMATION|` lines and normalized null diagnostics
with the [stock capture](../tests/fixtures/onesync-ped-animation/stock.log).

## Entity force and ped ragdoll

`ApplyForceToEntity`, `SetPedToRagdoll`, and `SetPedToRagdollWithFall`
are available by name and hash. The server sends force only to the
vehicle owner and ragdoll tasks only to the ped owner in the comparison.
The payloads retain the complete force and fall vectors, signed integer
parameters, and low-byte flags. An omitted word becomes zero. Lua
returns false by name or integer zero with `Citizen.ResultAsInteger()`.

The [loopback fixture](../tests/fixtures/onesync-entity-physics/native_entity_physics)
matched 19 Lua result rows, two completion markers, and all nine RPC
bodies in Windows FXServer 38781 and both Rust OneSync ID widths.
It used two admitted peers with owned player and automobile clones.
Neither recipient received the other recipient's payloads. GTA V
physics and animation remain unverified.

Install the fixture as `native_entity_physics`, enable OneSync with game
build 3889, and configure the pinned dictionary on Rust. Allow two
connections and bind TCP and UDP to the same loopback port. With the
listener on the sample port, run:

```powershell
$env:FX_ENTITY_PHYSICS_ADDRESS = '127.0.0.1:46582'
cargo test --locked drives_entity_physics_comparison_peers -- --ignored --nocapture
```

Compare ordered `ENTITY-PHYSICS|` lines with the
[stock capture](../tests/fixtures/onesync-entity-physics/stock.log).

## Ped combat and flee tasks

`TaskCombatPed`, `TaskDriveBy`, `TaskReactAndFleePed`, `TaskShootAtCoord`,
and `TaskShootAtEntity` use the ped as the routing context. The server
translates auxiliary entity handles and player server IDs to their
network object IDs. An unresolved target suppresses dispatch, including
either target handle in `TaskDriveBy`. The named firing-pattern
arguments accept strings and call `GetHashKey`. Hash invocations accept
the numeric pattern word. The `TaskDriveBy` flag carries the low byte.

Windows FXServer 38781 and both Rust OneSync ID widths matched 25 Lua
return rows, two completion markers, and all 11 RPC bodies delivered to
the ped owner. Two admitted ENet peers owned separate player clones.
The second peer also owned the automobile and initiated the calls. It
received no task RPCs. The calls cover named and hash entry points,
explicit integer results, wrapped handles, fractional coordinates,
omitted fields, and unresolved targets. GTA V client task execution
remains unverified.

Install the [probe resource](../tests/fixtures/onesync-ped-combat/native_ped_combat/)
on each runtime. Enable OneSync and the local test profile with game
build 3889, allow at least two connections, and bind TCP and UDP to the
same loopback port. Configure the pinned dictionary on Rust.

```powershell
$env:FX_PED_COMBAT_ADDRESS = '127.0.0.1:46585'
cargo test --locked drives_ped_combat_comparison_peers -- --ignored --nocapture
```

Compare ordered `PED-COMBAT|` lines with the
[stock capture](../tests/fixtures/onesync-ped-combat/stock.log).

## Vehicle and object creation at different heights

On 2026-12-13 two GTA V Legacy 3889 clients ran the
[focus fixture](../tests/fixtures/onesync_rpc_focus/) on Windows 38781
and Rust. Start a fresh server with OneSync, population disabled and
normal player spawning. Join as IDs 1 and 2. Repeat with fixed slots
and Infinity. Compare the six CHECK lines with the saved stock log.

Players stand at (210, -938, 50) and (230, -938, 150). Each creation
shares X with one player and height with the other. The upper car and
object started with owner 2 and the lower pair with owner 1. First and
current owners agreed in all four cases per mode. Both servers produced
six matching lines per mode including the position and finish markers.

Vehicle creation now uses the same three-dimensional player focus as
object creation, consistent with the [creation routing code](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp#L277-L327).
This case does not cover ties, changes of owner during creation or
disconnected recipients.
