# Lua native dispatch and output arguments

## Scope and comparison

On December 12, 2026 the Windows release at `0f2a734` and the candidate
ran on the same Ryzen 5 5500 host with rustc 1.100.1 MSVC and Python
3.12.14. The dev merges through `002ef39` changed only the working
ledger. This round compares against the previous **dev** release.
The [earlier measurements](runtime-performance-followup.md) used a
different baseline. Each executable ran on loopback without a stock
server or game clients.

The comparison checks the same work in both builds, including results
and resource visibility. Faster and slower count paired trials.
Ties count in neither column. Changes compare medians of both sample
sets. A positive duration or cycle change is slower. A positive request
rate change is faster. Wall times include scheduling noise. These
measurements cannot exclude small effects or guarantee performance on
other machines.

## What changed

The general `Citizen.InvokeNative` dispatcher determines the argument
type to decide whether to expand a vector. It now reuses that type for
scalar arguments, table conversion and error messages. It also reads
a pointer's registered value just once. After the handler returns,
the dispatcher replaces each private output record with its final
value and unpacks that array using its recorded length. This removes
one table allocation per call with output arguments. The first
return value can still be absent, nil or false. The existing `__data` lookup,
32-slot limit, result markers, argument order, vector expansion and
pointer writeback stay in place. The C dispatch path is unchanged.

Earlier experiments cached registry enumeration, simplified a scheduler
budget check, changed string and integer getters, and modified numeric
conversion. Faster resource counts came with slower index lookups in
some builds. One trial set had slower KVP scans in 11 of 12 pairs
and slower simulation in 10 of 12. The sleeper case used more cycles
in all five pairs. Other variants still showed repeated slowdowns or
lacked a clear benefit. Those changes were discarded.

## General native calls

The six focused probes ran in 12 alternating pairs. Each launch measured
nine batches of 2,000 calls after a warm-up. All checksums agreed.
The table reports medians of the 12 process medians in milliseconds.

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| meta ms | 10.708 | 8.347 | -22.0% | 12/12 | 0/12 |
| longhash ms | 4.684 | 3.914 | -16.4% | 10/12 | 2/12 |
| boolean ms | 7.156 | 6.022 | -15.9% | 8/12 | 4/12 |
| index ms | 4.518 | 3.536 | -21.7% | 11/12 | 1/12 |
| table ms | 6.563 | 5.254 | -20.0% | 12/12 | 0/12 |
| pointer ms | 5.784 | 4.501 | -22.2% | 12/12 | 0/12 |

All six medians fell. Metadata reads, table arguments and initialized
pointer calls were faster in all 12 launch pairs. The smallest median
change was 15.9% for a convar lookup with a boolean default and a
long result marker. These probes exercise the general dispatcher.
They do not predict the cost of every named or hashed call.

## Lua

The [server driver](../tools/server_benchmark.py) ran the complete
suite before editing. The comparison used four pairs of launches,
alternating which executable started first. For each probe a process
ran a warm-up and nine timed batches. The numbers below are medians
of the four process medians per build. All 13 checksums agreed with
the initial release.

| Lua, ms per batch | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| `arithmetic` | 0.110 | 0.119 | +7.8% | 1/4 | 3/4 |
| `hash` | 2.358 | 2.330 | -1.2% | 3/4 | 1/4 |
| `convar` | 6.838 | 6.899 | +0.9% | 2/4 | 2/4 |
| `state` | 2.265 | 2.369 | +4.6% | 0/4 | 4/4 |
| `simulation` | 1.175 | 1.193 | +1.5% | 2/4 | 2/4 |
| `named` | 0.848 | 0.878 | +3.6% | 1/4 | 3/4 |
| `hashed` | 0.945 | 0.983 | +4.0% | 0/4 | 4/4 |
| `registry` | 37.251 | 37.530 | +0.8% | 2/4 | 2/4 |
| `kvp` | 4.339 | 4.422 | +1.9% | 0/4 | 4/4 |
| `kvpmutation` | 13.458 | 13.639 | +1.3% | 1/4 | 3/4 |
| `kvpscan` | 3.611 | 3.678 | +1.8% | 0/4 | 4/4 |
| `files` | 254.237 | 254.549 | +0.1% | 1/4 | 3/4 |
| `password` | 305.540 | 305.137 | -0.1% | 2/4 | 2/4 |

Several control medians rose in the four paired launches, including
state and mixed hash calls. To distinguish these shifts from the
effects on the general dispatcher, the full suite ran in another
eight launch pairs, with one server running at a time and no HTTP
load between launches. The next table includes all twelve pairs.

