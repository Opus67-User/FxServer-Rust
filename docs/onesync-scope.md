# Ordinary OneSync scope exit

The [replication comparison](server-audit-comparisons.md#two-client-replication)
matched 10 of 11 ownership observations. After the former driver moved
away, stock 38781 still reported owner 2 and Rust reported owner 1.
Neither capture confirmed the empty Blista's position at that point.

## Repeat the measurement

1. Use fresh loopback servers with the same spawn script, GTA V Legacy 3889,
   fixed slots and eight places as in the comparison. Start
   [audit_replication](../tests/fixtures/audit_replication/) with
   `+set audit_scope_only 1` on both runtimes. Keep separate UTF-8 logs,
   one run per file. Retain only the audit and scope lines.
2. Connect the stationary observer first. Once `AUDIT|primary` appears,
   connect the driver. Use direct loopback for both clients on both
   servers and inject no packet loss. Keep both players idle. This run
   preserves the earlier movement and culling sequence and stops before
   the parked cone and loss stages. Close both sessions after
   `AUDIT|done` because the former driver's ped remains frozen.
3. Confirm the four flags at before-exit and after-exit are true, true,
   true, false. Run the analyzer from the repository root.

```sh
python -B tools/onesync_scope.py stock.log rust.log
python -B -m unittest discover -s tests -p test_onesync_scope.py
```

Each SCOPE row records stage, server timer in milliseconds, original
driver ID, observer ID, current vehicle owner, player count, current
vehicle handle of the former driver (zero on foot), and XYZ triples for
the Blista, former driver and observer. Coordinates are rounded to two
decimals. The final field is a completeness marker.

The analyzer aligns each run to the first observed driver X above 850.
It prints the baseline, crossing, sampled owner changes and final sample
at least 3500 ms after crossing. Inspect maximum displacement from the
baseline and both players' positions before comparing owners. A moving
car or distant observer can change the interpretation. The largest
sample gap shows scheduling delays relative to the requested 100 ms
wait. Changes between samples can be missed. These are server observations
and do not establish when the client lost scope.

Successful analysis means the trace passed structural checks. It does
not certify agreement between servers.

## Live comparison on 2026-12-12

One run per executable used the two Windows GTA V Legacy 3889 clients
above. The Rust executable used the code in `a08574d71`. The two stock
servers also loaded a server-only JavaScript and a classic C# startup
marker. Neither registers gameplay handlers. The clients spawned at
Legion Square. The server observed two players and an unseated driver
throughout each trace. Each row below links to the filtered output.

| Runtime | Samples | Largest gap | Owner before / crossing / final | First observed return to 2 | Final car X |
| --- | ---: | ---: | --- | ---: | ---: |
| [FXServer 38781](observations/2026-12-12/fxserver-38781.txt) | 31 | 128 ms | 2 / 1 / 2 | +250 ms | 900 |
| [FXServer 38435](observations/2026-12-12/fxserver-38435.txt) | 31 | 127 ms | 2 / 1 / 2 | +123 ms | 900 |
| [Rust](observations/2026-12-12/rust.txt) | 35 | 112 ms | 2 / 1 / 1 | Unobserved | 197 |

All three runs had the car at (197, -936, 40) when the driver first
crossed X = 850. The observer stayed at (195.16, -933.77, 30.68).
The driver's sampled position changed from (217.09, -936.08, 29.79)
to (900, -936, 40). Both stock servers next reported the vehicle at
the new driver position in the same sample as the return to owner 2.
Rust reported zero vehicle displacement through +3530 ms. Timings
are relative to the first crossing sample on each server.

Across the eight common AUDIT stages with an owner, seven owners agreed
between Rust and 38781. The mismatch is `after-exit`. This shorter run
does not repeat the loss and stale-owner stages of the earlier comparison.
The traces cannot distinguish a client correction from a server-side
state change. Capture the vehicle's network ID, driver seat, transform
updates and ownership acknowledgments on both sides before changing
migration logic.

```sh
python -B tools/onesync_scope.py docs/observations/2026-12-12/fxserver-38781.txt docs/observations/2026-12-12/rust.txt docs/observations/2026-12-12/fxserver-38435.txt
```

## Client transforms before the handoff

The second pair of runs added a client probe 250 ms before asking the
driver to exit. The changed fixture emits VTRACE records on a change of
vehicle handle, net ID, local car or ped X, control, owner index or driver
seat. The second field is the reporting server ID. Elapsed times start
on each client separately. Compare the net ID across clients, never the
local handles or player indexes.

| Server | Net ID | Driver car X | Observer car X | Observer gained control | Final owner and car X |
| --- | ---: | ---: | ---: | ---: | --- |
| [38781](observations/2026-12-12/stock-vehicle.txt) | 66 | 197 | 900 | +383 ms | 2 at 900 |
| [Rust experiment](observations/2026-12-12/rust-vehicle.txt) | 66 | 197 | 197 | +293 ms | 1 at 197 |

Both clients reported an empty driver seat before the move. The observer
already saw the car at X = 900 on stock, while the stock server and driver
reported 197. The observer took control at its existing position. The
driver lost the car and acquired a different local handle for net ID 66
at X = 900. On Rust both clients initially agreed with the server and
the observer kept the car after taking control. As in the baseline, 7 of
8 server ownership stages matched. No server-side teleport was added.

The Rust experiment used a debug build with the previous-owner change
on [onesync-parity at a459af847](https://github.com/Pandatean/FxServer-Rust/commit/a459af847).
The [upstream handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L3509-L3526)
accepts late updates from the previous peer for one second. No such
accepted update was logged during either Rust experiment. Keep that
change separate from the verified host fixes. The earlier cull and
recreation of the occupied vehicle still need per-node acknowledgement
and transform tracing to locate the first stale observer update.

Reproduce with the commands above, retaining VTRACE lines too. Compare
the two additional logs with the same scope analyzer.

## Vehicle re-entry and ownership

The driver (player 2) owns the Blista and the stationary observer is player 1.
The server sees the empty car at X = 197 when the driver moves to X = 900. On both reference runs the first new
owner was 1. Its local car position **before** taking control predicts
the next owner in these runs.

* At X = 197 the observer kept the vehicle.
* At X = 900 the observer acquired a car at its old position, reported
  that state and lost control again. The former driver became eligible
  for the same network ID at X = 900. Both clients observed an empty
  seat before the handoff.

On both stock traces the observer had first lost the occupied vehicle
and received a new local handle at X = 900. The observer log shows a
create, the additional first update, a regular update with dependency
zero, then a dependent update before migration. Receipt of that packet
alone does not establish that the game applied the position change.
In the delayed stock trace the seat cleared at +7549 ms and the car
moved locally at +7705 ms. In the other stock trace the seat cleared
at +7488 ms and the car stayed at 900 through acquisition at +10304 ms.
Client times are relative to the start of that client's trace.

### Implementation

The [reference send path](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L1785-L1986)
and [node selection](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Header.h#L395-L455)
keep the first additional update separate from the regular baseline.
Rust now tracks received nodes for client-created vehicles and players,
including identical retransmitted node values. Each recipient in NAK
mode gets a baseline after creation, then only nodes received since
its last delivery. An idle sync interval advances the schedule without
sending a redundant transform. A reported gap in the dependency chain
forces a full update. Ownership transfer resets the baseline and the
new owner receives a control update without an old transform.

For a vehicle leaving scope the server keeps a removal record for NAK
recovery. Re-entry can proceed after sending the removal, without
waiting for three speculative sends. See [stock removal](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L1616-L1635)
and [loss recovery](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L4407-L4410).
Actual deletion, reserved player slots and ARQ retry rules retain
their existing handling. The previous-owner experiment was reverted.
There is no coordinate, timer or player ID override in the server.

### Repeating the test

Follow the setup above with `audit_scope_only 1`. The client trace now
starts before the occupied move to 900 and includes frozen status and
driver activity. Set `audit_scope_delay 200` for the extra 200 ms wait
before that move, or leave it at zero. The two stock captures used
these two timings and player 2 as the driver. The final fixture passes
the actual driver ID to the activity probe. Set `audit_scope_runs 4`
to repeat without reconnecting. The default is one run. Between rounds
the fixture deletes both entities, unfreezes and resets the driver, and
creates fresh entities. Split the output at each `AUDIT|primary` and
stop each file at `TRIAL|done` or the final `AUDIT|done`. To inspect
delivery, also set a separate `onesync_logFile` on each client. The
files below append observer create, update and dependency lines from
the last creation of that round's vehicle.

### Final two-client results

Windows stock 38781 and [Rust 24995fef1](https://github.com/Pandatean/FxServer-Rust/commit/24995fef1834056bf736f70ec1ac16868017a695) used two real GTA V
Legacy 3889 clients, fixed slots, NAK mode and direct loopback with
no injected loss. The stock runs used fresh sessions. Rust used four
debug rounds with no extra delay and five release rounds with the
200 ms delay. Each batch used a separate pair of clients. The debug
session's second client needed a restart before joining.
The reference probes also loaded the server-only runtime markers
described above. The isolated Rust server did not enable local voice.

| Capture | Net ID | Samples | Max gap | Car X on observer at control | Sampled owners | First sampled return to 2 |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| [38781, 200 ms delay](observations/2026-12-12/stock-delay.txt) | 66 | 31 | 127 ms | 197.0 | 2 → 1 | none |
| [38781, no delay](observations/2026-12-12/stock-reentry.txt) | 66 | 31 | 127 ms | 900.0 | 2 → 1 → 2 | +246 ms |
| [Debug 1](observations/2026-12-12/rust-reentry-1.txt) | 66 | 36 | 113 ms | 197.0 | 2 → 1 | none |
| [Debug 2](observations/2026-12-12/rust-reentry-2.txt) | 68 | 36 | 112 ms | 197.0 | 2 → 1 | none |
| [Debug 3](observations/2026-12-12/rust-reentry-3.txt) | 70 | 35 | 116 ms | 197.0 | 2 → 1 | none |
| [Debug 4](observations/2026-12-12/rust-reentry-4.txt) | 72 | 35 | 114 ms | 197.0 | 2 → 1 | none |
| [Release 1](observations/2026-12-12/rust-release-1.txt) | 66 | 35 | 116 ms | 197.0 | 2 → 1 | none |
| [Release 2](observations/2026-12-12/rust-release-2.txt) | 68 | 35 | 115 ms | 197.0 | 2 → 1 | none |
| [Release 3](observations/2026-12-12/rust-release-3.txt) | 70 | 35 | 110 ms | 900.0 | 2 → 1 → 2 | +109 ms |
| [Release 4](observations/2026-12-12/rust-release-4.txt) | 72 | 36 | 114 ms | 197.0 | 2 → 1 | none |
| [Release 5](observations/2026-12-12/rust-release-5.txt) | 74 | 35 | 113 ms | 900.0 | 2 → 1 → 2 | +108 ms |

Compare each round with the stock trace having the same local car X at
acquisition. Check the stage, four convar flags and server owner in
all eight AUDIT records from frequency-on through after-exit. Separately
check the four visibility observations, player count and driver exit X.
Use the SCOPE sequence for intermediate owners. The cone update counts
and median intervals in the first two records vary across runs.

Before the removal change, [one of the diagnostic runs](observations/2026-12-12/before-removal-fix.txt)
already reported X = 900 at +108 ms but still listed owner 1 until
the +324 ms sample. Three of four diagnostic runs returned to player 2
at +324, +436 and +330 ms. One stayed at 197.

Across 318 final Rust samples, the observer kept 7 cars at 197 and
returned 2 at 900. When grouped by the car X observed at acquisition,
all 9 owner sequences matched, including the transient owner.
The audit matched 72/72 stage owners and flag sets and 54/54 other
observations listed above. Grouping by configured delay alone gives
**66/72** stage owners. The four zero-delay debug rounds ended
at 197, unlike the zero-delay stock run. Of the five delayed release
rounds, 2 ended at 900, unlike the delayed stock run. The delay
does not determine the observed result. The sample counts cannot
establish equal probabilities or identical timings.

The observer dependency is the last sent frame for that clone
in Rust. Stock can use an earlier source frame. A gap anywhere in
the Rust dependency interval can also cause a conservative full
resend. The evidence covers ordinary ownership outcomes on these
clients. It does not show byte-for-byte identity, exact migration
latency, behavior with several eligible recipients or live loss
recovery. The regression tests exercise dropped handoffs, missing
intermediate updates, separate driver and car dependencies, idle
scheduling and both ownership outcomes with simulated peers.

Formatting, Clippy, 342 active Rust tests per profile, the separately
enabled 1000-player slot simulation, the local Lua smoke test, three
scope parser tests, six native parity tests and the inventory check
passed. The simulation does not substitute for a 1000-client trial.
