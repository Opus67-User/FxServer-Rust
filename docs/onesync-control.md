# OneSync ownership and entity lifetime

These checks use Windows FXServer 38781 and GTA V Legacy 3889 on loopback.
Both game processes ran on the server host. The server and both clients
reported their observations separately. Each match is limited to the recorded
transition, client build and traffic conditions.

## Handoff under repeated control requests

Windows FXServer 38781 marks each relevant recipient for a forced update
[at the point of reassignment](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L2615-L2638).
Rust previously used a single flag to hold RPCs until the new owner synced
and to schedule its owner notification. An early sync could unblock the
RPC and suppress the outgoing control update in the same tick. The two
decisions are now separate. A recipient retains the notification through
a missed NAK frame or an ignored ARQ response. An old acknowledgment
cannot retire a new assignment. The new owner receives an empty update
instead of an old transform.

### Two GTA clients

Run [onesync_handoff_live](../tests/fixtures/onesync_handoff_live/)
with the fixed-slot ARQ settings below. Connect the observer first, then
the creator after `PROBE|primary`. Wait for `CHECK|done` on a fresh
server. Both game clients use build 3889. Run the comparator on each log.

```sh
python -B tools/onesync_control.py handoff stock.log
python -B tools/onesync_control.py handoff rust.log
```

The clients exchange the same frozen cone 16 times. Each new controller
writes a numbered state value. The server issues a move after either
100 or 850 ms, waits 1100 ms, requests both views, then waits for both
replies before requesting another pair. Each client tracks changes in
local control and remote ownership every rendered frame. The replies
include that change counter. Client clocks are local to each process.
The comparator requires 64 distinct ordered samples, a stable counter
across each pair, the expected server and client owners, position and
state. It rejects missing replies and disagreement.

The ownership change alone matched all 16 stock steps with 64 samples.
No pair spanned a frame-observed change or showed two controllers.
These observations do not prove which transition produced the earlier
one-off report or exclude changes between sampled frames.

### Four admitted peers

On a fresh loopback server start [onesync_owner_group](../tests/fixtures/onesync_owner_group/)
alone with eight slots, population off and NAK. Use a disposable server.
The resource drops its fourth test peer. Set `FX_OWNER_GROUP_ADDRESS`
to its loopback IP and port in the test process and run the following
commands once with fixed slots and once with big mode.

```sh
cargo test --locked --bin fxserver-rust drives_four_peer_ownership_comparison -- --ignored
python -B tools/onesync_control.py group server.log
```

The first peer creates a vehicle before three other peers join. All four
supply player clones. After 1 transfers to 2, a request by former owner 1
to hand the vehicle to 3 leaves it with 2. Peer 2 transfers to 3 and
3 transfers to 4. After 4 disconnects, three candidates remain and 1
regains ownership. The original owner stays 1. All six rows matched stock
in each mode. These are ENet clients with controlled inputs. This test
does not measure four running GTA instances or all distance ties.

### Live train

Use [onesync_clone_types_live](../tests/fixtures/onesync_clone_types_live/)
with fixed slots, ARQ and `set train_handoff 1`. Connect the second
player after `PROBE|primary`. Disconnect only the indicated player at
`PROBE|disconnect`. Compare with `python -B tools/onesync_control.py train server.log`.

All six observations matched. Both players saw the linked engine and first
carriage. A request on the carriage left both with player 1. After player
1 disconnected both moved to player 2. That client still saw the link and
server deletion removed both handles. No successful voluntary carriage
takeover was observed in this run.

### ARQ retry cadence

The 38781 [sync tick](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L885-L914)
has a nominal 20 Hz cadence with ordinary sends. Rust now schedules
unconfirmed creates, unchanged updates and removals by elapsed time
with a 50 ms interval. This is independent of the number of network
polls. Changed payloads retain the existing distance gates. A test polls
at one-millisecond intervals and checks both sides of each deadline.

In the fixed-slot ARQ control fixture the first create replacement took
203 ms on the pre-change binary, 62 ms after the change and 47 ms on
stock. Removal replacements took 109, 63 and 47 ms respectively. These
are single loopback traces from the observer proxy. The three
intentional losses were verified and all 65 control rows matched after
the change. The different poll intervals and frame numbering remain
observable. The per-recipient delivery frame and the upstream source
frame can still diverge.

