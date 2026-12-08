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
