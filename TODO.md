# FxServer-Rust roadmap

This list holds known defects, missing features and work that affects players or server owners. Live test cases are in the [FiveM client checklist](testing.md). Reference comparisons and measurements are in the [38781 audit](docs/fxserver-38781-audit.md) and [Windows roadmap checks](docs/windows-roadmap-checks.md).

Many defects below were reproduced only on Rust or found in source. Confirm the expected behavior against the Windows reference before changing it. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Damage and game events

- [ ] **Kill desync in PvP.** The shooter sees the victim die, but the victim stays alive. This happened in Redzone and did not happen on stock FXServer with the same resources. Rust no longer loses hits to short payloads, a full script queue, a bucket change during Lua handlers or an unacknowledged ped create ([current behavior](docs/native-compatibility.md#game-events-between-players)). Repeat the fight with two live clients. The `[sebzes]` lines (convar `dream_sebzesdiag`) show whether the framework cancels the event.
- [ ] **Game build 3095 is untested.** The Dream PvP profile enforces `sv_enforceGameBuild 3095`, but every `GameEvent::read` test uses 3889. Capture real `WEAPON_DAMAGE_EVENT` and reply packets from 3095 clients (pistol, rifle, headshot, melee, vehicle) and add parser fixtures for that build. Do the same for the ped health and game-state sync nodes used by `GetEntityHealth`.
- [ ] **Unexplained damage sequence failure.** One load test with 1,000 peers in 100 buckets stopped on a [damage sequence mismatch](docs/performance-review.md#separate-cpu-control). It did not recur in four later runs. The driver now reports the peer IDs and sequence numbers. Find where the event was lost or reordered.
- [ ] **Missing health events.** Rust updates ped health without emitting `onPedHealthChanged` and `onPedDeath`. Add both for players and NPCs using the [reference order and arguments](docs/fxserver-38781-audit.md#scripting-and-network-observations).

## Players and OneSync

- [ ] **Entities lost with their last owner.** Rust removes a client-scripted ped or vehicle when its owner leaves and nobody else is in range. The reference can return it to its first owner.
- [ ] **State bag overwrite.** Setting a key locally to B after replicating A can leave late joiners on A. A later replicated B can also be sent again to existing clients.
- [ ] **Delayed state bag deletions.** With 32 keys changing constantly, [Bags::updates](src/server/onesync/state_bags.rs) postpones deletion of a later key until traffic drops. Let every key make progress.
- [ ] **Blip limit.** Blip creation stops after 8,192 blips even when old ones were removed. Reuse freed capacity without reviving stale handles.
- [ ] **Lost blip removals.** [RemoveBlip](src/scripting/natives/blips.rs) is dropped when the server event queue is full. Add a bounded retry that cannot remove a replacement blip.
- [ ] **Shared RPC queue.** All ownerless entities share 256 pending RPCs, so one busy vehicle can block the others.

## Resources and scripting

- [ ] **XeroShield anticheat does not run on Rust.** Find which natives, events or file paths it depends on.
- [ ] **C# support.** Only trusted classic assemblies run. Check whether the Dream PvP profile ships any `*.net.dll`. Resolve the [vMenu.Enhanced CLR failure](docs/managed-vmenu.md) and support exports between C# resources.
- [ ] **Lost nil results.** An export returning `1, nil, nil` delivers one value to another resource. Preserve the count in [pack_results and unpack_values](src/scripting/messagepack.rs).
- [ ] **Stale exports.** Replacing an export inside a running resource leaves callers on the old function. Invalidate the [cached lookup](src/scripting/natives/exports.lua) if the reference exposes the replacement.
- [ ] **Expired callbacks.** Function references between Lua and Node stop working after [512 newer callbacks](docs/native-compatibility.md#node-event-bytes-and-callback-lifetime), even while they are still in use.
- [ ] **Entity and Player proxies.** [Rust proxies](src/scripting/natives/state_bags.lua) accept writes to arbitrary fields and lose their identity when passed between resources.
- [ ] **Failed dependency cycles.** If A fails in an A → B → A cycle, B stays started. Roll back only the resources started by that attempt.
- [ ] **Command permissions.** Stopping a public command removes a [manually granted ACE](src/scripting/administration.rs) for the same name. Registering a command again changes its handler but keeps the first public or restricted setting.
- [ ] **Binary database parameters.** Using the same parameter table twice in one [oxmysql request](src/scripting/node.lua) converts invalid UTF-8 bytes only on the first use.
- [ ] **Node module paths.** `require('./a/')` picks `a.js` over `a/index.js`, and a folder such as `app_node_modules` is mistaken for a package boundary in [CommonJS](src/scripting/node_commonjs.js).
- [ ] **Managed HTTP cancellation.** A cancelled C# request is not reported when the [callback queue](src/scripting/managed/callbacks.rs) is at its 64 KiB limit.
- [ ] **Missing console and manifest functions.** Add `toggle`, `vstr`, `+vstr` and `-vstr` to the console and `json.decode` to the manifest environment.

## Fog of War

- [ ] Attach the packed `fog-of-war.bin` to a release. No current release contains it, so the [automatic download](docs/fog-of-war.md#set-up-the-collision-file) has nothing to install.
- [ ] Check [resource maps](docs/fog-of-war.md#resource-maps-and-interiors) with two live clients: an exterior map, an MLO, a map with static YDR collision and an escrowed map. Record load time and memory with the full profile.

## txAdmin and Escrow

- [ ] **No customized txAdmin monitor.** `verify_monitor` accepts only the original 8.1.3 fingerprint, and the game server runs the embedded `rust-resources/monitor` (server.lua, menu.lua) instead of `citizen/system_resources/monitor`. Patches to `sv_main.lua` are therefore ignored. This affects the fixed player ID, `TxGetFixId`, `TxGetSourceFromFixId`, display names and the join gate. Either allow an opt-in custom monitor or expose hooks for player IDs and names.
- [ ] **Escrow fingerprints the whole citizen directory.** The escrow worker hashes all of `txRuntime/citizen`, so an unrelated change to a txAdmin file stops license authentication. The error now names the mismatch. Limit the fingerprint to the files Escrow needs, using the original 38790 artifact to compute it. Check the new message with a modified citizen file on an MSVC build.
- [ ] **Hung menu requests.** Requests pending in the [txAdmin menu](tools/portable/monitor/menu.lua) never get a reply when the admin list changes. Answer each one once before clearing the sessions.

## Voice, discovery and hosting

- [ ] **Mumble state updates.** A channel change sent together with `plugin_context` never reaches other players. An invalid channel combined with self-mute stops audio without notifying them. Fix both in [Lease::update](src/server/voice.rs).
- [ ] **Voice bandwidth.** Rust advertises 72,000 bit/s and the reference 144,000. Compare the [accounting rules](docs/fxserver-38781-audit.md#scripting-and-network-observations) before raising the limit.
- [ ] **LAN discovery.** An eight-byte challenge followed by LF or CRLF gets no reply from [info_response](src/server/discovery.rs).
- [ ] **Listing privacy.** Without a license, the `private` flag sent to a custom master depends on whether it is listed before the Cfx master in [Listing::for_masters](src/server/listing.rs).
- [ ] **nginx.** Verify the [proxy setup](docs/guide.md#nginx-and-other-proxies) with a live client: cached downloads through `fileserver_add`, a proxied connection endpoint and `X-Real-IP` identifiers. Then restore the profile's `fileserver_add` line and its 1 MB/s limit.
- [ ] **Public hosting.** Verify [licensed registration](docs/txadmin.md#optional-licensed-directory-registration) and internet play with provider-issued credentials.
- [ ] **RedM.** Verify [signed admission](docs/native-compatibility.md#redm-admission), then add RDR3 replication and mount state.

## Before the next release

- [ ] Verify a clean install and an upgrade of the Windows 38790 package with a signed FiveM client using the [txAdmin checklist](testing.md#signed-accounts-and-external-services).
- [ ] Run the [live client checklist](testing.md) with two clients and a late joiner.
