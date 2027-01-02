use std::{collections::HashMap, sync::LazyLock};

use mlua::{Function, Lua, Table, ffi};

unsafe extern "C-unwind" {
    fn fxserver_new_native_dispatch(state: *mut ffi::lua_State) -> std::ffi::c_int;
    fn fxserver_read_marker(state: *mut ffi::lua_State) -> std::ffi::c_int;
    fn fxserver_set_markers(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

use super::{arguments::data_metafield, convars::FloatWordBindings};
use crate::scripting::builtin;

include!(concat!(env!("OUT_DIR"), "/server_hashes.rs"));

macro_rules! binding {
    ($name:ident, $args:literal, $result:literal $(, $handler_hash:expr)? $(,)?) => {{
        const HASH: i64 = server_hash!($name);
        $(const _: () = assert!(HASH == $handler_hash);)?
        (HASH, stringify!($name), $args, $result)
    }};
}

const BINDINGS: &[(i64, &str, &str, &str)] = &[
    binding!(ScanResourceRoot, "ss", "void", super::resource_scan::HASH),
    binding!(
        StartResource,
        "s",
        "int32",
        super::resources::START_RESOURCE
    ),
    binding!(StopResource, "s", "int32", super::resources::STOP_RESOURCE),
    binding!(DeleteEntity, "n", "void"),
    binding!(GetEntityOrphanMode, "n", "int32"),
    binding!(SetEntityOrphanMode, "nn", "void"),
    binding!(SetEntityDistanceCullingRadius, "nn", "void"),
    binding!(SetPlayerCullingRadius, "sn", "void"),
    (
        super::entities::SET_CAN_SEE_PLAYER as i64,
        "SetCanSeePlayer",
        "snn",
        "void",
    ),
    (
        super::players::SET_PLAYER_DECOY as i64,
        "SetPlayerDecoy",
        "snnnnnnn",
        "int32",
    ),
    (
        super::nearby::PLAYERS_IN_RADIUS as i64,
        "GetPlayersInRadius",
        "nnnn",
        "object",
    ),
    (
        super::nearby::PLAYERS_IN_BUCKET as i64,
        "GetPlayersInBucket",
        "n",
        "object",
    ),
    (
        super::nearby::GROUND_Z as i64,
        "GetGroundZ",
        "nnn",
        "object",
    ),
    (
        super::nearby::LINE_OF_SIGHT as i64,
        "HasLineOfSight",
        "nnnnnn",
        "int32",
    ),
    (
        super::nearby::EVENT_IN_RADIUS as i64,
        super::nearby::EVENT_IN_RADIUS_NAME,
        "snnnnsn",
        "int32",
    ),
    binding!(DeleteTrain, "n", "void"),
    binding!(GetTrainBackwardCarriage, "n", "int32"),
    binding!(GetTrainCarriageEngine, "n", "int32"),
    binding!(GetTrainCarriageIndex, "n", "int32"),
    binding!(GetTrainCruiseSpeed, "n", "float"),
    binding!(GetTrainDirection, "n", "int32"),
    binding!(GetTrainForwardCarriage, "n", "int32"),
    binding!(GetTrainState, "n", "int32"),
    binding!(GetTrainTrackIndex, "n", "int32"),
    binding!(IsTrainCaboose, "n", "int32"),
    binding!(DoesTrainStopAtStations, "n", "int32"),
    binding!(
        AddConvarChangeListener,
        "ss",
        "int32",
        super::convar_listeners::ADD_HASH
    ),
    binding!(DoesEntityExist, "n", "int32"),
    binding!(DoesBoatSinkWhenWrecked, "n", "int32"),
    binding!(IsBoatAnchoredAndFrozen, "n", "int32"),
    binding!(IsBoatWrecked, "n", "int32"),
    binding!(GetEntityType, "n", "int32"),
    binding!(GetEntityCoords, "n", "vector"),
    binding!(GetEntityRotation, "n", "vector"),
    binding!(GetEntityHeading, "n", "float"),
    binding!(GetPedDesiredHeading, "n", "float"),
    binding!(IsEntityVisible, "n", "int32"),
    binding!(GetEntityCollisionDisabled, "n", "int32"),
    binding!(IsEntityPositionFrozen, "n", "int32"),
    binding!(GetEntityScript, "n", "string"),
    binding!(GetVehicleRadioStationIndex, "n", "int32"),
    binding!(GetIsVehicleEngineRunning, "n", "int32"),
    binding!(HasEntityBeenMarkedAsNoLongerNeeded, "n", "int32"),
    binding!(IsVehicleEngineStarting, "n", "int32"),
    binding!(GetVehicleHandbrake, "n", "int32"),
    binding!(GetMount, "n", "int32"),
    binding!(IsPedOnMount, "n", "int32"),
    binding!(IsPedAPlayer, "n", "int32"),
    binding!(GetPedStealthMovement, "n", "int32"),
    binding!(IsPedStrafing, "n", "int32"),
    binding!(IsPedUsingActionMode, "n", "int32"),
    binding!(IsPedHandcuffed, "n", "int32"),
    binding!(IsPedRagdoll, "n", "int32"),
    binding!(GetCurrentPedWeapon, "n", "int32"),
    binding!(GetSelectedPedWeapon, "n", "int32"),
    binding!(IsFlashLightOn, "n", "int32"),
    binding!(GetVehiclePedIsIn, "nn", "int32"),
    binding!(GetSeatPedIsUsing, "n", "int32"),
    binding!(IsPedInAnyVehicle, "n", "int32"),
    binding!(IsPedInVehicle, "nn", "int32"),
    binding!(GetPedInVehicleSeat, "nn", "int32"),
    binding!(GetLastPedInVehicleSeat, "nn", "int32"),
    binding!(GetVehicleDoorLockStatus, "n", "int32"),
    binding!(GetVehicleDoorsLockedForPlayer, "n", "int32"),
    binding!(IsVehicleSirenOn, "n", "int32"),
    binding!(GetVehicleDoorStatus, "nn", "int32"),
    binding!(GetVehicleLivery, "n", "int32"),
    binding!(GetVehicleRoofLivery, "n", "int32"),
    binding!(GetVehicleWheelType, "n", "int32"),
    binding!(GetVehicleWindowTint, "n", "int32"),
    binding!(GetVehicleNumberPlateTextIndex, "n", "int32"),
    binding!(GetVehicleHornType, "n", "int32"),
    binding!(GetVehicleTotalRepairs, "n", "int32"),
    binding!(GetVehicleHeadlightsColour, "n", "int32"),
    binding!(
        GetVehicleNeonEnabled,
        "nn",
        "int32",
        super::entities::VEHICLE_NEON as i64
    ),
    binding!(
        IsVehicleExtraTurnedOn,
        "nn",
        "int32",
        super::entities::VEHICLE_EXTRA as i64
    ),
    binding!(HasVehicleBeenOwnedByPlayer, "n", "int32"),
    binding!(GetVehicleSteeringAngle, "n", "float"),
    binding!(GetIsVehiclePrimaryColourCustom, "n", "int32"),
    binding!(GetIsVehicleSecondaryColourCustom, "n", "int32"),
    binding!(GetVehicleDirtLevel, "n", "float"),
    binding!(GetVehicleNumberPlateText, "n", "string"),
    binding!(
        GetVehicleLightsState,
        "nPP",
        "int32",
        super::entities::VEHICLE_LIGHTS as i64
    ),
    binding!(GetHeliPitchControl, "n", "float"),
    binding!(GetHeliRollControl, "n", "float"),
    binding!(GetHeliThrottleControl, "n", "float"),
    binding!(GetHeliYawControl, "n", "float"),
    binding!(GetThrusterSideRcsThrottle, "n", "float"),
    binding!(GetThrusterThrottle, "n", "float"),
    binding!(GetVehicleFlightNozzlePosition, "n", "float"),
    binding!(GetVehicleHomingLockonState, "n", "int32"),
    binding!(GetVehicleLockOnTarget, "n", "int32"),
    binding!(GetLandingGearState, "n", "int32"),
    binding!(GetEntityAttachedTo, "n", "int32"),
    binding!(GetEntityHealth, "n", "int32"),
    binding!(GetEntityMaxHealth, "n", "int32"),
    binding!(GetPedRelationshipGroupHash, "n", "int32"),
    binding!(GetPedMaxHealth, "n", "int32"),
    binding!(GetPedArmour, "n", "int32"),
    binding!(GetPedScriptTaskCommand, "n", "int32"),
    binding!(GetPedScriptTaskStage, "n", "int32"),
    binding!(GetPedSpecificTaskType, "nn", "int32"),
    binding!(GetPedCauseOfDeath, "n", "int32"),
    binding!(GetPedSourceOfDamage, "n", "int32"),
    binding!(GetPedSourceOfDeath, "n", "int32"),
    binding!(GetVehicleEngineHealth, "n", "float"),
    binding!(GetVehiclePetrolTankHealth, "n", "float"),
    binding!(GetVehicleBodyHealth, "n", "float"),
    binding!(GetHeliBodyHealth, "n", "int32"),
    binding!(GetHeliEngineHealth, "n", "int32"),
    binding!(GetHeliGasTankHealth, "n", "int32"),
    binding!(GetHeliMainRotorHealth, "n", "float"),
    binding!(GetHeliRearRotorHealth, "n", "float"),
    binding!(GetHeliTailRotorHealth, "n", "float"),
    binding!(GetHeliMainRotorDamageScale, "n", "float"),
    binding!(GetHeliRearRotorDamageScale, "n", "float"),
    binding!(GetHeliTailRotorDamageScale, "n", "float"),
    binding!(GetHeliDisableExplodeFromBodyDamage, "n", "int32"),
    binding!(GetIsHeliEngineRunning, "n", "int32"),
    binding!(IsHeliTailBoomBreakable, "n", "int32"),
    binding!(IsHeliTailBoomBroken, "n", "int32"),
    binding!(IsVehicleTyreBurst, "nnn", "int32"),
    binding!(HasVehicleBeenDamagedByBullets, "n", "int32"),
    binding!(IsVehicleWindowIntact, "nn", "int32"),
    binding!(GetEntityVelocity, "n", "vector"),
    binding!(GetEntityRotationVelocity, "n", "vector"),
    binding!(GetEntitySpeed, "n", "float"),
    binding!(GetEntityModel, "n", "int32"),
    binding!(GetEntityPopulationType, "n", "int32"),
    binding!(GetNetTypeFromEntity, "n", "int32"),
    binding!(GetVehicleType, "n", "string"),
    binding!(GetAllPeds, "", "object"),
    binding!(GetAllVehicles, "", "object"),
    binding!(
        GetEntitiesInRadius,
        "nnnnnnsn",
        "object",
        super::entities::ENTITIES_IN_RADIUS as i64
    ),
    binding!(GetAllObjects, "", "object"),
    binding!(GetGamePool, "s", "object"),
    binding!(GetRegisteredCommands, "", "object"),
    binding!(GetResourceCommands, "s", "object"),
    binding!(GetStateBagKeys, "s", "object"),
    binding!(GetStateBagValue, "ss", "object"),
    binding!(GetEntityRoutingBucket, "n", "int32"),
    binding!(SetEntityIgnoreRequestControlFilter, "nn", "void"),
    binding!(GetEntityRemoteSyncedScenesAllowed, "n", "int32"),
    binding!(SetEntityRemoteSyncedScenesAllowed, "nn", "void"),
    binding!(GetPlayerPed, "s", "int32"),
    binding!(
        GetPlayerCameraRotation,
        "s",
        "vector",
        super::players::CAMERA_ROTATION_HASH
    ),
    binding!(
        GetPlayerFocusPos,
        "s",
        "vector",
        super::players::FOCUS_POSITION_HASH
    ),
    binding!(
        NetworkGetVoiceProximityOverrideForPlayer,
        "s",
        "vector",
        super::players::VOICE_PROXIMITY_HASH
    ),
    binding!(
        GetPlayerInvincible,
        "s",
        "int32",
        super::players::INVINCIBLE_HASH
    ),
    binding!(
        GetPlayerMaxArmour,
        "s",
        "int32",
        super::players::MAX_ARMOUR_HASH
    ),
    binding!(
        GetPlayerMaxHealth,
        "s",
        "int32",
        super::players::MAX_HEALTH_HASH
    ),
    binding!(
        GetAirDragMultiplierForPlayersVehicle,
        "s",
        "float",
        super::players::AIR_DRAG_HASH
    ),
    binding!(
        GetPlayerMeleeWeaponDamageModifier,
        "s",
        "float",
        super::players::MELEE_DAMAGE_HASH
    ),
    binding!(
        GetPlayerWeaponDamageModifier,
        "s",
        "float",
        super::players::WEAPON_DAMAGE_HASH
    ),
    binding!(
        GetPlayerWeaponDefenseModifier,
        "s",
        "float",
        super::players::WEAPON_DEFENSE_HASH
    ),
    binding!(
        GetPlayerWeaponDefenseModifier_2,
        "s",
        "float",
        super::players::WEAPON_DEFENSE_SECONDARY_HASH
    ),
    binding!(
        IsPlayerUsingSuperJump,
        "s",
        "int32",
        super::players::SUPER_JUMP_HASH
    ),
    binding!(
        IsPlayerInFreeCamMode,
        "s",
        "int32",
        super::players::FREE_CAMERA_HASH
    ),
    binding!(GetPlayerTeam, "s", "int32", super::players::TEAM_HASH),
    binding!(GetPlayerFakeWantedLevel, "s", "int32"),
    binding!(GetPlayerWantedLevel, "s", "int32"),
    binding!(GetPlayerTimeInPursuit, "sn", "int32"),
    binding!(IsPlayerEvadingWantedLevel, "s", "int32"),
    binding!(GetPlayerWantedCentrePosition, "s", "vector"),
    binding!(SetPlayerControl, "snn", "void"),
    binding!(SetPlayerInvincible, "sn", "void"),
    binding!(SetPlayerModel, "sn", "void"),
    binding!(SetPlayerWantedLevel, "snn", "void"),
    binding!(ClearPlayerWantedLevel, "s", "void"),
    binding!(GetPlayerRoutingBucket, "s", "int32"),
    binding!(NetworkGetEntityOwner, "n", "int32"),
    binding!(NetworkGetFirstEntityOwner, "n", "int32"),
    binding!(NetworkGetEntityFromNetworkId, "n", "int32"),
    binding!(NetworkGetNetworkIdFromEntity, "n", "int32"),
    binding!(SetPlayerRoutingBucket, "sn", "void"),
    binding!(SetEntityRoutingBucket, "nn", "void"),
    binding!(SetRoutingBucketEntityLockdownMode, "ns", "void"),
    binding!(SetRoutingBucketPopulationEnabled, "nn", "void"),
    binding!(SetEntityCoords, "nnnnnnnn", "void"),
    binding!(SetEntityHeading, "nn", "void"),
    binding!(SetEntityRotation, "nnnnnn", "void"),
    binding!(SetEntityVelocity, "nnnn", "void"),
    binding!(FreezeEntityPosition, "nn", "void"),
    binding!(
        AddPedDecorationFromHashes,
        "nnn",
        "void",
        super::entity_rpc::PED_DECORATION_HASH
    ),
    binding!(SetPedHairTint, "nnn", "void"),
    binding!(ClearPedProp, "nn", "void"),
    binding!(SetPedComponentVariation, "nnnnn", "void"),
    binding!(SetPedDefaultComponentVariation, "n", "void"),
    binding!(SetPedEyeColor, "nn", "void"),
    binding!(SetPedFaceFeature, "nnn", "void"),
    binding!(SetPedHeadBlendData, "nnnnnnnnnnn", "void"),
    binding!(SetPedHeadOverlay, "nnnn", "void"),
    binding!(SetPedHeadOverlayColor, "nnnnn", "void"),
    binding!(SetPedPropIndex, "nnnnn", "void"),
    binding!(SetPedRandomComponentVariation, "nn", "void"),
    binding!(SetPedRandomProps, "n", "void"),
    binding!(GiveWeaponComponentToPed, "nnn", "void"),
    binding!(GiveWeaponToPed, "nnnnn", "void"),
    binding!(RemoveAllPedWeapons, "nn", "void"),
    binding!(RemoveWeaponComponentFromPed, "nnn", "void"),
    binding!(RemoveWeaponFromPed, "nn", "void"),
    binding!(SetCurrentPedWeapon, "nnn", "void"),
    binding!(SetPedAmmo, "nnn", "void"),
    binding!(ClearPedTasks, "n", "void"),
    binding!(ClearPedTasksImmediately, "n", "void"),
    binding!(ClearPedSecondaryTask, "n", "void"),
    binding!(SetPedArmour, "nn", "void"),
    binding!(SetPedCanRagdoll, "nn", "void"),
    binding!(SetPedConfigFlag, "nnn", "void"),
    binding!(SetPedResetFlag, "nnn", "void"),
    binding!(SetPedIntoVehicle, "nnn", "void"),
    binding!(TaskWarpPedIntoVehicle, "nnn", "void"),
    binding!(TaskEnterVehicle, "nnnnnnn", "void"),
    binding!(TaskLeaveAnyVehicle, "nnn", "void"),
    binding!(TaskLeaveVehicle, "nnn", "void"),
    binding!(TaskEveryoneLeaveVehicle, "n", "void"),
    binding!(ApplyForceToEntity, "nnnnnnnnnnnnnn", "void"),
    binding!(SetPedToRagdoll, "nnnnnnn", "void"),
    binding!(SetPedToRagdollWithFall, "nnnnnnnnnnnnnn", "void"),
    binding!(TaskGoStraightToCoord, "nnnnnnnn", "void"),
    binding!(TaskGoToCoordAnyMeans, "nnnnnnnnn", "void"),
    binding!(TaskGoToEntity, "nnnnnnn", "void"),
    binding!(TaskHandsUp, "nnnnn", "void"),
    binding!(TaskCombatPed, "nnnn", "void"),
    binding!(TaskDriveBy, "nnnnnnnnnn", "void"),
    binding!(TaskReactAndFleePed, "nn", "void"),
    binding!(TaskShootAtCoord, "nnnnnn", "void"),
    binding!(TaskShootAtEntity, "nnnn", "void"),
    binding!(SetVehicleAlarm, "nn", "void"),
    binding!(SetVehicleBodyHealth, "nn", "void"),
    binding!(SetVehicleColourCombination, "nn", "void"),
    binding!(SetVehicleColours, "nnn", "void"),
    binding!(SetVehicleCustomPrimaryColour, "nnnn", "void"),
    binding!(SetVehicleCustomSecondaryColour, "nnnn", "void"),
    binding!(SetVehicleDirtLevel, "nn", "void"),
    binding!(SetVehicleDoorBroken, "nnn", "void"),
    binding!(SetVehicleDoorsLocked, "nn", "void"),
    binding!(
        SetVehicleNumberPlateText,
        "ns",
        "void",
        super::entity_rpc::VEHICLE_PLATE_HASH
    ),
    binding!(
        TaskPlayAnim,
        "nssnnnnnnnn",
        "void",
        super::entity_rpc::PLAY_ANIMATION_HASH
    ),
    binding!(
        TaskPlayAnimAdvanced,
        "nssnnnnnnnnnnnnn",
        "void",
        super::entity_rpc::PLAY_ADVANCED_ANIMATION_HASH
    ),
    binding!(AddBlipForArea, "nnnnn", "int32"),
    binding!(AddBlipForCoord, "nnn", "int32"),
    binding!(AddBlipForEntity, "n", "int32"),
    binding!(AddBlipForRadius, "nnnn", "int32"),
    binding!(GetBlipSprite, "n", "int32"),
    binding!(SetBlipSprite, "nn", "void"),
    binding!(RemoveBlip, "P", "void"),
    binding!(CreateObject, "nnnnnnn", "int32"),
    binding!(CreateObjectNoOffset, "ifffiii", "int32"),
    binding!(CreateVehicleServerSetter, "isffff", "int32"),
    binding!(CreatePed, "nnnnnnnn", "int32"),
    binding!(CreatePedInsideVehicle, "nnnnnn", "int32"),
    binding!(CreateVehicle, "iffffii", "int32"),
    binding!(
        AddStateBagChangeHandler,
        "sss",
        "int32",
        super::state_bags::ADD_HANDLER
    ),
    binding!(RemoveStateBagChangeHandler, "n", "void"),
    binding!(GetEntityFromStateBagName, "s", "int32"),
    binding!(SetStateBagValue, "sssnn", "void"),
    binding!(StateBagHasKey, "ss", "int32"),
    binding!(EnsureEntityStateBag, "n", "void"),
    binding!(CancelEvent, "", "void"),
    binding!(CreateColshapeCircle, "nnn", "int32"),
    binding!(CreateColshapeCuboid, "nnnnnn", "int32"),
    binding!(CreateColshapeCylinder, "nnnnn", "int32"),
    binding!(CreateColshapePolygon, "nnsn", "int32"),
    binding!(CreateColshapeRectangle, "nnnnnn", "int32"),
    binding!(CreateColshapeSphere, "nnnn", "int32"),
    binding!(DeleteColshape, "n", "void"),
    binding!(DeleteFunctionReference, "s", "void"),
    binding!(DeleteResourceKvp, "s", "int32"),
    binding!(DeleteResourceKvpNoSync, "s", "int32"),
    binding!(DoesColshapeExist, "n", "int32"),
    binding!(DoesPlayerExist, "s", "int32"),
    binding!(DuplicateFunctionReference, "s", "string"),
    binding!(EnableEnhancedHostSupport, "n", "int32"),
    binding!(EndFindKvp, "n", "int32"),
    binding!(FindKvp, "n", "string"),
    binding!(ExecuteCommand, "s", "void"),
    binding!(GetConsoleBuffer, "", "string"),
    binding!(
        RegisterConsoleListener,
        "s",
        "void",
        super::administration::CONSOLE_LISTENER
    ),
    binding!(FlushResourceKvp, "", "int32"),
    binding!(FormatStackTrace, "sn", "string"),
    binding!(GetColshapeCircleData, "nppp", "int32"),
    binding!(GetColshapeCuboidData, "npppppp", "int32"),
    binding!(GetColshapeCylinderData, "nppppp", "int32"),
    binding!(GetColshapePolygonData, "npp", "int32"),
    binding!(GetColshapeRectangleData, "npppppp", "int32"),
    binding!(GetColshapeSphereData, "npppp", "int32"),
    binding!(GetConvar, "ss", "string"),
    binding!(GetConvarBool, "sn", "int32"),
    binding!(GetConvarFloat, "sn", "float_bits"),
    binding!(GetConvarInt, "sn", "int32"),
    binding!(GetCurrentResourceName, "", "string"),
    binding!(GetGameBuildNumber, "", "int32"),
    binding!(GetGameName, "", "string"),
    binding!(GetGameTimer, "", "int64"),
    binding!(GetHashKey, "s", "int32"),
    binding!(GetHostId, "", "string", super::players::HOST_ID_HASH),
    binding!(GetInstanceId, "", "int32"),
    binding!(GetInvokingResource, "", "string"),
    binding!(
        PrintStructuredTrace,
        "s",
        "void",
        super::structured_trace::HASH
    ),
    binding!(ProfilerEnterScope, "s", "void"),
    binding!(ProfilerExitScope, "", "void"),
    binding!(ProfilerIsRecording, "", "int32"),
    binding!(
        PerformHttpRequestInternal,
        "sn",
        "int32",
        super::outbound_http::JSON_HASH
    ),
    binding!(
        PerformHttpRequestInternalEx,
        "sn",
        "int32",
        super::outbound_http::OBJECT_HASH
    ),
    binding!(
        GetNumPlayerIdentifiers,
        "s",
        "int32",
        super::players::NUM_IDENTIFIERS_HASH
    ),
    binding!(
        GetNumPlayerTokens,
        "s",
        "int32",
        super::players::NUM_TOKENS_HASH
    ),
    binding!(GetPlayerToken, "sn", "string", super::players::TOKEN_HASH),
    binding!(
        LoadPlayerCommerceDataExt,
        "s",
        "int32",
        super::players::LOAD_COMMERCE
    ),
    binding!(
        IsPlayerCommerceInfoLoadedExt,
        "s",
        "int32",
        super::players::COMMERCE_LOADED
    ),
    binding!(DoesPlayerOwnSkuExt, "sn", "int32", super::players::OWNS_SKU),
    binding!(FlagServerAsPrivate, "i", "void"),
    binding!(TempBanPlayer, "ss", "void"),
    binding!(GetNumPlayerIndices, "", "int32"),
    binding!(GetNumResourceMetadata, "ss", "int32"),
    binding!(GetNumResources, "", "int32"),
    binding!(GetPasswordHash, "s", "string"),
    binding!(GetPlayerFromIndex, "n", "string"),
    binding!(
        GetPlayerFromStateBagName,
        "s",
        "int32",
        super::players::PLAYER_FROM_BAG_HASH
    ),
    binding!(
        GetPlayerEndpoint,
        "s",
        "string",
        super::players::ENDPOINT_HASH
    ),
    binding!(GetPlayerGuid, "s", "string", super::players::GUID_HASH),
    binding!(
        GetPlayerIdentifier,
        "sn",
        "string",
        super::players::IDENTIFIER_HASH
    ),
    binding!(
        GetPlayerIdentifierByType,
        "ss",
        "string",
        super::players::IDENTIFIER_BY_TYPE_HASH
    ),
    binding!(
        GetPlayerLastMsg,
        "s",
        "int32",
        super::players::LAST_MESSAGE_HASH
    ),
    binding!(GetPlayerName, "s", "string"),
    binding!(DropPlayer, "ss", "void", super::players::DROP_PLAYER_HASH),
    binding!(
        SetPlayerName,
        "ss",
        "int32",
        super::players::SET_PLAYER_NAME_HASH
    ),
    binding!(GetPlayerPing, "s", "int32", super::players::PING_HASH),
    binding!(
        GetPlayerPeerStatistics,
        "sn",
        "int32",
        super::players::PEER_STATISTICS_HASH
    ),
    binding!(
        GetPlayerTimeOnline,
        "s",
        "int32",
        super::players::TIME_ONLINE_HASH
    ),
    binding!(GetResourceByFindIndex, "n", "string"),
    binding!(GetResourceKvpFloat, "s", "float"),
    binding!(GetResourceKvpInt, "s", "int32"),
    binding!(GetResourceKvpString, "s", "string"),
    binding!(GetResourceMetadata, "ssn", "string"),
    binding!(GetResourcePath, "s", "string"),
    binding!(GetResourceState, "s", "string"),
    binding!(
        ScheduleResourceTick,
        "s",
        "void",
        super::resources::TICK_HASH
    ),
    binding!(IsColshapeCircle, "n", "int32"),
    binding!(IsAceAllowed, "s", "int32"),
    binding!(IsPlayerAceAllowed, "ss", "int32"),
    binding!(IsPrincipalAceAllowed, "ss", "int32"),
    binding!(IsColshapeCuboid, "n", "int32"),
    binding!(IsColshapeCylinder, "n", "int32"),
    binding!(IsColshapeEntityTypeSet, "nn", "int32"),
    binding!(IsColshapePolygon, "n", "int32"),
    binding!(IsColshapeRectangle, "n", "int32"),
    binding!(IsColshapeSphere, "n", "int32"),
    binding!(IsDuplicityVersion, "", "int32"),
    binding!(IsPointInsideColshape, "nnnn", "int32"),
    binding!(MumbleCreateChannel, "n", "void"),
    binding!(MumbleIsPlayerMuted, "n", "int32"),
    binding!(MumbleSetPlayerMuted, "nn", "void"),
    binding!(LoadResourceFile, "ss", "string"),
    binding!(
        RegisterResourceAsset,
        "ss",
        "string",
        super::resource_files::REGISTER_ASSET
    ),
    binding!(RegisterResourceAsEventHandler, "s", "void"),
    binding!(
        RegisterCommand,
        "ssn",
        "void",
        super::administration::REGISTER
    ),
    binding!(
        RegisterResourceBuildTaskFactory,
        "ss",
        "void",
        super::build_tasks::HASH
    ),
    binding!(RemoveConvarChangeListener, "n", "void"),
    binding!(SaveResourceFile, "sssn", "int32"),
    binding!(SetColshapeEntityType, "nnn", "void"),
    binding!(SetConvar, "ss", "int32"),
    binding!(SetConvarServerInfo, "ss", "int32"),
    binding!(SetConvarReplicated, "ss", "int32"),
    binding!(SetGameType, "s", "int32"),
    binding!(SetHttpHandler, "s", "void", super::http::HASH),
    binding!(SetMapName, "s", "int32"),
    binding!(SetResourceKvp, "ss", "int32"),
    binding!(SetResourceKvpFloat, "sn", "int32"),
    binding!(SetResourceKvpFloatNoSync, "sn", "int32"),
    binding!(SetResourceKvpInt, "sn", "int32"),
    binding!(SetResourceKvpIntNoSync, "sn", "int32"),
    binding!(SetResourceKvpNoSync, "ss", "int32"),
    binding!(StartFindKvp, "s", "int32"),
    binding!(TriggerClientEventInternal, "sssn", "void"),
    binding!(TriggerLatentClientEventInternal, "sssnn", "void"),
    binding!(TriggerEventInternal, "ssn", "void"),
    binding!(VerifyPasswordHash, "ss", "int32"),
    binding!(WasEventCanceled, "", "int32"),
];

pub(in crate::scripting) fn bindings()
-> impl Iterator<Item = (i64, &'static str, &'static str, &'static str)> {
    let colours = super::entities::VEHICLE_COLOURS
        .iter()
        .map(|&(hash, name, args, _)| (i64::from(hash), name, args, "void"));
    let commerce = super::deprecated_commerce::BINDINGS
        .iter()
        .map(|&(hash, name, args, _)| (hash, name, args, "int32"));
    let unlisted = super::unlisted::BINDINGS
        .into_iter()
        .map(|(hash, name, args)| (hash, name, args, super::unlisted::RESULT));
    BINDINGS
        .iter()
        .copied()
        .chain(colours)
        .chain(commerce)
        .chain(unlisted)
}

pub(in crate::scripting) fn node_bindings()
-> impl Iterator<Item = (i64, &'static str, &'static str)> {
    bindings().filter_map(|(hash, name, _, result)| {
        (result != super::unlisted::RESULT
            && !matches!(
                name,
                "AddStateBagChangeHandler"
                    | "GetConvar"
                    | "GetConvarBool"
                    | "GetConvarFloat"
                    | "GetConvarInt"
                    | "RegisterCommand"
                    | "SetHttpHandler"
            ))
        .then_some((hash, name, result))
    })
}

pub(in crate::scripting) fn supports_hash(hash: u64) -> bool {
    i64::try_from(hash).is_ok_and(|hash| LAYOUT.indices.contains_key(&hash))
}

struct FastLayout {
    key: i64,
    result: i64,
    needs_direct: bool,
}

impl FastLayout {
    fn new(hash: i64, arguments: &str, result: &str) -> Option<Self> {
        let shape = match arguments {
            "" => 0,
            "s" => 1,
            "ss" => 2,
            "sn" => 2 | 4,
            _ => return None,
        };
        let result = match result {
            "int32" => 0,
            "float" | "float_bits" => 8,
            "string" => 16,
            _ => return None,
        };
        Some(Self {
            key: hash * 32 + shape,
            result,
            needs_direct: arguments == "sn",
        })
    }
}

struct NativeLayout {
    hash: i64,
    name: &'static str,
    signature: usize,
    float_bits: bool,
    fast: Option<FastLayout>,
}

struct DispatchLayout {
    natives: Vec<NativeLayout>,
    indices: HashMap<i64, usize>,
    signatures: Vec<(&'static str, &'static str)>,
    fast_capacity: usize,
}

static LAYOUT: LazyLock<DispatchLayout> = LazyLock::new(|| {
    let mut natives = Vec::new();
    let mut indices = HashMap::new();
    let mut signatures = Vec::new();
    let mut ids = HashMap::new();
    let mut fast_capacity = 0;
    for (hash, name, arguments, result) in bindings() {
        let signature = *ids.entry((arguments, result)).or_insert_with(|| {
            signatures.push((arguments, result));
            signatures.len() - 1
        });
        let float_bits = result == "float_bits";
        let fast = FastLayout::new(hash, arguments, result);
        if fast.is_some() {
            fast_capacity += if float_bits { 3 } else { 2 };
        }
        indices.insert(hash, natives.len());
        natives.push(NativeLayout {
            hash,
            name,
            signature,
            float_bits,
            fast,
        });
    }
    DispatchLayout {
        natives,
        indices,
        signatures,
        fast_capacity,
    }
});

impl DispatchLayout {
    fn handlers<'a>(&self, bindings: &'a [(i64, Function)]) -> Vec<Option<&'a Function>> {
        let mut handlers = vec![None; self.natives.len()];
        for (hash, handler) in bindings {
            if let Some(&index) = self.indices.get(hash) {
                handlers[index].get_or_insert(handler);
            }
        }
        handlers
    }
}

