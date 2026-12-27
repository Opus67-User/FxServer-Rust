use std::ffi::c_int;

use mlua::{Function, Lua, Result, ffi};

unsafe extern "C-unwind" {
    fn fxserver_oal_boolean(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_oal_void(state: *mut ffi::lua_State) -> c_int;
    fn fxserver_oal_checked(state: *mut ffi::lua_State) -> c_int;
}

pub(in crate::scripting) const MANIFEST_KEY: &[u8] = b"use_experimental_fxv2_oal";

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
    SaveResourceFile SetPlayerName StartResource StateBagHasKey StopResource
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
    SetPedResetFlag SetPedToRagdoll SetPedToRagdollWithFall SetPlayerControl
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
    for (_, name, arguments, _) in super::native_signatures() {
        if !arguments.contains('s')
            || matches!(name, "RegisterCommand" | "PerformHttpRequestInternalEx")
        {
            continue;
        }
        let native: Function = globals.raw_get(name)?;
        let checked: Function = unsafe {
            lua.exec_raw((native, arguments), |state| {
                ffi::lua_pushcclosure(state, fxserver_oal_checked, 2);
            })?
        };
        globals.raw_set(name, checked)?;
    }
    let kinds: [(&str, unsafe extern "C-unwind" fn(_) -> _); 2] = [
        (BOOLEANS, fxserver_oal_boolean),
        (WITHOUT_RESULT, fxserver_oal_void),
    ];
    for (names, wrapper) in kinds {
        for name in names.split_whitespace() {
            let native: Function = globals.raw_get(name)?;
            let typed: Function =
                unsafe { lua.exec_raw(native, |state| ffi::lua_pushcclosure(state, wrapper, 1))? };
            globals.raw_set(name, typed)?;
        }
    }
    Ok(())
}
