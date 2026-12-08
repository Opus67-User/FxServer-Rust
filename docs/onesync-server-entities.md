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
records. No FXServer 38781 executable records or GTA V clients were used for
this milestone. Non-finite or out-of-range spawn coordinates return zero.
Follow-up live scenarios include water and aircraft streaming, real door
movement, and train chains. Linked-train removal, simultaneous migration,
and orphan policy propagation require chain handling. The five added named
bindings are tracked independently from `Citizen.InvokeNative` hash coverage.

Pinned references are [vehicle setters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerSetters.cpp),
[vehicle tree definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h),
[entity setters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp),
and [server clone management](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp).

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