fn wrapper(name: &[u8]) -> Option<[&'static str; 5]> {
    static WRAPPERS: LazyLock<HashMap<&str, [&str; 5]>> = LazyLock::new(|| {
        include_str!("wrappers.txt")
            .lines()
            .filter_map(|row| {
                let fields: Vec<_> = row.split(' ').collect();
                let fields: [&str; 5] = fields.try_into().ok()?;
                Some((fields[0], fields))
            })
            .collect()
    });
    WRAPPERS.get(std::str::from_utf8(name).ok()?).copied()
}

pub(in crate::scripting) fn wrapper_source(name: &[u8]) -> Option<String> {
    let [name, line, parameters, hash, call] = wrapper(name)?;
    let line: usize = line.parse().ok()?;
    let parameters: usize = parameters.parse().ok()?;
    let parameters: Vec<_> = (0..parameters).map(|index| format!("p{index}")).collect();
    let mut setup = String::new();
    let mut arguments = vec![hash.to_owned()];
    for argument in call.split(',').filter(|argument| *argument != "-") {
        if let Some(object) = argument
            .strip_prefix("_obj(")
            .and_then(|object| object.strip_suffix(')'))
        {
            setup = format!("\tlocal {object}_bytes, {object}_len = _obj({object})\r\n");
            arguments.push(format!("{object}_bytes, {object}_len"));
        } else {
            arguments.push(argument.to_owned());
        }
    }
    Some(format!(
        "{}function Global.{name}({})\r\n{setup}\treturn _in({})\r\nend\r\n",
        "\r\n".repeat(line - 1),
        parameters.join(", "),
        arguments.join(", ")
    ))
}

