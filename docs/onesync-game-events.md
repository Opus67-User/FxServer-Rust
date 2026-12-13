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

## Stock V2 routing checks

Windows FXServer 38781 and Rust matched nine routing decisions with two
admitted loopback ENet peers. Sound and script entity state packets both
relayed with default settings, both stopped relaying when their convars
were set to `false`, and both relayed again when set to `true`.
The `block_net_game_event` and `unblock_net_game_event` commands change
the server's block set by event name and use the standard command ACEs.
Blocking the sound event with its lowercase name stopped only that event.
Unblocking with its uppercase name allowed it again. For each
relayed case, the receiving peer checked the sender ID and the original
event header and payload byte for byte. This probe measures the
server's forwarding decision with empty payloads.

Two additional records cover `NETWORK_CLEAR_PED_TASKS_EVENT` with a
valid ped ID. The server decodes the negotiated 13- or 16-bit ID and the immediate bit
and dispatches `clearPedTasksEvent` with the sender's decimal net ID
as a Lua string and a table containing integer `pedId` and Boolean
`immediately`. Both runtimes forwarded the deferred event unchanged.
The fixture canceled the immediate event, and neither runtime forwarded
it. The admitted peers checked the callback types, ID values and relay
bytes. These observations cover Lua and server forwarding. A fixed
13-bit encoding in the first test made stock read ped ID 8 for ID 1
with extended IDs. Using the negotiated width matched all eleven rows
with both ID widths.

Copy the [fixture](../tests/fixtures/game-event-policy/) to the resources
directory as `game_event_policy` and start it on a loopback LAN server
running non-big OneSync with game build 3889. Grant
`resource.game_event_policy` the `command.block_net_game_event` and
`command.unblock_net_game_event` ACEs for this isolated probe. Point
`FX_GAME_EVENT_POLICY_ADDRESS` at that server's loopback address and run
`cargo test --locked drives_game_event_policy_comparison -- --ignored --nocapture`.
Repeat with equivalent settings on the second runtime and compare the
133 `GAME-EVENT-POLICY` rows.
For the extended-ID repeat, use stock OneSync On with Infinity and
Beyond enabled, and enable `local_onesync_extended_ids` in the Rust
configuration.
[Recorded stock decisions](../tests/fixtures/game-event-policy/stock.log)

### GTA V events on build 3889

On 2026-12-13 two admitted local ENet peers per server compared
Windows FXServer 38781 with Rust. Fixed slots and Infinity share the
same normalized 133-line capture. The probe verifies the sending player,
cancellation and the entire forwarded packet body.

Nine additional calls exercise eight Lua callbacks.

| Callback | Observations |
| --- | --- |
| `giveWeaponEvent`, `removeWeaponEvent`, `removeAllWeaponsEvent` | Signed hash, negative quantity, pickup flag, ped ID and cancellation of the last call |
| `weaponDamageEvent`, `weaponDamageReply` | Explicit vehicle target with optional fields, inferred player ped with repeated recipient and missing ID, canceled reply |
| `fireEvent` | Nested arrays, entity reference, optional coordinates and cancellation |
| `explosionEvent` | Signed type, extended coordinates, flags and optional data |
| `startProjectileEvent` | Optional vectors, sequence and final low byte |

These nine rows compare floats at five decimal places. For inferred
targets the driver verifies the assigned ped ID in both fields before
replacing it with `recipient`. The [stock fire parser](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L4841-L4937)
serializes v4 and v12 without assigning them. In two stock runs v12
changed with identical input. The fixture checks the Boolean types only.
Rust uses the optional-position flag for v4 and false for v12.

Thirteen more payloads matched on 38781 and Rust at both widths.

| Family | Additional cases |
| --- | --- |
| Give | Zero, maximum positive quantity and negative zero |
| Damage | Object, basic vehicle, component, explicit ped with action data and long f112_1, and an empty reply |
| Fire | Empty, one ground record, and seven declared records capped to five |
| Projectile and explosion | Minimal payloads with the optional blocks absent |

The expanded checks use two admitted ENet peers and build 3889. The
same five-decimal float formatting and Boolean-only checks for v4 and
v12 apply. The test compares every serialized field and verifies
forwarding or cancellation separately. Earlier 97-line runs did not
include these thirteen cases.

The next 23 records cover all 14 remaining combinations of attachment,
optional integer, RGB and opacity for particle effects, the seven other
respawn flag triples, and two scripted task boundaries. Both stock
runs agreed. Before the fix all 14 new particle rows differed in Lua
numeric types. Stock emits integer 10 for maximum scale and integers
0 and 1 for the opacity endpoints. The Lua fixture checks math.type
before formatting fractional values. The shared gameplay scalar
serializer preserves that distinction for particle fields too.

The final 69 records exercise 67 relay-only names and two denied
events. The 67 include 64 newly recognized names and three previously
supported projectile updates. The vehicle blow-up request stays blocked
and the phone event is disabled by default. These isolated synthetic
payloads test server routing. They are never sent to a game client.
Unknown hashes remain excluded. Other builds, legacy packets, arbitrary
field combinations and effects inside GTA need separate observations.

### Scripted tasks and particle effects

The [expanded fixture](../tests/fixtures/game-event-policy/) matched 19
records per mode in fresh fixed-slot and Infinity NAK comparisons with
two admitted peers per runtime. Four additional rows check
`givePedScriptedTaskEvent` and `ptFxEvent`. The task uses a 16-bit
entity ID in both modes and a 10-bit task ID. The particle effect
uses a negotiated ID only for the attached variant. The Lua probe
records all 23 values with fractional fields rounded to five places.
It cancels the attached effect and the second task. The driver
checks that the other two packets arrive byte-for-byte unchanged.
The stock Z rotation was 33.05418. Scaling by the precomputed
single-precision step before subtracting 1700 reproduced it.
See the pinned [particle parser](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L5840-L5967)
and [task parser](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L6279-L6297).
Actual rendering, task execution and untested field combinations remain open.

### Respawn request and reply

The earlier probe matched all 15 records in both fixed-slot and Infinity
NAK sessions against Windows 38781 with two admitted ENet peers. Four rows
exercise `respawnPlayerPedEvent` and `respawnPlayerPedReply`. The Lua handler
checks the sender via its return event. The request has three integer
coordinates, signed 32-bit fields, the 13-bit or 16-bit f70 reference, four
booleans and three optional integers. Omitting the optional block gives
three zeros. Replies expose `respawnFailedResult`. The fixture cancels one
request and one reply and compares the two forwarded packet bodies. An
initial Infinity experiment using a 13-bit reference shifted the remaining
fields on stock. The corrected probe uses the negotiated width.
See the [pinned parser](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L5500-L5573).
This verifies Lua and wire behavior only.

The [per-entity request-control comparison](onesync-lua-gameplay.md#request-control-filtering-per-entity)
also matched 21 forwarding decisions on stock and Rust, including filter
mode changes and bucket isolation. Actual GTA client effects, legacy
packets and additional callback
families remain in [TODO.md](../TODO.md).

Pinned reference [packet declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/NetGameEventPacket.h),
[server handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/NetGameEventPacketHandler.cpp),
and [Lua callback definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp).