| Complete suite, ms | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| arithmetic | 0.111 | 0.117 | +4.7% | 4/12 | 8/12 |
| hash | 2.367 | 2.362 | -0.2% | 6/12 | 6/12 |
| convar | 6.896 | 6.890 | -0.1% | 6/12 | 6/12 |
| state | 2.298 | 2.379 | +3.5% | 3/12 | 9/12 |
| simulation | 1.229 | 1.172 | -4.6% | 8/12 | 4/12 |
| named | 0.848 | 0.852 | +0.5% | 4/12 | 8/12 |
| hashed | 0.956 | 0.999 | +4.4% | 6/12 | 6/12 |
| registry | 38.255 | 37.994 | -0.7% | 8/12 | 4/12 |
| kvp | 4.339 | 4.439 | +2.3% | 4/12 | 8/12 |
| kvpmutation | 13.484 | 13.639 | +1.1% | 5/12 | 7/12 |
| kvpscan | 3.669 | 3.696 | +0.7% | 4/12 | 8/12 |
| files | 256.677 | 258.035 | +0.5% | 5/12 | 7/12 |
| password | 306.331 | 307.007 | +0.2% | 4/12 | 8/12 |

The mixed hash median increased 4.4% with an even split of faster
and slower runs. State reads were slower in 9 of 12 pairs. Both
medians moved in the opposite direction in the shorter suites.
The arithmetic control varied by a few microseconds and was slower
in 8 of 12 full pairs. The file and password differences were below
1%. The controls provide no evidence for a general server speedup.

The initial shorter comparison ran the ten probes below in the same
order with only one server running at a time. The registry fixture
therefore contained 100 resources instead of 130.

| Short suite, ms | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| `arithmetic` | 0.121 | 0.124 | +2.5% | 3/6 | 3/6 |
| `hash` | 2.555 | 2.533 | -0.9% | 3/6 | 3/6 |
| `convar` | 8.031 | 7.754 | -3.4% | 4/6 | 2/6 |
| `state` | 2.397 | 2.340 | -2.4% | 2/6 | 4/6 |
| `simulation` | 1.143 | 1.157 | +1.2% | 2/6 | 4/6 |
| `named` | 0.842 | 0.829 | -1.5% | 4/6 | 2/6 |
| `hashed` | 0.999 | 0.962 | -3.7% | 4/6 | 2/6 |
| `registry` | 38.503 | 37.059 | -3.8% | 5/6 | 1/6 |
| `kvp` | 4.494 | 4.438 | -1.3% | 2/6 | 4/6 |
| `kvpscan` | 3.771 | 4.098 | +8.7% | 2/6 | 4/6 |

The follow-up ran 12 more launch pairs, with the same checksums as
the baseline, to check the consistency of the short runs.

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| arithmetic ms | 0.103 | 0.107 | +4.0% | 5/12 | 7/12 |
| hash ms | 2.485 | 2.431 | -2.2% | 6/12 | 6/12 |
| convar ms | 7.296 | 7.352 | +0.8% | 6/12 | 6/12 |
| state ms | 2.330 | 2.284 | -2.0% | 9/12 | 3/12 |
| simulation ms | 1.145 | 1.099 | -4.0% | 8/12 | 4/12 |
| named ms | 0.875 | 0.810 | -7.4% | 11/12 | 1/12 |
| hashed ms | 0.985 | 0.941 | -4.4% | 7/12 | 5/12 |
| registry ms | 36.321 | 35.508 | -2.2% | 7/12 | 5/12 |
| kvp ms | 4.377 | 4.400 | +0.5% | 5/12 | 7/12 |
| kvpmutation ms | 14.444 | 13.570 | -6.1% | 9/12 | 3/12 |
| kvpscan ms | 3.756 | 3.653 | -2.7% | 9/12 | 3/12 |

## Timers

The [timer driver](../tools/timer_benchmark.py) starts fresh processes.
Setup and reverse cancellation are measured in integer milliseconds
for 10,000 delayed timers. The remaining rows show millions of server
process cycles over 200 observer resumptions after warm-up. The busy
test checks exactly 200,000 background resumptions. Process cycles
include all server threads and cannot be interpreted as a percentage
of system CPU usage.

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| cancel setup_ms | 20.000 | 21.000 | +5.0% | 2/7 | 4/7 |
| cancel cancel_ms | 4.000 | 4.000 | +0.0% | 2/7 | 2/7 |
| sleeping cycles | 120.643 | 121.101 | +0.4% | 3/5 | 2/5 |
| empty cycles | 116.773 | 118.976 | +1.9% | 1/3 | 2/3 |
| active cycles | 1794.803 | 1808.634 | +0.8% | 1/3 | 2/3 |