fn dispatch_tables(
    lua: &Lua,
    globals: &Table,
    direct_bindings: &[(i64, Function)],
    float_word: FloatWordBindings,
    raw_bindings: &[(i64, Function)],
) -> mlua::Result<(Table, Table, Table)> {
    let layout = &*LAYOUT;
    let count = layout.natives.len();
    let slots = lua.create_table_with_capacity(0, count)?;
    let entries = lua.create_table_with_capacity(count + 2 * layout.signatures.len(), 0)?;
    let fast = lua.create_table_with_capacity(0, layout.fast_capacity)?;
    let signature_slot = |index: usize| (count + 2 * index + 1) as i64;
    for (index, &(args, result)) in layout.signatures.iter().enumerate() {
        let slot = signature_slot(index);
        entries.raw_set(slot, args)?;
        entries.raw_set(slot + 1, result)?;
    }
    let raw = layout.handlers(raw_bindings);
    let direct = layout.handlers(direct_bindings);
    for (index, native) in layout.natives.iter().enumerate() {
        let named;
        let binding = if native.float_bits {
            &float_word.wrapped
        } else if let Some(handler) = raw[index] {
            handler
        } else {
            named = globals.raw_get::<Function>(native.name)?;
            &named
        };
        if let Some(slot) = &native.fast
            && (!slot.needs_direct || direct[index].is_some())
        {
            let handler = direct[index].unwrap_or(binding);
            fast.raw_set(slot.key + slot.result, handler)?;
            if native.float_bits {
                fast.raw_set(slot.key, &float_word.direct)?;
                fast.raw_set(slot.key + 24, &float_word.direct)?;
            } else {
                fast.raw_set(slot.key + 24, handler)?;
            }
        }
        let handler_slot = (index + 1) as i64;
        entries.raw_set(handler_slot, binding)?;
        slots.raw_set(
            native.hash,
            (signature_slot(native.signature) << 32) | handler_slot,
        )?;
    }
    Ok((slots, entries, fast))
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    direct_bindings: &[(i64, Function)],
    float_word: FloatWordBindings,
    raw_bindings: &[(i64, Function)],
) -> mlua::Result<()> {
    let (slots, entries, fast) =
        dispatch_tables(lua, globals, direct_bindings, float_word, raw_bindings)?;
    let make_dispatch = unsafe { lua.create_c_function(fxserver_new_native_dispatch)? };
    let vector_components = lua.create_function(|_, data: mlua::AnyUserData| {
        let Some(vector) = super::vectors::Vector::read(&data) else {
            return Ok(mlua::MultiValue::new());
        };
        Ok(vector
            .components()
            .map(|value| mlua::Value::Number(f64::from(value)))
            .collect())
    })?;
    let invoke: Function = builtin::INVOKER.load(lua)?.call((
        slots,
        data_metafield(lua)?,
        make_dispatch,
        fast,
        unsafe { lua.create_c_function(fxserver_read_marker)? },
        vector_components,
        entries,
    ))?;
    let citizen: Table = globals.raw_get("Citizen")?;
    citizen.raw_set("InvokeNative", invoke)?;
    unsafe {
        lua.exec_raw::<()>(citizen, |state| {
            fxserver_set_markers(state);
            ffi::lua_settop(state, 0);
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use anyhow::{Context, Result, ensure};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    use super::{FloatWordBindings, bindings, dispatch_tables};

    const CUSTOM: [&str; 7] = [
        "GetGroundZ",
        "GetPlayersInBucket",
        "GetPlayersInRadius",
        "HasLineOfSight",
        "SetCanSeePlayer",
        "SetPlayerDecoy",
        "TriggerClientEventInRadiusInternal",
    ];

    #[test]
    fn dispatch_tables_preserve_all_signatures_and_vm_local_handlers() -> Result<()> {
        use mlua::{Function, Lua, Table};

        let lua = Lua::new();
        let globals = lua.create_table()?;
        let function = |result: i64| lua.create_function(move |_, ()| Ok(result));
        for (hash, name, _, _) in bindings() {
            globals.raw_set(name, function(hash)?)?;
        }
        let raw = [
            (server_hash!(GetHashKey), function(-1)?),
            (server_hash!(GetGameBuildNumber), function(-2)?),
        ];
        let direct = [
            (server_hash!(GetHashKey), function(-3)?),
            (server_hash!(GetConvarFloat), function(-4)?),
        ];
        let float_word = FloatWordBindings {
            wrapped: function(-5)?,
            direct: function(-6)?,
        };
        let (slots, entries, fast) = dispatch_tables(&lua, &globals, &direct, float_word, &raw)?;
        let call = |table: &Table, key: i64| table.raw_get::<Function>(key)?.call::<i64>(());
        let mut layouts = std::collections::HashMap::new();
        for (hash, name, args, result) in bindings() {
            let slot = slots.raw_get::<i64>(hash)?;
            let signature = slot >> 32;
            assert_eq!(entries.raw_get::<String>(signature)?, args, "{name}");
            assert_eq!(entries.raw_get::<String>(signature + 1)?, result, "{name}");
            assert_eq!(
                *layouts.entry((args, result)).or_insert(signature),
                signature
            );
            let expected = match name {
                "GetHashKey" => -1,
                "GetGameBuildNumber" => -2,
                "GetConvarFloat" => -5,
                _ => hash,
            };
            assert_eq!(call(&entries, slot & 0xffff_ffff)?, expected, "{name}");
        }
        assert_eq!(
            bindings().count(),
            392 + super::super::unlisted::BINDINGS.len()
        );
        assert_eq!(layouts.len(), super::LAYOUT.signatures.len());
        assert_eq!(entries.raw_len(), bindings().count() + 2 * layouts.len());
        let hash_key = server_hash!(GetHashKey) * 32 + 1;
        assert_eq!(call(&fast, hash_key)?, -3);
        assert_eq!(call(&fast, hash_key + 24)?, -3);
        assert_eq!(call(&fast, server_hash!(GetGameBuildNumber) * 32)?, -2);
        let float = server_hash!(GetConvarFloat) * 32 + 6;
        assert_eq!(call(&fast, float + 8)?, -4);
        assert_eq!(call(&fast, float)?, -6);
        assert_eq!(call(&fast, float + 24)?, -6);
        assert!(!fast.contains_key(server_hash!(GetConvarInt) * 32_i64 + 6)?);
        Ok(())
    }

    #[test]
    fn invokes_startup_natives_by_hash_with_stock_lua_results() -> Result<()> {
        let inventory = include_str!("../../../docs/server-native-inventory.csv");
        let mut hashes = std::collections::BTreeSet::new();
        for (hash, name, _, result) in bindings() {
            ensure!(
                hashes.insert(hash),
                "duplicate hash 0x{hash:08X} for {name}"
            );
            if CUSTOM.contains(&name) || result == super::super::unlisted::RESULT {
                continue;
            }
            let row = format!("{name},0x{hash:08X},");
            ensure!(
                inventory.lines().any(|line| line.starts_with(&row)),
                "invalid hash for {name}"
            );
        }
        let config_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native-invoke.toml");
        let config = ServerConfig::load(&config_path)?;
        let catalog = ResourceCatalog::discover(&config.resources_dir)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resource = runtime
            .lifecycle
            .resources
            .borrow()
            .first()
            .cloned()
            .context("hash probe did not start")?;
        let lua = resource.test_lua();
        ensure!(
            lua.globals().get::<bool>("hash_dispatch_passed")?,
            "hash probe did not finish"
        );
        lua.load(
            r#"
local invoke = Citizen.InvokeNative
for _, unknown in ipairs({1, 391, 392, 393, 0x100000001, -1}) do
    assert(invoke(unknown) == false)
    assert(invoke(unknown, Citizen.ResultAsInteger()) == 0)
end
assert(invoke(1, table.unpack({}, 1, 32)) == false)
local ok, failure = pcall(invoke, 1, table.unpack({}, 1, 33))
assert(not ok and failure == "native 0000000000000001: too many arguments")
local first = Citizen.PointerValueIntInitialized(-7)
local second = Citizen.PointerValueFloatInitialized(1.25)
local values = table.pack(invoke(0x804b9f7b, first, second, first))
assert(values.n == 3 and values[1] == -7 and values[2] == 0.0 and values[3] == -7)
values = table.pack(invoke(0x804b9f7b, first, Citizen.ReturnResultAnyway(), second))
assert(values.n == 3 and values[1] == false and values[2] == -7 and values[3] == 0.0)
values = table.pack(invoke(0x387246b7, -1, first, Citizen.ResultAsString(), second))
assert(values.n == 3 and values[1] == nil and values[2] == -7 and values[3] == 0.0)
local vector = Citizen.PointerValueVector()
local zero = vector3(0, 0, 0)
local alias = 0xCE5D0E5E315DB238
values = table.pack(invoke(alias, first, vector, Citizen.ResultAsVector()))
assert(values.n == 3 and values[1] == zero and values[2] == -7 and values[3] == zero)
assert(invoke(0x804b9f7b, vector) == zero)
assert(invoke(alias, Citizen.PointerValueIntInitialized('23')) == 23)
assert(invoke(alias, Citizen.PointerValueIntInitialized(nil)) == 0)
assert(math.type(invoke(alias, second)) == 'float')
for _, init in ipairs({Citizen.PointerValueFloatInitialized, Citizen.PointerValueIntInitialized}) do
    local ok, err = pcall(init)
    assert(not ok and err == "bad argument #1 to '?' (number expected, got no value)")
    assert(not pcall(init, true) and not pcall(init, {}) and not pcall(init, 'abc'))
end
assert(not pcall(Citizen.PointerValueIntInitialized, 1.25))
local _, named = pcall(load('local _ii = Citizen.PointerValueIntInitialized local result = _ii(vector3(1, 2, 3)) return result', '@probe.lua'))
assert(named == "probe.lua:1: bad argument #1 to '_ii' (number expected, got vector)", named)
"#,
        )
        .exec()?;

        for (call, error) in [
            (
                "Citizen.InvokeNative(0x804b9f7b, Citizen.ResultAsString())",
                "native 00000000804b9f7b: result type is not a string",
            ),
            (
                "Citizen.InvokeNative(0x4039b485, nil, Citizen.ResultAsString())",
                "native 000000004039b485: Argument at index 0 was null.",
            ),
            (
                "Citizen.InvokeNative(0x98eff6f1, 42, Citizen.ResultAsInteger())",
                "native 0000000098eff6f1: arg[0]: expected pointer, got non-zero integer",
            ),
            (
                "GetPlayerPed(nil)",
                "native 000000006e31e993: Argument at index 0 was null.",
            ),
            (
                "Citizen.InvokeNative(0x52441c34, 0, Citizen.ResultAsInteger())",
                "native 0000000052441c34: Argument at index 0 was null.",
            ),
            (
                "Citizen.InvokeNative(0x98eff6f1, nil, Citizen.ResultAsInteger())",
                "native 0000000098eff6f1: Argument at index 0 was null.",
            ),
            (
                "Citizen.InvokeNative(0x804b9f7b, {}, Citizen.ResultAsInteger())",
                "native 00000000804b9f7b: invalid table argument",
            ),
        ] {
            let actual = lua
                .load(call)
                .exec()
                .expect_err("invalid native call succeeded");
            ensure!(actual.to_string().contains(error), "{actual}");
        }
        Ok(())
    }

    #[test]
    fn reads_synthetic_tokens_and_packages_by_name_and_hash() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/extended-commerce");
        let mut config = ServerConfig::default();
        config
            .start_resources
            .push("extended_commerce_probe".into());
        let sessions = crate::server::Sessions::with_test_player_tokens(&["first", "second"])
            .with_test_store();
        let runtime = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            crate::config::StartupState::new(&config),
            Some(sessions),
            None,
            None,
        )?;
        let resources = runtime.lifecycle.resources.borrow();
        let lua = resources
            .first()
            .context("commerce probe did not start")?
            .test_lua();
        lua.load("assert(LoadPlayerCommerceDataExt('1') == false)")
            .exec()?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !lua
            .load("return IsPlayerCommerceInfoLoadedExt(1)")
            .eval::<bool>()?
        {
            ensure!(
                std::time::Instant::now() < deadline,
                "timed out waiting for commerce data"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        lua.load(
            r#"
local invoke = Citizen.InvokeNative
assert(GetNumPlayerTokens(1) == 2 and invoke(0x619e4a3d, '1', Citizen.ResultAsInteger()) == 2)
assert(GetPlayerToken(1) == 'first' and GetPlayerToken('1', nil) == 'first')
assert(table.concat(GetPlayerTokens(1), ',') == 'first,second')
assert(GetPlayerToken('1', 1) == 'second' and invoke(0x54c06897, '1', 1, Citizen.ResultAsString()) == 'second')
assert(GetPlayerToken(1, -1) == nil and GetPlayerToken(1, 2) == nil)
assert(GetPlayerIdentifier(1, 0) == 'fivem:123' and GetNumPlayerIdentifiers(1) == 1)
assert(invoke(0x1d14f4fe, '1') == 1 and invoke(0x7995539e, '1') == 1)
assert(DoesPlayerOwnSkuExt('1', 42) == 1 and invoke(0xdef0480b, '1', 42) == 1)
assert(DoesPlayerOwnSkuExt('1', 7) == false and DoesPlayerOwnSkuExt('1') == false)
assert(DoesPlayerOwnSkuExt('1', {__data = 42}) == 1)
assert(DoesPlayerOwnSkuExt('2', 42) == false)
"#,
        )
        .exec()?;
        Ok(())
    }

    #[test]
    fn matches_stock_server_signature_and_spawn_outputs() -> Result<()> {
        compare_world_probe(
            "server_probe",
            "server_records",
            include_str!("../../../tests/native_invoke/server_probe/stock-38781.txt"),
        )
    }

    #[test]
    fn matches_stock_coordinate_arguments_and_outputs() -> Result<()> {
        compare_world_probe(
            "coordinate_probe",
            "coordinate_records",
            include_str!("../../../tests/native_invoke/coordinate_probe/stock-38781.txt"),
        )
    }

    fn compare_world_probe(name: &str, records_name: &str, stock: &str) -> Result<()> {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native_invoke");
        let mut config = ServerConfig::default();
        config.start_resources.push(name.into());
        let (world, _process_world) = crate::server::test_onesync_world();
        let (send, _events) = tokio::sync::mpsc::channel(16);
        let runtime = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&fixtures)?,
            &config,
            crate::config::StartupState::new(&config),
            None,
            Some(send),
            Some(world),
        )?;
        let resources = runtime.lifecycle.resources.borrow();
        let probe = resources.first().context("world probe did not start")?;
        let records = probe
            .test_lua()
            .globals()
            .get::<Vec<String>>(records_name)?;
        assert_eq!(records.len(), stock.lines().count());
        for (actual, expected) in records.iter().zip(stock.lines()) {
            if cfg!(target_os = "linux")
                && name == "server_probe"
                && actual != expected
                && adjacent_vehicle_yaw(actual, expected)
            {
                continue;
            }
            assert_eq!(actual, expected);
        }
        Ok(())
    }

    fn adjacent_vehicle_yaw(actual: &str, expected: &str) -> bool {
        fn split_yaw(record: &str) -> Option<(&str, f32)> {
            let (prefix, yaw) = if record.starts_with("SERVERTEST|rotation-") {
                record.strip_suffix(')')?.rsplit_once(", ")?
            } else if record.starts_with("SERVERTEST|heading-") {
                record.rsplit_once("|float=")?
            } else {
                return None;
            };
            Some((prefix, yaw.parse().ok()?))
        }
        let (Some((a, x)), Some((b, y))) = (split_yaw(actual), split_yaw(expected)) else {
            return false;
        };
        a == b && x.is_finite() && y.is_finite() && x.to_bits().abs_diff(y.to_bits()) == 1
    }

    #[test]
    fn vehicle_yaw_comparison_only_accepts_one_step_with_matching_fields() {
        let stock = "SERVERTEST|rotation-8|1|true|vector3=vec3(-0.055986, 0.000000, 90.000038)";
        let linux = stock.replace("90.000038", "90.000031");
        assert!(adjacent_vehicle_yaw(&linux, stock));
        assert!(!adjacent_vehicle_yaw(
            &linux.replace("055986", "055985"),
            stock
        ));
        assert!(!adjacent_vehicle_yaw(
            &linux.replace("rotation", "position"),
            stock
        ));
        let heading = "SERVERTEST|heading-10|1|true|float=135.03550720215";
        assert!(adjacent_vehicle_yaw(
            &heading.replace("135.03550720215", "135.03552246094"),
            heading
        ));
        assert!(!adjacent_vehicle_yaw(
            &heading.replace("135.03550720215", "135.03553771973"),
            heading
        ));
    }

    #[test]
    fn matches_stock_alias_pointer_arguments_and_errors() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let name = "native_bridge_aliases";
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let fixture = directory.path().join(name);
        fs::create_dir(&fixture)?;
        for file in ["fxmanifest.lua", "probe.lua"] {
            fs::copy(source.join(file), fixture.join(file))?;
        }
        let mut config = ServerConfig::default();
        config.start_resources.push(name.into());
        let runtime = ScriptRuntime::start(&ResourceCatalog::discover(directory.path())?, &config)?;
        let resources = runtime.lifecycle.resources.borrow();
        let probe = resources.first().context("alias probe did not start")?;
        let lua = probe.test_lua();
        if let Some(deadline) = crate::scripting::scheduler::next_deadline(lua) {
            crate::scripting::scheduler::tick(lua, deadline);
        }
        let records = lua.globals().get::<Vec<String>>("alias_records")?;
        let stock = include_str!("../../../tests/fixtures/native_bridge_aliases/stock-38781.txt");
        assert_eq!(records, stock.lines().collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn invokes_entity_hashes_in_a_resource_with_native_dependencies() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let name = "native_bridge_entities";
        let fixture = root.join(name);
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        fs::create_dir(&fixture)?;
        for file in ["fxmanifest.lua", "server.lua"] {
            fs::copy(source.join(file), fixture.join(file))?;
        }
        let mut config = ServerConfig::default();
        config.server_root = root.to_path_buf();
        config.start_resources.push(name.into());
        let (world, mut process_world) = crate::server::test_onesync_world();
        let runtime = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(root)?,
            &config,
            crate::config::StartupState::new(&config),
            None,
            None,
            Some(world),
        )?;
        let resource = runtime
            .lifecycle
            .resources
            .borrow()
            .first()
            .cloned()
            .context("entity hash probe did not start")?;
        let lua = resource.test_lua();
        let records = lua.globals().get::<Vec<String>>("entity_records")?;
        let stock = include_str!("../../../tests/fixtures/native_bridge_entities/stock-38781.txt");
        assert_eq!(records, stock.lines().collect::<Vec<_>>());
        lua.load(
            r#"
local car, object = verify_hash_entities()
assert(car > 0 and object > 0 and car ~= object)
assert(GetEntityModel(car) == GetHashKey('blista') and GetVehicleType(car) == 'automobile')
assert(GetEntityType(object) == 3)
assert(GetEntityOrphanMode(car) == 2 and Citizen.InvokeNative(0xd16ea02f, car) == 2)
assert(Citizen.InvokeNative(0xd16ea02f, object) == false)
assert(Citizen.InvokeNative(0xd16ea02f, object, Citizen.ResultAsInteger()) == 0)
assert(Citizen.InvokeNative(0x489e9162, object, 2) == false and GetEntityOrphanMode(object) == 2)
assert(Citizen.InvokeNative(0xd3a183a3, car, 0.0) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x8a2fbad4, '9999', 10.0) == false)
local pos = GetEntityCoords(car)
assert(pos.x == 25.25 and pos.y == -50.5 and pos.z == 64.0)
local invoke = Citizen.InvokeNative
local int = Citizen.ResultAsInteger()
local other = invoke(0x58040420, 'model', 0x41200000, 0x40000000, 0.0, false, false, false, int)
assert(GetEntityModel(other) == 0x7fedcafe)
assert(GetEntityCoords(other).x == 10.0 and GetEntityCoords(other).y == 2.0)
assert(invoke(0xfaa3d236, other, int) == 0)
assert(invoke(0x58040420, 1, 1e99, 0, 0, int) == 0)
assert(invoke(0xfaa3d236, 0) == false)
local slow = {__data = car}
for _, name in ipairs({'GetEntityCoords', 'GetEntityRotation', 'GetEntityHeading', 'GetEntityModel',
    'DoesEntityExist', 'GetVehicleNumberPlateText', 'IsEntityVisible', 'GetVehicleColours',
    'GetVehicleCustomPrimaryColour', 'GetVehicleLightsState', 'GetPedInVehicleSeat'}) do
    local quick, general = table.pack(_G[name](car, -1)), table.pack(_G[name](slow, -1))
    assert(quick.n == general.n, name)
    for index = 1, quick.n do
        assert(rawequal(quick[index], general[index]) and math.type(quick[index]) == math.type(general[index]), name)
    end
end
SetVehicleColours(car, 5, 7)
assert(invoke(0x40d82d88, car) == 0x7fedcafe and invoke(0x40d82d88, car, int) == 0x7fedcafe)
assert(select('#', invoke(0x40d82d88, car, Citizen.PointerValueInt(), Citizen.PointerValueInt(), int)) == 3)
assert(select('#', invoke(0x40d82d88, car, Citizen.PointerValueFloat(), Citizen.PointerValueInt())) == 2)
local placed = invoke(0x58040420, 5, vector3(10.0, 2.0, 0.5), false, false, false, int)
assert(GetEntityCoords(placed) == vector3(10.0, 2.0, 0.5))
"#,
        )
        .exec()?;
        for (call, expected) in [
            (
                "0x6ae51d4b, 1, 12",
                "arg[1]: expected pointer, got non-zero integer",
            ),
            ("0x6ae51d4b, 1", "Argument at index 1 was null"),
            ("0x6ae51d4b, 1, 'invalid'", "Invalid entity type invalid"),
            ("0x8a2fbad4, 20, 1.0", "arg[0]: expected pointer"),
            (
                "0x489e9162, verify_hash_entities(), 3",
                "invalid orphan mode: 3",
            ),
            ("0xd16ea02f, 111", "Tried to access invalid entity: 111"),
            (
                "0xd3a183a3, 111, 1.0",
                "Tried to access invalid entity: 111",
            ),
            ("0xfaa3d236, 111", "Tried to access invalid entity: 111"),
        ] {
            let error = lua
                .load(format!("Citizen.InvokeNative({call})"))
                .exec()
                .unwrap_err();
            ensure!(error.to_string().contains(expected), "{call}: {error}");
        }
        process_world();
        lua.load("local car, object = verify_hash_entities(); assert(not DoesEntityExist(car) and not DoesEntityExist(object))").exec()?;
        Ok(())
    }

    #[test]
    fn finalizers_of_a_stopping_resource_can_read_entities() -> Result<()> {
        for manifest in ["", "lua54 'yes'\nuse_experimental_fxv2_oal 'yes'\n"] {
            let directory = tempfile::tempdir()?;
            let root = directory.path().join("finalizers");
            fs::create_dir(&root)?;
            fs::write(
                root.join("fxmanifest.lua"),
                format!(
                    "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n{manifest}"
                ),
            )?;
            fs::write(
                root.join("probe.lua"),
                r#"
local car = CreateVehicleServerSetter(`blista`, 'automobile', 1.5, 2.5, 3.5, 0.0)
local shape = CreateColshapeSphere(1.5, 2.5, 3.5, 2.0)
GlobalState.word = 'kept'
local function read()
    local first, second = GetVehicleColours(car)
    return table.concat({tostring(GetEntityCoords(car)), tostring(first), tostring(second),
        tostring(IsPointInsideColshape(shape, 1.5, 2.5, 3.5) ~= nil),
        tostring(GetPlayerName('1')), GlobalState.word}, ' ')
end
SaveResourceFile('finalizers', 'before.txt', read(), -1)
kept = setmetatable({}, {__gc = function() SaveResourceFile('finalizers', 'after.txt', read(), -1) end})
"#,
            )?;
            let mut config = ServerConfig::default();
            config.start_resources.push("finalizers".into());
            let (world, _process_world) = crate::server::test_onesync_world();
            let mut runtime = ScriptRuntime::start_with_state(
                &ResourceCatalog::discover(directory.path())?,
                &config,
                crate::config::StartupState::new(&config),
                None,
                None,
                Some(world),
            )?;
            runtime.stop_all();
            drop(runtime);
            let before = fs::read_to_string(root.join("before.txt"))?;
            assert!(before.starts_with("vec3(1.500000, 2.500000, 3.500000) "));
            assert!(before.ends_with(" kept"));
            let after = fs::read_to_string(root.join("after.txt"))?;
            assert_eq!(after, before);
        }
        Ok(())
    }

    #[test]
    fn invokes_startup_mutations_and_reads_by_hash() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let name = "hash_extended_probe";
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/native_invoke")
            .join(name);
        let fixture = directory.path().join("resources").join(name);
        fs::create_dir_all(&fixture)?;
        for file in ["fxmanifest.lua", "probe.lua"] {
            fs::copy(source.join(file), fixture.join(file))?;
        }
        let config_path = directory.path().join("server.toml");
        fs::write(
            &config_path,
            "bind = \"127.0.0.1:0\"\nstart_resources = [\"hash_extended_probe\"]\n",
        )?;
        let config = ServerConfig::load(&config_path)?;
        let catalog = ResourceCatalog::discover(&config.resources_dir)?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let resource = runtime
            .lifecycle
            .resources
            .borrow()
            .first()
            .cloned()
            .context("extended hash probe did not start")?;
        ensure!(
            resource
                .test_lua()
                .globals()
                .get::<bool>("hash_extended_passed")?,
            "extended hash probe did not finish"
        );
        Ok(())
    }
}
