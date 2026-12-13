# Additional server contracts

These observations were captured on Windows on December 12, 2026 against
FXServer 38781 and the Rust port on `dev`. The source reference is
[8cbec36](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08).
All game sessions used loopback. The OneSync runs used GTA V Legacy 3889,
fixed slots, eight places and the same spawn script. Use a fresh server
per resource, and a temporary stock configuration outside the checkout.
Provide the stock key through `CFX_BENCH_LICENSE_KEY` to the launch harness.
Do not retain the configuration, connection tokens or raw identity values.

## Client HTTP

All nine HTTP 200 responses matched after the fix. On each server, send
`method=initConnect&name=Audit&guid=42&protocol=12&gameName=gta5&gameBuild=3889`
to `/client` in LAN mode. Reuse its token in
`method=getEndpoints&token=...` throughout. Change `sv_endpoints` at the
console before each request. The array responses include a trailing CRLF.

| Input | Response on both servers |
| --- | --- |
| Empty | `[]` |
| `192.0.2.10:30120` | `["192.0.2.10:30120"]` |
| `192.0.2.12:30120  192.0.2.11:30121` | `["192.0.2.12:30120","192.0.2.11:30121"]` |
| Cleared | `[]` |
| 127 bytes at 128 | `[]` |
| 128 bytes at 128 | `[]` |
| 129 bytes at 128 | `{"error":"POST data too big"}` |
| 128 bytes, 128 to 127 during upload | `{"error":"POST data too big"}` |
| 128 bytes, 127 to 129 during upload | `[]` |

Pad the form with `&pad=` and ASCII x characters. For the last two rows,
send all but the last byte, change `sv_maxClientEndpointRequestSize` and
finish the request after the console has applied it. The error body has
no CRLF. Rust previously made the opposite decision in both split uploads.
The [process regression](../tests/native_startup.rs) uses HTTP 100 Continue
and a separate request to synchronize the change. Rust buffers at most the
larger of 100 KiB and the starting limit before applying the final limit.
Increasing the limit beyond that buffer during a larger upload remains
outside the measured range.

## Signed providers and registration

