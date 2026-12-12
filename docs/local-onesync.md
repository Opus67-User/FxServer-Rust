# Local GTA V 3889 OneSync

The local OneSync configuration targets the GTA V 3889 executable and
accepts up to 55 loopback sessions with the default fixed slots. Earlier live verification used two
clients. The server replicates client-owned players, automobiles, bikes,
and peds using the FiveM clone protocol, with 13-bit object IDs by default and fixed
client slots. This is a local Rust capacity setting. Public FiveM
servers are subject to the [Cfx.re OneSync slot requirements](https://docs.fivem.net/docs/scripting-reference/onesync/).

For the local virtual slot experiment, set the following top-level values
in the existing OneSync configuration, replacing any duplicate settings.

```toml
local_onesync_big = true
local_onesync_extended_ids = true
max_clients = 1000
```

Keep `local_game`, `local_onesync`, the dictionary and the loopback bind.
See [virtual slot tests and limits](onesync-wire.md#local-virtual-player-slots).

## Start the server

Place the reference OneSync dictionary in `onesync-dictionary.bin` next to
`server.local-onesync.toml`, or set `onesync_dictionary` to an external path.
The startup checks the file size and SHA-256. See the [dictionary format and
pinned source](onesync-wire.md#client-dictionary).

To prepare it from the pinned header, run this from the repository root.

```powershell
$reference = 'https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h'
$header = (Invoke-WebRequest -Uri $reference).Content
$entries = [regex]::Matches($header, '0x([0-9a-fA-F]{2})\b')
if ($entries.Count -ne 65536) { throw 'Unexpected OneSync dictionary length' }
$dictionary = [byte[]]($entries | ForEach-Object { [Convert]::ToByte($_.Groups[1].Value, 16) })
[IO.File]::WriteAllBytes((Join-Path (Get-Location).Path 'onesync-dictionary.bin'), $dictionary)
```

Start the Rust executable with the OneSync configuration.

```powershell
pwsh -NoProfile -File .\tools\start-fivem.ps1 -Config .\server.local-onesync.toml
```

Connect to `127.0.0.1:30124`. Start the normal FiveM client with `-b3889`
and the second client with `-cl2 -b3889`. FiveM may perform a documented
build switch if a different executable was previously selected. See the
[FiveM two-client guide](https://docs.fivem.net/docs/client-manual/running-two-fivem-clients/).

The preset sets `local_onesync_population = true`. The server assigns nearby
population sectors using each player's replicated position. FiveM generates
the ambient peds and road traffic in the sectors assigned to it. Set the
option to `false` for a session without game-generated population.

Set `local_onesync_extended_ids = true` to test 16-bit object IDs in a
local OneSync session. The option keeps the same player capacity and
slot mapping. The default configuration uses the earlier live-tested
13-bit mode. The 16-bit check uses a loopback protocol fixture and
still requires comparison with stock FXServer and retail GTA V.
[Mode and packet widths](onesync-wire.md#mode-and-packet-widths)

### GTA V Legacy 3258

On December 9, 2026, two clients running the GTA V Legacy 3258 executable
spawned and observed each other's player ped on Rust `1a84c94`. The clients
connected on loopback with 13-bit object IDs, fixed slots 128 and 127, eight
configured client slots, and population disabled.

Copy the OneSync preset and set the following values in the copy. Keep the
OneSync dictionary and other paths valid for the copied configuration.

```toml
local_onesync_population = false
max_clients = 8

[convars]
sv_enforceGameBuild = "3258"
sv_defaultGameBuild = ""
sv_replaceExeToSwitchBuilds = "true"
```

Connect both clients to the configured endpoint to let FiveM switch their
executables. Start the regular and secondary clients on that build, then
run the same [two-client verifier](../tools/live_fivem_pair.ps1) using
`-ExpectedGameBuild 3258 -ExpectedSlotMode Fixed`. Executable selection
follows the [FiveM server commands](https://docs.fivem.net/docs/server-manual/server-commands/#sv_replaceexetoswitchbuilds-newvalue).

## Custom clothes and vehicles

The Rust loopback server distributes ordinary clothing resources with no
Cfx server registration key or Element Club subscription. Clients receive a
local session token when they connect. Asset Escrow and any entitlement
requirements declared by a pack remain subject to the client's checks.

Put each GTA V Legacy pack in its own directory below `resources/`, with
its FiveM `fxmanifest.lua` and `stream/` folder. Add the resource names
to `start_resources` in the TOML configuration and restart the server.

```toml
start_resources = ["my_clothes", "my_cars"]
```

For an original clothing pack that replaces existing GTA V clothing,
put the matching `.ydd` and `.ytd` asset filenames under `stream/` and
use a manifest containing `fx_version 'cerulean'` and `game 'gta5'`.
For an unprotected addon pack with its own apparel metadata, keep its
`.ymt` in `stream/` and retain its `files` and
`data_file 'SHOP_PED_APPAREL_META_FILE' ...` declarations when supplied.
The server publishes the files as supplied by the pack.

For addon vehicles, list metadata under `files` and mount it with the
appropriate `data_file` directives. The packaged archive preserves
directories such as `data/`; the client fetches the models and textures
separately. For example:

```lua
fx_version 'cerulean'
game 'gta5'
files { 'data/*.meta' }
data_file 'VEHICLE_METADATA_FILE' 'data/vehicles.meta'
data_file 'HANDLING_FILE' 'data/handling.meta'
```

The loader supports GTA V Legacy models, textures and clothing collections
through `.yft`, `.ydd`, `.ytd`, `.ymt` and related `stream/` files. It
publishes SHA-1 hashes and RSC7 metadata when present. Download contents are
snapshotted at startup. Asset Escrow packs and resource hot reload are outside
this path. Downloadable files are limited to 64 MiB each and 512 MiB of
source files in total.

## Run the two-client probe

After both clients reach the main menu, run the following command from the
repository root. The test reads fresh portions of the two FiveM client logs
and checks that both reported visible remote characters are still in the
Rust roster. It uses the two local DevCon listeners.

```powershell
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30124 -ExpectedGameBuild 3889
```

For the entity probe, run the server with the opt-in fixture resource.
Leave both FiveM clients at the main menu and run the second command in
another terminal.

```powershell
cargo run --locked --features live-onesync-probe -- server.local-onesync.toml
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30124 -ExpectedGameBuild 3889 -VerifyEntities
```

The fixture checks the remote driver and the same car ID before and after a
position change, and observes both ends of a climb at the map ladder near
`281.31, -1005.75`. It counts game-generated, visible network peds near
Legion Square, requiring a local ped on the first client and a remote ped on
the second. The fixture never creates a ped.

## Vehicle control and weapons under delay

The driving probe uses the same normal resource and two GTA V Legacy 3889
clients. It moves a Blista, transfers the same network vehicle after its
first driver exits, and checks that the original driver sees the new
driver and the car's new position. A Rhino then fires its mounted weapon at
a vehicle owned by the other client. The target client reads its own
vehicle's engine health.

Start the server with `live-onesync-probe` as above. In another terminal,
run this loopback proxy with Python 3.11 or later. The TCP connection is
forwarded normally. The UDP proxy applies its settings in both directions
and prints forwarded and dropped datagram counts.

```powershell
python -B tests/fixtures/local_onesync/udp_delay.py --port 30127 --backend-port 30124 --delay 80 --jitter 15 --loss 1
```

With both FiveM clients at the main menu, run the probe against the proxy.
Restart the proxy between repeated trials to clear its UDP mappings.

```powershell
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30127 -ExpectedGameBuild 3889 -VerifyDriving
```

The replication scheduler gives player and vehicle state an age advantage
over ambient ped updates. Older ambient updates can still move ahead of
fresh player and vehicle updates. Clone frames remain unreliable even if
ENet fragments them. Weapon events are sent reliably to the addressed
peer, so retransmissions of old clone frames do not hold them up.
Control transfers retain the object's ID and switch which client can
send its clone updates. The wire handler routes an allowlist of FiveM V2
game events. Server-side Lua damage handlers remain future work.

### Driving probe results

On 2026-12-01, two live 3889 clients ran the driving probe against the Rust
release executable. A run with 80 ms nominal delay in each direction,
15 ms jitter and 1% configured UDP loss passed mutual player visibility,
vehicle position updates and handoff, and remote engine damage. A UDP
discovery sample measured 125–172 ms RTT over 12 replies. The Blista
retained ID 161 when control passed from client 1 to client 2. At the
target client, the Blista with ID 82 went from 1000 to -1 engine health
after a short cannon burst from a Rhino controlled by client 1.

In a separate single-shot trial with 100 ms nominal delay in each direction,
one projectile and its explosion were forwarded. The target's engine
health stayed unchanged. The trial verified event delivery and vehicle
handoff. Single-shot hit consistency remains unverified.

The full burst probe also passed with 100 ms nominal delay in each
direction, 15 ms jitter and 1% configured UDP loss. The Blista retained ID
158 through the handoff. The probe observed the first vehicle move after
521 ms, measured from the DevCon command write to detection in the polled
client logs. The remote target, ID 77, went from 1000 to -1.8 engine
health. In the single-shot run using these same delay settings, 16 UDP
discovery replies measured 168–232 ms RTT. These timings describe this
local test setup and include client and test overhead.

## Player pistol impacts

The local OneSync preset starts the `rust_pistol` client resource. When
a player on foot fires a `WEAPON_PISTOL`, the resource takes the impact
point from the shooter's game after a round is spent. The server sends
that point reliably to the other client after checking it against the
sender's replicated position. The observer places a small
non-looping impact effect at the same coordinates. Bullet simulation and
damage remain in the game's existing OneSync path.

Run the server with `live-onesync-probe` and start two GTA V Legacy 3889
clients. The probe equips a pistol, puts one round in its magazine, and
makes the local player ped fire. It waits for the observed ammunition
decrement and compares the shooter's native impact result with the point
accepted by the observer's particle-effect call.

```powershell
pwsh -NoProfile -File .\tools\live_fivem_pair.ps1 -ServerAddress 127.0.0.1:30124 -ExpectedGameBuild 3889 -VerifyPistol
```

In the baseline probe, the remote ped held the pistol, but
`GetPedLastWeaponImpactCoord` returned a point only for the local shooter.
The synchronized impact provides a common visual endpoint. Peer-side
native bullet collision remains unverified.

On 2026-12-01, the loopback run with two live 3889 clients recorded the
same coordinates on the shooter and observer at four decimal places
(`-1348.6260, -3058.1714, 12.9444`). The observer logged the point after
the game accepted the particle-effect call. A second debug run with
200 ms nominal RTT, 15 ms per-direction jitter and 1% configured UDP
loss also returned zero coordinate difference for a different shot
(`-1350.0956, -3061.3455, 13.1404`).
The release build passed with the same delay settings and recorded
`-1350.1757, -3061.4565, 13.1493` on both clients. Reuse the loopback
UDP proxy above with `--delay 100 --jitter 15 --loss 1` and point
`-VerifyPistol` at its listening port to repeat the delayed test.

## Network time on Windows

OneSync admission, time-sync replies, and server clone frames use the Windows
performance counter in milliseconds. This is the clock behind the reference
server's `std::chrono::high_resolution_clock` on Windows. In a two-client
trial with process-relative time, the second client's network time stopped
advancing, and it sent a player create without subsequent player updates.
[Microsoft C++ clock documentation](https://learn.microsoft.com/en-us/cpp/standard-library/steady-clock-struct?view=msvc-170).

After the clock change, both clients sent updates. Some nonempty updates
still failed the Rust sync tree parser because it expected the known nodes
to consume the full byte span. The reference walk does not require the
cursor to reach the end of the declared payload. Rust bounds the tree walk
to that payload, retains the total node size limit, and ignores trailing
bits after the known nodes have been read.

## Windows live verification

On 2026-12-01, two live FiveM processes using GTA V Legacy 3889 joined
`127.0.0.1:30124` over OneSync and spawned at Legion Square. The probe passed
once against the Rust debug executable and once against the release executable.
In both runs the client Lua probes found the other player's living, visible
ped, `MutualVisibility` returned `True` for server IDs `1` and `2`, and the
HTTP roster confirmed both IDs were still connected. The game clone logs
showed remote player creation and subsequent updates in both directions.
When client 2 disconnected after the debug run, client 1 logged deletion of
its remote object and the roster retained only client 1. The checks used
local DevCon and client logs.

### Entity probe results

On 2026-12-01, two live GTA V Legacy 3889 clients ran the entity probe through
the server's normal FiveM resource download and startup path at
`127.0.0.1:30126`. Mutual player visibility passed on both runs.

| Scenario | Debug | Release |
| --- | --- | --- |
| Ambient peds near Legion Square | 35 local peds on client 1 and 33 remote peds on client 2 | 37 local peds on client 1 and 37 remote peds on client 2 |
| Client-owned Blista with driver | Both clients observed ID 166 before and after repositioning | Both clients observed ID 163 before and after repositioning |
| Ascent on the map ladder | Climbing at Z 30.12 locally and Z 30.17 remotely | Climbing at Z 30.11 locally and Z 30.15 remotely |

The scope is client-owned entities in a single local session. Public
admission, routing buckets, other entity classes, and larger OneSync modes
remain on the [roadmap](../TODO.md).

## Population grid updates

The local OneSync population grid gives each routing bucket its own
sector ownership. A peer can acquire a free sector after covering it
for at least 100 ms. Moving out of coverage frees the corresponding
slot without moving the peer's other slots. Bucket changes and
disconnects release old ownership. Disabling population for a bucket
preserves its grids. When request-control filtering is enabled, Rust
blocks control requests from the disabled bucket.

The server sends the 32-entry snapshot and four-byte slot changes in
reliable `msgWorldGrid3` packets on ENet channel 1. Packet offsets are
relative to the recipient's grid. The server sends a new snapshot when
the recipient's bucket changes and after a failed ENet enqueue.
[Pinned world-grid implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L2219)

Run `cargo test --locked population` to exercise the exact 100 ms
eligibility window, position bounds, stable slots, reassignments after a
bucket move or disconnect, and grid retention on population toggles.
The ENet test admits a loopback client, creates a positioned player clone
and checks its empty snapshot, 25 sector updates and a new snapshot on
a bucket change. The pinned GTA grid update follows player focus and the
stock request-control path checks the bucket population setting.
The stock and GTA V comparison
of live population toggles is recorded below. Ownership migration under
packet loss has its own probe.

### Population coverage during driving

The [population fixture](../tests/fixtures/onesync_population_live/) uses
two GTA V Legacy 3889 clients. The driver creates 40 network objects
while the observer is in another bucket. The server waits for all 40
network IDs to resolve before revealing them to the observer. After
counting the visible objects, the observer signals the driver to spawn
a Blista and drive along the airport runway. The server samples the same
vehicle's coordinates only while the driver occupies it.

Use fixed-slot OneSync with population enabled in both servers. In stock
38781, set `onesync legacy`, `onesync_enableInfinity false`,
`onesync_enableBeyond false`, and `onesync_population true`. Load the
same spawn script that Rust serves in `rust_spawn` before the stock probe
client script. Connect the driver first and wait for its spawn before
connecting the observer.

Start the proxy with `--clone-wire --delay 0 --jitter 0 --loss 0` and
connect both clients through it. After `POPULATION|prepared`, send
`drop-clone` to the proxy's stdin, then issue `population_probe_start`
on the server console. The proxy removes the first unreliable
`msgPackedClones` fragment of the next multipart frame and preserves
other ENet commands in the same datagram. The wire log records the
frame and fragment numbers, the final fragment if forwarded, and a
matching missing-frame NAK from the same client. It also records
`msgWorldGrid3` offsets and entries for each peer. The fixture expects
uncompressed ENet datagrams.

In the initial Rust run on December 9, 2026, both clients connected in
fixed-slot mode on application revision `d173fef`. The observer resolved
all 48 objects, and the server recorded 23 samples in one vehicle. Its
first and last samples were 541.5 units apart. The driver's grid acquired
new runway sectors and relinquished previously held sectors while the
second client held its own sectors. That run lacked a confirmed isolated
fragment loss, so it only verified the driving phase.

The repeat run used staged bucket visibility to replicate the 48 objects
in a burst. The proxy dropped fragment 1 of Rust frame 1794 for the
observer and forwarded final fragment 2. That observer sent a
`gameStateNAck` for exactly frame 1794 and then resolved all 48 objects.
The server recorded 22 samples in the same occupied vehicle over 574.0
units of displacement. The driver acquired runway sectors as they
became available and cleared sectors that fell behind the vehicle.
The driver's grid retired 22 sectors and acquired 22 new sectors
between the fragment probe and the end of the drive.

In the first stock run, only 44 of the 48 boxes received network IDs
on the creating client. In the 40-box stock run, the creating client
initially registered 38 boxes. A registration retry supplied the last
two IDs. The shared fixture now retries registration before reporting
the list of network IDs.

The 40-box comparison matched [six ordered application records](../tests/fixtures/onesync_population_live/live_expected.log).
The proxy dropped stock frame 5835 fragment 1 and forwarded fragments 2
through 5. On Rust it dropped frame 1319 fragment 1, forwarded final
fragment 2, and recorded a missing-frame NAK for 1319. The stock capture
did not include a matching NAK. Each observer saw all 40 objects after
the isolated loss. The driver's grid retired 22 sectors and acquired 22
new ones in each run, moving from sector columns 44–48 to 40–44. In 22
occupied-vehicle samples, displacement was 603.9 units on stock and
573.4 on Rust.

In a repeat with `onesync_automaticResend false` on stock, both probes
again resolved all 40 objects after a fragment drop. Stock sent four
fragments for frame 4237 and the client requested frame 4237 after the
proxy discarded fragment 1. Rust sent two fragments for frame 1297 and
its client requested frame 1297 after the same targeted loss.

### Occupied vehicles and disabled population

After `POPULATION|parked`, run `population_probe_toggle` on the server
console. The fixture disables population in bucket 0, moves the driver
and occupied vehicle to bucket 31, disables population there, and
restores both buckets before returning the driver and vehicle to bucket 0.
Each step records the routing buckets and checks that the player remains
in the original vehicle.

Windows FXServer 38781 and Rust `d173fef` matched all six ordered
[bucket transition records](../tests/fixtures/onesync_population_live/live_toggle_expected.log)
with two GTA V Legacy 3889 clients per runtime. The driver remained
seated throughout. Replaying the reliable world-grid packets produced
these counts for the driver and observer after each transition:

| Transition | Stock sectors (driver, observer) | Original Rust | Fixed Rust |
| --- | ---: | ---: | ---: |
| Disable population in bucket 0 | 25, 22 | 0, 0 | 25, 22 |
| Move the occupied vehicle and driver to bucket 31 | 25, 25 | 25, 0 | 25, 25 |
| Disable population in bucket 31 | 25, 25 | 0, 0 | 25, 25 |
| Enable population and return both to bucket 0 | 22, 25 | 20, 23 | 22, 25 |

The fixed Rust run matched all six application records and all four
sector counts. It retained the disabled buckets' grid assignments and
kept the driver in the original vehicle. The transport test verifies
grid retention, and a separate Rust test verifies that a configured
request-control filter rejects requests from the disabled bucket.
Ambient clone admission and the other request-control policies were
outside the live comparison.

The repeat after merging current `main` into `dev` used Rust
`4c21fd5`. It reproduced all six bucket records and all four stock
sector counts. In the same session, the observer requested missing
frame 1849 and resolved all 40 objects. The driver remained in the
same vehicle over 559.2 units of displacement.

## Occupied migration during packet loss

On December 9, 2026, two GTA V Legacy 3889 clients ran the
[orphan fixture](../tests/fixtures/onesync_orphan_live/) against Rust
`d173fef` in fixed-slot OneSync with population disabled. They saw all
three vehicles. The original owner drove the mode 0 vehicle, and the
second client sat in the passenger seat. The server observed both
players in that vehicle before the owner's disconnect.

The original owner connected directly. The second client connected
through the loopback proxy with an 800 ms triggered UDP blackout. The
owner disconnected during the blackout, in which the proxy dropped 69
datagrams. The remaining client retained the same network vehicle and
its seat, received ownership of the mode 0 and mode 2 vehicles, and
stopped resolving the removed mode 1 vehicle. The fixture produced
[ten ordered lifecycle records](../tests/fixtures/onesync_orphan_live/live_burst_expected.log).

Start the fixture with `orphan_probe_occupied = "1"` in the server
`[convars]` table. Connect the owner directly and wait for spawn before
connecting the observer through the proxy.

```powershell
python -B tests/fixtures/local_onesync/udp_delay.py --port 30127 --backend-port 30124 --delay 0 --jitter 0 --loss 0 --burst-on-stdin --burst-duration-ms 800
```

When the server prints `ORPHAN|disconnect-now`, send `burst` to the
proxy's stdin. Wait for `burst started` and disconnect the owner during
the blackout. Check the proxy's drop count and the ordered server
records, including `ORPHAN|after-seat|true`.

## Pending live verification

Vehicle and pedestrian streaming uses a 424-unit entry radius and a 480-unit
exit radius for known vehicle and ped positions, measured horizontally.
Player clones stay in scope and a recipient's occupied vehicle stays
in scope. Unknown positions retain the existing streaming eligibility.
The scheduler favors nearby entities and player-occupied vehicles while
accounting for the age of the last send. On disconnect, a visible car or
bike occupied by a remaining player can migrate with its existing
network ID. An eligible peer already observing an unoccupied vehicle can
also take ownership. [Live orphan policy](onesync-server-entities.md#live-orphan-policy)

Clone removals are retried in bounded batches until acknowledged or until
the 1,800-frame retention window elapses. A missing-frame NAK can schedule
an earlier retry. For periodic burst-loss trials, the loopback proxy accepts
`--burst-every-ms 3000 --burst-duration-ms 500` and reports the number of
datagrams dropped during the bursts.

Crowded replication frames use numbered clone fragments with a target of
1,050 uncompressed bytes each. A single larger clone record travels in its
own fragment. When a seated player is in a synced car or bike with a known
position, population coverage uses the vehicle's position. Otherwise it
uses the player's position.

## Native pistol damage

Run the normal resource probe with `-ExpectedGameBuild 3889 -VerifyPistolDamage`
against both direct and delayed endpoints. It prepares stationary, moving,
and covered targets, fires one round with the local player ped, and
compares the target network ID, victim health changes, native damage events,
and last damaged bone. The covered scenario also checks the shooter's
native impact against the cover's bounds. The probe records the shooter's
native impact coordinates when available.

On Windows with two GTA V Legacy 3889 clients, the direct FXServer 38781
replay reached a stationary target roughly 12 m away. The line-of-sight
native returned the number `1`. The probe now accepts both the numeric and
Boolean success results. The following stock run spent one round and
reported an impact at `-1349.7155 -3060.8174 13.0981`. The target stayed
at 175 health and reported zero damage events and a zero last damaged bone.
Before the fixture correction, the direct Rust run at `ffb519d` spawned both
clients, observed both remote players, and stopped at the stationary-shot
readiness check. A repeat on direct Rust and the delayed runs on both
servers reached primary ENet admission and each timed out waiting for the
first spawn. The delayed proxy was configured for 100 ms delay per
direction, 15 ms jitter, and 1% packet loss. Moving and covered target
outcomes were still pending after those runs.

A fresh pair of GTA V Legacy 3889 clients per runtime then ran the same
camera-alignment fixture against FXServer 38781 and Rust
`2a8f080`. The shooter waited for the gameplay camera to align with
the target before triggering the native shot task. All six target and
transport combinations matched between FXServer 38781 and Rust.

| Target | Rounds spent | Target health | Health drops | Damage events | Events from the shooter | Last damaged bone |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| Stationary | 1 | 175 to 150 | 1 | 1 | 1 | 24817 |
| Moving | 1 | 175 to 150 | 1 | 1 | 1 | 24817 |
| Covered | 1 | 175 to 175 | 0 | 0 | 0 | 0 |

The delayed cases used the loopback UDP proxy at 100 ms delay per
direction, 15 ms jitter, and 1% packet loss. For the stationary and moving
run, the last proxy reports showed 5,789 forwarded and 59 dropped
datagrams on stock, and 7,344 forwarded and 73 dropped on Rust. The
separate covered run reported 5,270 forwarded and 55 dropped on stock,
and 5,696 forwarded and 59 dropped on Rust. The native impact coordinates
varied between runs.

The original covered setup still reported clear line of sight on both
runtimes and stopped before the shot. Loading the container's collision
and placing its long axis across the range blocked line of sight on both.
An intermediate object-only shape test returned entity `0` and stopped
before firing. The confirmed covered run uses blocked line of sight as
the readiness check and verifies the native impact against the rotated
container's local bounds. The measured local impact X was `-1.317627`
against a minimum X of `-1.317642` in all four covered runs. The other two
coordinates also fell inside the bounds, and the target took zero damage.

To repeat the comparison, serve `tests/fixtures/local_onesync/probe.lua`
as a client script on both runtimes. Include the repository's `spawn.lua`
from `src/server/client_resources/spawn.lua` in the stock resource to
produce the same spawn and visibility markers.
Run a loopback LAN server with non-big OneSync, population disabled, and
game build 3889. Compare the client log records from `-VerifyPistolDamage`
on the server port and on the proxy port. Keep the shot, damage, and spawn
records when a case fails so a setup failure can be distinguished from a
fired round that missed.

## Outfit replication

On 2026-12-07, two Windows GTA V Legacy 3889 FiveM clients ran the built-in
outfit probe against Rust revision `7233859` with
`--features live-onesync-probe`, LAN loopback, and population disabled.
Both clients spawned and observed each other. Player 1 changed component
4 on model `-1589423867` to drawable 1 and texture 0. Player 2 read the
same values on the remote player.

Run `tools/live_fivem_pair.ps1 -ExpectedGameBuild 3889 -VerifyClothing`
against the fixture build. In the successful Windows run, the primary
client joined and spawned before the second client started. The probe
uses the clothing assets installed with GTA V. Addon asset loading and
a 55-client session still need live verification.
