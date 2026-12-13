# OneSync Lua gameplay

A client resource can send a registered event to a server resource with
`TriggerServerEvent`. Server handlers receive the authenticated player ID in
`source` and can yield. They can send a reliable reply to one player or use
`-1` to broadcast. The Rust decoder preserves positional nils and binary
strings and rejects executable function references in client payloads.
The transport bounds the packet size, queue length and per-peer event rate.

In local OneSync, `CreateVehicle` sends the stock vehicle RPC to a selected
client. The returned script handle is reserved while the game creates the
clone. The server binds that handle to a network ID when the selected client
returns a vehicle with its creation token. The Lua resource can read the
entity type, owner and network ID, get the player ped, set routing buckets
and change server-owned state bags. The server handles cancellable
`entityCreating`, accepted `entityCreated`, `entityRemoved`, and player
scope and bucket events for the supported clone types.

A resource can write `Entity(handle).state`, `Player(id).state` and
`GlobalState`. Entity and remote player bags follow the recipient's clone
scope. Global data goes to all players. Leaving scope invalidates the
recipient's state snapshot so the current values are sent on reentry. Deleting
an absent key leaves capacity available. A replicated deletion stays
queued until the connected recipients that knew the old value have been
sent the deletion or left its scope.
The local NAK transport sends bounded removal retries and admits reentry
after the retry window without a positive removal ACK.

The original milestone covered local GTA V Legacy 3889 sessions. The
subsequent integration adds server-owned entities, client state bag writes,
entity lockdown, latent events, and startup and live package refresh.
The sections below distinguish recorded stock observations from local tests.

## Verified Windows session

On 2026-12-06, two GTA V Legacy 3889 FiveM clients connected to the Rust
loopback server. Both received the targeted reply for their own ID and a
broadcast after a yielding Lua handler. Player 2 could not see the vehicle
in a separate bucket. After returning to bucket 0, both clients reported
network vehicle ID 2 and the expected entity, player and global bag values.
The server logged cancellation and removal of the second creation. When
player 1 disconnected, the server logged removal of the first vehicle and
the roster still contained player 2. The gameplay and disconnect checks also passed
after merging the lifecycle fixes from `b560be4` into the working branch.

The automated tests use two ENet peers to verify registered events, local
event isolation, payload types, authenticated source, targeted delivery
and broadcast. Additional tests cover script-only resource archives,
token-to-handle resolution, bucket reentry without a positive removal ACK,
state bag replay and rejected or disconnected clone cleanup.