### Returning to a routing bucket

The [audit resource](../tests/fixtures/audit_onesync/) isolates the
two extra occupied IDs in the [earlier rectangle comparison](server-audit-comparisons.md#rectangle-and-object-counts).
In a new paired run with lifetime logging, vehicles from attempts 1 and
3 stayed in buckets 101 and 103 on stock. After the player left,
the stock client no longer had a local copy. The Rust client retained
control long enough for the fixture's delayed cleanup to delete both
vehicles. The two denied attempts created no lasting vehicles.

Rust now culls a non-player owner's copy across buckets, retaining the
server entity and its reservation. The culled owner cannot send clone
writes, deletes or transfers for it. Returning to the original bucket
recreates the clone, including ARQ retries until creation is acknowledged.
See [stock owner relevance](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L1216-L1241)
and [out-of-scope removal](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L1498-L1539).

Set `audit_lifetimes 1` before starting the resource. Use one fresh
client per server and follow the private-server setup below. At
`AUDIT|bounds`, issue `onesync_showObjectIds` and then
`onesync_clearArea` with the four printed coordinates within four seconds.
At `AUDIT|remaining` issue `onesync_showObjectIds` once more. Wait for
`AUDIT|done` and run `python -B tools/onesync_control.py lifetimes server.log`.

All 25 fixed-slot NAK observations matched. The counters went from
8/64 to 5/64 on both servers. The five object handles produced 00110
in fixture order. The player regained both vehicles in their original
buckets and final cleanup left both pools empty.

For Infinity with ARQ use the same commands and compare with
`python -B tools/onesync_control.py lifetimes-big server.log`.
The first Rust run had 8/36 and 5/36 against 8/16 and 5/16 on stock.
The [stock request handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/RequestObjectIdsPacketHandler.cpp)
grants six IDs per refill in big mode and 32 with fixed slots. The
initial allocations remain four and 64 respectively. With the corrected
refill size all 25 Infinity observations matched, including both totals.
The transport test requests another range after the initial allocation
and checks its encoded size in both modes.

## Control and scope

The initial fixed-slot run matched 26 of 34 stock rows before disconnect
testing was added. The Rust observer could take control of a Blista but
could not take control of a road cone or an NPC. Four removal callbacks
lost the entity metadata. Rust also emitted six virtual-slot events during
a fixed-slot session. Neither stock nor Rust emitted duplicate creation
events in that run.

The [fixture](../tests/fixtures/onesync_control_live/) asks player 2 to
create a frozen road cone, a non-player ped and an empty car. For each
entity, player 1 requests control, writes a replicated state value and
receives a server coordinate RPC to move from X = 202 to X = 212.
Player 2 requests control back and writes a second value. The recorded
server fields are current owner, first owner, rounded X and state. Each
client reports local control, owner by server ID, rounded X and state.
The server deletes each entity and the two clients check absence.
A fourth creation is cancelled in `entityCreating`.

The same run moves a server object and then player 2 through buckets
17, 17, -1 and 0. The repeated value fires both change events. The
negative value leaves both buckets unchanged and fires only the entity
event. The entity handle is numeric and the player ID is a string.
In big mode each observer sees entry, exit and re-entry for its peer.
Fixed slots emit none of those events. Disconnect frees the virtual slot
without a further Lua scope exit. Three fresh entities are still in view
when player 2 disconnects. Player 1 acquires all three at X = 202.
Their first-owner query changes to -1.

| Settings | Matched observations | What the count covers |
| --- | ---: | --- |
| Fixed slots, 13-bit IDs, NAK with loss | 65/65 | Control, lifecycle and buckets |
| Fixed slots, 13-bit IDs, ARQ with loss | 65/65 | Same sequence with positive acknowledgments |
| Big mode, 16-bit IDs, NAK | 71/71 | 65 ownership, lifecycle and bucket rows plus six scope notifications |

The [reference log](../tests/fixtures/onesync_control_live/stock-38781.txt)
contains the big-mode run. An independent fixed-slot reference matched
all 65 rows after excluding those six notifications. The comparator
requires the three run markers separately. It compares the ordered
server steps, the ordered lifecycle of each entity family and the ordered
transitions for each observer independently. The order of callbacks
across peers and between unrelated entities can vary. The tests do not
compare wall-clock intervals.

The [upstream transfer path](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L2771-L2888)
selects at most five relevant slots in descending server-slot order
during disconnect or stale-owner reassignment. The first player focus
and the 3D position determine distance. Local tests distinguish this
from ranking by network ID, horizontal distance or free camera. The
local tie break keeps the higher slot first. Stock can break ties by
client pointer. The two-client run exercises one eligible replacement.
Multi-candidate ranking, tied distances and the big-mode ten-second
stale-owner rule are covered by Rust tests only.

## Removal callbacks

A [server-owned object](../tests/fixtures/onesync_removal/) matched all
six observations with no clients. The fields after the stage are
existence, type, model, owner, first owner, rounded X, forward and reverse
ID resolution, deletion flag, object pool membership, local state value
and state bag lookup. `DeleteEntity` queues a removal. The immediate
sample races the stock sync thread. Across 20 repeats, five still saw
the live object in the pool, twelve saw it disappear before reverse ID
lookup, one saw the transition after that lookup and two already saw a
missing entity at the first getter. Rust matched the first sequence.
The stored trace retains that full sequence, including the immediate
sample. A separate set of 21 stock callbacks always saw an empty pool,
a set deletion flag, a missing reverse ID and readable coordinates.
During `entityRemoved`, existence is false and reverse network ID lookup
returns zero. The same callback can still read the model, type, ownership,
position, network ID and state bag. The callback snapshot is read-only
and cannot own a clone or route an RPC. An ID reuse test verifies the old
snapshot never overwrites the next entity's state. The follow-up sample
600 ms later checks that the snapshot is gone. The fixture deliberately
catches invalid-handle errors in the last sample.

See the [removal sequence](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L2066-L2081)
and the [script handle checks](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp#L28-L65).
The [native bridge fixture](../tests/fixtures/native_bridge_entities/) also
matched all eleven ordered values for seven canonical server hashes.

## Controlled loss and migration

The fixed-slot proxy dropped the first automobile create, regular update
and removal on the observer connection. In NAK mode both clients under
test reported each gap to their respective servers. In ARQ mode both
servers sent replacements without a missing-frame request. The initial control
runs above preceded the ARQ delta change. Two subsequent ARQ runs
with the final executable and the same three losses matched 64/65 and
65/65. During a concurrent release build, both clients reported control
in the first run's `object.move` sample. The server reported owner 2.
All three agreed on the next sample. The repeat after compilation matched
all rows. These snapshots are not simultaneous and do not establish the
cause or duration of the disagreement. The comparator rejects the
mismatched run.

A separate ARQ run of
[audit_replication](../tests/fixtures/audit_replication/) with the same
three drops tested the changed delivery code. Both observers received
smaller updates referencing earlier frames. The first replacement create
arrived after about 47 ms on stock and 188 ms on Rust. Rust still uses a
per-recipient frame counter and different retry intervals.

The audit sampled owner 2, then 1, then 2 with car X 197, 197 and 900
on both servers. The first sample back on owner 2 was 123 ms after the
crossing on stock and 108 ms on Rust. This is a sampled sequence. Neither
the exact migration time nor a speed difference follows from those values.
The first Rust attempt ended in a client handling pool error. Both
clients were restarted for the complete run.

Rust tests exercise the [one-second previous owner window](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L3510-L3525),
stale reports, reused peer IDs, linked train transfers and delayed ARQ
responses. The live captures do not establish the one-second cutoff. The later
[live train run](#live-train) checks migration on disconnect.

## Verification boundaries

The 2026-12-13 event, RPC focus and deletion update passed 377 tests
per profile with 55 ignored. NAK and ARQ each matched 984 records.
Each width adds four game event rows and restores three release reads
using the [pending phase](onesync-server-entities.md#entity-release-state-query).
The [two-client creation check](onesync-transform-rpc.md#vehicle-and-object-creation-at-different-heights)
and eight-vehicle phase trace ran separately.

The original handoff revision passed 371 tests in each profile with
55 ignored. The subsequent array, game event and state bag revision
passed 376 per profile with 55 ignored. The expanded NAK and ARQ
replays each matched 970 records, including 15 array and 15 game-event
records per width. The pending deletion name returned false on both.
The two subsequent hash and integer checks still returned false and
zero on Rust versus 1 and 1 in the saved capture. These three probes
per width are outside the replay totals.
The four-peer comparison is opt-in and ran separately.
The earlier 13-bit and 16-bit admitted-peer replays matched 956 records in
each acknowledgment mode. Both runs reported the existing differences
in three timing-sensitive pending-deletion getters at each width.
Those getters are outside the 956 total. Reproduce with the pinned
dictionary and a clean checkout.

```sh
python -B tools/onesync_replay.py PATH_TO_DICTIONARY
python -B tools/onesync_replay.py PATH_TO_DICTIONARY --arq
```

## Moving attachments and pickup placement

[Run the attachment resource](../tests/fixtures/onesync_attach_live/)
with fixed slots, NAK and no loss. Join the second player after
`PROBE|primary`. Wait for `CHECK|done` and compare the log with
`python -B tools/onesync_control.py attachment attachment.log`.

The two servers matched all 18 observations. Nine steps record the car X,
cone X and Y, attachment handle equality, hash lookup and both client
views. When the car turned 90 degrees the owner and server reported
(220, -921) while the observer still had (227, -928) on both runtimes.
A sphere around the parent received no child transitions. The two
spheres at the child's positions saw three and one enter/exit pairs
respectively. The car moved independently after detach. Both entities
disappeared after deletion.

The last five rows cover a health pickup placement. Both servers saw
net type 8, entity type 0 and the creating player as first owner. The
named and default hash existence queries returned numeric 1, then false.
The integer result marker returned 1, then 0. The object and network
object pools stayed empty throughout these two samples.

## Reproduction

Use a fresh private server for each run. Give both runtimes the same
resource scripts, eight slots, game build 3889, population disabled and
`onesync_automaticResend false`. Use `onesync legacy` with Infinity and
Beyond disabled for fixed slots, or `onesync on` with both enabled for
big mode. Disable the built-in Rust resources and use the same
[spawn script](../src/server/client_resources/spawn.lua) as the first
client script on both servers. Use distinct resource versions when
switching servers if a client tries to reuse an invalid cached archive.
The registration key stays in the stock server's private configuration.

1. Copy the control fixture into the resource directory. Set
   `control_drop 1` before starting it. Connect one player, wait for
   `PROBE|primary`, then connect the second. At `PROBE|disconnect`
   disconnect only player 2. Wait for `PROBE|done` before stopping.
2. On a separate fixed-slot server with no clients, start
   `onesync_removal` and `native_bridge_entities`. Wait for `CHECK|done`.
3. For packet loss install Python `lz4` and run the following command.
   Connect the observer through port 30384 and the driver directly to
   30381. Set `onesync_automaticResend true` for ARQ. For the scope
   comparison replace the resource with `audit_replication`, set
   `audit_scope_only 1`, `audit_scope_delay 200` and `audit_scope_runs 1`.
   Join the driver after `AUDIT|primary`. Wait for `AUDIT|done`.

   ```sh
   python -B tests/fixtures/local_onesync/udp_delay.py --port 30384 --backend-port 30381 --delay 0 --jitter 0 --loss 0 --vehicle-probe drop
   python -B tools/onesync_scope.py stock.log rust.log
   ```

4. Compare one capture at a time with the stored reference. Repeat the
   commands for a fresh stock capture before interpreting changes.

```sh
python -B tools/onesync_control.py legacy fixed.log --loss proxy.log --mode nak
python -B tools/onesync_control.py legacy resend.log --loss resend-proxy.log --mode arq
python -B tools/onesync_control.py big big.log
python -B tools/onesync_control.py removal server-only.log
python -B tools/onesync_control.py hashes server-only.log
python -B -m unittest discover -s tests -p test_onesync_control.py
```
