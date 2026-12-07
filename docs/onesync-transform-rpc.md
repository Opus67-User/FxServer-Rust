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

## Evidence

`cargo test --locked routes_lua_transform_rpcs_to_current_owner_over_enet`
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