After integrating server administration on 2026-12-07, the two-peer
transport test sent a player command and registered Lua events over the
same connection. The requesting peer received the command output before
the targeted and broadcast event checks. The separate administration
fixture matched Windows FXServer 38781 in 29 ordered records and both
occupied-port scenarios. [Administration comparison](native-compatibility.md#server-configuration-and-administration)

The OneSync gameplay executable comparison is pending. It requires a
registered stock server and a matching client spawn fixture.

## State bag change handlers

Windows FXServer 38781 and Rust returned the same **28 ordered records**
for global state bag changes from two live Lua resources. Named and hash
registrations match exact filters and wildcard filters. The callbacks
run before the value changes and receive the old value when reading the
bag. The probe covers repeated writes, nested MessagePack values with
embedded NUL bytes, local-only writes, deletions, explicit removal,
and callback cleanup on resource stop followed by a fresh registration.
Both returned zero for an absent entity and a name from another bag
type. The three new named natives also support hash invocation.
[Fixture and stock records](../tests/fixtures/state-bag-handlers/)

Run `cargo test --locked --test resource_lifecycle matches_stock_state_bag_callbacks_across_resource_stop_and_start`
to replay these records against Rust. The stock run used LAN mode with
OneSync off and no connected players. The existing OneSync tests cover
recipient scope and replay for server-written values. Executable
comparisons for client-originated writes and positive entity lookup
remain pending.

## Entity pool and type queries

The Lua runtime exposes `GetAllObjects`, `GetAllPeds`, `GetAllVehicles`, `GetGamePool`,
`GetNetTypeFromEntity`, and `GetVehicleType`. Pools return script handles
in creation order and exclude removed entities. The ped pool includes
player peds. Vehicle type results cover the eight supported vehicle classes
currently decoded by the local server. The two type queries also accept
their pinned hashes.

Windows FXServer 38781 with OneSync off and Rust returned the same **two
ordered records** for empty pools, the case-sensitive pool name, and
zero-handle type results. The Rust replication test also passed two
player-ped and two vehicle creation packets through the local clone
handler. The Lua fixture checked exact pool membership, order, normalized
and raw entity types, and positive state bag lookup. It verified that both
of a peer's entries were gone after its removal. A populated comparison
against the stock executable with real FiveM clients remains open.
[Fixture and stock records](../tests/fixtures/onesync-entity-pools/)

### `GetAllObjects`

`GetAllObjects()` and `Citizen.InvokeNative(0x6886C3FE, Citizen.ResultAsObject2(...))`
use the same registry query as `GetGamePool('CObject')` and
`GetGamePool('CNetObject')`. The pinned handler enumerates valid object-class
entities, including doors and pickups. Rust returns the handles for objects
in its local registry, including decoded doors and type-7 pickup clones.
[Pinned handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp#L1152-L1173)

Windows FXServer 38781 and Rust matched all six observations without
connected clients. Both entry points returned one Lua table. The populated
case checked the exact handles in creation order across two routing buckets,
compared the two `GetGamePool` selectors, and excluded a server-created vehicle.

| Observation | FXServer 38781 | Rust |
| --- | ---: | ---: |
| Empty pool with OneSync off | 0 | 0 |
| Empty pool with OneSync on | 0 | 0 |
| Two server-created objects | 2 | 2 |
| Immediately after requesting the first deletion | 2 | 2 |
| After the first deletion took effect | 1 | 1 |
| After both deletions took effect | 0 | 0 |

The immediate observation runs in the same startup Lua invocation as
`DeleteEntity`. Rust now queues script deletion requests for the OneSync
worker. The handle remains in all four queried pools until the worker processes
the request. The fixture repeats the first deletion request before yielding
and verifies that the other object remains.
[Pinned deletion handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/ServerGameState.h#L1485-L1527)

Copy the [same Lua fixture](../tests/fixtures/onesync-object-pool/) to
`resources/object_pool` in isolated instances with the bundled 38781 system
resources. On FXServer, start with `+set onesync off` and `ensure object_pool`.
Then start a fresh instance with `+set onesync on` and run
`set object_pool_spawn true` before `ensure object_pool`. On Rust, start
`object_pool` alone in both runs. For the second run set `local_game = true`,
`local_onesync = true`, and the convar `object_pool_spawn = "true"`. Use the
[pinned OneSync dictionary](local-onesync.md#start-the-server).

Combine the OneSync-off and OneSync-on log sections in that order for each
runtime. Keep the two runtime captures separate and compare them with
`python -B tools/native_parity.py --object-pool stock.log rust.log`.
For a local regression check without the executables, run
`cargo test --locked get_all_objects_lists_live_objects_in_creation_order -- --nocapture`.

#### Client-created object deletion

On 2026-12-07, two GTA V Legacy 3889 clients connected to Windows FXServer
38781 and to Rust. Both runs used fixed slots 128 and 127, confirmed mutual
player visibility, and validated the original owners of both client-created
road cones. All 13 ordered records matched. The named binding, hash binding,
and both `GetGamePool` selectors returned both objects in order, then object
2 after the first deletion, then an empty table. Both clients saw the removals.
[Stock capture](../tests/fixtures/onesync-live-object-pool/stock.log) · [Rust capture](../tests/fixtures/onesync-live-object-pool/rust.log)

In the earlier comparison, FXServer applied the second deletion between two
pool queries inside the same Lua callback. Rust ran Lua and transport on the
same async task, which prevented the transport from advancing during that
callback. The previous Rust executable also failed the revised fixture while
both clients were connected. Game transport now runs on an independently
scheduled Tokio task, which lets the OneSync worker process a deletion while
Lua is running. The revised fixture checks the pool before requesting each
deletion and polls for the new state within the same callback, without
yielding to the Lua scheduler. It then verifies all four query paths. The
number of individual queries that see the old list depends on when the sync
worker processes the request. [Earlier capture and follow-up scope](https://github.com/Pandatean/FxServer-Rust/commit/c2c9ccc70befd5b0abbe315887ec204abba8b6e4)

Run the [live object pool fixture](../tests/fixtures/onesync-live-object-pool/)
on both servers with two GTA V Legacy 3889 clients, fixed slots and ambient
population disabled. Copy the fixture into an isolated resource directory
as `object_pool_live`. On stock, start a separate client resource containing
the repository's [spawn script](../src/server/client_resources/spawn.lua)
before `ensure object_pool_live`. Use `onesync legacy` with Infinity and
Beyond disabled. On Rust, set `local_game = true`, `local_onesync = true`,
`local_onesync_population = false`, and start `object_pool_live`.
Run `tools/live_fivem_pair.ps1` with `-ExpectedGameBuild 3889` and
`-ExpectedSlotMode Fixed` for each loopback server.

Each client creates a networked road cone. The server verifies both initial
owners, and both clients confirm that the objects replicated. The server
calls `DeleteEntity` for each object and checks that the result becomes
visible within the same callback. Each record maps handles to the identities
of the two test objects and shows the count and list order from the named
binding, the hash binding, `CObject`, and `CNetObject`. Capture the ordered
`OBJECT-LIVE` records through `complete|true`, remove the console prefixes,
and compare the resulting 13 lines for each runtime.

#### Client-created door and pickup deletion

On 2026-12-08, Windows FXServer 38781 and Rust returned the same 38 ordered
records from an identical probe with two GTA V Legacy 3889 sessions on each
server. Both runs confirmed slots 128 and 127 and mutual player visibility.
The probe used legacy OneSync with Infinity, Beyond, and ambient population
disabled. Both runtimes set `game_enableDynamicDoorCreation` to `true`.

For each registered clone, the probe checked the creating client as owner,
recorded pool membership, called `DeleteEntity` on the server, and checked
the pool again after the handle disappeared. The named binding, hash binding,
`GetGamePool('CObject')`, and `GetGamePool('CNetObject')` each returned these
counts and agreed on the presence of the target handle.

| Registered client clone | Before deletion | After deletion |
| --- | ---: | ---: |
| Dynamic door (type 3) | 1 | 0 |
| Map script door (type 3) | 1 | 0 |
| Ambient health pickup (type 7) | 1 | 0 |

Portable pickup, the `CreatePickupRotate` placement, and persistent map door
attempts produced zero server candidates on both runtimes. The
[`CreatePickup` follow-up](#type-8-pickup-placement) found a placement on stock.
This probe covered server pool membership and deletion. The other client's
entity visibility result was unavailable for the three registered clones.

Rust now admits type-7 clones using the pickup sync tree and assigns them
to the existing object class. The server position uses the coarse sector
origin, and the pickup-specific offset payload is preserved for peers.
[Pinned pickup tree](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h#L4368-L4408)

Run the local clone and pool regression with
`cargo test --locked client_pickup_enters_the_object_pool_and_is_removed_by_script_deletion`.

#### Type-8 pickup placement

Use the same two-client GTA V Legacy 3889 setup with Windows FXServer 38781.
Load `prop_ld_health_pack` on the creating client and call the non-rotating
native near the two spawned players with flags `0`, value `1`, and
`scriptHostObject = true`.

```lua
local placement = CreatePickup(GetHashKey('PICKUP_HEALTH_STANDARD'),
    204.0, -938.0, 31.0, 0, 1, true, GetHashKey('prop_ld_health_pack'))
```

Use the server's `entityCreated` event to find the placement independently of
the pool query. The pickup object returned by `GetPickupObject(placement)`
had no network ID in this trial. Both servers found a live placement with
`GetNetTypeFromEntity = 8` and `GetEntityType = 0`, and confirmed the creating
client as first owner. The named binding, hash binding, `CObject`, and
`CNetObject` all returned an empty table with the placement present. Calling
server `DeleteEntity` removed its handle on both servers, and all four
queries stayed empty.
[Pinned class mapping](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp#L81-L112)

On 2026-12-08, the same Lua fixture ran on Windows FXServer 38781 and Rust
with two GTA V Legacy 3889 sessions and mutual player visibility on each
runtime. Nine of ten ordered records matched exactly. For the live placement,
`DoesEntityExist` returned `1` on stock and `true` on Rust.

A [two-client retest](onesync-control.md#moving-attachments-and-pickup-placement)
matched all five placement records including named, raw hash and integer
existence results before and after deletion.

Rust now admits the 49-byte type-8 clone that revision `6a85507` rejected.
The placement is registered for network and script handle lookup and uses
the normal deletion path. Its type classification excludes it from both
the vehicle and object pools. The placement's own creation node supplies
the coordinates used for scope.
[Pinned placement tree](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h#L4409-L4417)

On 2026-12-12 the local type-8 regression reproduced the Lua result mismatch
before the fix. The generated server wrapper calls hash `0x3AC90869` with
`Citizen.ReturnResultAnyway()`. Rust now returns integer `1` for an existing
handle and boolean `false` for a missing handle. The regression checks one
named result, default hash dispatch and explicit integer dispatch (1 or 0)
for handle zero and a placement before and immediately after requesting
deletion. The placement stays visible until replication processes the
request. The server vehicle startup test checks the missing handle after
removal. The earlier live comparison remains at nine of ten pending a new
two-client game session.

Run the local clone and pool regression with
`cargo test --locked client_pickup_placement_can_be_deleted_without_entering_the_pools`.

## Entity coordinates

`GetEntityCoords` returns the last accepted OneSync position for automobiles,
bikes, peds, and player peds. A seated ped uses the current position of its
replicated vehicle if that vehicle is available. The binding is also available
at hash `0x1647F1CB` with `Citizen.ResultAsVector()`.

The Windows FXServer 38781 startup probe matched six ordered records, covering
the three numeric components of the named and hash return values, the
unmarked and integer result for handle zero, and string-marker rejection.
The stock components for handle zero varied across process launches. Rust
returns a zero vector for that handle. In a separate fixed-slot run on
2026-12-13 the named and vector-marked calls both returned vectors for
an unknown nonzero handle. The values displayed as zero to six decimal
places. A second run during resource startup with handles 187654, 99999, 0
and -1 returned vectors through both paths without throwing, but with
unstable numeric components. Rust deliberately returns a deterministic
zero vector for unresolved handles. The missing-handle test checks this
Rust fallback separately from the stock result shapes.
The [removal probe](onesync-control.md#removal-callbacks) checks X at
creation, deletion, during the callback and 600 ms afterwards.

The local replication test sends an owner update and a nonowner update
through the clone parser, checks that only the owner can move the vehicle,
and observes the moved vehicle and its rider through Lua. After the vehicle
is removed, the rider's own position becomes visible again.

A real FiveM GTA V Legacy 3889 client reported positions at two fixed
points. Windows FXServer 38781 and Rust matched both ordered records.
On each server the named and hash vector components agreed exactly,
and each component was within 0.1 units of the client observation.
Stock comparisons for seated peds and other populated clone types
remain open.

To reproduce, start an isolated loopback OneSync server with the fixture
`live_server.lua` as a server script and `live_client.lua` as a client script.
On stock, declare the repository's `src/server/client_resources/spawn.lua`
as the first client script. Rust starts that spawn script with its local
game resources. Connect the 3889 client and compare the two `COORDS-LIVE`
records with `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-entity-coordinates/)

## Entity script, physics flags, and vehicle controls

The Lua names and hash forms read the accepted clone state for
visibility, collision, frozen position, radio, engine, and handbrake.
The script query resolves the replicated script hash against the current
resource registry, using up to 63 bytes of the resource's name.

Windows FXServer 38781 and Rust matched nine ordered startup records
and three live records with a GTA V Legacy 3889 FiveM client. The
live car was visible, frozen, and had collision disabled. Both
servers reported the creating resource, a running engine, a set
handbrake, and station 17. The positive engine-starting case was not
observed in that run.

To reproduce, use the loopback configuration from the live coordinate
fixture, name the resource `flags_live`, and declare this fixture's
`live_server.lua` and `live_client.lua`. Compare the `FLAGS-LIVE`
records with `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-entity-flags/)

## Server-created blips

The six named bindings and their canonical server hashes create coordinate,
radius, or entity blips, get and set sprites, and remove blips. Area blips
use the same handle space. Entity creation accepts an entity handle, a
player source with an existing ped, or a pending `CreateVehicle` handle.
Creation returns an opaque integer handle. Invalid entities return zero
through the named function and `false` through the raw hash without a result
marker. A sprite query starts at zero and retains the most recent signed
integer sprite, including for an unknown handle or after a removal.

The Windows FXServer 38781 fixture used three admitted loopback ENet peers
and real cloned player peds. Stock negotiated 16-bit object IDs. Rust ran
separately with 13-bit and 16-bit IDs. All three runs passed 19 Lua checks.
Both existing peers received 11 reliable RPCs in each run. After normalizing
opaque handles, nine packets matched per peer, including all five creates and
four sprite writes. The entity-handle and player-source forms sent the
same cloned player's network ID. The late peer received five shared replay
packets: the radius blip and its latest sprite, two entity blips, and the
sprite write for an unknown handle. The radius create preceded its sprite.

The two `RemoveBlip` calls returned the original initialized integer
pointer values on both servers. Directly supplying a nonzero integer to the
hash produced `native 00000000d8c3c1cd: arg[0]: expected pointer, got non-zero integer`
in the stock Lua probe. The stock remove packets encoded pointer-derived
tokens and left the coordinate and area blips in the replay list. Stock
therefore sent three extra replay packets to the late peer. Rust encodes
the handle's token and removes both blips from replay. Rust assigns
sequential opaque handles and caps creation at 8,192 tokens per server
lifetime. Rust bounds the retained entries for sprites written to arbitrary
handles. These observations cover Lua and the network.

To reproduce, install [the fixture](../tests/fixtures/onesync-blips/) as the
`blip_probe` resource and ensure it on an isolated stock server. On Rust,
start `blip_probe` with local game and OneSync enabled, the 3889 compression
dictionary, and space for three clients. Use a fresh server for each run.
Set `FX_BLIP_ADDRESS` to the loopback address and port and run:

```powershell
$env:FX_BLIP_STOCK = '1'
cargo test --locked drives_blip_comparison_peer -- --ignored --nocapture
```

Set `FX_BLIP_STOCK` to `0` for Rust and run once for each value of
`local_onesync_extended_ids`. Check the server's `BLIP-LIVE` line and the
test's `BLIP-WIRE` summary. The Rust probe expects the two removed blips
to be absent for the late peer. It keeps pointer-derived values out of the
comparison output.

### Two-client minimap probe

The [HUD fixture](../tests/fixtures/onesync-blip-hud/) creates one coordinate
blip near Legion Square once both GTA V Legacy 3889 clients have spawned.
It samples each client's HUD before creation, after assigning sprite 280,
after switching to sprite 162, and after calling `RemoveBlip`. Each sample
records the counts for both sprites at the marker coordinates,
`IsBlipOnMinimap`, and whether the handle acquired during creation still
exists. The clients query the HUD natives and the server emits results in
join order.

On Windows FXServer 38781, both GTA V Legacy 3889 clients reported the
marker on their minimaps with sprite 280, then reported only sprite 162.
After the server called `RemoveBlip`, both clients still reported sprite 162
on the minimap and the previously recorded HUD handle still existed.
Both clients on the Rust Windows release built from revision `2a8f080`
reported zero matches for both sprites and confirmed that the original
handle no longer existed after the call. Six of eight ordered observations
matched, covering the baseline, creation, and sprite change on each client.
The two removal observations reproduce the stock token difference at the
HUD.
[Stock HUD records](../tests/fixtures/onesync-blip-hud/stock.log) · [Rust HUD records](../tests/fixtures/onesync-blip-hud/rust.log)

Install the fixture as `blip_hud` on an isolated local server. On stock,
copy [the spawn script](../src/server/client_resources/spawn.lua) to that
resource and prepend `client_script 'spawn.lua'` to its manifest. On Rust,
enable local game and OneSync with the 3889 compression dictionary and use
the built-in spawn resource. Join with the primary client first and use a
fresh process pair for each runtime. Inspect the eight `BLIP-HUD` observation
rows through `BLIP-HUD|done` in the server console.

### Ped vehicle occupancy queries

`GetSeatPedIsUsing`, `IsPedInAnyVehicle`, and `IsPedInVehicle` read the
current replicated seat. A live ped without a seat returns `-3` from the
seat query, and the driver seat is `-1`. The two predicates return
integer `1` or boolean `false`. The named and canonical hash bindings do
not consult the ped's last vehicle.
[Pinned OneSync handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp)

Windows FXServer 38781 matched the eight records in
`tests/fixtures/ped-vehicle-queries-stock.txt` for zero handles and Lua result
types. Run the same resource from `tests/fixtures/ped-vehicle-queries/` on
stock or pass `tests/ped-vehicle-queries.toml` to Rust. The Rust replication
test `ped_vehicle_natives_follow_seat_updates` separately covers a driver,
a passenger, leaving the vehicle, and an invalid target vehicle through
the Lua entry points. Connected GTA V seat transitions still need a stock
comparison.

## Ped and vehicle health

The health natives read accepted GTA V 3889 clone snapshots. Ped and player
clones provide health, maximum health, armour, cause of death, and the
network ID of the damage source. An update that omits maximum health
retains the last accepted maximum. Damage and death source queries map
the current network ID to a script handle. Death source requires zero
ped health.

Automobile and bike clones provide aggregate, engine, petrol tank, and
body health. The tyre query checks the replicated burst or rim status for
the selected slot. A matching named tyre query returns integer `1`. Its
negative case returns `false`. The hash form with
`Citizen.ResultAsInteger()` returns `1` or `0`.

The Windows FXServer 38781 startup probe matched twelve ordered default
records including completion. The Rust replication test exercises useful
nonzero cases, including a signed engine result, retained ped maximum,
armour, a vehicle damage source, and separate burst and rim statuses.

A real FiveM GTA V Legacy 3889 client produced three matching ordered
records on Windows FXServer 38781 and Rust. They cover player health 180,
maximum health 200, armour 40, and vehicle engine, tank, and body health
650, 700, and 850, with a burst tyre. The fixture checks the named and hash
forms on each runtime. The live comparison uses a client-created
automobile and a living player ped. Live death-source and rim-status
comparisons remain open.

To reproduce, use the loopback configuration from the live coordinate
fixture with `live_server.lua` and `live_client.lua` in the health fixture.
Compare the `HEALTH-LIVE` records to `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-entity-health/)

## Ped movement and restraint state

`GetPedStealthMovement`, `IsPedStrafing`, and `IsPedRagdoll` read the ped
movement group. `IsPedUsingActionMode` and `IsPedHandcuffed` read the ped
game-state node. The default movement group clears its three flags. A
movement update that omits the game-state node preserves the last accepted
action-mode and restraint state. The named wrapper and untyped hash call
return `false` or integer `1`. `Citizen.ResultAsInteger()` returns `0` or `1`.

Windows FXServer 38781 and Rust matched 35 ordered records from one admitted
ENet peer with a live player clone. The cases covered the zero handle before
creation, clone defaults, nonzero values for all five natives, persistence,
and reset. Rust matched those cases with both clone ID widths. The stock
capture also records five invalid-handle diagnostics. The Rust fixture uses
direct calls because resource VMs disable protected calls, so those five
diagnostic records were compared only on stock. Native behavior with ordinary
ped clones, older game-build layouts, and an actual GTA client remains outside
this comparison.

Run `cargo test --locked exposes_ped_state_flags_through_clone_updates` for
the Rust replay. To repeat the stock run, start `ped_state_probe` on an isolated
loopback server using LAN admission, OneSync, and GTA V build 3889. Set
`FX_PED_STATE_ADDRESS` to the server's loopback address and run
`cargo test --locked drives_stock_ped_state_flags -- --ignored --nocapture`.
[Fixture and stock records](../tests/fixtures/ped-state-flags/)

## Ped equipment queries

`GetCurrentPedWeapon` and `GetSelectedPedWeapon` return the same current
weapon hash from the ped game-state node. The server wrappers take one ped
handle and return one signed integer. `IsFlashLightOn` reads the node's
flashlight bit and returns `false` or integer `1`. A missing weapon clears
the hash. When a clone update omits the game-state node, both fields retain
the last accepted values.

Windows FXServer 38781 and Rust matched 60 ordered Lua records from an
admitted ENet peer with a live player clone. The cases covered the zero
handle, clone defaults, a hash with the sign bit set, a weapon switch,
flashlight changes, persistence through a movement-only update, and reset.
The named and hash calls also covered absent output pointers, an explicit
`nil` slot, and an initialized extra pointer. Stock returned the untouched
pointer value when requested alongside the native result. Rust replayed both
clone ID widths. Ordinary ped clones and weapon or flashlight behavior in
the GTA client remain unverified.

Run `cargo test --locked exposes_ped_equipment_through_clone_updates` for
the Rust replay. To repeat the stock run, start `ped_equipment_probe` on an
isolated loopback server using LAN admission, OneSync, and GTA V build 3889.
Set `FX_PED_EQUIPMENT_ADDRESS` to that server's loopback address and run
`cargo test --locked drives_stock_ped_equipment_queries -- --ignored --nocapture`.
[Fixture and stock records](../tests/fixtures/ped-equipment-queries/)

## Entity model, population type, and first owner

The Lua names and hash bindings read the model and population type from the
accepted automobile, bike, ped, and player clone data. The ped and vehicle
script state can override the population type supplied on creation.
`NetworkGetFirstEntityOwner` retains the creating peer's ID across a vehicle
handoff and returns `-1` after that peer disconnects. Reusing the peer ID
does not restore the former owner on existing entities.

The Windows FXServer 38781 startup probe matched four ordered default
records including completion. Separate local replication tests cover
signed model hashes, population overrides, rejected updates from a
nonowner, and first-owner state across transfer and disconnect.

The real GTA V Legacy 3889 player produced one matching stock and Rust
record for model `0xa1435105`, population type zero, and first owner equal
to the connected player. Each server also agreed between the named and
hash forms. Use the same setup as the live coordinate fixture and swap
in the property fixture's `live_server.lua`. Populated stock comparisons
for vehicles, population overrides, and first-owner state after transfer
remain open.
[Fixture and stock records](../tests/fixtures/onesync-entity-properties/)

## Entity velocity and speed

`GetEntityVelocity` and `GetEntityRotationVelocity` expose the linear and
angular velocity of supported automobiles and bikes. `GetEntitySpeed`
returns the magnitude of the same linear velocity. All three are also
available by hash. Supported ped and player clones have no velocity node
for these natives and return zero components and speed.

The Windows FXServer 38781 startup probe matched four ordered default
records including completion. It checks the three-component vector shape
and zero scalar speed. The Rust replication test checks the signed linear
and angular components, magnitude, and resetting the angular velocity after
a zero-velocity update.

A real FiveM GTA V Legacy 3889 client created a networked automobile and
held its linear velocity close to `(3, -4, 0)`. Windows FXServer 38781 and
Rust matched the resulting motion record, including speed `5`. Each server
also returned equal values for the named and hash velocity, angular
velocity, and speed queries. A live angular speed comparison with a known
nonzero target remains open.

To reproduce, use the same loopback setup as the live coordinate fixture
with the motion fixture's `live_server.lua` and `live_client.lua`. Compare
the `MOTION-LIVE|velocity` row with `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-entity-motion/)

## Entity rotation and heading

`GetEntityRotation` reconstructs the automobile and bike rotation from
the compressed quaternion and extracts Lua's ZXY Euler angles. The
component scaling uses the pinned wire constant. Peds and player peds
report a zero X and Y rotation and expose their current heading on Z.
`GetEntityHeading` and `GetPedDesiredHeading` wrap negative angles by
adding 360 degrees. The named and hash bindings use the same
replicated state.
[Pinned ZXY extraction](https://raw.githubusercontent.com/citizenfx/glm/c1b4c6b60135d5c286052b4affaf5b330a057c8c/glm/gtx/euler_angles.inl)

The Windows FXServer 38781 startup probe matched four ordered default
records including completion. The Rust replication test checks the
three-axis vehicle rotation, the wrapped vehicle heading, distinct
current and desired ped headings, and the named and hash forms.

A real FiveM GTA V Legacy 3889 client set a networked automobile's rotation
near `(15, -20, -35)`. Stock and Rust matched the ordered record with
heading `325`. Each server checked all four values within 0.2 degrees
of the target and equality between the named and hash calls. The
servers also checked their own named and hash desired-heading results
for the connected ped. A fixed desired-heading comparison remains open.

To reproduce, use the same loopback setup as the live coordinate fixture
with the orientation fixture's `live_server.lua` and `live_client.lua`.
Compare the `ORIENTATION-LIVE|rotation` row with `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-entity-orientation/)

## Routing-bucket entity lockdown

`SetRoutingBucketEntityLockdownMode` accepts `strict`, `relaxed`,
`inactive`, and `no_dummy` by name or by hash. Strict mode blocks client
creation of supported vehicles and non-player peds. Relaxed mode allows
ambient population types 1 through 5. Player clones and legitimate
server vehicle creation reservations remain admissible. A rejected
clone is removed from the sender before its identity can be reused.
Dummy object replication remains outside the supported clone types.

The local Lua and replication test covers per-bucket scope, invalid mode
names, ambient admission, token ownership, and acknowledgement of rejected
clones. The Windows FXServer 38781 run matched six ordered records with a
real FiveM GTA V Legacy 3889 client. With ambient population disabled on
both servers, the test identifies the requested mission automobile by
its model and population type. Both servers rejected creation in relaxed
and strict modes and accepted it in inactive and no-dummy modes. The
baseline probe had counted a stock ambient automobile that reused the
requested object's network ID.

To reproduce, use the same loopback setup as the live coordinate fixture
with the lockdown fixture's `live_server.lua` and `live_client.lua`.
Start stock with `+set onesync on +set onesync_population false` and set
`local_onesync_population = false` on Rust. Compare the `LOCKDOWN-LIVE`
records with `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-bucket-lockdown/)

## Vehicle doors, siren, and lights

The Lua door and siren queries read accepted automobile and bike state,
including the selected door position, the lock status, and a lock for
all players. The per-player lock native follows the stock all-players
condition. The lights native returns the main result and two integer
states, with hash dispatch supporting the corresponding integer pointers.

The Windows FXServer 38781 startup probe matched nine ordered records.
For an empty handle, the lights native returns a false result and keeps
the initial values of caller-provided pointers. The Rust replication
fixture exercises nonzero door positions, a lock for all players, an
active siren, one enabled light, and the named and hash result forms.

A real FiveM GTA V Legacy 3889 client produced two matching live records.
Stock and Rust agreed on lock state 2, the all-players lock, driver door
position 7, and an active siren. The fixture checks the named and hash
forms on each runtime. Live positive lights comparison is still open.

To reproduce, use the loopback configuration from the live coordinate
fixture with `live_server.lua` and `live_client.lua` in the vehicle door
fixture. Compare the `DOORS-LIVE` records to `live_expected.log`.
[Fixture and stock records](../tests/fixtures/onesync-vehicle-doors/)

## Vehicle damage queries

`HasVehicleBeenDamagedByBullets` and `IsVehicleWindowIntact` read the OneSync
vehicle damage node through both their Lua names and hashes. An existing
vehicle with no damage update has eight intact windows and no bullet damage.
Window indices outside 0 through 7 return false. A true result is the integer
`1`. A false result is Lua `false` or integer `0` when the caller requests
`Citizen.ResultAsInteger()`.

Windows FXServer 38781 matched all 80 ordered Lua records with Rust in both
the 13-bit and 16-bit clone ID modes. An admitted ENet peer created a
player clone and a vehicle clone. The records cover a zero handle, initial
vehicle defaults, a damage update, an update that omits the damage node,
and explicit clearing. The damaged update includes optional deformation
and light and bumper fields before the window mask. Windows 0, 3, and 7
were broken. The probe also covers nil and omitted selectors, a boolean,
a float, and a wide integer. GTA V game-side damage effects and other
vehicle types remain unverified.

To reproduce, load the fixture resource on loopback. On stock, use
`+set onesync on +set sv_enforceGameBuild 3889`. On Rust, use `local_game`
and `local_onesync` with a OneSync dictionary, and run once for each value
of `local_onesync_extended_ids`. Set `FX_VEHICLE_DAMAGE_ADDRESS` to the
listener and run
`cargo test --locked --bin fxserver-rust drives_vehicle_damage_comparison_peer -- --ignored --nocapture`.
The driver compares all Lua receipts against the checked-in reference.
[Fixture and stock records](../tests/fixtures/vehicle-damage-queries/)

## Vehicle appearance

The 17 Lua appearance queries read the accepted automobile and bike
appearance node. The bindings expose paint, custom RGB colours, interior and
dashboard colours, extra colours, dirt, livery, horn, plate text and index,
tyre smoke, wheel type, and window tint. Hash dispatch supports both scalar
results and the stock integer pointer forms for colour outputs.

Windows FXServer 38781 and Rust matched 18 ordered startup records. These
include return types for a missing entity and preservation of initialized
integer pointers. The Rust replication fixture exercises populated values
across all 17 queries. A real FiveM GTA V Legacy 3889 client produced two
matching live records for primary and secondary paint, custom primary RGB,
number plate text, dirt and tint. The other populated appearance fields still
need live comparisons.

Use the loopback configuration from the live coordinate fixture with
`live_server.lua` and `live_client.lua` in the appearance fixture. Compare
the `APPEARANCE-LIVE` records to `live_expected.log`.

[Startup and live appearance fixtures](../tests/fixtures/onesync-vehicle-appearance/)

## Vehicle seats and player peds

The server tracks a replicated ped's current vehicle and most recent vehicle,
plus the current and last occupant of each seat. Lua exposes those values
through `GetVehiclePedIsIn`, `GetPedInVehicleSeat`, and
`GetLastPedInVehicleSeat`. `IsPedAPlayer` identifies the replicated player ped.
All four queries support `Citizen.InvokeNative` with the stock hashes.

Windows FXServer 38781 and Rust matched five ordered startup records. A real
FiveM GTA V Legacy 3889 client produced three matching live records. The driver
seat held the player ped before exit. After exit, the current vehicle and
occupant cleared while the previous vehicle and last occupant stayed visible.
The fixture also checks the player predicate and hash results. Driver-seat
transitions were verified live. Passenger seats and seat changes between two
clients still need a live comparison.

To reproduce, use the loopback configuration from the live coordinate fixture
with `live_server.lua` and `live_client.lua` in the vehicle seat fixture.
Compare `SEATS-LIVE` records with `live_expected.log`.

[Startup and live vehicle seat fixtures](../tests/fixtures/onesync-vehicle-seats/)

## Helicopter condition queries

The named Lua bindings and hashes for helicopter body, engine, gas-tank and
rotor health, rotor damage scales, and the engine and damage flags read
the replicated helicopter health and control nodes. Body, engine, and gas
tank return integers. Rotor health and damage scales return floats. The
flag wrappers return Lua integer `1` or boolean `false`. A force-integer
hash call returns `1` or `0`.

A zero handle supplies zero or false. A valid entity without a helicopter
node supplies 1000 for body, engine, and gas tank, with the other results
zero or false. A newly server-spawned helicopter starts with zero helicopter
health fields and reports its engine running until a control node marks it
off. An update without custom health retains the last body, engine, and gas
tank values. Rotor damage is signed and scaled to `[-100, 100]`.
`GetHeliTailRotorHealth` returns the rear rotor health and issues one
deprecation warning per server process. The tail rotor damage scale has a
separate replicated value.
[Pinned handlers](https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp) and [Pinned sync nodes](https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h)

Rust matched 65 Lua query records, six markers, and one warning against
Windows FXServer 38781. The [fixture and capture](../tests/fixtures/onesync-heli-health/)
cover a zero handle, a server-spawned helicopter, an automobile, and a
helicopter created and subsequently updated by an admitted ENet peer. The
update preserves custom body, engine, and gas tank health while changing
both rotors and all three scales, clearing both boom flags and the body
explosion flag, and turning the engine off. The output includes both Lua
entry points and their result counts and types.

Run `cargo test --locked --test resource_lifecycle matches_stock_helicopter_health_defaults -- --exact`
for the zero-handle comparison. To repeat the connected comparison, start
the fixture resource in OneSync loopback LAN mode with TCP and UDP sharing
one port. Use the pinned dictionary on Rust. After `HELI-HEALTH|ready`, set
`FX_HELI_HEALTH_ADDRESS` to that loopback address and run
`cargo test --locked drives_heli_health_comparison_peer -- --ignored`.
Compare the `HELI-HEALTH|` records and the tail rotor deprecation warning
with the stock capture after removing the stock console prefix and ANSI escapes.

## Aircraft controls and landing gear

The four helicopter control queries read the accepted helicopter control
node. Pitch, roll, and yaw decode signed magnitudes on a scale from -1 to
1. Throttle is unsigned on a scale from 0 to 2. `GetLandingGearState`
reads the optional three-bit helicopter gear state or the three-bit plane
game-state field. Helicopters without landing gear, other entity types, and
zero handles return gear state zero. The four control queries return single
Lua floats and the gear query returns a single Lua integer.

The two thruster throttle queries decode signed 9-bit magnitudes from the
helicopter control node, with a scale from -1 to 1. The next node update
retains these values if it omits the optional thruster fields.
`GetVehicleFlightNozzlePosition` reads an unsigned 8-bit plane control
field ranging from 0 to 1. A plane control update resets the nozzle to
zero when the optional field is absent. Each query returns one Lua
float, including zero for an absent entity or an unrelated entity type.

The [fixture and stock capture](../tests/fixtures/onesync-aircraft-controls/)
matched all 80 ordered query records and eleven markers between Windows
FXServer 38781 and Rust with both 13-bit and 16-bit clone IDs. Every query
checks the named Lua binding and its `Citizen.InvokeNative` hash. The
fixture covers a zero handle, server-created helicopter, plane, and
automobile, and both aircraft created and updated by an admitted ENet peer
with a player clone. The helicopter gear changes from 6 to 0 as the
optional field disappears. The plane gear changes from 5 to 2. The
thruster probes cover signed values, retaining those values without an
optional block, a modified nozzle with reversed throttle, and a nozzle
reset. Those three queries account for 30 of the records. GTA client
flight behavior is outside the comparison.

Run `cargo test --locked --test resource_lifecycle matches_stock_aircraft_control_defaults -- --exact`
for the zero-handle cases. For the connected comparison, stage the fixture
as the `aircraft_controls` resource in an isolated OneSync loopback LAN
server with matching TCP and UDP ports. Use the pinned dictionary on Rust.
After `AIRCRAFT-CONTROL|ready`, set `FX_AIRCRAFT_CONTROLS_ADDRESS` to the
loopback address and run
`cargo test --locked drives_aircraft_controls_comparison_peer -- --ignored`.
Compare the `AIRCRAFT-CONTROL|` lines after removing log prefixes and ANSI
escapes.

## Aircraft lock-on queries

`GetVehicleHomingLockonState` and `GetVehicleLockOnTarget` read the accepted
plane game-state node. The target resolves to the current script handle
for the replicated object ID. A missing target yields zero while the
mode can remain nonzero. Clearing lock-on resets both fields. The
decoder follows the negotiated width for the damaged-section mask, the
broken-section mask, and the target field. Only the low 13 damaged
section bits index the optional section health values.

Windows FXServer 38781 and Rust matched 13 Lua rows containing 52 named
and hash results, plus two markers, with one admitted ENet peer each.
The [fixture and stock capture](../tests/fixtures/onesync-aircraft-lock-on/)
cover zero, unrelated automobiles, the admitted player's live ped as
the target, an unallocated ID, resets, and the optional preceding damage
and rotor fields. Rust matched with 13-bit and 16-bit clone IDs. An
initial stock driver attempt timed out after the plane creation record.
The successful replay repeated that identical creation record once.
GTA V client targeting behavior and older game builds remain unverified.

Start the fixture in OneSync loopback LAN mode as `aircraft_lock_on` on
both runtimes. Use the pinned dictionary on Rust. After
`AIRCRAFT-LOCK-ON|ready`, set `FX_AIRCRAFT_LOCK_ON_ADDRESS` to the server's
loopback address and run
`cargo test --locked drives_aircraft_lock_on_comparison_peer -- --ignored`.
Compare the ordered `AIRCRAFT-LOCK-ON|` rows after stripping console
prefixes and ANSI escapes.

## Ped script task queries

`GetPedScriptTaskCommand`, `GetPedScriptTaskStage`, and
`GetPedSpecificTaskType` expose the accepted task state of a player or
ordinary ped by Lua name and hash. Specific task indices range from 0 to 7.
Before a task node arrives, the valid indices, command, and stage read as
zero. An accepted task node can clear the command to `0x811e343c`, the stage
to 3, and the task type to 531. Existing non-ped entities use those same
no-task values. An out-of-range index returns 531 for an existing entity
on the tested game build. A zero handle returns zero with the named or
explicit integer result and `false` with untyped hash dispatch.

Windows FXServer 38781 matched all 153 ordered Lua records with Rust in
both clone ID widths. An admitted ENet peer created a player clone and an
ordinary ped clone. The records cover a zero handle, a server-created
automobile, initial clone defaults, a signed script command and stage 6,
populated indices 0, 2, and 7, a player update without a task node, and
explicit clearing for both clone types. The selectors include nil, omitted,
boolean, float, and a wide integer. GTA V game-side behavior and older
game builds remain unverified.

Load the fixture resource on loopback. On stock, use
`+set onesync on +set sv_enforceGameBuild 3889`. On Rust, use `local_game`
and `local_onesync` with a OneSync dictionary, and run once for each value
of `local_onesync_extended_ids`. Set `FX_PED_SCRIPT_TASK_ADDRESS` to the
listener and run
`cargo test --locked --bin fxserver-rust drives_ped_script_task_comparison_peer -- --ignored --nocapture`.
The driver compares all Lua receipts against the checked-in reference.
[Fixture and stock records](../tests/fixtures/ped-script-task-queries/)

## Player wanted-state queries

`GetPlayerFakeWantedLevel`, `GetPlayerWantedLevel`,
`GetPlayerWantedCentrePosition`, `GetPlayerTimeInPursuit`, and
`IsPlayerEvadingWantedLevel` read the accepted player wanted-state node
by Lua name and hash. Missing player clones use zero levels, a zero
vector, pursuit durations of `-1`, and a false evasion flag. The
pursuit timer uses the reported difference between current and start
times, with a zero start yielding zero and a 32-bit wrapped difference
preserving the signed duration. When a pursuit ends, its duration
moves to the previous slot and survives later inactive updates.
The optional selector reads the low byte of a native scalar word.
The evasion flag can be set independently of the current level.
`Citizen.ResultAsVector()` returns all three center components.

Windows FXServer 38781 matched all 99 ordered Lua records with Rust in
both clone ID widths. An admitted ENet peer exercised the pre-clone and
initial-clone defaults, both levels, signed center coordinates, pursuit
transitions, wraparound, and nil, Boolean, integer, and floating-point
selectors. Each row covers the named, untyped hash, and explicit result
hash forms. The untyped center hash returned false when X was zero even
with nonzero Y and Z. Older game builds and actual gameplay that
generates these updates remain unverified.

Load the [fixture resource](../tests/fixtures/player-wanted-queries/)
on stock in loopback LAN mode with OneSync enabled and build 3889. On
Rust use `local_game` and `local_onesync` with the OneSync dictionary,
and repeat with and without `local_onesync_extended_ids`. Set
`FX_PLAYER_WANTED_ADDRESS` to the active listener after
`PLAYER-WANTED|ready`, then run
`cargo test --locked --bin fxserver-rust drives_player_wanted_comparison_peer -- --ignored`.
The driver compares all receipts against the checked-in reference.

## Entity attachment query

`GetEntityAttachedTo` and hash `0xfe1589f9` return the script handle for
the current attachment target. Player and NPC peds use the replicated ped
attachment node. Vehicles and objects use the physical attachment node.
The accepted attachment survives clone updates that omit its node, and an
explicit detach clears it. A zero source handle or missing target returns
zero by name and with `Citizen.ResultAsInteger()`, or boolean false through
untyped hash dispatch.

The [fixture and stock capture](../tests/fixtures/entity-attachment-query/)
contain 21 ordered queries and two markers that matched Windows FXServer
38781 with both Rust clone ID widths. One admitted ENet peer created a
player, ordinary ped, automobile, and object. The fixture checks each
entity before attachment, with a live target, after an omitted update,
with an unallocated target ID, and after detaching. It normalizes the
runtime's script handle only after checking that it matches the target's
network ID. Other clone families, older game builds, and GTA V client
attachment behavior remain unverified.

Start the probe resource on an isolated loopback OneSync LAN server with
GTA V build 3889. Bind TCP and UDP to the same port and configure the
pinned dictionary on Rust. After `ENTITY-ATTACHMENT|ready`, set
`FX_ENTITY_ATTACHMENT_ADDRESS` to the listener and run
`cargo test --locked drives_entity_attachment_comparison_peer -- --ignored`.
The driver asserts the ordered query results against the checked-in capture.

## Ped relationship group query

`GetPedRelationshipGroupHash` reads the signed 32-bit relationship-group
hash from the accepted ped AI node. The following decision-maker hash does
not affect the query. A node update can set or clear the group, while an
omitted node keeps the previous value. Before the first AI update, or
for an unrelated entity or a zero handle, the named binding and typed
hash call return zero. Untyped hash dispatch returns `false` for zero.

Windows FXServer 38781 and Rust returned the same ten Lua records, with
three return values per record, and two markers. One admitted ENet peer
created a player and an ordinary ped. The positive and negative group
hashes, omitted updates, and explicit clears matched with 13-bit and
16-bit Rust clone IDs. GTA V client behavior and older game builds
remain unverified.

Start the [fixture](../tests/fixtures/ped-relationship-group/) in OneSync
loopback LAN mode as `ped_relationship_probe` with GTA V build 3889. Use
the pinned dictionary on Rust. Set `FX_PED_RELATIONSHIP_ADDRESS` to the
listener and run
`cargo test --locked drives_ped_relationship_comparison_peer -- --ignored`.
Compare the ordered `PED-RELATIONSHIP|` lines in the separate server
logs after stripping console prefixes and ANSI codes.

## Vehicle ownership, repairs, steering, and neon

`HasVehicleBeenOwnedByPlayer`, `GetVehicleTotalRepairs`,
`GetVehicleSteeringAngle`, and `GetVehicleNeonColour` read the replicated
automobile and bike state. The bindings support the pinned hashes, including
integer pointers for the neon colour. An accepted appearance with no neon
lights returns three `-1` values.

Windows FXServer 38781 and Rust matched five ordered startup records. A real
FiveM GTA V Legacy 3889 client produced two matching live records. Both servers
observed player ownership, one repair, a steering angle of 14.9126 degrees,
and neon RGB values 151, 5, and 37. The server polls the accepted clone state
after the client identifies its vehicle, since steering updates and network
events can arrive on different ticks. The stock run returned false for all
four `GetVehicleNeonEnabled` selectors after the client enabled selector 0.

Run the live client and server resources in the same loopback configuration as
the vehicle appearance probe, then compare `DETAIL-LIVE` records.
[Startup and live vehicle detail fixtures](../tests/fixtures/onesync-vehicle-detail/)

## Vehicle headlights, neon selectors, and extras

The Lua bindings and hashes for `GetVehicleHeadlightsColour` (`0xD7147656`),
`GetVehicleNeonEnabled` (`0x684BDBF2`), and `IsVehicleExtraTurnedOn`
(`0x042098B5`) follow the Windows FXServer 38781 handlers.

- The headlights handler reads the colour only when the game-state node
  contains the standard-headlights flag. That branch resets the colour to
  zero, so both standard and custom headlights return integer zero.
- The neon handler reads the entity handle in the selector slot. Valid
  script handles are above the selector range, so all four queries return
  Lua `false`. The admitted-clone fixture checks that the neon RGB was
  received before it checks the selectors.
- The extras query reads the 16-bit disabled-extras mask from the vehicle
  appearance node. A clear bit at `extraId + 1` returns Lua integer `1`. A
  set bit returns `false`. The shift wraps at 32 bits on the pinned build.
  Omission supplies index zero through both Lua entry points. A vehicle
  without an appearance update starts with a zero mask. The handler
  reports a clear bit even for extra IDs the vehicle model may lack.

[Stock handlers](https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp)

Stock and Rust matched 36 Lua query records and four markers across the
[zero-handle, server-spawn, and admitted-clone fixtures](../tests/fixtures/onesync-vehicle-lights/).
The clone fixture admitted one loopback ENet peer on each runtime and
submitted the same automobile with custom headlights colour 5, active
left and front neon fields, neon RGB 151/5/37, and disabled mask `0x800a`.
The query covered extras on both sides of the mask and shift boundaries.

To repeat the zero-handle comparison, run
`cargo test --locked --test resource_lifecycle matches_stock_vehicle_light_defaults -- --exact`.
For the spawn and clone comparisons, install the chosen fixture as `probe.lua`
in an ordinary resource with `server_script 'probe.lua'`. Use OneSync in
loopback LAN mode and the same TCP and UDP port. The Rust server also needs
the pinned OneSync dictionary. For the clone fixture, wait for
`LIGHT-CLONE|ready`, set `FX_VEHICLE_LIGHT_ADDRESS` to the server's loopback
endpoint, and run
`cargo test --locked drives_vehicle_light_comparison_peer -- --ignored`.
Compare the records beginning with `LIGHT-SPAWN|` or `LIGHT-CLONE|` against
the corresponding captures.

## Client state bag writes

The admitted OneSync peer can update its own player bag and the bags of
entities it currently owns. Global bags remain server-owned. Queued
writes are rechecked against the player session and entity lifetime
before Lua dispatch and commit. Lua change handlers receive the sender's
OneSync slot and `replicated = true` before the new value is committed.
The existing scope rules control outgoing updates.

The pinned server advertises the V2 protocol and reads two little-endian
length-prefixed byte fields followed by MessagePack data. Its legacy
receive handler charges the packet budget and calls a decoder whose
body is excluded from the FXServer build. The Rust server likewise
meters legacy ingress without applying it and uses the legacy layout
for reliable outgoing updates on channel 1.
[Pinned packet definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/StateBag.h) ·
[Pinned rate policy](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/StateBagPacketHandler.cpp)

`sv_stateBagStrictMode` takes effect on receipt and permits server Lua
writes while suppressing both client packet types. The per-peer and
per-format defaults are 75 updates per second with a burst of 125,
150 updates per second with a flood burst of 175, and 128 KiB per second
with a data burst of 256 KiB. Server operators can set
`rateLimiter_stateBag_{rate,burst}`,
`rateLimiter_stateBagFlood_{rate,burst}`, and
`rateLimiter_stateBagSize_{rate,burst}`. Rust keeps the existing 16 KiB
state value limit and caps queued client writes at 256. Oversized values
within the wire budget are ignored. The transport disconnects an
over-budget peer with the state bag overflow message.

`cargo test --locked state_bag` exercises real loopback ENet admission,
V2 write and deletion, reliable outbound legacy packets, binary data with
an embedded NUL, the Lua callback's slot and previous value, global and
other-player isolation, stale ownership, session and entity ID reuse,
live strict mode, and limiter refill. The
[live comparison](#live-state-bag-comparison-fixture) verifies V2 with
Windows FXServer 38781. Legacy ingress is covered by the local ENet test.

## Live state bag comparison fixture

Use the [state bag probe resource](../tests/fixtures/onesync-state-bags/)
with an isolated Rust OneSync server and a registered Windows FXServer
38781 instance. Match the loopback configuration, game build 3889, a
two-slot OneSync server, disabled ambient population and normal initial
player spawning. Set `sv_stateBagStrictMode` to false. Use the same
two GTA V Legacy 3889 clients for each run. Start stock with
`+set onesync on +set onesync_population false`, and set
`local_onesync_population = false` on Rust. In the temporary stock resource,
copy `src/server/client_resources/spawn.lua` and declare it before `client.lua`
in the manifest. Rust includes the same spawn script with its local game
resources. Supply the stock registration key through `CFX_BENCH_LICENSE_KEY`
and the temporary configuration outside the checkout. The Rust startup test uses
`tests/state-bag-probe.toml` and validates that the server registrations
complete and the client script compiles.

After both clients spawn, the probe moves one player out of scope before
creating an automobile. The other player gets initial entity ownership.
The probe compares state delivery to the owner, replay on bucket entry,
attempted non-owner writes, accepted owner writes, ownership migration,
another scope reentry, and state and entity removal. The server logs
each matching callback's registration label, bag type, key, new and
previous values, reserved argument type and replication flag. A decoy
key and the player bag exercise both filters. The entity filter is
removed before deletion. The probe checks the server readback and asks the
clients to confirm the visible values. It records whether the attempted non-owner calls returned normally
and separately checks the server readback.

Require `STATE-BAG-PROBE|complete|state` in both server logs and check
for `STATE-BAG-PROBE|failed|` or Lua errors. Compare the ordered
`STATE-BAG-PROBE|change|`, `|write|` and `|visibility|` server
records, which omit run-specific IDs. Compare client records by named
step because the clients can log at different times.

For each rate trial use a fresh server and client session. Run the full
state probe in Infinity mode. For soft drops configure the limits before
the first state packet and use the fixed-slot fixture below. For a separate flood trial, use
`statebag_probe_rate 250` with the stock default rates. Compare the
accepted callback count, the connection outcome and the disconnect reason.
Keep client writes and the server tick settings equivalent and retain
the raw packet traces if the accepted counts differ. The client sends
distinct keys so that key reuse cannot hide writes from the count.

Windows FXServer 38781 and Rust produced the same 19 ordered server
records with two GTA V Legacy 3889 clients. This includes the startup
and completion markers, ten callbacks and seven case results. Both clients
confirmed deletion, and the observer received scope replay and wrote as
the new entity owner. A second Rust run produced the same trace.
[Matched trace](../tests/fixtures/onesync-state-bags/live_expected.log)

In the default-limiter trial, both servers accepted 125 of the 250
attempted V2 writes and disconnected the sender. Both clients displayed
`Reliable state bag packet overflow.` as the disconnect reason. Stock
also reported the reason through the server Lua `playerDropped` event.
The Rust comparison used the client log for the disconnect reason.
The separately configured soft-limit run was outside this comparison.

The GTA V Legacy 3889 clients negotiated V2 for client-originated writes.
The project owner closed the live legacy comparison because the available
clients send V2. The checked Rust ENet test sends both packet layouts,
checks that only the valid V2 write reaches Lua, verifies callback order
for bag and key filters and checks the outbound legacy write and deletion.
The limiter
test separately verifies independent packet-format budgets and strict
mode. Use `cargo test --locked state_bag` to run the local checks.

### Live state bag limit override

On 2026-12-12 Windows Rust release `3eb4307` ran `onesync-state-bags`
with two GTA V Legacy 3889 clients, fixed slots 128 and 127, 13-bit IDs
and population disabled on loopback. All 19 server records matched the
[saved trace](../tests/fixtures/onesync-state-bags/live_expected.log)
in order, including ten callbacks. The clients exercised non-owner
writes, transfer of ownership and deletion.

After `STATE-BAG-PROBE|complete|state`, run these server commands once.

```text
set rateLimiter_stateBag_burst 10
set rateLimiter_stateBag_rate 0
statebag_probe_rate 100
```

The older Rust-only run reported 10 of 100 accepted writes. Repeating
the commands on stock 38781 with Infinity, extended IDs, NAK and two
Legacy 3889 clients yielded 100 of 100. The
[stock handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/StateBagPacketHandler.cpp)
initialize their limiter pointers once. Rust now records the three limit
pairs on first use per protocol and server. Peers have individual budgets.
Strict mode still takes effect immediately. The Rust repeat matched all
19 stock lifecycle rows and the 100-of-100 result. Compare with
`python -B tools/onesync_delivery.py state-soft state.log`.

### Fixed-slot player bag visibility

On stock 38781 with fixed slots, the initial full probe timed out twice.
On the instrumented run, server readback showed both values. The owner
received the entity value but saw nil for the player value. The
[stock player setup](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L297-L308)
adds the owner as a live recipient only in big mode. A late connection
can still receive the [initial contents](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/StateBagComponent.cpp#L368-L379)
when no explicit targets exist.

Use [onesync_bag_scope](../tests/fixtures/onesync_bag_scope/) with the
same spawn script on both runtimes, fixed slots, NAK, population off and
13-bit IDs. Before startup set `rateLimiter_stateBag_burst 10` and
`rateLimiter_stateBag_rate 0.1` using `set`. Connect the second client
after `OBS|primary`. Wait for `OBS|count` and run
`python -B tools/onesync_delivery.py state-fixed server.log`.

All four observations matched with two GTA V Legacy 3889 clients per
runtime. The server set an initial player value for the first player before
the second connection. Only the late joiner saw it. Both saw the live global
value and neither saw a new player key. The server accepted ten of 100
distinct client writes in five seconds. The revision cutoff does not
preserve an older value overwritten between admission and the first
delivery tick. That race remains unverified.

## Reproduce with two Windows clients

Prepare the OneSync dictionary using the pinned source instructions in
[Local GTA V 3889 OneSync](local-onesync.md#start-the-server).
Start from `server.local-onesync.toml`, use an isolated loopback port and
resource directory, and place the
[fixture resource](../tests/fixtures/onesync_lua_events/) in that directory.
Set `start_resources = ["onesync_lua_events"]`. For this probe, set
`local_onesync_population = false` so ambient entities cannot interfere.
Launch the two existing FiveM clients with `-b3889` and `-cl2 -b3889`, a few
seconds apart so that their client logs are distinct, and wait for both
DevCon listeners.

```powershell
cargo run --release --locked -- C:\path\to\probe.toml
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30144 -ExpectedGameBuild 3889 -VerifyLuaGameplay
```

The client must report a targeted reply and the broadcast, exactly one
client must report bucket isolation, and both must report the same network
ID and all three replicated bags. Check server output for
`ONESYNC-LUA|vehicle`, `ONESYNC-LUA|canceled` and
`ONESYNC-LUA|removed-canceled`. Disconnect the reported vehicle owner to
exercise `ONESYNC-LUA|removed-vehicle`. Inspect the server and client logs
for `ONESYNC-LUA|unexpected` markers.

The pinned source contract is in the
[server event handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ServerEventPacketHandler.cpp),
[server RPC implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp),
[OneSync state](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp)
and [state bag component](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/StateBagComponent.cpp).


## Windows FXServer 38781 live gameplay comparison

Two GTA V Legacy 3889 clients ran the same gameplay fixture on
Rust and stock FXServer 38781 with ambient population disabled and the
same spawn script. Both direct fixed-slot runs used slots 128 and 127.
The clients received individually addressed replies and the broadcast.
Exactly one client confirmed bucket isolation. Both servers logged
vehicle creation, cancellation of the second vehicle and removal of
the canceled vehicle in that order.

The historical Rust fixed-slot run before the [player bag correction](#fixed-slot-player-bag-visibility) and both stock big-mode loss runs reported
all three bags to both clients after reentry. The stock fixed-slot run
timed out waiting for the bag observation. An instrumented repeat
showed that both stock fixed-slot clients could resolve the vehicle and
read its entity bag and the global bag. Neither client observed the
expected player-bag value during the ten-second polling window.

The Rust server logged `removed-vehicle` after the original owner
disconnected. In the stock big-mode ARQ run and the fixed-slot repeat,
the dynamic roster showed one remaining client after the owner
disconnected. Both runs ended the 12-second observation window without
a removal event. The fixture measured the notification. Subsequent
stock vehicle ownership and persistence are outside that measurement.
[Live mode and loss settings](onesync-wire.md#live-protocol-and-acknowledgment-comparison)

## Request-control filtering per entity

`SetEntityIgnoreRequestControlFilter` and hash `0x9f7f8d36` set an
entity's exception to `sv_filterRequestControl`. New entities start with
the exception disabled. The low byte of the second argument determines
the flag. An omitted or nil value clears it. The zero handle returns Lua
`false`. A successful call returns the stock integer `0x7fedcafe`.
Separate named and hash calls with a missing nonzero handle matched
the stock invalid-entity diagnostic.

An exception bypasses the selected filtering mode and strict bucket
lockdown for that entity's control requests. It still requires a live
non-player subject and a matching routing bucket when filtering is
enabled. Rust also retains its existing recipient ownership and scope
checks. V2 request forwarding never transfers ownership by itself.
Filtering mode 1 uses the existing player seat index and the configurable
settle timer. Modes 2 and 3 include player occupancy checks. Mode 4
denies requests without the per-entity exception.
[Pinned setter](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp#L1609-L1618) · [Pinned filter](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L7397-L7541)

Run the same [probe and capture](../tests/fixtures/entity-control-override/)
with loopback OneSync and the 3889 game build on both servers. Set
`FX_CONTROL_OVERRIDE_ADDRESS` to the server's loopback address and run
`cargo test --locked drives_control_override_comparison -- --ignored --nocapture`.
With two admitted peers, two player clones, and two automobile clones,
Windows FXServer 38781 and both Rust ID widths matched all 40 rows.
The rows contain 11 native result records, eight setup acknowledgments,
and 21 request decisions. The driver verified all 11 relayed packets
against the original bytes. The decisions cover modes 0, 2, 3, and 4,
strict lockdown, entity isolation, clearing the exception, player
clones, and routing buckets. Rust also tests player occupancy, settlement,
and removal and replacement of a clone. GTA client ownership behavior
and legacy game-event packets remain unverified.

## Remote synchronized scene permissions

`GetEntityRemoteSyncedScenesAllowed` and `SetEntityRemoteSyncedScenesAllowed`
use the entity's server-side allowlist value. It starts at zero. The setter
stores the low byte of the native argument. The getter returns one Lua
`false` for zero and one integer for a nonzero value. The setter returns one
`false` for the zero handle and one integer `0x7fedcafe` for a successful
mutation. The hash handlers preserve requested numeric results. Stock also
reported an invalid entity error for both named bindings with a nonzero
missing handle.

A V2 scene start checks every ped and non-ped participant before invoking
Lua or forwarding. An entity's owner may include it with permission zero.
An entity owned by another client needs nonzero permission. Unowned and
missing entities do not require permission. The attachment point and map
entries are outside the participant check. The four V2 scene events have
their stock Lua callback payloads, and `CancelEvent()` suppresses forwarding.
The transport keeps the existing routing-bucket and peer-scope checks.
[Pinned native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp#L307-L322) · [Pinned scene event](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L5987-L6220)

Run the same [probe resource and capture](../tests/fixtures/entity-remote-scenes/)
with loopback OneSync and the 3889 game build on both servers. Set
`FX_REMOTE_SCENE_ADDRESS` to the server's loopback address and run
`cargo test --locked drives_remote_scene_comparison -- --ignored --nocapture`.
The driver admits two ENet peers, creates two player clones and an
automobile, and compares 24 ordered records from Windows FXServer 38781.
They cover eight Lua native records, six event callbacks, and ten
forwarding decisions. The driver also compares five forwarded event bodies
byte for byte with the original sends. Rust uses the same fixture with
13- and 16-bit object IDs. GTA animation playback, older game builds, and
legacy game-event packet handling remain unverified.