The active and sleeping cycle medians rose by 0.8% and 0.4%.
The empty control rose by 1.9%. No cycle measurement moved in the
same direction in every pair. Registration rose by a single game
timer unit and cancellation was unchanged. These cases do not
exercise the modified dispatcher. The sample sizes are too small
to resolve differences of this magnitude.

## HTTP controls

Each launch pair kept both servers alive for the HTTP comparison.
The four runs each measured seven alternating trials per load after
warm-up. Each trial fetched `/dynamic.json`. The two latency rows
per load give the median of 28 measured percentiles in milliseconds.

| HTTP | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| keep_alive/1 req_per_sec | 5059.015 | 5195.916 | +2.7% | 15/28 | 13/28 |
| keep_alive/1 p50_ms | 0.171 | 0.170 | -0.4% | 16/28 | 12/28 |
| keep_alive/1 p95_ms | 0.227 | 0.227 | -0.1% | 14/28 | 14/28 |
| keep_alive/8 req_per_sec | 6888.344 | 6892.639 | +0.1% | 16/28 | 12/28 |
| keep_alive/8 p50_ms | 0.993 | 0.973 | -2.0% | 18/28 | 10/28 |
| keep_alive/8 p95_ms | 2.200 | 2.222 | +1.0% | 12/28 | 16/28 |
| keep_alive/32 req_per_sec | 6611.406 | 6632.701 | +0.3% | 15/28 | 13/28 |
| keep_alive/32 p50_ms | 3.578 | 3.613 | +1.0% | 16/28 | 12/28 |
| keep_alive/32 p95_ms | 9.809 | 9.780 | -0.3% | 15/28 | 13/28 |
| new_tcp/1 req_per_sec | 396.379 | 440.676 | +11.2% | 16/28 | 12/28 |
| new_tcp/1 p50_ms | 0.416 | 0.415 | -0.4% | 19/28 | 9/28 |
| new_tcp/1 p95_ms | 15.674 | 15.391 | -1.8% | 14/28 | 14/28 |
| new_tcp/8 req_per_sec | 3982.118 | 3999.617 | +0.4% | 17/28 | 11/28 |
| new_tcp/8 p50_ms | 1.894 | 1.881 | -0.7% | 12/28 | 16/28 |
| new_tcp/8 p95_ms | 2.826 | 2.836 | +0.4% | 15/28 | 13/28 |
| new_tcp/32 req_per_sec | 3836.468 | 3886.751 | +1.3% | 14/28 | 14/28 |
| new_tcp/32 p50_ms | 7.483 | 7.551 | +0.9% | 14/28 | 14/28 |
| new_tcp/32 p95_ms | 12.646 | 12.734 | +0.7% | 14/28 | 14/28 |

All six throughput medians were at least as high as the baseline.
Some latency medians increased by up to 1.0%. The largest throughput
difference, 11.2% on new TCP connections with one worker, favored
the candidate in 16 of 28 trials. No HTTP changes are part of the
patch.

## Startup and downloads

The [startup driver](../tools/startup_stream_benchmark.py) reused the
same directory for each pair and varied launch order after one
warm-up per build and case. The checks cover the started resource set,
completion of the script workload and every downloaded SHA-1.
Readiness includes the first `/info.json` response. Downloads total
32 MiB in one or 128 files. These are elapsed milliseconds. The first
four rows cover 12 pairs per layout. The two stream fixtures ran
48 pairs per layout. The updated executable ran first in the first two
pairs and second in the next two, repeating that pattern.

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| start32 ready_ms | 184.772 | 190.512 | +3.1% | 4/12 | 8/12 |
| server_only32 ready_ms | 161.284 | 161.536 | +0.2% | 8/12 | 4/12 |
| discover32 ready_ms | 83.374 | 89.270 | +7.1% | 3/12 | 9/12 |
| many_scripts ready_ms | 95.981 | 95.650 | -0.3% | 7/12 | 5/12 |

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| one_stream ready_ms | 70.573 | 71.424 | +1.2% | 17/48 | 31/48 |
| one_stream download_ms | 59.097 | 56.939 | -3.7% | 28/48 | 20/48 |
| many_streams ready_ms | 73.595 | 75.901 | +3.1% | 14/48 | 34/48 |
| many_streams download_ms | 76.927 | 74.951 | -2.6% | 21/48 | 27/48 |