The local registration callback emits a structured trace on the
`citizen-server-impl` channel when trace output is enabled. Its data contains
`type = nucleus_connected` and the same HTTPS URL as the Lua event.
[Stock notification](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerNucleusMock.cpp#L127-L145)
and [Rust process logic](../src/scripting/lifecycle.rs) use a trailing slash.
Run `cargo test --locked registration_dispatches_lua_callback_and_targeted_notices`
to check the local provider, one exact trace payload, the Lua callback and notices.
This fixture does not establish public registration or directory visibility.

Run [audit_identity](../tests/fixtures/audit_identity/) with `sv_lan false`
and public listing disabled. On the registered stock server, one signed
client reached `playerConnecting`. The fixture observed license, Steam and
IP identifiers. The server was stopped after the provider observation,
before completion of the game download. The registration callback carried
one argument, the host convar was nonempty, and the argument equaled
`https://` plus that host and a trailing slash. The console listener saw
zero notice headers in the following ten seconds. An empty observation
cannot establish selection of matching notices.

Rust still requires a provider-issued server identity and a trusted key.
For loopback tests configure `local_game = true` and set `sv_lan = 'false'`
in the TOML convars. Set `CFX_SERVER_ID` and `CFX_TICKET_PUBLIC_KEY` in
the server process environment. The latter is the base64 PKCS#1 DER public
key from a trusted issuer. The operator pins the key at launch and must
restart for rotation. Missing configuration leaves signed admission closed.
LAN mode continues to use only the transport IP.

The [verifier](../src/server/client/ticket.rs) follows the pinned
[two-signature format](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp)
including the legacy RSA and SHA-1 parameters. It binds the GUID, expiry,
game and server identity, takes account identifiers from authenticated
data and rejects replay within the process. It keeps up to 65,536 active
GUID and expiry pairs. Restart clears that cache. The test vectors use a
disposable local key and a fictional server ID. Never configure a running
game server to trust the test key.

Run `cargo test --locked verifies_signed_admission` to send 14 requests
through the executable. The [offline vectors](../tests/fixtures/audit-ticket.json)
exercise linked acceptance, Steam-required rejection despite a form claim,
replay, wrong GUID, wrong game, wrong server, expiry, truncation and six
mutations. Lua sees three identifiers on the passing case. The session
test checks temporary and connected lifetimes and disconnect cleanup.
The [registration test](../src/server/registration/tests.rs) uses a local
provider for the event, host and positive and negative notice rules.

The stock license does not supply the two Rust registration inputs
`CFX_NUCLEUS_TOKEN` and `CFX_LICENSE_KEY_TOKEN`. An issued Rust registration,
live signed comparison with both account types, automatic public key
rotation, hardware tokens and live matching notices remain unverified.
Directory visibility is tracked independently.

## OneSync setup

On stock set `onesync legacy`, `onesync_enableInfinity false`,
`onesync_enableBeyond false` and `onesync_population false` on the command
line before loading the CFG. Prepend the [spawn script](../src/server/client_resources/spawn.lua)
to the client scripts in the temporary stock resource. On Rust enable
`local_game` and `local_onesync` with the matching dictionary and population
disabled. The Rust server supplies the spawn script. Use a separate port
for every launch. The initial Rust lockdown comparison used the release
build at `6ffc4af`. Follow-up runs used a debug build with the HTTP and
console changes, before the signed admission work. These LAN runs used
the same replication code throughout.

### Lockdown

Run [audit_onesync](../tests/fixtures/audit_onesync/) with one client.
All four attempts obtained a positive local network ID. The server checked
the same Blista model, mission population type 7, creating owner and
assigned bucket after 1.8 seconds. All four decisions matched.

| Global | Bucket | Both servers |
| --- | --- | --- |
| inactive | 101 inherited | admitted |
| strict | 102 inherited | rejected |
| strict | 103 inactive | admitted |
| inactive | 104 strict | rejected |

### Rectangle and object counts

A [follow-up with per-bucket lifetime tracking](onesync-control.md#returning-to-a-routing-bucket)
identified the two vehicles and verified matching 8/64 and 5/64 counts
after owner culling was corrected. The original measurements follow.

Issue `onesync_showObjectIds` before connecting. Both servers now report
`GLOBAL: 0/0 object IDs used/sent (-nan percent)`. After HTTP admission
and before ENet join both also print the client's 0/0 line. Rust previously
printed `nan` and omitted that line.

At `AUDIT|bounds`, issue `onesync_showObjectIds`, then `onesync_clearArea`
with the four reported coordinates. At `AUDIT|remaining`, issue another
dump. The fixture takes the bounds directly from server positions to
avoid rounding the edges. Both servers returned `00110` in left, lower,
right, upper, interior order. The upper two bounds are exclusive.

After the four vehicle attempts the global and per-client counts on
stock went from 8/64 to 5/64. Rust went from 6/64 to 3/64. Both released
three used IDs while retaining the grants. Stock repeated the higher
counts with the fixed-slot startup flags. The two additional used IDs
must be distinguished from the five measured objects.

On fresh servers with `set audit_edges_only 1` before connecting, the
fixture skips the vehicle attempts. All five removal decisions matched
again. The global and client lines on both servers went from 6/64
(9.38 percent) to 3/64 (4.69 percent). This isolates the difference to
the combined scenario. The dumps alone cannot identify the extra entities.

### Two-client replication

Run [audit_replication](../tests/fixtures/audit_replication/) on the
same settings. Connect the primary client directly. After `AUDIT|primary`,
connect the second through [udp_delay.py](../tests/fixtures/local_onesync/udp_delay.py)
with `--delay 0 --jitter 0 --loss 0 --burst-on-stdin --burst-duration-ms 14500`
and separate loopback proxy and backend ports. Send `burst` to the proxy
at `AUDIT|pause`. The observer is player 1 and the creator is player 2.
Each record contains the server game timer in milliseconds, the four
settings in order, the current owner and the observed value.

The observer samples changes of more than 0.05 units in the cone's Y
coordinate over 5.5 seconds at about 325 units. This measures client-visible
changes including rendering and scheduling effects. It cannot determine
exact packet cadence. In the first pair of runs with radius frequency
enabled, stock recorded 21 intervals with a 258 ms median and Rust 21 with
a 261 ms median. With it disabled the counts were 44 and 47 and the medians
73 and 68 ms. The occupied vehicle was visible at about 705 units, hidden
after vehicle culling was enabled, then visible with distance culling
disabled. Owner 2 persisted through those observations.

During the first 14.5 second loss burst, 803 stock and 931 Rust datagrams
were dropped. Both still reported two players and owner 2 after 11 seconds
with forced migration disabled. Both reported owner 1 two seconds after
enabling it. The stock client subsequently timed out. The vehicle had
already migrated, so the fixture now measures ordinary exit before loss.

The second pair completed all stages. The four flags below are
`onesync_distanceCulling`, `onesync_distanceCullVehicles`,
`onesync_radiusFrequency` and `onesync_forceMigration`, in that order.
1 means true. Times are local server timers in ms, with independent
origins. Each observation lists time, owner and the fixture value.
Frequency values give the number of intervals and the lower median in ms.

| Stage | Flags | Stock 38781 | Rust |
| --- | --- | --- | --- |
| frequency-on | 1010 | 207932 / 2 / 20,284 | 125862 / 2 / 19,258 |
| frequency-off | 1000 | 215726 / 2 / 36,110 | 133724 / 2 / 43,69 |
| distant-occupied | 1000 | 219587 / 2 / true | 136268 / 2 / true |
| vehicle-cull | 1100 | 222040 / 2 / false | 138587 / 2 / false |
| distance-off | 0100 | 225717 / 2 / true | 140908 / 2 / true |
| returned | 1110 | 229394 / 2 / true | 143576 / 2 / true |
| before-exit | 1110 | 229394 / 2 / 2 players | 143578 / 2 / 2 players |
| after-exit | 1110 | 234632 / 2 / x=900 | 147190 / 1 / x=900 |
| pause | 1110 | 240025 / 2 / x≈250 | 150833 / 2 / x≈250 |
| stale-disabled | 1110 | 251056 / 2 / 2 players | 161843 / 2 / 2 players |
| stale-enabled | 1111 | 253113 / 1 / 2 players | 163849 / 1 / 2 players |

All four visibility checks and ten of eleven owner samples agreed.
The exception was the empty Blista after ordinary scope exit. It was
last confirmed near x=197 before the driver left. The fixture waited
3.5 seconds after the driver's ped passed x=850 and sampled the ped
position again, without resampling the car position. This difference
needs a separate trace of the vehicle position and ownership over time.
The loss test used a fresh stationary cone owned by player 2. Both
servers kept the owner until forced migration was enabled. Concurrent
builds and frame hitches limit comparisons of the interval samples.
