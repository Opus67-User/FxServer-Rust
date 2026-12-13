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

## Local transfer limits and pacing

The server reads `sv_netEventReassemblyMaxPendingEvents` at player
admission. The default is 100 incoming transfers. Both packet formats
share this count. Zero rejects new transfers. Values from 1 through
254 set a finite count. Invalid values fall back to 100 at startup
and leave the previous setting unchanged at runtime.
`sv_netEventReassemblyUnlimitedPendingEvents` disables the count limit
for new connections. The local memory and cache limits remain active.
See [target registration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp#L442-L467).

Each direction has a per-peer byte budget of twice the maximum encoded
event size. The payload cap remains 1 MiB and the name cap is 1,024
bytes. The outgoing queue holds up to 16 events per peer. Incoming
fragments reserve space based on the fragment count and release it on
completion or expiry. The receiver tracks up to 8,192 transfer IDs.
Completed IDs expire after two minutes without another acknowledgment.

V2 sends use the full 2,047-byte fragment size to calculate the interval
in whole milliseconds, with a minimum of one millisecond. Each tick
allows up to 100 ms of catch-up, 64 fragments per transfer and 1,024
across peers on that transport. The scheduler rotates through peers
and transfers when the budget runs out. At the end of a pass it waits
250 ms before retrying unacknowledged fragments. The no-progress
timeout is the greater of 120 seconds and four fragment intervals.
See [pinned scheduling](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/EventReassemblyComponent.cpp#L550-L785).

Run `cargo test --locked server::latent_events` for deterministic checks.
With a simulated 10 ms gap between input fragments, legacy and V2
delivered 1,048,576 bytes on the final fragment and withheld a payload
one byte larger. With a 10,000,000 B/s request, the simulated V2 sender
emitted 19, 64 and 1 fragments at 20, 120 and 140 ms, totaling 171,948
bytes. It resumed at 392 ms after a tick at 390 ms. These are local
scheduler tests. Stock allows larger packets and Rust only sends V2.
A timed stock transfer and disconnect comparison remains open.

## Event limits and Lua delivery

The following live settings use the prefix `rateLimiter_` and the
suffixes `_rate` and `_burst`. For example, `rateLimiter_netEvent_burst`
sets the number of immediately available ordinary event tokens.
Each peer has separate budgets for ordinary and completed latent events.

| Setting family | Rate per second | Burst | Applies to |
| --- | ---: | ---: | --- |
| netEvent | 50 | 200 | Ordinary events and completed latent events |
| netEventFlood | 75 | 300 | Events over the count limit |
| netEventSize | 131072 | 393216 | Ordinary event name and payload bytes |
| latentEventFlood | 150 | 175 | Incoming V2 data fragments |
| latentEventAckAbuse | 100 | 200 | Unrecognized V2 acknowledgments |
| latentEventAckAbuseFlood | 500 | 1000 | Excess unrecognized V2 acknowledgments |
| stateBag | 75 | 125 | State bag writes |
| stateBagFlood | 150 | 175 | Every state bag attempt |
| stateBagSize | 131072 | 262144 | Accepted state bag bytes |

Rust keeps a separate local legacy fragment budget of 150/s with a
burst of 175. Only V2 writes enter the Lua state bag handler.
See the pinned [ordinary event](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ServerEventPacketHandler.cpp#L20-L54),
[V2 fragment](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ReassembledEventPacketHandler.cpp#L127-L183)
and [state bag](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/StateBagPacketHandler.cpp#L201-L315)
handlers.

Run `cargo test --locked server::transport::tests::event_limits`.
Three two-peer tests change the limits after admission, disable refill
and send four distinct values. Lua observes values 1 and 2. Values 3
and 4 are throttled. The fifth attempt disconnects only the sender.
The observer delivers one value before and one after that disconnect.
Each case checks four ordered Lua callbacks.

A fourth test holds Lua processing until the sender disconnects after
a 540-event burst. With the default burst sizes and refill disabled,
the 64-entry queue delivered 64 callbacks. The 256-entry queue delivered
200 callbacks before `playerDropped` with the expected overflow reason.
This test controls the timing independently of the earlier live run.
The shared queue can still fill during simultaneous bursts. Larger
queued payloads can consume more memory. Fresh live comparisons with
FXServer 38781 remain open.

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
  recorded Lua callback count predates the [queue change](#event-limits-and-lua-delivery).

### Live queue retest

On 2026-12-12 the Windows release build of `3eb4307` ran
`onesync_network_events` on loopback with two GTA V Legacy 3889
clients, population disabled, 13-bit IDs and fixed slots 128 and 127.
The clients spawned and saw one another. All 12 normalized records
matched the saved capture, including ten case results and the two
markers. The 12,288-byte binary value was checked on upload, targeted
download and both broadcast recipients.

After completion, `network_probe_rate` sent 540 ordinary events with
default limits. The Lua counter reported 200 after five seconds. The
server drop callback and sender log reported
`Reliable network event overflow.`. The roster count fell from two to
one. The count and reason match the earlier FXServer 38781 observation.
This was a new Rust run against saved evidence. The earlier 128-callback
result still describes the old queue.

For the override, start a fresh server and wait for
`NETWORK-PROBE|complete|true` before entering these commands.

```text
set rateLimiter_netEvent_burst 10
set rateLimiter_netEvent_rate 0
set rateLimiter_netEventFlood_burst 600
set rateLimiter_netEventFlood_rate 0
network_probe_rate
```

Both override sessions matched all 12 baseline records. The first
reported zero accepted events after five seconds. A fresh run reported
ten. Both rosters still contained two players at measurement time.
Those historical captures lacked dispatch markers. The zero count
alone cannot identify where delivery stopped.

### Reliable event limits after initialization

The updated client logs `NETWORK-SENDER|begin|540` before the loop and
`NETWORK-SENDER|queued|540` after the last local call. These markers
verify local dispatch. Server acceptance is measured separately. On a fresh Windows 38781 session
with two GTA V Legacy 3889 clients, fixed slots and NAK, both markers
appeared. Entering the four settings above **after** the baseline left
the original limits in place. The sender disconnected for reliable
network event overflow. The observer stayed connected and the resource
reported 200 accepted events. The [pinned server handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ServerEventPacketHandler.cpp)
initializes the three reliable event limiters once. Rust now records
those limits on first use per game host and accounts for each peer
separately. The latent path remains separate.

Both Rust trials logged both sender markers, matched the 12 baseline
records and dropped only the sender with the same reason. The roster
fell to one on all three servers. During concurrent replay work the first
Rust run counted 202 accepted calls. A fresh repeat counted 200 and
matched all 14 records. The comparator still rejects 202. The configured
50 events per second can replenish one token every 20 ms, but without
per-packet arrival times the cause of the two extra callbacks is unknown.
The earlier zero and ten counts were recorded before this fix.

Check one UTF-8 server log per run with the following commands.

```sh
python -B tools/onesync_delivery.py network-default default.log
python -B tools/onesync_delivery.py network-default late-override.log
python -B tools/onesync_delivery.py network-soft historical-soft.log
```

The checker compares the network baseline as a multiset and the burst
records in order. It rejects the zero count. After the soft result it
allows one client exit or server quit marker. Check the roster separately
before teardown. See also the [state bag override](onesync-lua-gameplay.md#live-state-bag-limit-override).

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
