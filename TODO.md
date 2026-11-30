# FxServer-Rust TODO

Status checked on `native/parity-roadmap` after the first native compatibility batch. The reference is the official Windows
FXServer build **38781**. The [native inventory](docs/server-native-inventory.csv)
contains **385 canonical server-side Lua natives** and **4 aliases**. Of those
385 natives, 78 have direct OneSync RPC entries.

**The startup runtime exposes 14 of 385 named Lua bindings. The other 371 are pending.** The native
checklist tracks whether a binding is available. Full behavioral parity is
tracked by the release gates below. See the
[compatibility findings](docs/native-compatibility.md) and the
[measured performance](README.md#performance-benchmark).

## Available and tested

- [x] Run the Rust server with TOML configuration, a configurable loopback listener, and Ctrl+C shutdown.
- [x] Expose HTTP status through `/healthz`, `/info.json`, `/dynamic.json`, and `/players.json`.
- [x] Discover resources in bracketed categories, prefer `fxmanifest.lua`, and support legacy `__resource.lua` discovery.
- [x] Run opted-in local server and shared Lua scripts in declaration order, with a separate VM per resource and bounded startup execution.
- [x] Expose fourteen named Lua natives during resource startup. Each is checked individually in the inventory below.
- [x] Verify the upstream native inventory against the pinned FXServer artifact.
- [x] Run the 23-case Lua probe against the actual reference executable and reproduce the resource count and ordering differences.
- [x] Compare 16 live edge cases for `GetHashKey()` and `GetResourceState()`, including coercion, embedded NUL bytes, signed hashes, and case-sensitive names.
- [x] Re-run the same HTTP and Lua benchmark after optimizing both natives. In the repeated-name and own-resource workloads, Rust was 1.73× and 1.82× faster, respectively, than the prior Rust release build.
- [x] Pass all 20 Rust release tests and 4 Python parity-comparator tests on this snapshot.

- [x] Bind `GetGameBuildNumber()`, `GetConvarFloat()`, `GetNumResourceMetadata()`, and `GetResourceMetadata()`. All 22 new live cases matched the reference. The existing registry count difference remains open.

## Resolve differences already measured

- [ ] Reproduce the stock default resource registry. The live probe counted five resources on FXServer and one on Rust. The four stock entries were `yarn`, `chat`, `monitor`, and `webpack`. Define which built-ins the server must provide and test their registration and lifecycle.
- [ ] Match resource enumeration for the same registry creation and mutation sequence. With five identical names, index 0 returned `native_parity` on stock and `chat` on Rust. Test the initial snapshot, refresh timing, and indexed results after resource changes.
- [ ] Expand the live probe to cover event dispatch, hash-based invocation, resource stop and restart, and console writes as each becomes usable.
- [ ] Profile concurrent HTTP runs where the optimized build lost throughput. Repeat on the same host and retain both independent HTTP results and the native timing results.

## Resource lifecycle and script hosting

- [ ] Add a live resource registry with refresh, start, stop, restart, removal, and failed-start cleanup. Match the observable state transitions.
- [ ] Resolve dependency order, dependency failures, and `provide` aliases. Test their effects on resource lookup, state, metadata, and startup order.
- [ ] Finish manifest metadata compatibility, including `_extra`, globbing, cross-resource paths, and resource files. Port `GetResourcePath()` and compare it with the stock server.
- [ ] Add resource file access and packaging with script-visible permissions. Test path resolution, containment, and missing-file behavior.
- [ ] Match the relevant `server.cfg` startup commands and resource controls. Test their interaction with configuration and runtime transitions.
- [ ] Add a scheduler for Lua threads, timers, and waits with deterministic cleanup on resource stop.
- [ ] Implement local event registration and dispatch, cancellation, resource lifecycle events, exports, and cross-resource function references.

## Native call bridge, console, and storage

- [ ] Implement hash-based `Citizen.InvokeNative` dispatch with the pinned server hashes and aliases.
- [ ] Verify argument coercion, omitted arguments, result types and counts, output parameters, error text, and side effects against the same stock build.
- [x] Add `GetConvarFloat()` for configured startup values and compare the standard decimal, hexadecimal, special-value and default cases with FXServer 38781.
- [ ] Close remaining float conversion edge cases and verify typed reads of live console values.
- [ ] Implement `SetConvar()`, `SetConvarReplicated()`, `SetConvarServerInfo()`, and convar listener registration and removal. Test the appropriate console permissions, notifications, and visibility.
- [ ] Port console and ACL behavior with tests for successful and denied operations.
- [ ] Implement resource KVP storage with typed values, enumeration, deletion, flushing, and persistence across restarts.
- [ ] Add smoke tests for real scripts that exercise multiple native families in the same resource.

## Client networking and OneSync

- [ ] Implement the FiveM client handshake, connection and disconnection lifecycle, resource downloads, and session cleanup. Verify them with real clients.
- [ ] Implement the player registry and server-side player natives. Test connected and disconnected handles, identifiers, and permissions.
- [ ] Add network event delivery with correct event scope, ordering, payload handling, peer validation, and rate limits.
- [ ] Implement state bags, change handlers, replication, entity handles and ownership, and routing buckets.
- [ ] Make the 78 inventoried OneSync RPC entries callable through the appropriate client or entity context. Verify their return values, failure paths, synchronization, and side effects using real connected clients.
- [ ] Validate status responses as players connect and resources change. The current prototype publishes startup data.
- [ ] Track Cfx Lua runtime helpers and any JavaScript and C# host compatibility separately from the named Lua native count.

## Release gates

- [ ] Bind every canonical name and all four aliases in the pinned inventory. Run a runtime audit for missing names.
- [ ] Maintain a live comparison case for every implemented native. Cover ordinary input, edge input, and state transitions or client effects where applicable.
- [ ] Pass the full reference comparison with equivalent configuration, resource registry, and client scenarios. Record the exact FXServer build, Rust revision, platform, and comparison output.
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

Check a native here when its named Lua binding is available in the runtime.
The release gates above track full compatibility. Hashes and RPC mappings
are in the [canonical inventory](docs/server-native-inventory.csv).

<details>
<summary>A–F (51 natives)</summary>

- [ ] `AddBlipForArea`
- [ ] `AddBlipForCoord`
- [ ] `AddBlipForEntity`
- [ ] `AddBlipForRadius`
- [ ] `AddConvarChangeListener`
- [ ] `AddPedDecorationFromHashes`
- [ ] `AddStateBagChangeHandler`
- [ ] `ApplyForceToEntity`
- [ ] `CanPlayerStartCommerceSession`
- [ ] `CancelEvent`
- [ ] `ClearPedProp`
- [ ] `ClearPedSecondaryTask`
- [ ] `ClearPedTasks`
- [ ] `ClearPedTasksImmediately`
- [ ] `ClearPlayerWantedLevel`
- [ ] `CreateColshapeCircle`
- [ ] `CreateColshapeCuboid`
- [ ] `CreateColshapeCylinder`
- [ ] `CreateColshapePolygon`
- [ ] `CreateColshapeRectangle`
- [ ] `CreateColshapeSphere`
- [ ] `CreateObject`
- [ ] `CreateObjectNoOffset`
- [ ] `CreatePed`
- [ ] `CreatePedInsideVehicle`
- [ ] `CreateVehicle`
- [ ] `CreateVehicleServerSetter`
- [ ] `DeleteColshape`
- [ ] `DeleteEntity`
- [ ] `DeleteFunctionReference`
- [ ] `DeleteResourceKvp`
- [ ] `DeleteResourceKvpNoSync`
- [ ] `DeleteTrain`
- [ ] `DoesBoatSinkWhenWrecked`
- [ ] `DoesColshapeExist`
- [ ] `DoesEntityExist`
- [ ] `DoesPlayerExist`
- [ ] `DoesPlayerOwnSku`
- [ ] `DoesPlayerOwnSkuExt`
- [ ] `DoesTrainStopAtStations`
- [ ] `DropPlayer`
- [ ] `DuplicateFunctionReference`
- [ ] `EnableEnhancedHostSupport`
- [ ] `EndFindKvp`
- [ ] `EnsureEntityStateBag`
- [ ] `ExecuteCommand`
- [ ] `FindKvp`
- [ ] `FlagServerAsPrivate`
- [ ] `FlushResourceKvp`
- [ ] `FormatStackTrace`
- [ ] `FreezeEntityPosition`

</details>

<details>
<summary>G (172 natives)</summary>

- [ ] `GetAirDragMultiplierForPlayersVehicle`
- [ ] `GetAllObjects`
- [ ] `GetAllPeds`
- [ ] `GetAllVehicles`
- [ ] `GetBlipSprite`
- [ ] `GetColshapeCircleData`
- [ ] `GetColshapeCuboidData`
- [ ] `GetColshapeCylinderData`
- [ ] `GetColshapePolygonData`
- [ ] `GetColshapeRectangleData`
- [ ] `GetColshapeSphereData`
- [ ] `GetConsoleBuffer`
- [x] `GetConvar`
- [x] `GetConvarBool`
- [x] `GetConvarFloat`
- [x] `GetConvarInt`
- [ ] `GetCurrentPedWeapon`
- [x] `GetCurrentResourceName`
- [ ] `GetEntitiesInRadius`
- [ ] `GetEntityAttachedTo`
- [ ] `GetEntityCollisionDisabled`
- [ ] `GetEntityCoords`
- [ ] `GetEntityFromStateBagName`
- [ ] `GetEntityHeading`
- [ ] `GetEntityHealth`
- [ ] `GetEntityMaxHealth`
- [ ] `GetEntityModel`
- [ ] `GetEntityOrphanMode`
- [ ] `GetEntityPopulationType`
- [ ] `GetEntityRemoteSyncedScenesAllowed`
- [ ] `GetEntityRotation`
- [ ] `GetEntityRotationVelocity`
- [ ] `GetEntityRoutingBucket`
- [ ] `GetEntityScript`
- [ ] `GetEntitySpeed`
- [ ] `GetEntityType`
- [ ] `GetEntityVelocity`
- [x] `GetGameBuildNumber`
- [x] `GetGameName`
- [ ] `GetGamePool`
- [ ] `GetGameTimer`
- [x] `GetHashKey`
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
- [ ] `GetInstanceId`
- [ ] `GetInvokingResource`
- [ ] `GetIsHeliEngineRunning`
- [ ] `GetIsVehicleEngineRunning`
- [ ] `GetIsVehiclePrimaryColourCustom`
- [ ] `GetIsVehicleSecondaryColourCustom`
- [ ] `GetLandingGearState`
- [ ] `GetLastPedInVehicleSeat`
- [ ] `GetMount`
- [ ] `GetNetTypeFromEntity`
- [ ] `GetNumPlayerIdentifiers`
- [ ] `GetNumPlayerIndices`
- [ ] `GetNumPlayerTokens`
- [x] `GetNumResourceMetadata`
- [x] `GetNumResources`
- [ ] `GetPasswordHash`
- [ ] `GetPedArmour`
- [ ] `GetPedCauseOfDeath`
- [ ] `GetPedDesiredHeading`
- [ ] `GetPedInVehicleSeat`
- [ ] `GetPedMaxHealth`
- [ ] `GetPedRelationshipGroupHash`
- [ ] `GetPedScriptTaskCommand`
- [ ] `GetPedScriptTaskStage`
- [ ] `GetPedSourceOfDamage`
- [ ] `GetPedSourceOfDeath`
- [ ] `GetPedSpecificTaskType`
- [ ] `GetPedStealthMovement`
- [ ] `GetPlayerCameraRotation`
- [ ] `GetPlayerEndpoint`
- [ ] `GetPlayerFakeWantedLevel`
- [ ] `GetPlayerFocusPos`
- [ ] `GetPlayerFromIndex`
- [ ] `GetPlayerFromStateBagName`
- [ ] `GetPlayerGuid`
- [ ] `GetPlayerIdentifier`
- [ ] `GetPlayerIdentifierByType`
- [ ] `GetPlayerInvincible`
- [ ] `GetPlayerLastMsg`
- [ ] `GetPlayerMaxArmour`
- [ ] `GetPlayerMaxHealth`
- [ ] `GetPlayerMeleeWeaponDamageModifier`
- [ ] `GetPlayerName`
- [ ] `GetPlayerPed`
- [ ] `GetPlayerPeerStatistics`
- [ ] `GetPlayerPing`
- [ ] `GetPlayerRoutingBucket`
- [ ] `GetPlayerTeam`
- [ ] `GetPlayerTimeInPursuit`
- [ ] `GetPlayerTimeOnline`
- [ ] `GetPlayerToken`
- [ ] `GetPlayerWantedCentrePosition`
- [ ] `GetPlayerWantedLevel`
- [ ] `GetPlayerWeaponDamageModifier`
- [ ] `GetPlayerWeaponDefenseModifier`
- [ ] `GetPlayerWeaponDefenseModifier_2`
- [ ] `GetRegisteredCommands`
- [x] `GetResourceByFindIndex`
- [ ] `GetResourceCommands`
- [ ] `GetResourceKvpFloat`
- [ ] `GetResourceKvpInt`
- [ ] `GetResourceKvpString`
- [x] `GetResourceMetadata`
- [ ] `GetResourcePath`
- [x] `GetResourceState`
- [ ] `GetSeatPedIsUsing`
- [ ] `GetSelectedPedWeapon`
- [ ] `GetStateBagKeys`
- [ ] `GetStateBagValue`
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
- [ ] `GetVehicleBodyHealth`
- [ ] `GetVehicleColours`
- [ ] `GetVehicleCustomPrimaryColour`
- [ ] `GetVehicleCustomSecondaryColour`
- [ ] `GetVehicleDashboardColour`
- [ ] `GetVehicleDirtLevel`
- [ ] `GetVehicleDoorLockStatus`
- [ ] `GetVehicleDoorStatus`
- [ ] `GetVehicleDoorsLockedForPlayer`
- [ ] `GetVehicleEngineHealth`
- [ ] `GetVehicleExtraColours`
- [ ] `GetVehicleFlightNozzlePosition`
- [ ] `GetVehicleHandbrake`
- [ ] `GetVehicleHeadlightsColour`
- [ ] `GetVehicleHomingLockonState`
- [ ] `GetVehicleHornType`
- [ ] `GetVehicleInteriorColour`
- [ ] `GetVehicleLightsState`
- [ ] `GetVehicleLivery`
- [ ] `GetVehicleLockOnTarget`
- [ ] `GetVehicleNeonColour`
- [ ] `GetVehicleNeonEnabled`
- [ ] `GetVehicleNumberPlateText`
- [ ] `GetVehicleNumberPlateTextIndex`
- [ ] `GetVehiclePedIsIn`
- [ ] `GetVehiclePetrolTankHealth`
- [ ] `GetVehicleRadioStationIndex`
- [ ] `GetVehicleRoofLivery`
- [ ] `GetVehicleSteeringAngle`
- [ ] `GetVehicleTotalRepairs`
- [ ] `GetVehicleType`
- [ ] `GetVehicleTyreSmokeColor`
- [ ] `GetVehicleWheelType`
- [ ] `GetVehicleWindowTint`
- [ ] `GiveWeaponComponentToPed`
- [ ] `GiveWeaponToPed`

</details>

<details>
<summary>H–R (70 natives)</summary>

- [ ] `HasEntityBeenMarkedAsNoLongerNeeded`
- [ ] `HasVehicleBeenDamagedByBullets`
- [ ] `HasVehicleBeenOwnedByPlayer`
- [ ] `IsAceAllowed`
- [ ] `IsBoatAnchoredAndFrozen`
- [ ] `IsBoatWrecked`
- [ ] `IsColshapeCircle`
- [ ] `IsColshapeCuboid`
- [ ] `IsColshapeCylinder`
- [ ] `IsColshapeEntityTypeSet`
- [ ] `IsColshapePolygon`
- [ ] `IsColshapeRectangle`
- [ ] `IsColshapeSphere`
- [x] `IsDuplicityVersion`
- [ ] `IsEntityPositionFrozen`
- [ ] `IsEntityVisible`
- [ ] `IsFlashLightOn`
- [ ] `IsHeliTailBoomBreakable`
- [ ] `IsHeliTailBoomBroken`
- [ ] `IsPedAPlayer`
- [ ] `IsPedHandcuffed`
- [ ] `IsPedInAnyVehicle`
- [ ] `IsPedInVehicle`
- [ ] `IsPedOnMount`
- [ ] `IsPedRagdoll`
- [ ] `IsPedStrafing`
- [ ] `IsPedUsingActionMode`
- [ ] `IsPlayerAceAllowed`
- [ ] `IsPlayerCommerceInfoLoaded`
- [ ] `IsPlayerCommerceInfoLoadedExt`
- [ ] `IsPlayerEvadingWantedLevel`
- [ ] `IsPlayerInFreeCamMode`
- [ ] `IsPlayerUsingSuperJump`
- [ ] `IsPointInsideColshape`
- [ ] `IsPrincipalAceAllowed`
- [ ] `IsTrainCaboose`
- [ ] `IsVehicleEngineStarting`
- [ ] `IsVehicleExtraTurnedOn`
- [ ] `IsVehicleSirenOn`
- [ ] `IsVehicleTyreBurst`
- [ ] `IsVehicleWindowIntact`
- [ ] `LoadPlayerCommerceData`
- [ ] `LoadPlayerCommerceDataExt`
- [ ] `LoadResourceFile`
- [ ] `MumbleCreateChannel`
- [ ] `MumbleIsPlayerMuted`
- [ ] `MumbleSetPlayerMuted`
- [ ] `NetworkGetEntityFromNetworkId`
- [ ] `NetworkGetEntityOwner`
- [ ] `NetworkGetFirstEntityOwner`
- [ ] `NetworkGetNetworkIdFromEntity`
- [ ] `NetworkGetVoiceProximityOverrideForPlayer`
- [ ] `PerformHttpRequestInternal`
- [ ] `PerformHttpRequestInternalEx`
- [ ] `PrintStructuredTrace`
- [ ] `ProfilerEnterScope`
- [ ] `ProfilerExitScope`
- [ ] `ProfilerIsRecording`
- [ ] `RegisterCommand`
- [ ] `RegisterConsoleListener`
- [ ] `RegisterResourceAsEventHandler`
- [ ] `RegisterResourceAsset`
- [ ] `RegisterResourceBuildTaskFactory`
- [ ] `RemoveAllPedWeapons`
- [ ] `RemoveBlip`
- [ ] `RemoveConvarChangeListener`
- [ ] `RemoveStateBagChangeHandler`
- [ ] `RemoveWeaponComponentFromPed`
- [ ] `RemoveWeaponFromPed`
- [ ] `RequestPlayerCommerceSession`

</details>

<details>
<summary>S–Z (92 natives)</summary>

- [ ] `SaveResourceFile`
- [ ] `ScanResourceRoot`
- [ ] `ScheduleResourceTick`
- [ ] `SetBlipSprite`
- [ ] `SetColshapeEntityType`
- [ ] `SetConvar`
- [ ] `SetConvarReplicated`
- [ ] `SetConvarServerInfo`
- [ ] `SetCurrentPedWeapon`
- [ ] `SetEntityCoords`
- [ ] `SetEntityDistanceCullingRadius`
- [ ] `SetEntityHeading`
- [ ] `SetEntityIgnoreRequestControlFilter`
- [ ] `SetEntityOrphanMode`
- [ ] `SetEntityRemoteSyncedScenesAllowed`
- [ ] `SetEntityRotation`
- [ ] `SetEntityRoutingBucket`
- [ ] `SetEntityVelocity`
- [ ] `SetGameType`
- [ ] `SetHttpHandler`
- [ ] `SetMapName`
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
- [ ] `SetPlayerCullingRadius`
- [ ] `SetPlayerInvincible`
- [ ] `SetPlayerModel`
- [ ] `SetPlayerName`
- [ ] `SetPlayerRoutingBucket`
- [ ] `SetPlayerWantedLevel`
- [ ] `SetResourceKvp`
- [ ] `SetResourceKvpFloat`
- [ ] `SetResourceKvpFloatNoSync`
- [ ] `SetResourceKvpInt`
- [ ] `SetResourceKvpIntNoSync`
- [ ] `SetResourceKvpNoSync`
- [ ] `SetRoutingBucketEntityLockdownMode`
- [ ] `SetRoutingBucketPopulationEnabled`
- [ ] `SetStateBagValue`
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
- [ ] `StartFindKvp`
- [ ] `StartResource`
- [ ] `StateBagHasKey`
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
- [ ] `TriggerClientEventInternal`
- [ ] `TriggerEventInternal`
- [ ] `TriggerLatentClientEventInternal`
- [ ] `VerifyPasswordHash`
- [ ] `WasEventCanceled`

</details>

### Lua aliases

- [ ] `ApplyPedOverlay` → `AddPedDecorationFromHashes`
- [ ] `N_0xce5d0e5e315db238` → `AddBlipForArea`
- [ ] `SetPedDecoration` → `AddPedDecorationFromHashes`
- [ ] `SetPedHairColor` → `SetPedHairTint`
