# OneSync clone wire format

The codec targets GTA V and the CitizenFX revision
`8cbec36a01aedf659430869cddaee6ac1c949d08`, corresponding to the Windows
FXServer 38781 reference.

Client clone and acknowledgement payloads use a four-byte little-endian
message type followed by a raw LZ4 block with an external dictionary. The
client carries these payloads in `msgRoute` addressed to `0xffff`. The two
message type hashes use the lowercase hash variant.

Server clone and acknowledgement packets carry a case-sensitive message
type hash and a little-endian packed 64-bit frame header before a raw LZ4
block. The header stores a 56-bit frame number, a seven-bit one-based
fragment index, and a final-fragment flag in the low bit. Clone fragments
in a frame share the same frame number and carry complete records. Only
the final fragment has its flag set. Packet bit fields use
most-significant-bit order. The server sends these packets on the
unreliable data channel.

## Local NAK recovery

The local server defaults to negative acknowledgments. For a
valid missing-frame report, it retries a create that was sent in the
reported range and resends the current full sync state when its last
update fell in the range. A missing fragment is reported using the
same frame index for both ends of the missing range. A matching
removal is queued for retry, and reuse of that network ID remains
blocked for the recipient until the removal retry window allows it.

The regression tests send raw compressed client packets through
`OneSync::route` and decode the server's numbered, compressed clone
fragments. They omit a middle fragment and verify recovery of its
creates, omit a sync frame and verify the replacement's exact payload,
and omit a removal before reusing its ID with a new uniqifier. A late
positive create acknowledgment cannot clear an already scheduled
recreation. Lua player scope emits one enter and one exit across a lost
or retried creation.

