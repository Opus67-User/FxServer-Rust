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

Rust now admits the 49-byte type-8 clone that revision `6a85507` rejected.
The placement is registered for network and script handle lookup and uses
the normal deletion path. Its type classification excludes it from both
the vehicle and object pools. The placement's own creation node supplies
the coordinates used for scope.
[Pinned placement tree](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h#L4409-L4417)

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
returns a zero vector for that handle. The Rust CLI test also checks the
diagnostic for an unknown nonzero handle.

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
The selector native remains open.

Run the live client and server resources in the same loopback configuration as
the vehicle appearance probe, then compare `DETAIL-LIVE` records.
[Startup and live vehicle detail fixtures](../tests/fixtures/onesync-vehicle-detail/)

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

For each rate trial, use a fresh server and client session and wait for
the state probe to complete before entering `statebag_probe_rate 100`
in the server console. Lower `rateLimiter_stateBag_burst` and its
refill rate to expose soft drops while allowing the trial to stay below
the flood threshold. For a separate flood trial, use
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

The Rust fixed-slot run and both stock big-mode loss runs reported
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
