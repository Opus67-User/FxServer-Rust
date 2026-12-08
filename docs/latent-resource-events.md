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

The [live comparison](#live-resource-event-comparison) covers ordinary
and latent delivery to two GTA V Legacy 3889 clients.

Pinned reference [packet declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/ReassembledEventPacket.h),
[fragment scheduling and reassembly](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/EventReassemblyComponent.cpp),
and [server native and packet sink](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp).


## Live resource event comparison

Windows FXServer 38781 and Rust each ran the same
[resource](../tests/fixtures/onesync_network_events/) with two GTA V Legacy
3889 clients, fixed slots 128 and 127, the same spawn script, direct
loopback connections, and ambient population disabled. Ten case records
matched. The [normalized trace](../tests/fixtures/onesync_network_events/live_expected.log)
also includes the startup and completion markers.

- The three indexed regular events arrived in order from the authenticated
  sender. Their nested MessagePack table retained integers, floats, false,
  an array, and a string containing NUL. The Lua-only event ran locally
  once and the client could not trigger it. The targeted reply went to
  the sender only, and both players observed the broadcast. The two
  peers acknowledged their broadcasts in a different order between runs.
- The latent upload arrived from the sender with all 12,288 bytes intact,
  including NUL and non-UTF-8 bytes. The other player received the targeted
  download and both players received independent broadcasts at the
  configured 12,000 bytes per second. The companion MessagePack data
  matched at all applications. Exact transfer timing was outside the comparison.
- A separate 540-event burst disconnected the sender on both servers
  with `Reliable network event overflow.` Stock delivered 200 callbacks
  to Lua while Rust delivered 128 in each of two runs. Rust uses a bounded
  network-to-Lua queue in addition to the packet-rate budget. The
  recorded Lua callback count measures delivery after queuing.

Use `tests/network-event-probe.toml` for the fixture startup test.
For the live run, enable local game and OneSync on Rust, supply the
reference dictionary, and start `onesync_network_events`. On stock,
disable Infinity and Beyond for fixed slots and add the repository
`spawn.lua` as the first client script in the temporary fixture
manifest. Set max clients to two and keep the endpoints on loopback.
Run `tools/live_fivem_pair.ps1` with `-ExpectedGameBuild 3889` and
`-ExpectedSlotMode Fixed`. Inspect `NETWORK-PROBE|` records on both
consoles. After `complete|true`, run `network_probe_rate` once at
the server console for the burst trial and record the client's
disconnect reason separately from the server callback count.
