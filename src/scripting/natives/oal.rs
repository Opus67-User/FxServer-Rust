use std::ffi::c_int;

use mlua::{Function, Lua, Result, ffi};

use super::entities::queries;

unsafe extern "C-unwind" {
    fn fxserver_oal_boolean(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_oal_void(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_typed_hash_key(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_typed_native(state: *mut ffi::lua_State) -> c_int;
}

pub(in crate::scripting) const MANIFEST_KEY: &[u8] = b"use_experimental_fxv2_oal";

const ARGUMENT_TYPES: &str = include_str!("argument_types.txt");

#[unsafe(no_mangle)]
unsafe extern "C" fn fxserver_native_error(text: *const std::ffi::c_char) {
    let text = unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy();
    if text.starts_with("native ") {
        crate::console::line(
            "c-scripting-core",
            format_args!("script error in {text}"),
            true,
        );
    }
}

const BOOLEANS: &str = "
    CanPlayerStartCommerceSession DoesBoatSinkWhenWrecked DoesColshapeExist DoesEntityExist
    DoesPlayerExist DoesPlayerOwnSku DoesPlayerOwnSkuExt DoesTrainStopAtStations
    GetColshapeCircleData GetColshapeCuboidData GetColshapeCylinderData GetColshapePolygonData
    GetColshapeRectangleData GetColshapeSphereData GetConvarBool GetEntityCollisionDisabled
    GetEntityRemoteSyncedScenesAllowed GetHeliDisableExplodeFromBodyDamage
    GetIsHeliEngineRunning GetIsVehicleEngineRunning GetIsVehiclePrimaryColourCustom
    GetIsVehicleSecondaryColourCustom GetPedStealthMovement GetPlayerInvincible
    GetTrainDirection GetVehicleHandbrake GetVehicleLightsState GetVehicleNeonEnabled
    HasEntityBeenMarkedAsNoLongerNeeded HasVehicleBeenDamagedByBullets
    HasVehicleBeenOwnedByPlayer IsAceAllowed IsBoatAnchoredAndFrozen IsBoatWrecked
    IsColshapeCircle IsColshapeCuboid IsColshapeCylinder IsColshapeEntityTypeSet
    IsColshapePolygon IsColshapeRectangle IsColshapeSphere IsDuplicityVersion
    IsEntityPositionFrozen IsEntityVisible IsFlashLightOn IsHeliTailBoomBreakable
    IsHeliTailBoomBroken IsPedAPlayer IsPedHandcuffed IsPedInAnyVehicle IsPedInVehicle
    IsPedOnMount IsPedRagdoll IsPedStrafing IsPedUsingActionMode IsPlayerAceAllowed
    IsPlayerCommerceInfoLoaded IsPlayerCommerceInfoLoadedExt IsPlayerEvadingWantedLevel
    IsPlayerInFreeCamMode IsPlayerUsingSuperJump IsPointInsideColshape IsPrincipalAceAllowed
    IsTrainCaboose IsVehicleEngineStarting IsVehicleExtraTurnedOn IsVehicleSirenOn
    IsVehicleTyreBurst IsVehicleWindowIntact MumbleIsPlayerMuted ProfilerIsRecording
    SaveResourceFile SetPlayerDecoy SetPlayerName StartResource StateBagHasKey StopResource
    VerifyPasswordHash WasEventCanceled
";

const WITHOUT_RESULT: &str = "
    AddPedDecorationFromHashes ApplyForceToEntity CancelEvent ClearPedProp
    ClearPedSecondaryTask ClearPedTasks ClearPedTasksImmediately ClearPlayerWantedLevel
    DeleteColshape DeleteEntity DeleteFunctionReference DeleteResourceKvp
    DeleteResourceKvpNoSync DeleteTrain DropPlayer EnableEnhancedHostSupport EndFindKvp
    EnsureEntityStateBag ExecuteCommand FlagServerAsPrivate FlushResourceKvp
    FreezeEntityPosition GiveWeaponComponentToPed GiveWeaponToPed LoadPlayerCommerceData
    LoadPlayerCommerceDataExt MumbleCreateChannel MumbleSetPlayerMuted PrintStructuredTrace
    ProfilerEnterScope ProfilerExitScope RegisterConsoleListener
    RegisterResourceAsEventHandler RegisterResourceBuildTaskFactory RemoveAllPedWeapons
    RemoveConvarChangeListener RemoveStateBagChangeHandler RemoveWeaponComponentFromPed
    RemoveWeaponFromPed RequestPlayerCommerceSession ScanResourceRoot ScheduleResourceTick
    SetBlipSprite SetColshapeEntityType SetConvar SetConvarReplicated SetConvarServerInfo
    SetCurrentPedWeapon SetEntityCoords SetEntityDistanceCullingRadius SetEntityHeading
    SetEntityIgnoreRequestControlFilter SetEntityOrphanMode SetEntityRemoteSyncedScenesAllowed
    SetEntityRotation SetEntityRoutingBucket SetEntityVelocity SetGameType SetHttpHandler
    SetMapName SetPedAmmo SetPedArmour SetPedCanRagdoll SetPedComponentVariation
    SetPedConfigFlag SetPedDefaultComponentVariation SetPedEyeColor SetPedFaceFeature
    SetPedHairTint SetPedHeadBlendData SetPedHeadOverlay SetPedHeadOverlayColor
    SetPedIntoVehicle SetPedPropIndex SetPedRandomComponentVariation SetPedRandomProps
    SetPedResetFlag SetPedToRagdoll SetPedToRagdollWithFall SetCanSeePlayer SetPlayerControl
    SetPlayerCullingRadius SetPlayerInvincible SetPlayerModel SetPlayerRoutingBucket
    SetPlayerWantedLevel SetResourceKvp SetResourceKvpFloat SetResourceKvpFloatNoSync
    SetResourceKvpInt SetResourceKvpIntNoSync SetResourceKvpNoSync
    SetRoutingBucketEntityLockdownMode SetRoutingBucketPopulationEnabled SetStateBagValue
    SetVehicleAlarm SetVehicleBodyHealth SetVehicleColourCombination SetVehicleColours
    SetVehicleCustomPrimaryColour SetVehicleCustomSecondaryColour SetVehicleDirtLevel
    SetVehicleDoorBroken SetVehicleDoorsLocked SetVehicleNumberPlateText TaskCombatPed
    TaskDriveBy TaskEnterVehicle TaskEveryoneLeaveVehicle TaskGoStraightToCoord
    TaskGoToCoordAnyMeans TaskGoToEntity TaskHandsUp TaskLeaveAnyVehicle TaskLeaveVehicle
    TaskPlayAnim TaskPlayAnimAdvanced TaskReactAndFleePed TaskShootAtCoord TaskShootAtEntity
    TaskWarpPedIntoVehicle TempBanPlayer TriggerClientEventInternal TriggerEventInternal
    TriggerLatentClientEventInternal
";

pub(in crate::scripting) fn install(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let mut direct = Vec::new();
    for row in ARGUMENT_TYPES.lines() {
        let (name, types) = row.split_once(' ').unwrap_or((row, ""));
        let native: Function = globals.raw_get(name)?;
        if types.bytes().all(|kind| matches!(kind, b'i' | b'b'))
            && let Some(query) = queries::query(lua, &native)?
        {
            direct.push((name, query));
        }
        let wrapper = if name == "GetHashKey" {
            fxserver_typed_hash_key
        } else {
            fxserver_typed_native
        };
        let typed: Function = unsafe {
            lua.exec_raw((native, types), |state| {
                ffi::lua_pushcclosure(state, wrapper, 2);
            })?
        };
        globals.raw_set(name, typed)?;
    }
    let kinds: [(&str, unsafe extern "C-unwind" fn(_) -> _); 2] = [
        (BOOLEANS, fxserver_oal_boolean),
        (WITHOUT_RESULT, fxserver_oal_void),
    ];
    for (names, wrapper) in kinds {
        for name in names.split_whitespace() {
            let native: Function = globals.raw_get(name)?;
            let typed: Function = unsafe {
                let boolean_outputs = name == "GetVehicleLightsState";
                lua.exec_raw((native, boolean_outputs), |state| {
                    ffi::lua_pushcclosure(state, wrapper, 2);
                })?
            };
            globals.raw_set(name, typed)?;
        }
    }
    for (name, query) in direct {
        let typed: Function = globals.raw_get(name)?;
        let listed = |names: &str| names.split_whitespace().any(|listed| listed == name);
        let result = if listed(BOOLEANS) {
            queries::BOOLEAN
        } else if listed(WITHOUT_RESULT) {
            queries::WITHOUT_RESULT
        } else {
            queries::UNCHANGED
        };
        globals.raw_set(name, queries::typed_query(lua, &typed, query, result)?)?;
    }
    Ok(())
}
