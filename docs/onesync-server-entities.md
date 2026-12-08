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
