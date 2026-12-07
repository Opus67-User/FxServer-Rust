# Latent resource events

The server accepts legacy `msgReassembledEvent` and V2
`msgReassembledEventV2` packets from admitted ENet peers. A complete upload
feeds the existing resource event dispatcher with the sender's authenticated
player ID. The Lua resource still has to call `RegisterNetEvent` before it
receives the event.

`TriggerLatentClientEvent` packs MessagePack arguments for an individual
player or all current players. The lower-level
`TriggerLatentClientEventInternal` also accepts an explicit payload length and
is registered at hash `0x70B35890`. The server sends V2 fragments on ENet
channel 1 with unreliable fragmentation. It paces the transfer at the requested
byte rate, uses 25,000 bytes per second for non-positive rates, and retries
unacknowledged fragments.

`sv_enableNetEventReassembly` defaults to true. A false value suppresses
incoming fragments and outgoing transfers. A disabled Lua call issues the
compatibility warning. Transfer state belongs to the individual connection,
so disconnecting also releases partial reassembly and outstanding sends.

The local server caps the MessagePack payload at 1 MiB and the name at 1,024
bytes. Each direction has up to 16 concurrent transfers and a byte budget of
twice the maximum encoded event size per connection. Incoming fragments
reserve space based on their declared count and release it on completion or
expiry. A bounded cache tracks completed IDs for two minutes after the last
acknowledgement. Outbound scheduling checks for at most 16 sends per connection
every 20 ms. These are local transport limits. Stock's larger payloads,
configurable pending limits, and exact high-rate pacing remain open.

## Verification

`cargo test --locked server::latent_events` checks the legacy bit-packed
envelope and ACK, reservation and expiry, pacing, retransmission, and ACKs for
unsent fragments. The
`serves_player_commands_and_resource_events_between_two_enet_clients` test starts
a Lua resource and admits two local UDP/ENet peers. It sends a 4,500-byte string
with NUL bytes in reordered and duplicate fragments, verifies the
targeted Lua reply and authenticated source, reconnects a recipient with the
same net ID while a send is unacknowledged, and verifies the convar in both
directions and broadcast through the native hash.

Zero latent scenarios were compared with an executable FXServer 38781 or a
GTA V client in this milestone. Live testing is tracked in
[TODO.md](../TODO.md).

Pinned reference [packet declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/ReassembledEventPacket.h),
[fragment scheduling and reassembly](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/EventReassemblyComponent.cpp),
and [server native and packet sink](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp).
