# FiveM FXServer 38781 comparison

Reviewed Rust revision `36eec30fb` against Windows build 38781, pinned to [8cbec36a](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08). The 30 reviews sampled server-facing behavior across the project. Each row gives the highest-priority finding or comparison to run in that area. The audit does not establish line-by-line coverage or an overall compatibility percentage.

**Reading the evidence**. Rows linking upstream files describe source comparisons. Confirm the observable effect on the Windows executable before changing behavior. Rows marked **Capture** refer to existing recorded observations. **Probe** identifies an unverified integration question. The [roadmap](../TODO.md) tracks planned fixes. Keep the intentional blip behavior separate from missing APIs.

## Follow-up reviews

Fifteen reviews started from Rust `fd6e2a3` on `dev`. The table combines overlapping findings. The reference column describes the pinned CitizenFX source for 38781. **Local** means a Linux Rust run, **Source** means code inspection only. No new Windows 38781 executable capture or live GTA session was available. The [roadmap](../TODO.md) lists the differences that need a fix.

### Player departure

[GameServer.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L1136-L1169) triggers `playerDropped` before `OnDrop`. The [OneSync drop callback](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L327-L341) schedules cleanup on the sync thread. [GetPlayerPed](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp#L330-L342) reads the client's player entity.

The Rust transport previously queued the notification, then removed the clone before scripts read it. The original fix captured the synchronized ped for transport drops and queued scope exits. A separate [Lua DropPlayer path](../src/scripting/natives/players.rs) dispatched the event directly. In the 13-bit loopback case at `b1a3aa1`, a script kick after explicit clone removal still returned handle 0, false and (0, 0, 0). The script path now makes the saved ped visible during synchronous dispatch when the clone is already gone. Creating a replacement ped clears that saved value. A live ped continues to use the normal lookup.

The expanded [loopback test](../src/server/transport/tests/player_sync.rs) covered 20 combinations in both debug and release builds on Linux. For 13-bit and 16-bit streams, each path ran with a live ped and again after explicitly removing its clone. All 20 returned handle 131072, true and (−108, 162, 163) in the handler. Each run matched all [120 historical pre-disconnect records](../tests/fixtures/player-sync-positions/expected.log). In the removal cases the normal lookup returned 0 before dispatch. The handle and position no longer resolved after cleanup.

| Path | Drop code | Cases |
|---|---|---|
| ENet disconnect | 2 | 4 |
| Client quit packet | 2 | 4 |
| Transport shutdown | 7 | 4 |
| Console command calling Lua `DropPlayer` | 1 | 4 |
| No game packets for 30 seconds, ENet still serviced | 5 | 4 |

The separate world test covered a seated ped, a clone removed before disconnect, a pending scope exit and reuse of the player and vehicle IDs. The snapshot cannot receive RPCs. Run `cargo test --locked --bin fxserver-rust -- departing_ped exposes_player_sync_positions --include-ignored --nocapture` to include the 30-second timeout checks.

The historical stock position rows end before the disconnect. Follow [testing.md](../testing.md#single-client-checks) for the new live comparison. Read the ped and coordinates before yielding. A player who never synchronized a ped has no snapshot. The ox_core bridge also tries to refresh its saved ped when the handler begins. Its previous polling interval was 250 ms. Verify the persisted character position on a signed profile. `playerLeftScope` reports a change in visibility and may occur independently of disconnect. The fix preserves existing event emission rules.

### Connection metrics

Run `cargo test --locked --test server_administration hides_departing_player -- --nocapture`. The two loopback peers use HTTP admission and ENet. [metrics.lua](../tests/fixtures/player-sync-positions/drop_position/metrics.lua) prints the stage, player ID, whether a name resolves, ping by name and hash, then last-message age by name and hash. The raw calls take the ID as a string and use `Citizen.ResultAsInteger()`. The test checks the temporary ID handoff and records eight rows across two joins and one departure before reconnecting.

| Stage | Name resolves | Ping, named and 0xFF1290D4 | Last message, named and 0x427E8E6A |
|---|---|---|---|
| Connecting, temporary ID | Yes | 0 | 2147483647 |
| Joining, previous ID | No | 0 | 2147483647 |
| Joining, assigned ID | Yes | 3 ms | 0 ms |
| Dropped, assigned ID | Yes | 3 ms | 0 ms |
| After dispatch, assigned ID | No | 0 | 2147483647 |

These are Linux loopback samples. Active timings vary between runs. Follow the [FiveM checklist](../testing.md#single-client-checks) on both hosts. The temporary ID is the unresolved comparison. The script only logs whether the player name exists.

### Repeat the startup and HTTP comparison

Use an isolated [audit_38781_events](../tests/fixtures/audit_38781_events) resource with Node enabled. Start it once per log. The Rust command creates a temporary profile with an ephemeral loopback port and uses Node from PATH. On 38781, start the resource with the same files, save the server log as `stock.log` and supply the game port to the timing command. Use UTF-8 logs.

```sh
python -B tests/audit_38781.py --rust target/release/fxserver-rust.exe > rust.log
python -B tests/audit_38781.py --port 30120
python -B tests/audit_38781.py --compare stock.log rust.log
```

The comparator checks 11 Lua and six JS rows, including listener order. Missing, duplicate and malformed rows fail the comparison. Compare HTTP timings separately. The timer starts immediately before sending the request and measures complete headers and the two-byte body. Both responses must have status 202 and body `ok`.

Linux debug and release agreed on 17/17 startup rows with Node 24.22.3. On release the HTTP/1.0 headers and body arrived at 1.0 and 1008.7 ms. HTTP/1.1 took 1.0 and 1019.1 ms. The manifest could neither resume a coroutine nor decode a JSON object. The proxy probes decoded tags 41 and 42 as strings. Both fresh proxies packed as hex `90` and lost their IDs. Both accepted an extra field.

For an isolated JS control, the following commands load the three hash-checked files from the extracted Windows 38781 artifact. A Node VM supplies an empty local sender, synchronous event forwarding and no-op boundary hooks. The bundled event dispatcher, MessagePack library and EventEmitter2 run unchanged. This control omits the native Windows host.

```sh
node tests/node_listener_reference.cjs PATH_TO_38781 > listeners.log
python -B tests/audit_38781.py --compare listeners.log rust.log --listeners-only
```

The six stages ran in the same order. **0/6 rows matched**. The strict outer and inner receivers were null in the bundled dispatcher and undefined on Rust. Both observed an empty source string on entry. After the inner event the dispatcher cleared source to null and Rust restored the empty string. Immediately after the outer emit, in the promise continuation and in the immediate callback, source was null in the dispatcher and undefined on Rust. Confirm these results on the full Windows executable before changing dispatch.

### Classic callbacks

The [classic host](../tools/managed/Host.cs) grants `RestrictedMemberAccess` to the resource domain. This permits reflection on assemblies whose permission set is the same as or a subset of the caller's. Keep the SHA-256 pins and rebuild both `Host.exe` and `CitizenFX.Core.Server.dll`. The [private handler probe](../tests/fixtures/fx_audit_12/Probe.cs) previously skipped its private method. Adding nonpublic discovery alone reproduced a `MethodAccessException` on Windows. The restricted grant enabled private instance and static methods. The [permission checks](../tests/fixtures/fx_audit_12/Permissions.cs) still denied unrestricted member access, skipping IL verification and unmanaged code. A read of an existing test file still raised `SecurityException`. This does not resolve vMenu's init-only setter verification failure.

The [Windows Server 2022 run](https://github.com/Pandatean/FxServer-Rust/actions/runs/50126812830/job/154563401192) passed the restricted host and server integration checks at `a3a5123`. Across two resource starts, the console probe checked 12 callbacks and two restricted command denials. It removed a deny principal to allow the command in each round.

Run from the repository root on Windows with .NET Framework 4 and a debug server build.

```powershell
python -B tests/fixtures/fx_audit_12/test_host.py
python -B tests/fixtures/fx_audit_12/check_server.py target/debug/fxserver-rust.exe
pwsh -NoProfile -File tools/managed/compare_callbacks.ps1 -Artifact PATH_TO_38781
```

The [comparison](../tools/managed/compare_callbacks.ps1) checks the SHA-256 of the extracted 38781 `CitizenFX.Core.dll` and runs its event dispatcher and the port on the same CLR. One delegate records A, waits for a controlled task and records B. A second delegate records C. In PowerShell 7.7.1 on Linux the completed task yielded ABC on both dispatchers. With the task pending the port originally recorded AC before release and ACB afterwards. It now matches the DLL in **2/2 cases**, recording A before release and ABC afterwards for the delayed case.

The port retains the handler list and arguments for that invocation within its existing 256 pending task limit. The script thread resumes the remaining handlers on a tick with the original invoking resource. Other events can proceed. [Order.cs](../tests/fixtures/fx_audit_12/Order.cs) checks a separate control event, an awaited delay, the script thread and the caller name. A delayed network exception logs its type, skips local-only listeners and continues with the original player ID. The isolated reference's error logger raised `SecurityException` outside FXServer. Full host exception handling and signed client comparisons remain open.

For the [client check](../testing.md#single-client-checks), set `FX_CLASSIC_REFERENCE` to the absolute path of `citizen/clr2/lib/mono/4.5/ref/CitizenFX.Core.Server.dll`. Compile into a disposable resource directory, setting `$resource` to its absolute path.

```powershell
& "$env:SystemRoot/Microsoft.NET/Framework64/v4.0.30319/csc.exe" /nologo /target:library "/r:$env:FX_CLASSIC_REFERENCE" "/out:$resource/Probe.net.dll" tests/fixtures/fx_audit_12/Probe.cs
if ($LASTEXITCODE) { throw 'Fixture compilation failed' }
Get-FileHash "$resource/Probe.net.dll" -Algorithm SHA256
```

Use a manifest with `fx_version 'cerulean'`, `game 'gta5'`, `server_only 'yes'` and `server_script 'Probe.net.dll'`. Pin that digest under `[managed.assemblies]` for the resource name on Rust. Use disposable profiles and supply a nonempty argument to each probe command.

### Scripting and network observations

The original observations below predate the expanded fixture. The Lua `check` rows include the success flag from `pcall` before the reported values.

| Case | Pinned reference | Rust evidence |
|---|---|---|
| Timeout and internal events | [ClearTimeout](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp#L1136-L1159) narrows IDs to an int. [RegisterNetEvent](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua#L288-L307) excludes command fallback. | **Local**. Clearing the ID plus 2³² then the original returned false then true. **Source**. [Lua registration](../src/scripting/natives/events.lua) marks every name network-safe. Verify internal event filtering across all layers. |
| Temporary player ID | [InitConnect](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp#L744) assigns a temporary ID. [Player natives](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp#L167-L205) return −1 without a peer and time since last seen for a resolved client. | **Local**. Name present, ping 0, last message 2147483647. [The numeric lookup](../src/scripting/natives/players.rs) only handles 16-bit IDs here. |
| Manifest environment | [Metadata libraries](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-metadata-lua/src/LuaMetaDataLoader.cpp#L21-L31) load coroutine and RapidJSON. | **Local**. The manifest reported `function` for `coroutine` and `nil` for `json.decode`. [Rust](../src/scripting/manifest.rs) supplies an encode-only JSON table. |
| Bag overwrite | [StateBagComponent.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/StateBagComponent.cpp#L274-L313) suppresses an equal current value. [New targets](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/StateBagComponent.cpp#L567-L588) receive current data. | **Source**. [Rust](../src/server/onesync/state_bags.rs) compares with the last replicated value. A local B after replicated A can leave a late joiner on A and cause a later replicated B to reach existing clients. |
| Ownership | [No migration candidate](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L2972-L2981) can return a client-scripted creation to its first owner. [Takeover](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L3121-L3162) can assign a connected target directly. | **Source**. [Rust ownership](../src/server/onesync/replication/ownership.rs) removes ordinary unretained entities with no candidate. [Transfer eligibility](../src/server/onesync/replication.rs) requires a matching visible creation. |
| JS listener context | [V8 event dispatch](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/v8/main.js#L519-L539) uses a null receiver and resets source to null. | **Local**. In [Rust Node](../src/scripting/node.js), the strict listener's receiver was undefined. After dispatch, `globalThis.source` was undefined in the fresh resource. |
| Status and HTTP timing | [Info handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp#L307-L323) uses four requests/s and burst ten with proxy exemptions. [Resource HTTP](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceHttpHandler.cpp#L214-L217) skips early headers for HTTP/1.0. | **Source**. No equivalent limiter on the [info route](../src/server/status.rs). **Local**. Response headers arrived in 1 ms for HTTP/1.0 and 13 ms for HTTP/1.1. Both bodies finished after about 1.03 s in one loopback run. |
| Player and entity proxies | [Lua proxy types](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua#L813-L943) preserve identity using tags 41 and 42 and reject arbitrary new fields. | **Local**. [Rust proxies](../src/scripting/natives/state_bags.lua) wrapped a string entity, exposed no numeric ID for `Player("007")` and accepted a field write. Tag 42 decoded to a string. A round trip lost the player ID. |
| Mumble | [Defaults](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/conf.cpp#L48) advertise 144,000 bit/s. [Voice accounting](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/client.cpp#L845-L850) charges an extra 32 bytes and skips charging rejected packets. | **Source**. [Rust](../src/server/voice.rs) advertises 72,000. Its [one-second window](../src/server/voice/udp.rs) charges payload bytes including rejected attempts. Compare twenty valid 500-byte target-31 loopback packets within one window after authentication. |
| Console | [Console variables](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/Console.Variables.cpp#L67-L134) support toggling a value and buffering a command stored in a convar. | **Local**. After `set audit_flag true`, `toggle audit_flag` was unknown and left true. With `audit_cmd` set to `set audit_result after`, `vstr audit_cmd` was unknown and left `audit_result` at before. |
| KVP | [Raw setters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp#L345-L355) exist in source. [FindKvp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp#L266-L292) takes a substring before advancing. Check access to undeclared hashes and handling of out-of-range offsets. | **Local**. On a disposable key containing integer 1, invoking 0xF1C42CF8 with one byte 42 returned false and left 1. Resource `a` passed an iterator for key `x` to `observer`. [Rust](../src/scripting/natives/kvp.rs) returned an empty string there, then nil in `a`. |
| Classic C# | [Handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/clrcore/EventHandlerDictionary.cs#L98-L119) await each returned task. [ExportDictionary](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/clrcore/ExportDictionary.cs#L15-L70) resolves other resources. | **Local**. [The isolated dispatcher comparison](#classic-callbacks) now matches both completed and delayed task order. A second resource calling a `Twice(21)` export encounters an unsupported indexer. |
| RPCs and blips | [Ownerless callbacks](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp#L493-L502) are per entity. [Creation tokens](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp#L361-L365) use a 24-bit generator. | **Source**. [Deferred RPCs](../src/server/transport/host/events.rs) share a host limit of 256. [Blip tokens](../src/server/onesync/world/rpc.rs) stop after 8,192 allocations in the same world. |
| Ped health events | [Health changes](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp#L3744-L3817) emit a change before a death on a positive-to-zero transition. The seven change arguments include previous and current health and armour, attacker and weapon hash. | **Source**. [Rust](../src/server/onesync/replication/entity_data.rs) decodes health but lacks both event emitters. Record initial synchronization, unchanged repeats and an unresolved attacker separately. |

### December 25 follow-up

These results replace the matching rows above. Rust and stock 38781 ran the same resources on one Windows host.

| Area | Result |
|---|---|
| Entity and Player proxies | All eight proxy rows of the [startup fixture](#repeat-the-startup-and-http-comparison) matched, including tags 41 and 42, the packed bytes and the write error. |
| Node callbacks | 18 of 18 [lifetime observations](native-compatibility.md#node-event-bytes-and-callback-lifetime) matched. |
| LAN discovery | Six `getinfo` challenges matched. Stock also stays silent when eight bytes are followed by LF or CRLF, and returns CR and byte 255 unchanged. |
| Ped health | `onPedHealthChanged` and `onPedDeath` run in the reference order with the seven and three reference arguments. |
| State bags | A bag holds one current value. A late joiner receives it even if the last write was local. Writing an equal value sends nothing. Deletions take their turn when every key keeps changing. |
| Ownership | A client-scripted entity returns to its connected first owner when its last owner leaves and nobody else is in range. |
| Blips and RPCs | Removed blips free capacity. Removals wait when the event queue is full. Each ownerless entity has its own queue. |
| Voice | Rust advertises 144,000 bit/s, charges 32 bytes per packet in addition to its length and does not charge rejected packets. |

Source review of the pinned commit found three earlier entries to be stock behavior. Rust keeps them. Stock [does not broadcast](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/messagehandler.cpp) a channel change sent with `plugin_context`. It applies a self-mute and then stops at an invalid channel without telling others. The listing's `private` flag [depends on master order](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp).

The startup fixture matched 8 of 17 rows.

On December 26 all 17 rows matched stock 38781 on Windows. Node listeners receive a null `this` and `source` is null after dispatch. Manifests can use `coroutine` within the manifest instruction limit, and `ClearTimeout` uses the low 32 bits of an ID. The listener order still differs on one point. Stock runs the immediate callback before the promise continuation and Rust runs it after, as Node.js does.

#### Server profile from the Cfx Portal

Stock 38781 does not load the Portal profile. After license authentication `sv_hostname` stayed at its default, and `info.json` had no icon, `sv_projectName` or tags. Stock sent an unlisted heartbeat even with an empty `sv_master1`. Cfx then returned the Portal name, tagline, description, tags, language, banner and icon URL for the server's join code at `https://frontend.cfx-services.net/api/servers/single/CODE`.

The same heartbeat from Rust was accepted, but Cfx replaced the name with `Invalid server (internal validation failed)` and omitted the Portal fields. A new stock heartbeat restored them. The profile was still available four minutes after the last heartbeat and gone after eight. Rust therefore sends no heartbeat for the profile. It registers with the license's nucleus token as stock does, takes the join code from `web_baseUrl` and only reads the profile, which it saves for later starts. In a local Windows run the name, texts and icon were in `info.json` and `dynamic.json` 5.6 s after launch.

#### Two live clients

Two FiveM Legacy clients on one PC joined [onesync_live_regressions](../tests/fixtures/onesync_live_regressions) over loopback. The run was repeated on Rust with `sv_enforceGameBuild` 3889 and 3095, and on stock 38781 with 3889. Player 2 disconnected at `LIVE|reconnect` and rejoined as the late joiner. The fixture ends with `LIVE|done`.

| Check | Rust 3889 | Rust 3095 | Stock 3889 |
|---|---|---|---|
| Local write B after replicated A, then late join | A keeps A, late joiner gets B | Same | Same |
| Key deleted while 32 others change every tick | Gone on both clients | Same | Same |
| Vehicle after its last owner disconnects | Kept, owned by its first owner | Same | Same |
| Player armour and health edits, NPC killed by script | Same rows and order as stock | Same | Reference |
| Pistol kill of a player | Zero health on the server and both clients, one death event | Same | Same |
| 8,300 blips created and removed, then one kept | Kept blip visible, none left over | Same | 1,697 removed blips remained |

One row differed. The first NPC shot raised its health from 140 back to 200 before the kill on both servers at 3889. Stock's row named the attacker and weapon while Rust's had zeros. Both parsers take these values from the client's packet, so the cause may be the game. The leftover stock blips are the known [RemoveBlip difference](native-compatibility.md).

With 3095 the client log reads `build 3095 (exe 3889)`. The reference [tells clients](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/shared/CrossBuildRuntime.h#L44-L49) to run the 3889 executable, so damage and health packets use the 3889 layout. Rifles, melee and vehicle damage were not repeated on 3095.
## First checks

1. Reproduce admission and permission behavior in isolation (rows 16 and 3). Compare actual outcomes as well as messages.
2. Run paired scripting fixtures for missing public interfaces (6, 7, 11 and 12). Use the same manifests, scripts, build and resource order.
3. Check operational compatibility before migrating an existing server (2, 9 and 15). Use disposable copies of persisted data.
4. Use two real FiveM clients for ownership, scope, state and voice claims. Capture client and server results separately.

## Client-free integration

The table below records the original findings at `36eec30fb`. The follow-up on `dev` through `e615ef4` integrated 24 worker commits and tested the combined server on Windows. The tests below use local fixtures and synthetic traffic. They do not establish full 38781 parity.

- CLI, resources and permissions (1–5, 16, 30). Public plus-prefixed set values can be reconsidered as commands. Runtime `exec` accepts bounded server-root CFG files with caller permissions. The tests exercise nested reloads, missing files, cycles, direct and inherited everyone rules, Windows literal names, constraint diagnostics and empty names. A two-resource HTTP admission probe confirms that a second successful completion cannot erase a rejection or issue a token.
- Lua and JS (6–8, 10–11). Start [audit06](../tests/fixtures/audit06) as the only resource for 11 promise checks. Run `python -B tests/fixtures/fx_audit_7/run.py target/debug/fxserver-rust.exe` for 12 checks across two VMs. These verify the observed marker behavior, not a custom native decoder. JSON precedence and JS selection are regression coverage only. Run `python -B tests/fixtures/fx_audit_10/test_selection.py` and `node tests/node_events.cjs`. With NODE_EXECUTABLE pointing to Node 26.14.0, all 11 tests selected by `cargo test --locked --bin fxserver-rust scripting::lifecycle::node_tests -- --ignored --test-threads=1` passed. Local Node events preserve binary payloads and call raw listeners first. The [cross-resource and loopback probes](native-compatibility.md#node-event-bytes-and-callback-lifetime) preserve raw bytes locally. Paired stock runs remain open.
- Storage and managed scripts (9, 12). With rocksdict 0.3.29, `python -B -m unittest discover -s tests -p test_stock_kvp_import.py` passed six cases including rejection of target-table triggers. `python -B tests/fixtures/fx_audit_12/test_host.py` passed the restricted host probe for public static events and attributed commands. See the [subsequent private-handler checks](#classic-callbacks).
- HTTP and assets (13–15). Tests cover request-time refresh of separate public and private player snapshots after one second, per-peer rate limits, proxy exemption, default and overridden outbound user agents, empty 404 results, particle files, dot directories and repeat asset discovery.
- Networking (17–20, 25). The mDNS tests preserve loopback privacy. ENet scales shared peer capacity with endpoint count. Latent sends keep the existing byte cap and allow up to one tick's packet budget in pending transfers per peer. Tests check 17 transfers, tiny-event saturation, acknowledgements and expiration. ACK frame selection is separate from entity ordering. Mumble tests cover both permission masks on the wire, with the live listener using the regular role.
- txAdmin (26). The loopback check uses the test ticket and mock panel. In five trials a 503 followed by approval completed in 30.14 s, delayed approval in 3.13 s, and malformed, denied and approved decisions each took one request. The server sends progress, stops on a decision and allows up to five attempts spaced 30 seconds apart for transport failures or non-200 responses. The framework must also approve. WebPipe tests exercise a 196,608-byte reply in both reassembly modes.
- Profiler (28). Local tests cover MessagePack round trips, JSON export, invalid paths and oversized files. The loader caps files at 32 MiB. Stock file interchange remains open.

Both `cargo test --locked` and `cargo test --release --locked` passed 600 tests each, with 95 ignored in each default run. Formatting, all-target Clippy with warnings denied, six comparator tests and the inventory check passed. The local native smoke run emitted 63 cases and six completion groups. No FiveM client, public listing or live commerce test was used.

## Comparison by area

| ID | Area | Reference | Rust project | Finding and verification |
|---|---|---|---|---|
| 1 | Launcher and CLI | [OptionTokenizer.h](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/OptionTokenizer.h) | [startup.rs](../src/config/startup.rs) | Tokenization differs from configure_with_license. Capture argv and executed commands with an empty value and with +exec as a +set value. Check the Windows launcher separately. |
| 2 | Runtime configuration | [ServerInstance.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp) | [administration.rs](../src/scripting/administration.rs) | Stock registers exec at runtime. Rust parses it at startup. Test a console reload, a nested include, a missing file and command permissions. |
| 3 | ACE inheritance | [Security.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/se/Security.cpp) | [acl.rs](../src/scripting/administration/acl.rs) | CheckPrivilege adds everyone but traverses parents from the queried principal. Acl::access traverses both. Compare inherited allow and deny for an unrelated principal. |
| 4 | Manifest discovery | [ResourceMetaDataComponent.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceMetaDataComponent.cpp) | [manifest.rs](../src/scripting/manifest.rs) | MatchFiles and file_paths treat literal names differently. Compare Main.lua against main.lua on Windows with both a literal and a glob. |
| 5 | Resource dependencies | [ResourceDependencyLoader.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp) | [lifecycle.rs](../src/scripting/lifecycle.rs) | prepare_start can return early on a dependency constraint error. Place a stopped valid dependency between two failed constraints and record diagnostics and start events. |
| 6 | Lua promises | [deferred.lua](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/deferred.lua) | [promise.lua](../src/scripting/promise.lua) | Missing all, map, first and initializer handling in new. Compare resolution order, nested promises, first rejection and thrown initializers. |
| 7 | Lua native results | [LuaScriptRuntime.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp) | [invoke.lua](../src/scripting/natives/invoke.lua) | ResultAsObject2 ignores the supplied decoder. Compare the binary input and return values of successful and failing GetAllPeds decoders across two VMs. |
| 8 | Serialization | [stock.records](../tests/fixtures/json_layout_probe/stock.records) | [encode.rs](../src/scripting/json/encode.rs) | Capture. Conflicting pretty and indent options produced both layouts across eight stock runs. Rust prioritizes pretty. Repeat with reversed insertion order before choosing behavior. |
| 9 | KVP storage | [ServerKVScriptFunctions.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp) | [kvp.rs](../src/scripting/natives/kvp.rs) | Stock uses RocksDB and Rust opens kvp.sqlite3. Test migration on copies with binary values and resource namespaces. This concerns existing data, not the Lua API count. |
| 10 | JavaScript selection | [NodeScriptRuntime.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-node/src/NodeScriptRuntime.cpp) | [node.rs](../src/scripting/node.rs) | HandlesFile checks for a .js substring while Rust checks the suffix. Compare a harmless probe.js.txt marker under each runtime before broadening file selection. |
| 11 | Node events | [main.js](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/v8/main.js) | [node.js](../src/scripting/node.js) | Verify addRawEventListener, addRawEventHandler and setMaxRawEventListeners against stock. Compare raw MessagePack bytes, sender identity and ordinary decoded callbacks on one binary event. |
| 12 | Classic C# | [BaseScript.cs](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/clrcore/BaseScript.cs) | [Core.cs](../tools/managed/Core.cs) | The [restricted host](#classic-callbacks) now discovers public and nonpublic handlers. Compare permissions and restart cleanup with a signed client on both hosts. |
| 13 | Server status | [InfoHttpHandler.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp) | [status.rs](../src/server/status.rs) | Compare players.json throttling and snapshot cadence. Stock declares 4 requests per second with burst 10 and periodically rebuilds lists. Check all middleware before adding another limiter. |
| 14 | Resource HTTP | [HttpScriptFunctions.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/HttpScriptFunctions.cpp) | [outbound_http.rs](../src/scripting/natives/outbound_http.rs) | Use a loopback echo endpoint to check the default FXServer/PerformHttpRequest user agent and caller override. Compare the exact error text for an empty HTTP 404 response. |
| 15 | Streaming assets | [ResourceStreamComponent.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceStreamComponent.cpp) | [custom.rs](../src/server/client_resources/custom.rs) | find_streams filters extensions including exclusion of .ypt and traverses dot directories. Compare published streamFiles for a valid particle asset and a hidden subfolder. Preserve canonical path checks. |
| 16 | Connection deferrals | [ClientDeferral.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientDeferral.cpp) | [connection.rs](../src/scripting/natives/events/connection.rs) | Stock retains rejection in the deferral state. Rust assigns a new result on each done call. Check final admission and message for repeated completion with another resource still pending. |
| 17 | LAN discovery | [TcpListenManager.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-net/src/TcpListenManager.cpp) | [mdns.rs](../src/server/mdns.rs) | RegisterDns and game_port differ on loopback, IPv6 and bind timing. Measure actual Windows announcements before changing local-only privacy behavior. |
| 18 | ENet endpoints | [GameServerNet.ENet.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServerNet.ENet.cpp) | [host.rs](../src/server/transport/host.rs) | Stock constructs per-endpoint hosts. GameHost shares capacity. Measure simultaneous pending and admitted peers on two bound UDP ports while enforcing the global slot limit. |
| 19 | Latent events | [EventReassemblyComponent.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/EventReassemblyComponent.cpp) | [latent_events.rs](../src/server/latent_events.rs) | Rust limits pending sends to 16 per peer. Queue 17 identifiable V2 events and compare delivery after drain. Check all upstream queues before concluding stock has no limit. |
| 20 | Clone ACKs | [ServerGameState.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) | [clones.rs](../src/server/onesync/replication/clones.rs) | Stock updates fidx on each frame record. Rust selects the first and encodes zero if absent. Compare ACK headers for two indices followed by an unnumbered packet. |
| 21 | Entity ownership | [ServerGameState.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) | [ownership.rs](../src/server/onesync/replication/ownership.rs) | A retained client entity may acquire server_slot. Compare protection after ownership transfer with a genuine server script spawn using KeepEntity and sv_protectServerEntities. |
| 22 | OneSync scope | [ServerGameState.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp) | [scope.rs](../src/server/onesync/replication/scope.rs) | Rust uses 424 m entry and 480 m exit. Test both directions at 424 and 450 m with an unoccupied foreign vehicle outside owned sectors. Isolate other scope rules. |
| 23 | State bags | [StateBagComponent.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/StateBagComponent.cpp) | [state_bags.rs](../src/server/onesync/state_bags.rs) | SendAll reads current data while SentBags tracks replicated values. Replicate A then write B locally. Compare a late recipient with an existing observer before changing privacy semantics. |
| 24 | Entity RPC | [stock.log](../tests/fixtures/onesync-blip-hud/stock.log) | [blips.rs](../src/scripting/natives/blips.rs) | Capture. RemoveBlip leaves the blip visible in stock and removes it in Rust. This intentional difference accounts for two of 156 calls per ID width. Keep it documented. |
| 25 | Mumble | [messagehandler.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/messagehandler.cpp) | [listener.rs](../src/server/voice/listener.rs) | Compare PermissionQuery responses over TLS. Check returned permission bits for regular and admin sessions with the same channel configuration. |
| 26 | txAdmin | [txadmin.md](../docs/txadmin.md) | [menu.lua](../tools/portable/monitor/menu.lua) | Probe. Compare monitor 8.1.2 join retries and status messages with check_join in src/scripting/txadmin.rs. Check WebPipe transport and response completion with event reassembly on and off. |
| 27 | Escrow and components | [asset-escrow.md](../docs/asset-escrow.md) | [escrow.rs](../src/escrow.rs) | Capture. The fat_cop denial stopped the resource but Rust reported a generic package rejection. Distinguish entitlement errors only when supplied by the bridge. Gameplay enforcement remains unverified. |
| 28 | Profiler and diagnostics | [Profiler.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/Profiler.cpp) | [profiler.rs](../src/profiler.rs) | Stock supports MessagePack save and view from a file. Rust exposes saveJSON and live view. Compare file interchange, malformed input and console errors. |
| 29 | Commerce | [ServerExtCommerce.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerExtCommerce.cpp) | [commerce.rs](../src/server/commerce.rs) | Static only. Compare the package service with stock command queues and join or leave notifications. Review pending request coalescing separately. No live Tebex tests. |
| 30 | Resource commands | [ServerResources.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp) | [lifecycle.rs](../src/scripting/lifecycle.rs) | Stock ensure and restart handlers attempt lookup when the name is empty. Rust accepts empty names early. Compare quoted empty arguments through the console parser first. |

## Local verification

- `cargo test --locked stock` ran 80 matching tests successfully and skipped 17 ignored tests. The filter selects test names. It does not launch a new paired Windows comparison for every row.
- `python -B tools/native_inventory.py` verified 385 native hashes, four aliases and 78 RPC entries. This inventory does not include every scripting helper or establish behavioral equivalence.
- `python -B -m unittest discover -s tests -p test_native_parity.py` passed six comparator tests.
- See [compatibility notes](native-compatibility.md) for prior measurements, [Rust blip output](../tests/fixtures/onesync-blip-hud/rust.log) for the RPC exception and [managed host notes](managed-vmenu.md) for assembly constraints.