The 128-file readiness median rose by 3.1%, with 34 of 48 pairs
slower. Discovery with no resources started rose by 7.1% in the
smaller sample. A separate control used identical executable names
under two directories, included an empty server and ran 24 pairs
per case, with one warm-up per build.

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| empty ready_ms | 66.069 | 66.289 | +0.3% | 10/24 | 14/24 |
| discover32 ready_ms | 82.476 | 82.903 | +0.5% | 11/24 | 13/24 |
| start32 ready_ms | 181.495 | 184.305 | +1.5% | 11/24 | 13/24 |
| many_streams ready_ms | 74.095 | 74.574 | +0.6% | 12/24 | 12/24 |
| many_streams download_ms | 76.287 | 74.143 | -2.8% | 17/24 | 7/24 |

With matching executable names the difference for 128 files fell
to 0.6% and the wins split evenly. One more run swapped the two
executables between directories A and B after 24 pairs. Each half
used a warm-up and alternating launch order with the first build
reversed between halves. The fixtures were on the same volume as
the executables. The table covers all 48 pairs.

| Case | Baseline | Updated | Change | Faster | Slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| empty ready_ms | 67.726 | 67.961 | +0.3% | 22/48 | 26/48 |
| start32 ready_ms | 176.701 | 176.855 | +0.1% | 22/48 | 26/48 |
| many_streams ready_ms | 75.351 | 75.513 | +0.2% | 20/48 | 28/48 |
| many_streams download_ms | 86.802 | 85.750 | -1.2% | 19/48 | 29/48 |

The 32-resource and 128-file readiness gaps were 0.15 and 0.16 ms
in this control, both smaller than the 0.24 ms difference for an
empty server. The larger initial delays did not repeat at that
scale. All three readiness medians still increased slightly.
Download times fell on median, although 29 of 48 pairs were slower.
There is no reliable evidence here for an asset loading improvement.

## Correctness checks

The startup hash test covers repeated and mixed output arguments,
including a leading false or nil result. Formatting and Clippy passed.
Both debug and release suites passed 332 tests each with 46 ignored.
The six Python comparator tests, inventory validation and local
native-parity smoke run passed. The smoke run used only Rust.

## Reproduction

Build each version separately with `cargo build --release --locked`.
Save the executables as `D:\bench\base.exe` and `D:\bench\new.exe`.
Use the [previous driver and commands](runtime-performance.md#reproduction).
For the full Lua and HTTP run repeat the two launch orders twice
and use the median of each nine-batch Lua sample. For the initial shorter
comparison use three repetitions of both orders, select the workloads
from its table, launch one server at a time and skip HTTP. The follow-up
control uses the full suite except `files` and `password`, repeating
both orders six times. Repeat both orders four times with the complete
suite and one server at a time for the eight additional Lua pairs.
For startup extend the paired case list with `start32`, `server_only32`,
`discover32` and `many_scripts`.

For the general native check use the following probes with the
one-server driver and six repetitions of both launch orders.

```python
import statistics
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory
from tools import server_benchmark as b

root = Path(r"D:\bench")
setup = "local invoke, long, text = Citizen.InvokeNative, Citizen.ResultAsLong(), Citizen.ResultAsString()\nlocal model = {__data='adder'}\nlocal ptr = Citizen.PointerValueIntInitialized(11)\n"
ops = {
    'meta': "#invoke(0x964bab1d,resource,'description',0,text)",
    'longhash': "invoke(0x98eff6f1,'adder',long)",
    'boolean': "invoke(0x935c0ab2,'missing',true,long)",
    'index': "(invoke(0x387246b7,-1,text) == nil and 1 or 0)",
    'table': "invoke(0x98eff6f1,model,long)",
    'pointer': "invoke(0x804b9f7b,ptr)",
}
probes = {k: b.LuaWorkload(v, iterations=2000, setup=setup) for k, v in ops.items()}

checksums = {}
for order in [("base", "new"), ("new", "base")] * 6:
    for label in order:
        with ExitStack() as stack:
            scratch = Path(stack.enter_context(TemporaryDirectory()))
            names = b.write_fixtures(scratch, probes)
            server, _ = b.launch(stack, root / (label + ".exe"), scratch, names, "<unused>", False)
            for name in probes:
                rows = server.lua_samples(name)
                assert all(checksums.setdefault(name, c) == c for t, c in rows)
                print(label, name, statistics.median(t for t, c in rows))
```
