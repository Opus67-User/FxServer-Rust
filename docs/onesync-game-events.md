# OneSync game events

`msgNetGameEventV2` vehicle component control requests and replies have
cancellable Lua callbacks. Both callbacks take the authenticated sender's
decimal net ID as a string and a table. They use `AddEventHandler` like
other server-generated events.

| Callback | Table fields |
| --- | --- |
| `vehicleComponentControlEvent` | `vehicleGlobalId`, `pedGlobalId`, `componentIndex`, `request`, `componentIsSeat`, `pedInSeat` |
| `vehicleComponentControlReply` | `isGranted`, `componentIsSeat`, `pedGlobalId` |

When a handler calls `CancelEvent()` during dispatch, the server drops that
game packet. Otherwise it forwards the original header and payload on ENet
channel 1 with the authenticated sender prefixed. Each listed recipient
receives at most one copy and must share the sender's bucket. Replication must
have scheduled the sender's player clone for that recipient. The server checks
these conditions again after Lua
dispatch. A reused player ID cannot inherit an event addressed to its earlier
session.

The admitted sender has a game-event budget of 200 packets per second with a
burst of 300. The server reads three policy convars during routing.

| Convar | Default |
| --- | --- |
| `sv_enableNetworkedSounds` | `true` |
| `sv_enableNetworkedPhoneExplosions` | `false` |
| `sv_enableNetworkedScriptEntityStates` | `true` |

The integration test
`dispatches_cancellable_game_events_to_lua_before_forwarding` starts a Lua
resource and admits three loopback ENet peers. Two peers send player clones.
The test checks the Lua request table, in-handler cancellation, the
authenticated source on the forwarded packet, duplicate-target suppression,
bucket isolation, the reply table and packet, and the live sound policy. The
decoder tests also check the existing request-control header and the three
policy defaults and overrides.

Zero scenarios have been compared with the FXServer 38781 executable and
GTA V in this milestone. Additional event decoders, legacy packets, the
stock request-control filter modes, and administrative event hash blocking
remain in [TODO.md](../TODO.md).

Pinned reference [packet declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/NetGameEventPacket.h),
[server handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/NetGameEventPacketHandler.cpp),
and [Lua callback definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp).
