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

## Entity release-state query

`HasEntityBeenMarkedAsNoLongerNeeded` is available by Lua name and hash
`0x9c9a3be0`. It reads the replicated random-ambient population type
or the entity's pending removal state. Zero returns false by name and
with untyped hash dispatch, or 0 with `Citizen.ResultAsInteger()`.
A removed handle is invalid once the entity leaves the registry.

The [fixture](../tests/fixtures/onesync-entity-release/) covers an admitted
ENet peer's mission, random-ambient, and parked vehicle clones, a zero
handle, and a server-created mission vehicle. Fifteen query records and
two markers matched with both Rust clone ID widths. Windows FXServer 38781
returns numeric 1 for the ambient clone, and false for the other live
clones. Three calls immediately after `DeleteEntity` observed a race with
the stock removal queue: an initial run returned false for all three
calls; the connected run switched from false to true between the name
and hash calls. Rust marks the entity as pending removal synchronously.
No fixed parity result is asserted for those three calls.

Start the fixture as `release_probe` with OneSync on, LAN mode and game
build 3889. Bind TCP and UDP to a shared loopback port and configure the
pinned dictionary on Rust. After `ENTITY-RELEASE|ready`, set
`FX_ENTITY_RELEASE_ADDRESS` to that endpoint and run
`cargo test --locked drives_entity_release_comparison_peer -- --ignored`.
Compare the `ENTITY-RELEASE|` lines after stripping stock console prefixes.