Run `cargo test --locked server::onesync::replication` to reproduce
the deterministic wire tests. They exercise local NAK recovery
without launching a GTA V client. The
[live protocol comparison](#live-protocol-and-acknowledgment-comparison)
covers both stock acknowledgment styles under loss. The Rust server
can also select [positive acknowledgments](#local-arq-recovery).
[Pinned server NAK handling](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L4353) ·
[Pinned NAK packet declaration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/GameStateNAck.h)

## Local ARQ recovery

Set `onesync_automaticResend = "true"` under `[convars]` or enter
`set onesync_automaticResend true` in the console. The sixth byte of
the `msgFrame` body selects ARQ (1) or NAK (0). Changing style clears
pending frame history and schedules a fresh send for visible objects.
The client acknowledges creates and removals by ID and uniqifier in
`netacks`. Only a matching create acknowledgment makes a new remote
player eligible for event delivery. A frame acknowledgment alone
cannot retire a pending creation or removal.

Rust tracks the objects sent in the last 64 frames per observer.
A `gameStateAck` for a sent update confirms only the matching revision.
An ignored object gets a full update, and a recreation request schedules
a new create. Rust sends full snapshots and skips the supplied last-frame
baseline for ignored objects. The local retry intervals are ten frames
for creates and unchanged updates and six for removals. Pending removals
continue past the three-send NAK limit until acknowledged or until the
existing 1,800-frame expiry. These are local bounds. Exact resend timing
and live state convergence under loss still need a stock comparison.

Run `cargo test --locked --bin fxserver-rust arq_` to exercise style
changes over ENet, loss of create, update and removal acknowledgments,
stale and malformed reports, history expiry and virtual slot stability.
The [replay runner](#local-replay-without-a-game-client) accepts `--arq`.
Its game event fixture reads the other player's create and returns the
object and frame acknowledgments before checking delivery.

[Pinned frame format](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/Frame.h),
[style values](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/ServerGameStatePublic.h#L31-L35),
[acknowledgment format](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/GameStateAck.h),
[client acknowledgments](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/gta-net-five/src/CloneManager.cpp#L719-L746)
and [server processing](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L4486-L4586).

## Mode and packet widths

The server chooses the mode at startup and returns it in `initConnect`.
The pinned client reads `onesync_big` for player virtualization and
`onesync_lh` for the bit-width change independently. Rust maintains
the fixed-slot local OneSync mode and its 55-session capacity.
`local_onesync_extended_ids = true` sets `onesync_lh` and expands the
object ID pool to 65,534. The allocator keeps zero and 65,535 outside
the pool. The default pool supports IDs through 8,191.
[Pinned handshake](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp#L696)

The extended mode widens the clone and acknowledgment object ID fields,
the length fields in client sync-tree nodes, embedded standing and
occupied-vehicle references, and object IDs in request-control and
vehicle-component control events. It also widens the pinned 13-bit
fields in the replicated health and vehicle-state decoders and the
maximum health field in server ped creation. A 13-bit maximum in an
extended creation shifted the following fields. In a two-client test
five server peds initially received owners, returned positions near
(0, 0, 0) on the first update and lost ownership. Encoding 200 in 16
bits restored the ped on both clients in the
[gameplay comparison](onesync-transform-rpc.md#additional-two-client-effects-on-build-3889).
The fixed-slot creation still encodes 200 in 13 bits. The regression
test reads through the following flags in both formats.

Client IDs in clone records are always
16 bits. Clone payload byte lengths stay 12 bits. Server-issued grants
use the existing little-endian range layout. The transport and script
world share the same allocator. Client grants start from the low end
and server-created entities reserve IDs from the high end. The object ID and field width change follows the pinned
GTA V bit reader and writer.
[Pinned bit buffer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/RlMessageBuffer.h)

`cargo test --locked uses_the_advertised_clone_width` uses real HTTP
admission and two ENet peers for each mode. It checks the HTTP mode
bits, ENet slots 128 and 127, first object grants, acknowledgment bits,
and peer clone bits for both ID widths. The extended case reserves
lower IDs in the fixture and sends an admitted clone at ID 8,193
through the normal transport. Each mode also checks the server-created
automobile's ID and model hash in the outbound clone.
`cargo test --locked reads_extended_sync_tree_lengths` checks embedded
references that cross the 13-bit maximum.
`cargo test --locked gives_lua_the_extended_vehicle_component_reference_values`
checks the MessagePack arguments generated for Lua from an extended
vehicle-component request and reply.
[Pinned event readers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L5097)

## Local virtual player slots

`local_onesync_big = true` enables per-recipient slots on loopback.
The default remains fixed. Big mode accepts a configured maximum of
2,048 sessions. The 13-bit pool holds at most 2,047 initial grants of
four IDs each, so the last capacity step requires extended IDs. Later
object requests compete for the same pool.

Each client sees itself at 128. Other players receive slots from 127
down to 0, skipping 31, for at most 127 remote players per observer.
A player outside the bucket or distance scope releases its slot.
A retransmitted create keeps the original slot. The server queues the
name and slot announcement before sending the corresponding clone.
See the pinned [connection reply](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L730-L756),
[self announcement](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientRegistry.cpp#L213-L236),
[distance rules](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L1130-L1170)
and [virtual slot allocation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L1658-L1708).

Reproduce the local checks without GTA or a registration key.

```sh
cargo test --locked --bin fxserver-rust uses_the_advertised_clone_width
cargo test --release --locked --bin fxserver-rust big_mode -- --include-ignored --test-threads=1
```

Two HTTP/ENet peers exercise all four combinations of fixed or virtual
slots and 13- or 16-bit IDs. The larger transport test admits sessions
directly and holds 1,000 ENet peers on loopback, checks 4,000 distinct
initial IDs and rejects session 1,001. A separate simulation puts 1,000
player clones in 100 buckets of ten and builds one frame per observer.
It checks 9,000 remote creates against slot announcements and script
scope events, draining the event queue between observers. This does
not measure sustained tick rate, queue pressure or live gameplay.
The [two-client Rust run](#live-rust-virtual-slot-check) covers a separate
live session.

## Live protocol and acknowledgment comparison

Two GTA V Legacy 3889 clients ran the same
[Lua gameplay resource](../tests/fixtures/onesync_lua_events/) in stock
FXServer 38781 big mode with `onesync_automaticResend false` (NAK) and
`true` (ARQ). Both clients received slot 128 in `connectOK`, spawned,
and observed each other in both runs. Both runs completed the targeted
round trips and broadcast, vehicle creation, bucket isolation and
reentry, all three state bags, and cancellation and removal of the
rejected vehicle in the same server-side order.

The direct Rust and stock fixed-slot runs used slots 128 and 127 and
kept distinct player IDs. To reproduce stock fixed-slot mode on build
38781, set `+set onesync legacy +set onesync_enableInfinity false
+set onesync_enableBeyond false` on the command line. In this build,
`onesync legacy` alone retains the default Infinity setting. Use
`-ExpectedSlotMode Fixed` with the live pair helper. The Rust local
preset uses fixed slots.

The loopback proxy used 18 ms delay, 4 ms jitter, 3% random loss and
45 ms burst windows every 1,800 ms with seed 3889. At the final proxy
samples, NAK forwarded 10,258 datagrams and dropped 578, 250 during
bursts. ARQ forwarded 10,141 and dropped 561, 235 during bursts. These
are whole-session proxy counters. They include connection traffic and
the observation window after the gameplay checks.

To repeat, use the same spawn resource and disable ambient population.
Set `sv_endpoints` to the loopback proxy address on stock so ENet
crosses the proxy. Use separate ports for the proxy and the server:

```powershell
python -B tests/fixtures/local_onesync/udp_delay.py --port 30145 --backend-port 30146 --delay 18 --jitter 4 --loss 3 --burst-every-ms 1800 --burst-duration-ms 45 --seed 3889
pwsh -NoProfile -File tools/live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30145 -ExpectedGameBuild 3889 -ExpectedSlotMode Big -VerifyLuaGameplay
```

[Stock acknowledgment implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp)

## Live Rust virtual slot check

On 2026-12-12 Windows Rust release `3eb4307` ran two GTA V Legacy
3889 clients on direct loopback. The server used NAK, 13-bit IDs,
`local_onesync_big = true`, `local_onesync_population = false` and
`max_clients = 2`. Follow the [Lua gameplay setup](onesync-lua-gameplay.md#reproduce-with-two-windows-clients)
and run the pair helper with the virtual slot expectation.

```powershell
pwsh -NoProfile -File tools/live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30148 -ExpectedGameBuild 3889 -ExpectedSlotMode Big -VerifyLuaGameplay
```

Players 1 and 2 each received local slot 128 in `connectOK`, spawned,
and saw each other after reentry. Both clients received their targeted
reply and the broadcast. Player 2 reported isolation while in bucket 7.
Both reported the entity, player and global state values for the same
vehicle after reentry. The server logged vehicle 2 with owner 1, then
`canceled` and `removed-canceled` for the rejected creation. Neither
client nor the server emitted an unexpected gameplay marker.

These observations agree with the saved FXServer 38781 big-mode NAK
run above. The Rust session did not inject loss, measure remote slot
indices, test distance culling or exercise larger live populations.

## Client dictionary

Provide the raw 65,536 dictionary bytes as a local binary file. The reference
data is the sequence of byte entries in the pinned
[CitizenFX dictionary header](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h).
The expected SHA-256 is
`e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6`.
The applicable terms for upstream files are stated in the
[CitizenFX license](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/LICENSE).
This repository contains the verification digest and its own codec implementation.

## Local replay without a game client

From the repository root, supply the [verified dictionary](#client-dictionary).

```sh
python -B tools/onesync_replay.py path/to/dict.bin
python -B tools/onesync_replay.py path/to/dict.bin --arq
python -B tools/onesync_replay.py path/to/dict.bin --case game-event-policy
```

The runner builds the debug server and Rust test executable with locked
dependencies. Each run starts one resource in a temporary directory on
an ephemeral loopback port with LAN OneSync, build 3889, population off
and four available slots. It runs one ignored ENet test by name and
compares ordered marker lines with the checked-in reference. The game
event fixture receives only the two administrative command grants it
needs. Registration and listing tokens are excluded from the child
environment. The runner exits unsuccessfully on a peer failure, timeout,
missing or extra record, or unexpected value. The
[RPC inventory](onesync-transform-rpc.md#full-rpc-inventory-comparison)
verifies both intentional RemoveBlip differences separately at each width.
Use `--case rpc_inventory` to run the named and hash calls alone.

The subsequent [13 additional game event cases](onesync-game-events.md#gta-v-events-on-build-3889)
bring the total to 1,474 matched rows in each acknowledgment mode
on Windows with both ID widths. Both modes also checked the same four
intentional native RemoveBlip differences. The ENet driver exercises
the native fallback. The [client resource comparison](onesync-transform-rpc.md#repeated-blip-removal-after-reconnect)
runs separately in GTA.

On 2026-12-13 Windows NAK and ARQ each matched 1,448 rows over both
ID widths. Each mode also verified four intentional RemoveBlip differences.
Compared with the 984-row run, each width adds 78 V2 game event rows
and 154 matching RPC rows. During concurrent release compilation and GTA
loading one earlier ARQ scan stopped before all RPC packets arrived.
The inventory driver now waits for 76 packet bodies and 78 Lua results
per invocation form, with a 12-second deadline and a brief duplicate
check. Both full runs and three more ARQ inventory runs passed. Each
additional ARQ run matched 308 rows and checked the four differences.

The fixtures cover entity creation, release, attachments, event policy,
arrays, aircraft controls and lock-on, boat condition, train deletion,
ped relationships, task resets, protection, player control, vehicle
access, movement, physics and combat tasks. The entity release fixture
compares [all three release reads](onesync-server-entities.md#entity-release-state-query)
after replication processes deletion and before the removal callback.
The earlier timing-dependent capture remains available for comparison.

On 2026-12-12 Windows Rust revision `27feaca` matched 478 fixed records
at each ID width across 17 fixtures (956 comparisons, 34 runs). The
three separate immediate deletion reads returned false, false and
integer 0 at each width. The saved connected stock run returned false,
integer 1 and integer 1. The earlier stock run had all three unset.

The 2026-12-12 Windows ARQ check repeated all 34 runs per mode,
including a rerun on integrated revision `7948f78bd`. Both
NAK and ARQ matched 956 fixed records each, with the same separate
deletion timing differences above. The game event policy peers sent
create and frame acknowledgments in ARQ mode and matched 11 records at
each ID width. Other fixtures check existing behavior with the server
mode selected and do not simulate a full ARQ client.

These are server and wire checks. Actual gameplay and a fresh execution
of FXServer 38781 require separate sessions.

## Synchronized arrays

GTA V array handlers 4 (dispatch incidents) and 7 (sticky bombs) each accept
50 elements with up to 128 payload bytes per element. A client update carries an 8-bit handler,
16-bit element index, 16-bit byte length, and the element bytes. The
reliable channel 0 server reply carries the same handler, the 16-bit
owner network ID, a 32-bit element index, a 32-bit byte length, and
the element bytes. Multibyte fields are little-endian. The server
meters input per peer at 75 updates per second with a burst of 125.

Each routing bucket holds independent elements. The first update with a
nonempty payload assigns ownership to the submitting client. A zero-byte
update by the owner or an owner disconnect releases the element. Pinned
FXServer sends only elements with a live owner, so release does not
emit a standalone packet. The server replays live elements to late peers
in the bucket and discards data for empty buckets.

The packet layouts and owner checks follow the pinned
[declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/net-packet/include/ArrayUpdate.h),
[server handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L3915-L4094),
and [GTA V sender](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/gta-net-five/src/CloneExperiments_ArrayHandler.cpp#L46-L101).
The local ENet test covers a binary element, bucket isolation, late replay,
and replacement after the owner leaves. A focused test covers release,
rejected foreign writes, the burst, and retry after a failed enqueue.

An isolated Windows comparison of FXServer 38781 and Rust release
`2a8f080` matched all 12 ordered observations with four admitted ENet
peers on each runtime. Handler 4 forwarded a binary element containing a
NUL at index 49 and handler 7 forwarded 128 bytes at index 0. Both
packets traveled on reliable channel 0 and reached the late peer. The
sender received no echo, the other bucket used its own element, and an
update by a second peer could not replace the first owner's element.
Explicit release and disconnect each stayed silent and allowed a new
owner to publish.
[Ordered stock observations](../tests/fixtures/onesync-array-wire/stock.log)

To reproduce the wire comparison, start the
[`array_wire` fixture](../tests/fixtures/onesync-array-wire/) on a
private LAN loopback server with GTA V Legacy 3889, non-big OneSync and
population disabled. Start both runtimes independently and set
`FX_ARRAY_ADDRESS` to each server's loopback address in turn. Run
`cargo test --locked --bin fxserver-rust drives_stock_array_comparison -- --ignored --nocapture`.
Compare the `ARRAY-COMPARISON|` output in order. The server fixture
records the four peers' bucket assignments as `0, 7, 0, 0`.

A follow-up added a fifth connection after the first left. Stock and
Rust matched [15 ordered observations](../tests/fixtures/onesync-array-wire/stock.log)
in both fixed and Infinity mode with NAK. The replacement received the
handler 7 write after departure, no older handler 4 value during 350 ms,
then the next handler 4 write. Delivery is tracked per server slot, while
write ownership and the wire sender remain player IDs. A never-used slot
still receives both existing values. These are admitted ENet peers.

The separate real-client trial connected two GTA V Legacy 3889 processes
to Rust through a passive loopback relay. Both players spawned. With
population disabled, creating a dispatch incident returned false and
incident ID zero. A projectile task left the player's ammunition
unchanged. The relay recorded no array update from either action. The
stock rerun stalled while the primary client was waiting for its Rockstar
launcher process, before DevCon became available. A real GTA comparison
still requires an action that emits an array update and an observable
result on the receiving client.
[Rust client observations](../tests/fixtures/onesync-array-wire/rust-live.log)

## Culling overrides

The named Lua bindings store squared radii in the OneSync world. An entity
override takes precedence over the observing player's override. Zero
clears an override, and a negative player radius leaves the old value in
place. The distance comparison uses the horizontal plane and excludes an
entity at the exact override boundary. Bucket isolation still applies.

Without an override, the Rust streaming path keeps its existing 424-unit
entry and 480-unit exit distances. It still keeps remote player peds and
the local occupied vehicle in scope within the same bucket. An occupied
remote vehicle is exempt from the override in the supported non-big mode,
consistent with stock's default vehicle setting. A player that owns an
entity's world-grid sector can also receive the clone beyond its culling
radius. The sector lookup uses the recipient's routing bucket.

Run `cargo test --locked lua_culling_overrides_change_one_sync_clone_scope`
to exercise a real Lua startup with two registered OneSync peer identities.
The test checks override priority, a negative player radius, exact boundary
removal, reset, bucket isolation, and the world-grid exception.

An initial run with two GTA V Legacy 3889 clients per runtime matched all
eight records on Windows FXServer 38781 and Rust `73caa49`. The client
observed the vehicle with a five-unit radius in its world-grid area.
Routing bucket isolation removed it, and returning to the same bucket
restored it. The vehicle remained visible in both runtimes after attempting
to cross the distance boundary with population enabled. Stock reported
virtual client slots, while Rust used fixed slots.

The [live culling fixture](../tests/fixtures/onesync_culling_live/) enables
population and holds the observer at the spawn point. The other player
creates and moves the vehicle. Server records check that this player
retains ownership and that the vehicle reaches the requested position.
Start the repository spawn script before the fixture client script on
stock. Let the primary 3889 client spawn before connecting the secondary,
then collect the ordered `CULL|` records from the server.

The controlled rerun matched all eight [ordered records](../tests/fixtures/onesync_culling_live/live_expected.log)
on Windows FXServer 38781 and Rust `d173fef` with two GTA V Legacy 3889
clients on each runtime. Both used fixed slots 128 and 127 and 13-bit
object IDs. Stock used `onesync legacy`, `onesync_population true`,
`onesync_enableInfinity false`, and `onesync_enableBeyond false`.
Rust used `local_onesync_population = true`.

The observer saw the remote vehicle at approximately 25 units with an
entity culling radius of 5 because it was in the observer's world grid.
At approximately 453 units, the entity override hid the vehicle.
Clearing it and setting the player's override to 500 made the vehicle
visible again. Moving the vehicle back restored near visibility, and
the bucket change removed and restored it. The creating player retained
ownership at every step.

## Regular resource event limits

An admitted peer gets 50 client-to-server Lua events per second with a
burst of 200. While that first bucket is empty, excess events use the
75-per-second flood allowance with a burst of 300. Exhausting both
buckets disconnects the peer. Accepted events also consume the byte
allowance of 128 KiB per second with a burst of 384 KiB, counting the
name without its terminator plus the payload. Overrunning the byte
allowance disconnects the peer immediately. Rust retains its existing
application event name cap.

The constants and outcomes follow the
[pinned server event handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ServerEventPacketHandler.cpp).
Local checks exercise the two count buckets, byte accounting and a
two-peer ENet session where the over-limit peer is the only one removed.
The [live FXServer 38781 comparison](latent-resource-events.md#live-resource-event-comparison)
recorded a difference in callback counts before the queue change.
The [live Rust retest](latent-resource-events.md#live-queue-retest)
matched both the disconnect reason and the 200 callbacks. The
[local override tests](latent-resource-events.md#event-limits-and-lua-delivery)
use separate counters per peer.
