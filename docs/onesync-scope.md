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
