# Server-owned OneSync entities

The local GTA V Legacy 3889 OneSync preset supports all eight type names for
`CreateVehicleServerSetter`: automobile, bike, boat, heli, plane, submarine,
trailer, and train. `CreateObjectNoOffset` creates a server-owned object with
the specified position and initial physics flag. A successful call immediately
returns a script handle and reserves a network object ID from the high end of
the same pool used for client grants. An entity can exist with no connected clients. Its owner reads as
`-1` until a nearby player in its routing bucket is eligible to own the clone.
The script runtime queues `serverEntityCreated` separately from
`entityCreating` and `entityCreated`.

The server serializes the initial vehicle model, mission population type,
creation token, position, heading and resource ownership into the GTA sync
tree. Server-created objects use the high-resolution sector position encoding.
Client-created objects and doors also enter the clone pipeline. Door positions
come from their creation nodes. The first owner and nearby peers receive a clone
through the existing OneSync frame path. State bags follow the entity's scope. A server-owned
vehicle survives when the owner leaves and an eligible client can take
ownership later. Lua deletion removes the clone and its state bag and keeps
a server-reserved ID out of the free pool until recipient removal tracking
ends.

`GetEntityOrphanMode` and `SetEntityOrphanMode` support modes 0 (default),
1 (delete on the first owner's disconnect), and 2 (retain without an owner).
For entities created by a client, mode 1 refers to the first client that
created the clone even if another client now owns it. A server-created
entity has no client first owner. The supported entity types continue to
accept owner-originated deletion in mode 2.

## Evidence

The startup fixture exercises all eight vehicle types and object creation
before any peer connects. It checks creation event delivery, the ownerless result, handle and
network-ID lookups, routing bucket changes, orphan mode, invalid arguments,
and deletion. The replication fixture checks the serialized clone header and
vehicle creation data, per-bucket scope, state bag visibility, owner-only
updates, migration after disconnect, and ID reuse after removal. A separate
fixture covers orphan policy after transfer and after the first owner has
already left. Additional fixtures check the first clone for every vehicle
class, the server object creation fields and position, and client door
admission, bucket visibility, and deletion.

```powershell
cargo test --locked server_vehicle
cargo test --locked server_owned_clone
cargo test --locked orphan_policy
cargo test --locked server_spawn
cargo test --locked server_objects
```

These fixtures exercise the Rust Lua and clone paths using local protocol
records. Non-finite or out-of-range spawn coordinates return zero.
Follow-up live scenarios include water and aircraft streaming, real door
movement, and train chains. Linked-train removal, simultaneous migration,
and orphan policy propagation require chain handling. The five added named
bindings are tracked independently from `Citizen.InvokeNative` hash coverage.

## Live creation, ownership, and deletion

Windows FXServer 38781 and Rust `716ad6c` matched all eight ordered probe
records with two GTA V Legacy 3889 clients per server. The servers ran on
loopback with population disabled and eight configured client slots. Rust
used fixed client slots 128 and 127. Stock reported virtual slot 128 for
both clients with its default infinity flags. The test spawned a Blista
and a barrel from server Lua. Both
clients resolved the expected model for each network ID and read the
replicated state bag values. The server observed an owner from the connected
pair for each entity. After explicit deletion, both clients stopped
resolving either network ID.

Install the [fixture](../tests/fixtures/onesync_server_owned_live/) as a
resource and start it on both runtimes. Use `onesync legacy` and
`onesync_population false` on stock, and enable `local_game` and
`local_onesync` with the clone dictionary on Rust. On stock, include the
[spawn script](../src/server/client_resources/spawn.lua) before the fixture
client script. Connect both clients, wait for `OWNED|done` in the server
console, and compare the `OWNED|` lines against the
[ordered records](../tests/fixtures/onesync_server_owned_live/live_expected.log).

## Live orphan policy

The [client-created vehicle fixture](../tests/fixtures/onesync_orphan_live/)
uses the same population-disabled setup and runtime slot modes. Include
the repository spawn script before the fixture client script on stock.
Let the primary 3889 client spawn before connecting the secondary. The
primary creates three instances of the same vehicle and the server
applies orphan modes 0, 1, and 2. Wait for
`ORPHAN|disconnect-now` and disconnect the primary client. The server and
secondary client report the result for each mode.

The Windows FXServer 38781 [capture](../tests/fixtures/onesync_orphan_live/live_expected.log)
recorded that modes 0 and 2 transferred to the remaining client. Mode 1
removed the vehicle on the first owner's disconnect. The three vehicles
were visible to the second client before disconnect. They were unoccupied.

The initial Rust comparison matched five of seven records. It removed
the default-mode vehicle along with the mode 1 vehicle. Rust `34b5abb`
now transfers a visible vehicle to an eligible peer on disconnect before
cleaning up the departing player's remaining clones. The repeated live
run matched all seven ordered records, including the second client's
visibility and the server's ownership after the disconnect.

Pinned references are [vehicle setters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerSetters.cpp),
[vehicle tree definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h),
[entity setters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp),
and [server clone management](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp).

## Object and ped creation

Windows FXServer 38781 creates `CreatePed` peds on the server even when
no clients are connected. The ped is immediately available by handle
with the supplied model, position, heading, and resource, mission
population type, and no owner. The Windows handler ignores ped type and
network flags. Rust uses the ped clone schema for creation, sector
position, orientation, and script information.

`CreateObject` dispatches a reliable creation RPC to the client whose
focus is closest in three dimensions. `CreatePedInsideVehicle` uses an
admitted client with a player ped and translates the supplied vehicle
handle to its network ID or to its pending creation token. Rust selects
the lowest player source when equivalent candidates exist. Both
client-assisted calls return a temporary script handle before the
corresponding clone arrives. The clone's token resolves that handle
when the clone type and selected peer match. Rust shares the 15-second
pending reservation limit with `CreateVehicle`. When there is no
eligible client for `CreateObject` or the vehicle argument to
`CreatePedInsideVehicle` is invalid, the named function returns integer
zero and the untyped hash call returns `false`.

The [loopback fixture](../tests/fixtures/onesync-entity-creation/) matched
six normalized Lua records and the startup marker on stock FXServer
38781 and Rust. It compares immediate ped state through the named and
hash paths, failure results, pending handle existence, and final network
IDs, types, and owners. The original `DoesEntityExist` result was
normalized from stock integer `1` and Rust boolean `true`. Before clone
creation the two servers both rejected a network-ID lookup of a pending
handle. Both creation RPC payloads matched after ignoring opaque
creation token values. The client with the player ped received both RPCs,
and the second admitted peer without a ped received neither.
Stock used 16-bit clone IDs. Rust passed at both 13 and 16 bits.
Separate Rust tests cover focus altitude, wrong-owner and wrong-type
clones, and server-generated ped creation and update data.

On 2026-12-12 two local ENet peers exercised the updated Rust server at
each ID width. All seven saved lines matched at 13 bits and again at 16
bits, including the startup marker. Each run delivered two creation packets
and resolved two handles. The fixture now also asserts the raw named result
(integer `1` or boolean `false`), default hash result and explicit integer
result for server peds, pending creations and resolved handles. These new
assertions ran on Rust only. The saved lines normalize existence and cannot
establish raw result parity on their own.

Install the fixture as the `entity_create_probe` resource, ensure it at
startup, and allow two loopback connections in GTA V build 3889 mode.
For Rust, enable local game and OneSync with its compression dictionary
and run once with each `local_onesync_extended_ids` setting.

```powershell
$env:FX_ENTITY_CREATION_ADDRESS = '127.0.0.1:46588'
cargo test --locked drives_entity_creation_comparison_peer -- --ignored --nocapture
```

Compare the captured `ENTITY-CREATE` lines with the fixture's
`expected.log` and confirm the test's `ENTITY-CREATION-WIRE` summary.

### Live entity placement

On 2026-12-10, the [entity placement fixture](../tests/fixtures/onesync_entity_placement_live/)
matched all 13 ordered records on Windows FXServer 38781 and Rust release
`2a8f080`. Each runtime ran with two GTA V Legacy 3889 clients, loopback
OneSync, fixed slots, and population disabled.

- Both clients resolved the server-created ped and vehicle by network ID
  and verified their types and models. The ped was within 3 m on each axis
  of its requested position.
- The first client created two networked barrels using `CreateObject` and
  `CreateObjectNoOffset` at a requested Z of 31 m. The client measured
  31.4849 m and 31.0000 m on both runtimes. The server and both clients
  confirmed the placements within 0.1 m per axis, and the server confirmed
  that both objects belonged to the first client.
- The server resolved the handle from `CreatePedInsideVehicle` to the
  seated network ped. Both clients and the server confirmed the driver's
  seat relationship in both directions.

Install the fixture as `entity_placement_probe`. For stock, copy
[`spawn.lua`](../src/server/client_resources/spawn.lua) into that resource
and declare it as a client script before `client.lua`. For Rust, use
`local_game = true`, `local_onesync = true`, and the OneSync compression
dictionary. Disable population on both servers. Start two fresh 3889
clients for each runtime and connect the second after
`ENTITY-PLACEMENT|client-ready|1`. Extract the `ENTITY-PLACEMENT|` lines
in order and compare them with
[`live_expected.log`](../tests/fixtures/onesync_entity_placement_live/live_expected.log).
A trial that reused the Rust client processes for stock failed during
content download. The recorded runs used fresh clients for each runtime.

## Live clone type comparison

Install the [clone type fixture](../tests/fixtures/onesync_clone_types_live/)
as `clone_types_probe` with ambient population disabled and dynamic door
creation enabled. Run Windows FXServer 38781 with legacy OneSync, Infinity
and Beyond disabled, and game build 3889. Prepend the repository's
[`spawn.lua`](../src/server/client_resources/spawn.lua) to the stock
fixture manifest. On Rust, enable local game and OneSync with the 3889
compression dictionary and use the built-in spawn resource.

Join the loopback server with two fresh GTA V Legacy 3889 client processes.
The fixture checks the script model and horizontal position for a boat,
helicopter, plane, trailer, object, and door. Both clients check for the same
network ID in scope and again after deletion. The trailer owner changes
routing bucket while the other client remains in scope. For the train case,
both players move to the freight track and the first creates a mission train.
The fixture checks the engine and first carriage together, including their
links, controller change after moving the owner out of the bucket, and
removal. Compare the ordered `CLONE-TYPES` records through the completion
marker.

On Windows, two fresh GTA V Legacy 3889 clients per runtime completed the
initial fixture on stock FXServer 38781 and Rust release `2a8f080`. Eighteen of
twenty ordered rows matched, including fourteen of sixteen assertion rows.
Both clients saw the helicopter, plane, trailer, object, door, train engine,
and linked first carriage. The trailer migrated to the other player. Every
removal matched. The Rust boat matched the server model, type, and position
and was observed by the first client. The second client did not report the
expected boat in scope, and the sampled server owner was not a test player
after the observation window. Rust also timed out waiting for the engine and
its first carriage to share the second player's controller after the first
player moved to another bucket.
[Stock records](../tests/fixtures/onesync_clone_types_live/stock.log) ·
[Rust records](../tests/fixtures/onesync_clone_types_live/rust.log)

A follow-up on stock FXServer 38781 and Rust debug `935d35a` matched all
23 ordered rows, including 18 assertions and five setup or completion
records. The fixture waited for mutual player visibility before comparing
the plaza boat, then added a boat at a marina where both clients could
read the waterline. Both boats streamed and were removed on both clients.
The controller of the linked train engine and first carriage changed to
the remaining player on both runtimes after the original owner changed
bucket. The portable fixture includes both boat locations.
[Stock follow-up](../tests/fixtures/onesync_clone_types_live/followup-stock.log) ·
[Rust follow-up](../tests/fixtures/onesync_clone_types_live/followup-rust.log)

Rust assigns the whole observed train chain to a player in the train's
bucket once the current controller leaves that bucket. The reassignment
moves each car's network ID grant and keeps the existing handles and
first-owner identity. The focused regression checks that migration waits
until the destination has received the linked cars, then transfers both
without changing their IDs. The full Windows debug and release suites
each passed 246 tests.
[Pinned stock scope and train reassignment](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L2484-L2577)

## Train state queries

The ten train queries read the GTA V build 3889 train state node from
type-13 clones. `GetTrainCarriageEngine`, `GetTrainBackwardCarriage`, and
`GetTrainForwardCarriage` resolve network IDs to current script handles.
The engine has no forward result and the caboose has no backward result,
even when those links are present in its node. Missing links return zero
through the named wrappers. Before a train receives its first state node,
its scalar fields use their default values. Named cruise speed returns a
float and untyped hash calls return its native integer word. Truthy flag
results return the Lua integer `1`.

Windows FXServer 38781 and Rust returned the same 100 ordered Lua results
with one admitted ENet peer each. The fixture covered a missing handle,
engine, caboose, a train without its state node, and a replicated update.
It compared both named and hash calls, including link resolution, positive
and negative cruise speed, and changes to direction and station stopping.
The fixture logs link results as network IDs to compare script handles
allocated independently by each server. Rust matched with both 13-bit and
16-bit clone IDs. GTA V client behavior and train chain migration remain open.

Install the [`native_train_state` fixture](../tests/fixtures/onesync-train-state/native_train_state/)
on both servers and use GTA V build 3889 with OneSync enabled. Use LAN mode
on stock. Bind TCP and UDP to the same loopback port on each runtime. The
driver uses the clone ID width advertised during admission. Compare the
`TRAIN-STATE|` lines in the two server logs after stripping console prefixes.

```powershell
$env:FX_TRAIN_STATE_ADDRESS = '127.0.0.1:41633'
cargo test --locked drives_train_state_comparison_peer -- --ignored
```

## Linked train deletion

`DeleteTrain` is available by Lua name and hash `0x523ba3da`. The
server marks the supplied entity for removal. A linked train resolves
its engine and follows the backward carriage chain. It stops at a
missing link or an already visited object ID. A train without a usable
engine link still removes the starting carriage. Both entry points
return boolean false under the default Lua result mode.

The [fixture and stock capture](../tests/fixtures/onesync-train-deletion/)
matched eight Lua rows and two markers on Windows FXServer 38781 and
Rust with both clone ID widths. An admitted ENet peer created a
linked engine and caboose and a separate train without its state node.
Deleting via the caboose removed both linked members. Deleting the
separate train by hash removed that train as well. The checks observe
server registry removal. GTA V rendering, chain migration, and the
train-specific rules of `DeleteEntity` remain separate.

Run the fixture as `train_deletion_probe` with the same loopback and
build settings as the train query comparison. Set
`onesync_distanceCulling false` on stock, then point
`FX_TRAIN_STATE_ADDRESS` at each listener and run
`cargo test --locked drives_train_deletion_comparison_peer -- --ignored`.
Compare the ordered `TRAIN-DELETE|` rows.

## Boat condition queries

`DoesBoatSinkWhenWrecked`, `IsBoatAnchoredAndFrozen`, and `IsBoatWrecked`
are available by Lua name and through `Citizen.InvokeNative` by hash.
For an invalid handle each returns `false`. A valid automobile returns
numeric `1` for `DoesBoatSinkWhenWrecked` and `false` for the other two.
For a boat, sinking corresponds to wreck action 2 and anchoring corresponds
to the replicated locked-to-XY flag.

The pinned source checks whether the sink timer is zero for
`IsBoatWrecked`. Windows FXServer 38781 also returns `false` when the
movement-resistance flag is enabled, whether the node carries a resistance
value or omits it. With that flag clear, both raw timer encodings
`0x0000` and `0x2000` yield numeric `1`. The no-update boat starts
with the same numeric `1`. Rust follows the executable results.

All 96 ordered Lua query records and 16 completion markers matched stock
with an admitted ENet peer and both Rust clone ID widths. The probes covered
a zero handle, a server-spawned automobile, a live boat before any condition
update, and 13 owner updates with different timers, wreck actions, anchoring,
and resistance encodings. See the [normalized stock capture](../tests/fixtures/onesync-boat-condition/stock.log).
GTA client rendering and sinking physics remain unverified.

To reproduce, copy the [fixture resource](../tests/fixtures/onesync-boat-condition/native_boat_condition)
into both resource directories, include the stock system resources, and
start both fixtures on isolated loopback ports. Set `onesync on`,
`onesync_distanceCulling false`, and `sv_enforceGameBuild 3889` on stock.
The culling setting keeps the boat relevant because the local driver does
not create a player clone. Enable `local_game` and `local_onesync` in the
Rust configuration, configure the [OneSync dictionary](local-onesync.md#start-the-server),
and run once for each value of `local_onesync_extended_ids`.

```powershell
$env:FX_BOAT_CONDITION_ADDRESS='127.0.0.1:46536'
cargo test --locked drives_boat_condition_comparison_peer -- --ignored --nocapture
```

Use the active listener port for each run. Compare the ordered suffixes
starting at `BOAT-CONDITION|` in the separate server logs with the stock
capture. The final marker is `BOAT-CONDITION|timer-and-resistance.complete`.

## Entity radius query

`GetEntitiesInRadius` and hash `0xdffba12f` query the OneSync registry.
The last named argument is a dense sequence of signed 32-bit model hashes.
The hash entry point takes its MessagePack array and byte count, followed
by `Citizen.ResultAsObject2()`. An omitted or undecodable filter matches
all models. Entity type 1, 2, or 3 selects peds, vehicles, or objects.
Other types return an empty Lua sequence. An entity's squared distance
must be strictly below the squared radius. The optional ordering uses
distance or the registry's creation order.

The [fixture](../tests/fixtures/entity-radius-query/probe.lua) creates
four server-owned automobiles across two models, including a vehicle on
the radius boundary and another above the center. The [stock capture](../tests/fixtures/entity-radius-query/stock.log)
records 17 Windows FXServer 38781 queries and the completion marker that
matched Rust, including a query after deletion. Set OneSync on, use GTA V build
3889, include the stock system resources, and start this file as a server
script in a resource on each runtime. Compare the ordered `RADIUS|` lines.
The Cargo test exercises the startup queries using the same resource and
a test OneSync registry. Connected or seated peds, objects, and ties
between distances need separate stock comparisons.

## Entity release-state query

`HasEntityBeenMarkedAsNoLongerNeeded` is available by Lua name and hash
`0x9c9a3be0`. It reads the replicated random-ambient population type
or the entity's pending removal state. Zero returns false by name and
with untyped hash dispatch, or 0 with `Citizen.ResultAsInteger()`.
A removed handle is invalid once the entity leaves the registry.

The [fixture](../tests/fixtures/onesync-entity-release/) covers an admitted
ENet peer's mission, random-ambient, and parked vehicle clones, a zero
handle, and a server-created mission vehicle. On 2026-12-13 Windows 38781
and Rust matched all 20 records per ID width. One initial stock peer
timed out after the mission rows. A fresh fixed-slot run completed,
as did Infinity. Random ambient returns numeric 1, mission and parked
return false.

The [original immediate run](../tests/fixtures/onesync-entity-release/immediate-38781.log)
returned false, 1, 1. Replication can run between any two Lua calls.
The replay now waits for DoesEntityExist to become false in the same
script turn before testing the named, raw and integer forms. This
bounded test-only poll fails on timeout. All three forms return 1
while removal is pending. No timing exceptions remain in the comparator.

The [phase probe](../tests/fixtures/onesync_delete_phases/) separately
samples eight vehicles with no peers. Start it alone on a fresh OneSync
server and compare OBS lines with stock.log. Each tuple contains the
named result, raw result, integer result and existence. The probe
alternates the first two calls on immediate reads. Before the fix Rust
lost the flag before dispatch in seven trials and missed the polling
window once. After the fix all 25 rows matched per width. The immediate
sample was false, false, 0, 1 in these runs. The pending and entityRemoved
samples were 1, 1, 1, false. After yielding and again 150 ms later the
handle was invalid. The protected calls intentionally produce invalid
entity diagnostics on stock. This establishes phase behavior, without
guaranteeing which phase an unsynchronized read will observe.

Start the fixture as `release_probe` with OneSync on, LAN mode and game
build 3889. Bind TCP and UDP to a shared loopback port and configure the
pinned dictionary on Rust. After `ENTITY-RELEASE|ready`, set
`FX_ENTITY_RELEASE_ADDRESS` to that endpoint and run
`cargo test --locked drives_entity_release_comparison_peer -- --ignored`.
Compare the `ENTITY-RELEASE|` lines after stripping stock console prefixes.
