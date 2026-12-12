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
not certify agreement between servers. No new live comparison has been
recorded. The earlier difference remains open.
