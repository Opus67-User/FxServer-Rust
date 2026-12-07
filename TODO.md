# FxServer-Rust TODO

The reference is the official Windows
FXServer build **38781** and its [pinned CitizenFX source][upstream]. The [native inventory](docs/server-native-inventory.csv)
contains **385 canonical server-side Lua natives** and **4 aliases**. Of those
385 natives, 78 have direct OneSync RPC entries.

**The Lua runtime exposes 204 of 385 named bindings. The other 181 are pending.** Completed work and available bindings are recorded in [DONE.md](DONE.md). Full behavioral parity is
tracked by the release gates below. See the
[compatibility findings](docs/native-compatibility.md) and the
[measured performance](README.md#performance-benchmark).

## 1.5× benchmark targets

Measure each workload against stock in both launch orders. [Current results](docs/benchmarks.md#mixed-numeric-lua-prototype-and-transport-measurements) · [Feasibility plan](docs/performance-next-steps.md)

- [ ] Synchronous bcrypt verification at the original work factor.
- [ ] Fresh TCP throughput with one worker and with 32 workers.

## Native call bridge, console, and storage

- [ ] Extend hash dispatch to new native families, the pinned aliases, and pointer and vector results. Seven object-returning hashes and the tested coordinate result forms have stock comparisons. [Object results](docs/native-compatibility.md#object-results-through-the-native-bridge) · [Entity coordinates](docs/onesync-lua-gameplay.md#entity-coordinates)
- [ ] Compare live OneSync colshape enter and exit delivery against FXServer 38781 with two connected GTA V clients. Local tests cover clone movement, altitude, type filters, disconnect, and resource stop. [Live colshape behavior](docs/native-compatibility.md#live-colshape-events)
- [ ] Verify argument coercion, omitted arguments, result types and counts, output parameters, error text, and side effects against the same stock build.

## Client sessions and resource delivery

- [ ] Run the native pistol damage probe against stationary, moving, and covered targets on direct and delayed connections. [Pending live verification](docs/local-onesync.md#pending-live-verification)
- [ ] Verify OneSync entity streaming, occupied vehicle migration on owner disconnect, and clone removal after burst loss with two live 3889 clients. [Pending live verification](docs/local-onesync.md#pending-live-verification)
- [ ] Observe multipart clone frames and recovery after fragment loss under population load. Verify that population coverage follows the player's vehicle during sustained driving. [Pending live verification](docs/local-onesync.md#pending-live-verification)
- [ ] Verify OneSync spawn and mutual visibility on other supported GTA V builds.
- [ ] Verify signed admission with a registered Cfx.re server and compare incompatible build or protocol responses and cleanup when a client cancels or loses the connection during setup. [Connection method][upstream-connect] · [Game server][upstream-game-server]
- [ ] Implement `playerConnecting` deferrals and cancellation. Compare accept and reject outcomes, multi-resource progress, handover data, and the transition from a temporary `source` to the joined player ID. [Connection method][upstream-connect] · [Deferrals][upstream-deferrals]
- [ ] Maintain the player registry and its natives across join, normal exit, server drop, and reconnect. With two real clients, verify `playerJoining` and `playerDropped` ordering, player enumeration, identifiers, and cleanup. [Game server][upstream-game-server] · [Player natives][upstream-player-natives]

## Network events and OneSync

The current live baseline is loopback GTA V Legacy 3889 with non-big
OneSync. See
[WORKING.md](WORKING.md) for in-progress and reviewed branches before
claiming an item.

### Entity creation, ownership, and scope

- [ ] Compare server-created vehicles and objects, owner assignment, and state bag visibility with two stock GTA V clients. [Implementation and local checks](docs/onesync-server-entities.md)
- [ ] Compare explicit deletion, orphan modes, owner disconnect and retargeting with stock GTA V clients. [Local lifecycle checks](docs/onesync-server-entities.md)
- [ ] Compare boat, aircraft, trailer, train, object and door clones with stock clients. Check linked train carriages, controller changes and removal. [Implemented clone schemas](docs/onesync-server-entities.md)
- [ ] Compare the timing, arguments, and visibility of `entityCreating`, `entityCreated`, `entityRemoved`, `playerEnteredScope`, `playerLeftScope`, and the player/entity bucket change events. Verify cancellation, late join, and scope reentry without duplicate notifications. [OneSync state][upstream-onesync] · [OneSync natives][upstream-onesync-natives]
- [ ] Compare culling overrides against stock while crossing the distance and bucket boundaries. Verify the world-grid exception. [Local Lua and clone checks](docs/onesync-wire.md#culling-overrides)
- [ ] Compare population deltas and bucket transitions, including occupied vehicles and disabled population, with stock clients. [Population wire evidence](docs/local-onesync.md) · [Lockdown branch ready for review](https://github.com/Pandatean/FxServer-Rust/commit/8b2924f)
- [ ] Compare GTA V network array updates with stock clients. Local ENet tests covered late join, binary payloads, bucket isolation and release on disconnect. [Wire format and limits](docs/onesync-wire.md#synchronized-arrays)
- [ ] Expand the OneSync RPC bridge beyond entity transforms and `CreateVehicle`. [Transform payload and owner tests](docs/onesync-transform-rpc.md) Use the 78 inventoried RPC definitions and verify each family with connected clients. Cover target selection, missing or changing owners, pending creations, result types, and observable client effects. [Native inventory](docs/server-native-inventory.csv) · [Server RPC implementation][upstream-onesync-rpc]

### State bags

- [ ] Compare legacy and V2 client-originated state bag writes, ownership changes and stock rate-limit outcomes with real clients. [Local ENet and Lua verification](docs/onesync-lua-gameplay.md#client-state-bag-writes)
- [ ] Compare live entity and player bags, filters, callback order, scope replay and deletion with stock. [Stock global callback baseline](docs/onesync-lua-gameplay.md#state-bag-change-handlers)

### Network events and voice

- [ ] Extend the stock comparison for registered client/server Lua events. Cover MessagePack, sender context, targeted delivery, broadcasts, registration, ordering and rate limits with two stock clients. [Local event budget evidence](docs/onesync-wire.md#regular-resource-event-limits) [Server event routing][upstream-resources] · [Lua scheduler][upstream-scheduler]
- [ ] Compare bidirectional latent event delivery with stock. Local ENet covers throttling, duplicate fragments, binary data and reconnect. [Local verification](docs/latent-resource-events.md)
- [ ] Expand stock OneSync game-event coverage beyond vehicle component control request and reply. Compare additional callback families, request-control policy and blocking options with stock clients. [Local cancellable event verification](docs/onesync-game-events.md)
- [ ] Compare built-in Mumble voice against FXServer 38781 with two GTA V Legacy 3889 clients. Verify UDP media, proximity, whispers, listeners, and external voice-server coexistence. [Voice server natives][upstream-voice]

### Protocol modes and live verification

- [ ] Verify stock big mode and fixed-slot modes with real clients. Local ENet tests cover negotiation, extended client and server IDs, and vehicle-component event widths. [Mode and packet widths](docs/onesync-wire.md#mode-and-packet-widths)
- [ ] Compare the clone acknowledgment styles with two stock GTA V clients under induced packet loss. Local NAK tests cover missing fragments, updates and removals, stale acknowledgments, scope events and ID reuse. [Recovery tests](docs/onesync-wire.md)
- [ ] Run the local Lua gameplay fixture on stock Windows FXServer 38781 with equivalent spawn, OneSync, and resource settings. Compare ordered results for event delivery, vehicle creation, bucket reentry, state bags, cancellation, and owner disconnect. [Gameplay probe](docs/onesync-lua-gameplay.md)

## Script HTTP, public status, and diagnostics

- [ ] Match server listing heartbeat, privacy settings, and fallback status data through supported Cfx registration. Compare the payload with a controlled receiver before checking normal listing visibility with an authorized test server. [Listing heartbeat][upstream-game-server]
- [ ] Compare stack traces across scheduler boundaries and runtime transitions when those hosts are available.

## Release gates

- [ ] Bind every canonical name and all four aliases in the pinned inventory. Audit the full Lua surface.
- [ ] Maintain a live comparison case for every implemented native. Cover ordinary input, edge input, and state transitions or client effects where applicable.
- [ ] Pass the full reference comparison with equivalent configuration, resource registry, and client scenarios. Record the exact FXServer build, Rust revision, platform, and comparison output.
- [ ] Keep a repeatable two-client test session for the shipped protocol and OneSync modes. Record the client build, fixtures, settings, and which normal and failure scenarios passed against stock.
- [ ] Pass formatting, Clippy, debug and release tests, and an end-to-end startup check on each supported platform.
- [ ] Re-run the unchanged status and Lua benchmark after performance work. Publish native timings, HTTP throughput, latency, checksums, and any regressions in the English README.
- [ ] Assign each native family to an isolated development branch, review its evidence, and commit and push each verified change.

### Local verification commands

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
python -B -m unittest discover -s tests -p test_native_parity.py
python -B tools/native_inventory.py
```

## Native-by-native checklist

Pending named Lua bindings. Available bindings are in [DONE.md](DONE.md#native-by-native-checklist).
See the [canonical inventory](docs/server-native-inventory.csv) for hashes and RPC mappings.

<details>
<summary>A–F</summary>

- [ ] `AddBlipForArea`
- [ ] `AddBlipForCoord`
- [ ] `AddBlipForEntity`
- [ ] `AddBlipForRadius`
- [ ] `AddPedDecorationFromHashes`
- [ ] `ApplyForceToEntity`
- [ ] `CanPlayerStartCommerceSession`
- [ ] `ClearPedProp`
- [ ] `ClearPedSecondaryTask`
- [ ] `ClearPedTasks`
- [ ] `ClearPedTasksImmediately`
- [ ] `ClearPlayerWantedLevel`
- [ ] `CreateObject`
- [ ] `CreatePed`
- [ ] `CreatePedInsideVehicle`
- [ ] `DeleteTrain`
- [ ] `DoesBoatSinkWhenWrecked`
- [ ] `DoesPlayerOwnSku`
- [ ] `DoesPlayerOwnSkuExt`
- [ ] `DoesTrainStopAtStations`
- [ ] `DropPlayer`
- [ ] `FlagServerAsPrivate`

</details>

<details>
<summary>G</summary>

- [ ] `GetAirDragMultiplierForPlayersVehicle`
- [ ] `GetAllObjects`
- [ ] `GetBlipSprite`
- [ ] `GetConsoleBuffer`
- [ ] `GetCurrentPedWeapon`
- [ ] `GetEntitiesInRadius`
- [ ] `GetEntityAttachedTo`
- [ ] `GetEntityRemoteSyncedScenesAllowed`
- [ ] `GetHeliBodyHealth`
- [ ] `GetHeliDisableExplodeFromBodyDamage`
- [ ] `GetHeliEngineHealth`
- [ ] `GetHeliGasTankHealth`
- [ ] `GetHeliMainRotorDamageScale`
- [ ] `GetHeliMainRotorHealth`
- [ ] `GetHeliPitchControl`
- [ ] `GetHeliRearRotorDamageScale`
- [ ] `GetHeliRearRotorHealth`
- [ ] `GetHeliRollControl`
- [ ] `GetHeliTailRotorDamageScale`
- [ ] `GetHeliTailRotorHealth`
- [ ] `GetHeliThrottleControl`
- [ ] `GetHeliYawControl`
- [ ] `GetHostId`
- [ ] `GetIsHeliEngineRunning`
- [ ] `GetLandingGearState`
- [ ] `GetMount`
- [ ] `GetNumPlayerTokens`
- [ ] `GetPedRelationshipGroupHash`
- [ ] `GetPedScriptTaskCommand`
- [ ] `GetPedScriptTaskStage`
- [ ] `GetPedSpecificTaskType`
- [ ] `GetPedStealthMovement`
- [ ] `GetPlayerCameraRotation`
- [ ] `GetPlayerFakeWantedLevel`
- [ ] `GetPlayerFocusPos`
- [ ] `GetPlayerInvincible`
- [ ] `GetPlayerMaxArmour`
- [ ] `GetPlayerMaxHealth`
- [ ] `GetPlayerMeleeWeaponDamageModifier`
- [ ] `GetPlayerPeerStatistics`
- [ ] `GetPlayerTeam`
- [ ] `GetPlayerTimeInPursuit`
- [ ] `GetPlayerToken`
- [ ] `GetPlayerWantedCentrePosition`
- [ ] `GetPlayerWantedLevel`
- [ ] `GetPlayerWeaponDamageModifier`
- [ ] `GetPlayerWeaponDefenseModifier`
- [ ] `GetPlayerWeaponDefenseModifier_2`
- [ ] `GetSeatPedIsUsing`
- [ ] `GetSelectedPedWeapon`
- [ ] `GetThrusterSideRcsThrottle`
- [ ] `GetThrusterThrottle`
- [ ] `GetTrainBackwardCarriage`
- [ ] `GetTrainCarriageEngine`
- [ ] `GetTrainCarriageIndex`
- [ ] `GetTrainCruiseSpeed`
- [ ] `GetTrainDirection`
- [ ] `GetTrainForwardCarriage`
- [ ] `GetTrainState`
- [ ] `GetTrainTrackIndex`
- [ ] `GetVehicleFlightNozzlePosition`
- [ ] `GetVehicleHeadlightsColour`
- [ ] `GetVehicleHomingLockonState`
- [ ] `GetVehicleLockOnTarget`
- [ ] `GetVehicleNeonEnabled`
- [ ] `GiveWeaponComponentToPed`
- [ ] `GiveWeaponToPed`

</details>

<details>
<summary>H–R</summary>

- [ ] `HasEntityBeenMarkedAsNoLongerNeeded`
- [ ] `HasVehicleBeenDamagedByBullets`
- [ ] `IsBoatAnchoredAndFrozen`
- [ ] `IsBoatWrecked`
- [ ] `IsFlashLightOn`
- [ ] `IsHeliTailBoomBreakable`
- [ ] `IsHeliTailBoomBroken`
- [ ] `IsPedHandcuffed`
- [ ] `IsPedInAnyVehicle`
- [ ] `IsPedInVehicle`
- [ ] `IsPedOnMount`
- [ ] `IsPedRagdoll`
- [ ] `IsPedStrafing`
- [ ] `IsPedUsingActionMode`
- [ ] `IsPlayerCommerceInfoLoaded`
- [ ] `IsPlayerCommerceInfoLoadedExt`
- [ ] `IsPlayerEvadingWantedLevel`
- [ ] `IsPlayerInFreeCamMode`
- [ ] `IsPlayerUsingSuperJump`
- [ ] `IsTrainCaboose`
- [ ] `IsVehicleExtraTurnedOn`
- [ ] `IsVehicleWindowIntact`
- [ ] `LoadPlayerCommerceData`
- [ ] `LoadPlayerCommerceDataExt`
- [ ] `NetworkGetVoiceProximityOverrideForPlayer`
- [ ] `PrintStructuredTrace`
- [ ] `RegisterConsoleListener`
- [ ] `RegisterResourceAsset`
- [ ] `RemoveAllPedWeapons`
- [ ] `RemoveBlip`
- [ ] `RemoveWeaponComponentFromPed`
- [ ] `RemoveWeaponFromPed`
- [ ] `RequestPlayerCommerceSession`

</details>

<details>
<summary>S–Z</summary>

- [ ] `ScanResourceRoot`
- [ ] `ScheduleResourceTick`
- [ ] `SetBlipSprite`
- [ ] `SetCurrentPedWeapon`
- [ ] `SetEntityIgnoreRequestControlFilter`
- [ ] `SetEntityRemoteSyncedScenesAllowed`
- [ ] `SetPedAmmo`
- [ ] `SetPedArmour`
- [ ] `SetPedCanRagdoll`
- [ ] `SetPedComponentVariation`
- [ ] `SetPedConfigFlag`
- [ ] `SetPedDefaultComponentVariation`
- [ ] `SetPedEyeColor`
- [ ] `SetPedFaceFeature`
- [ ] `SetPedHairTint`
- [ ] `SetPedHeadBlendData`
- [ ] `SetPedHeadOverlay`
- [ ] `SetPedHeadOverlayColor`
- [ ] `SetPedIntoVehicle`
- [ ] `SetPedPropIndex`
- [ ] `SetPedRandomComponentVariation`
- [ ] `SetPedRandomProps`
- [ ] `SetPedResetFlag`
- [ ] `SetPedToRagdoll`
- [ ] `SetPedToRagdollWithFall`
- [ ] `SetPlayerControl`
- [ ] `SetPlayerInvincible`
- [ ] `SetPlayerModel`
- [ ] `SetPlayerName`
- [ ] `SetPlayerWantedLevel`
- [ ] `SetVehicleAlarm`
- [ ] `SetVehicleBodyHealth`
- [ ] `SetVehicleColourCombination`
- [ ] `SetVehicleColours`
- [ ] `SetVehicleCustomPrimaryColour`
- [ ] `SetVehicleCustomSecondaryColour`
- [ ] `SetVehicleDirtLevel`
- [ ] `SetVehicleDoorBroken`
- [ ] `SetVehicleDoorsLocked`
- [ ] `SetVehicleNumberPlateText`
- [ ] `StartResource`
- [ ] `StopResource`
- [ ] `TaskCombatPed`
- [ ] `TaskDriveBy`
- [ ] `TaskEnterVehicle`
- [ ] `TaskEveryoneLeaveVehicle`
- [ ] `TaskGoStraightToCoord`
- [ ] `TaskGoToCoordAnyMeans`
- [ ] `TaskGoToEntity`
- [ ] `TaskHandsUp`
- [ ] `TaskLeaveAnyVehicle`
- [ ] `TaskLeaveVehicle`
- [ ] `TaskPlayAnim`
- [ ] `TaskPlayAnimAdvanced`
- [ ] `TaskReactAndFleePed`
- [ ] `TaskShootAtCoord`
- [ ] `TaskShootAtEntity`
- [ ] `TaskWarpPedIntoVehicle`
- [ ] `TempBanPlayer`

</details>

### Lua aliases

- [ ] `ApplyPedOverlay` → `AddPedDecorationFromHashes`
- [ ] `N_0xce5d0e5e315db238` → `AddBlipForArea`
- [ ] `SetPedDecoration` → `AddPedDecorationFromHashes`
- [ ] `SetPedHairColor` → `SetPedHairTint`

[upstream]: https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08
[upstream-resources]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp
[upstream-scheduler]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua
[upstream-connect]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp
[upstream-deferrals]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientDeferral.cpp
[upstream-player-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp
[upstream-game-server]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp
[upstream-onesync]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState.cpp
[upstream-onesync-rpc]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerRPC.cpp
[upstream-onesync-natives]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp
[upstream-voice]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/voip-server-mumble/src/ServerMumbleVoice.cpp
