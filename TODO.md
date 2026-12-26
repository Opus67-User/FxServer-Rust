# FxServer-Rust roadmap

This list holds known defects, missing features and work that affects players or server owners. Live test cases are in the [FiveM client checklist](testing.md). Reference comparisons and measurements are in the [38781 audit](docs/fxserver-38781-audit.md) and [Windows roadmap checks](docs/windows-roadmap-checks.md).

Many defects below were reproduced only on Rust or found in source. Confirm the expected behavior against the Windows reference before changing it. [Compatibility](docs/native-compatibility.md) · [Native inventory](docs/server-native-inventory.csv)

## Damage and game events

- [ ] **Kill desync in PvP.** The shooter sees the victim die, but the victim stays alive. This happened in Redzone and did not happen on stock FXServer with the same resources. Rust no longer loses hits to short payloads, a full script queue, a bucket change during Lua handlers or an unacknowledged ped create ([current behavior](docs/native-compatibility.md#game-events-between-players)). A scripted pistol kill between two live clients on game builds 3889 and 3095 left both clients and the server at zero health ([results](docs/fxserver-38781-audit.md#december-25-follow-up)). Repeat a real Redzone fight with the full profile. The `[sebzes]` lines (convar `dream_sebzesdiag`) show whether the framework cancels the event.
- [ ] **Unexplained damage sequence failure.** One load test with 1,000 peers in 100 buckets stopped on a [damage sequence mismatch](docs/performance-review.md#separate-cpu-control). It did not recur in four later runs. The driver now reports the peer IDs and sequence numbers. Find where the event was lost or reordered.
- [ ] **Shots seen by other players.** A client 4 m from a shooter fired by `TaskShootAtCoord` recorded no `IsPedShooting` frame and no bullet impact. The previous build behaved the same. Compare with stock before changing the server.

## Resources and scripting

- [ ] **XeroShield anticheat does not run on Rust.** Find which natives, events or file paths it depends on.
- [ ] **C# support.** Only trusted classic assemblies run. Check whether the Dream PvP profile ships any `*.net.dll`. Resolve the [vMenu.Enhanced CLR failure](docs/managed-vmenu.md) and support exports between C# resources.
- [ ] **Node listener context.** Event listeners see `this` as undefined and `source` returns to its previous value. Stock passes null and sets `source` to null after dispatch. An immediate callback also runs before a promise continuation there. See the [measured rows](docs/fxserver-38781-audit.md#december-25-follow-up).
- [ ] **Manifest coroutines and long timeout IDs.** Manifests cannot use `coroutine`, and `ClearTimeout(id + 2^32)` does not clear the timeout. Stock allows both.

## Fog of War

- [ ] Attach the packed `fog-of-war.bin` and `fog-of-war-props.bin` to a release. No current release contains them, so the [automatic download](docs/fog-of-war.md#set-up-the-collision-file) has nothing to install.
- [ ] Check [resource maps](docs/fog-of-war.md#resource-maps-and-interiors) with two live clients: an exterior map, an MLO, a map with its own YDR models and an escrowed map. Record load time and memory with the full profile.
- [ ] **Custom map props after a resource restart.** After another script resource restarted, two live clients lost a prop from a started map resource, while Fog of War still used it as cover ([steps](docs/fog-of-war.md#props)). Compare with stock and keep client and server props in step.

## Hosting

- [ ] **nginx.** Verify the [proxy setup](docs/guide.md#nginx-and-other-proxies) with a live client: cached downloads through `fileserver_add`, a proxied connection endpoint and `X-Real-IP` identifiers. Then restore the profile's `fileserver_add` line and its 1 MB/s limit.
- [ ] **Public hosting.** Verify [licensed registration](docs/txadmin.md#optional-licensed-directory-registration) and internet play with provider-issued credentials.
- [ ] **RedM.** Verify [signed admission](docs/native-compatibility.md#redm-admission), then add RDR3 replication and mount state.

## Before the next release

- [ ] Verify a clean install and an upgrade of the Windows 38790 package with a signed FiveM client using the [txAdmin checklist](testing.md#signed-accounts-and-external-services).
- [ ] Run the [live client checklist](testing.md) with two clients and a late joiner.
