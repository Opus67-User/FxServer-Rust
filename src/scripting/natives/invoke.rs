use std::collections::{HashMap, hash_map::Entry};

use mlua::{Function, Lua, Table, UserData, ffi};

unsafe extern "C-unwind" {
    fn fxserver_new_native_dispatch(state: *mut ffi::lua_State) -> std::ffi::c_int;
}

use super::{arguments::data_metafield, convars::FloatWordBindings};

const BINDINGS: &[(i64, &str, &str, &str)] = &[
    (super::resource_scan::HASH, "ScanResourceRoot", "ss", "void"),
    (
        super::resources::START_RESOURCE,
        "StartResource",
        "s",
        "int32",
    ),
    (
        super::resources::STOP_RESOURCE,
        "StopResource",
        "s",
        "int32",
    ),
    (0xfaa3_d236, "DeleteEntity", "n", "void"),
    (0xd16e_a02f, "GetEntityOrphanMode", "n", "int32"),
    (0x489e_9162, "SetEntityOrphanMode", "nn", "void"),
    (0xd3a1_83a3, "SetEntityDistanceCullingRadius", "nn", "void"),
    (0x8a2f_bad4, "SetPlayerCullingRadius", "sn", "void"),
    (0x523b_a3da, "DeleteTrain", "n", "void"),
    (0x0456_e34a, "GetTrainBackwardCarriage", "n", "int32"),
    (0x0950_70fa, "GetTrainCarriageEngine", "n", "int32"),
    (0x4b82_85cf, "GetTrainCarriageIndex", "n", "int32"),
    (0xa492_1ef5, "GetTrainCruiseSpeed", "n", "float"),
    (0x8daf_79b6, "GetTrainDirection", "n", "int32"),
    (0x24dc_88d9, "GetTrainForwardCarriage", "n", "int32"),
    (0x81b5_0033, "GetTrainState", "n", "int32"),
    (0x09aa_339d, "GetTrainTrackIndex", "n", "int32"),
    (0xfa93_36e5, "IsTrainCaboose", "n", "int32"),
    (0x77cc_80dc, "DoesTrainStopAtStations", "n", "int32"),
    (
        super::convar_listeners::ADD_HASH,
        "AddConvarChangeListener",
        "ss",
        "int32",
    ),
    (0x3ac9_0869, "DoesEntityExist", "n", "int32"),
    (0x43f1_5989, "DoesBoatSinkWhenWrecked", "n", "int32"),
    (0xd5c3_9ee6, "IsBoatAnchoredAndFrozen", "n", "int32"),
    (0x9049_db44, "IsBoatWrecked", "n", "int32"),
    (0x0b1b_d08d, "GetEntityType", "n", "int32"),
    (0x1647_f1cb, "GetEntityCoords", "n", "vector"),
    (0x8ff4_5b04, "GetEntityRotation", "n", "vector"),
    (0x972c_c383, "GetEntityHeading", "n", "float"),
    (0xc182_f76e, "GetPedDesiredHeading", "n", "float"),
    (0x120b_4ed5, "IsEntityVisible", "n", "int32"),
    (0xe8c0_c629, "GetEntityCollisionDisabled", "n", "int32"),
    (0xedbe_6add, "IsEntityPositionFrozen", "n", "int32"),
    (0xb7f7_0784, "GetEntityScript", "n", "string"),
    (0x5703_7960, "GetVehicleRadioStationIndex", "n", "int32"),
    (0x7dc6_d022, "GetIsVehicleEngineRunning", "n", "int32"),
    (
        0x9c9a_3be0,
        "HasEntityBeenMarkedAsNoLongerNeeded",
        "n",
        "int32",
    ),
    (0xbb34_0d04, "IsVehicleEngineStarting", "n", "int32"),
    (0x483b_013c, "GetVehicleHandbrake", "n", "int32"),
    (0x4047_94ca, "IsPedAPlayer", "n", "int32"),
    (0x4032_1b83, "GetPedStealthMovement", "n", "int32"),
    (0xefee_d13c, "IsPedStrafing", "n", "int32"),
    (0x5ae7_eda2, "IsPedUsingActionMode", "n", "int32"),
    (0x2586_5633, "IsPedHandcuffed", "n", "int32"),
    (0xc833_bbe1, "IsPedRagdoll", "n", "int32"),
    (0xb023_7302, "GetCurrentPedWeapon", "n", "int32"),
    (0xd240_123e, "GetSelectedPedWeapon", "n", "int32"),
    (0x7687_6154, "IsFlashLightOn", "n", "int32"),
    (0xafe9_2319, "GetVehiclePedIsIn", "nn", "int32"),
    (0x57b7_8c17, "GetSeatPedIsUsing", "n", "int32"),
    (0x3b01_71ee, "IsPedInAnyVehicle", "n", "int32"),
    (0x7da6_bc83, "IsPedInVehicle", "nn", "int32"),
    (0x388f_de9a, "GetPedInVehicleSeat", "nn", "int32"),
    (0xf7c6_792d, "GetLastPedInVehicleSeat", "nn", "int32"),
    (0x0d72_cef2, "GetVehicleDoorLockStatus", "n", "int32"),
    (0x1dc5_0247, "GetVehicleDoorsLockedForPlayer", "n", "int32"),
    (0x25eb_5873, "IsVehicleSirenOn", "n", "int32"),
    (0x6e35_c49c, "GetVehicleDoorStatus", "nn", "int32"),
    (0xec82_a51d, "GetVehicleLivery", "n", "int32"),
    (0x0872_cf42, "GetVehicleRoofLivery", "n", "int32"),
    (0xda58_d7ae, "GetVehicleWheelType", "n", "int32"),
    (0x13d5_3892, "GetVehicleWindowTint", "n", "int32"),
    (0x4997_47b6, "GetVehicleNumberPlateTextIndex", "n", "int32"),
    (0xdea4_9773, "GetVehicleHornType", "n", "int32"),
    (0x9963_d5f9, "GetVehicleTotalRepairs", "n", "int32"),
    (0xd714_7656, "GetVehicleHeadlightsColour", "n", "int32"),
    (
        super::entities::VEHICLE_NEON as i64,
        "GetVehicleNeonEnabled",
        "nn",
        "int32",
    ),
    (
        super::entities::VEHICLE_EXTRA as i64,
        "IsVehicleExtraTurnedOn",
        "nn",
        "int32",
    ),
    (0xe4e8_3a5b, "HasVehicleBeenOwnedByPlayer", "n", "int32"),
    (0x1382_fcea, "GetVehicleSteeringAngle", "n", "float"),
    (0xd7ec_8760, "GetIsVehiclePrimaryColourCustom", "n", "int32"),
    (
        0x288a_d228,
        "GetIsVehicleSecondaryColourCustom",
        "n",
        "int32",
    ),
    (0xfd15_c065, "GetVehicleDirtLevel", "n", "float"),
    (0xe852_2d58, "GetVehicleNumberPlateText", "n", "string"),
    (
        super::entities::VEHICLE_LIGHTS as i64,
        "GetVehicleLightsState",
        "nPP",
        "int32",
    ),
    (0x1944_ac95, "GetHeliPitchControl", "n", "float"),
    (0x1294_8de9, "GetHeliRollControl", "n", "float"),
    (0x8e86_238d, "GetHeliThrottleControl", "n", "float"),
    (0x8fdc_0768, "GetHeliYawControl", "n", "float"),
    (0x1c93_9e87, "GetThrusterSideRcsThrottle", "n", "float"),
    (0x94e2_4c96, "GetThrusterThrottle", "n", "float"),
    (0xad40_ad55, "GetVehicleFlightNozzlePosition", "n", "float"),
    (0xfbde_9fd8, "GetVehicleHomingLockonState", "n", "int32"),
    (0x4a55_7117, "GetVehicleLockOnTarget", "n", "int32"),
    (0xa6f0_2670, "GetLandingGearState", "n", "int32"),
    (0xfe15_89f9, "GetEntityAttachedTo", "n", "int32"),
    (0x8e32_22b7, "GetEntityHealth", "n", "int32"),
    (0xc7ae_6aa1, "GetEntityMaxHealth", "n", "int32"),
    (0x354f_283c, "GetPedRelationshipGroupHash", "n", "int32"),
    (0xa45b_6c8d, "GetPedMaxHealth", "n", "int32"),
    (0x2ce3_11a7, "GetPedArmour", "n", "int32"),
    (0x084f_e084, "GetPedScriptTaskCommand", "n", "int32"),
    (0x44b0_e5e2, "GetPedScriptTaskStage", "n", "int32"),
    (0x7f45_63d3, "GetPedSpecificTaskType", "nn", "int32"),
    (0x6345_8c27, "GetPedCauseOfDeath", "n", "int32"),
    (0x535d_b43f, "GetPedSourceOfDamage", "n", "int32"),
    (0x84ad_f9eb, "GetPedSourceOfDeath", "n", "int32"),
    (0x8880_038a, "GetVehicleEngineHealth", "n", "float"),
    (0xe415_95ce, "GetVehiclePetrolTankHealth", "n", "float"),
    (0x2b2f_cc28, "GetVehicleBodyHealth", "n", "float"),
    (0xa886_495d, "GetHeliBodyHealth", "n", "int32"),
    (0xa0fa_0354, "GetHeliEngineHealth", "n", "int32"),
    (0xd4ec_7858, "GetHeliGasTankHealth", "n", "int32"),
    (0xf01e_2aab, "GetHeliMainRotorHealth", "n", "float"),
    (0x33ee_6e2b, "GetHeliRearRotorHealth", "n", "float"),
    (0xa41b_c13d, "GetHeliTailRotorHealth", "n", "float"),
    (0x0c37_d668, "GetHeliMainRotorDamageScale", "n", "float"),
    (0xc401_61e2, "GetHeliRearRotorDamageScale", "n", "float"),
    (0x2223_9130, "GetHeliTailRotorDamageScale", "n", "float"),
    (
        0x82af_c0a3,
        "GetHeliDisableExplodeFromBodyDamage",
        "n",
        "int32",
    ),
    (0x3efe_38d1, "GetIsHeliEngineRunning", "n", "int32"),
    (0x23e4_6bd7, "IsHeliTailBoomBreakable", "n", "int32"),
    (0x2c59_f987, "IsHeliTailBoomBroken", "n", "int32"),
    (0x48c8_0210, "IsVehicleTyreBurst", "nnn", "int32"),
    (0xb8af_3137, "HasVehicleBeenDamagedByBullets", "n", "int32"),
    (0xac4e_f23d, "IsVehicleWindowIntact", "nn", "int32"),
    (0xc14c_9b6b, "GetEntityVelocity", "n", "vector"),
    (0x9bf8_a73f, "GetEntityRotationVelocity", "n", "vector"),
    (0x9e1e_4798, "GetEntitySpeed", "n", "float"),
    (0xdafc_b3ec, "GetEntityModel", "n", "int32"),
    (0xfc30_ddff, "GetEntityPopulationType", "n", "int32"),
    (0x23b2_a641, "GetNetTypeFromEntity", "n", "int32"),
    (0xa273_060e, "GetVehicleType", "n", "string"),
    (0xb858_4fef, "GetAllPeds", "", "object"),
    (0x3321_69f5, "GetAllVehicles", "", "object"),
    (
        super::entities::ENTITIES_IN_RADIUS as i64,
        "GetEntitiesInRadius",
        "nnnnnnsn",
        "object",
    ),
    (0x6886_c3fe, "GetAllObjects", "", "object"),
    (0x2b9d_4f50, "GetGamePool", "s", "object"),
    (0xd4be_f069, "GetRegisteredCommands", "", "object"),
    (0x9762_8584, "GetResourceCommands", "s", "object"),
    (0x78d8_64c7, "GetStateBagKeys", "s", "object"),
    (0x637f_4c75, "GetStateBagValue", "ss", "object"),
    (0xed4b_0486, "GetEntityRoutingBucket", "n", "int32"),
    (
        0x9f7f_8d36,
        "SetEntityIgnoreRequestControlFilter",
        "nn",
        "void",
    ),
    (
        0x91b3_8fb6,
        "GetEntityRemoteSyncedScenesAllowed",
        "n",
        "int32",
    ),
    (
        0xd3fc_9d88,
        "SetEntityRemoteSyncedScenesAllowed",
        "nn",
        "void",
    ),
    (0x6e31_e993, "GetPlayerPed", "s", "int32"),
    (
        super::players::CAMERA_ROTATION_HASH,
        "GetPlayerCameraRotation",
        "s",
        "vector",
    ),
    (
        super::players::FOCUS_POSITION_HASH,
        "GetPlayerFocusPos",
        "s",
        "vector",
    ),
    (
        super::players::VOICE_PROXIMITY_HASH,
        "NetworkGetVoiceProximityOverrideForPlayer",
        "s",
        "vector",
    ),
    (
        super::players::INVINCIBLE_HASH,
        "GetPlayerInvincible",
        "s",
        "int32",
    ),
    (
        super::players::MAX_ARMOUR_HASH,
        "GetPlayerMaxArmour",
        "s",
        "int32",
    ),
    (
        super::players::MAX_HEALTH_HASH,
        "GetPlayerMaxHealth",
        "s",
        "int32",
    ),
    (
        super::players::AIR_DRAG_HASH,
        "GetAirDragMultiplierForPlayersVehicle",
        "s",
        "float",
    ),
    (
        super::players::MELEE_DAMAGE_HASH,
        "GetPlayerMeleeWeaponDamageModifier",
        "s",
        "float",
    ),
    (
        super::players::WEAPON_DAMAGE_HASH,
        "GetPlayerWeaponDamageModifier",
        "s",
        "float",
    ),
    (
        super::players::WEAPON_DEFENSE_HASH,
        "GetPlayerWeaponDefenseModifier",
        "s",
        "float",
    ),
    (
        super::players::WEAPON_DEFENSE_SECONDARY_HASH,
        "GetPlayerWeaponDefenseModifier_2",
        "s",
        "float",
    ),
    (
        super::players::SUPER_JUMP_HASH,
        "IsPlayerUsingSuperJump",
        "s",
        "int32",
    ),
    (
        super::players::FREE_CAMERA_HASH,
        "IsPlayerInFreeCamMode",
        "s",
        "int32",
    ),
    (super::players::TEAM_HASH, "GetPlayerTeam", "s", "int32"),
    (0x0098_d244, "GetPlayerFakeWantedLevel", "s", "int32"),
    (0xbdcd_d163, "GetPlayerWantedLevel", "s", "int32"),
    (0x7ade_63e1, "GetPlayerTimeInPursuit", "sn", "int32"),
    (0x89a3_881a, "IsPlayerEvadingWantedLevel", "s", "int32"),
    (0x821f_2d2c, "GetPlayerWantedCentrePosition", "s", "vector"),
    (0xd17a_fcd8, "SetPlayerControl", "snn", "void"),
    (0xdfb9_a2a2, "SetPlayerInvincible", "sn", "void"),
    (0x774a_4c54, "SetPlayerModel", "sn", "void"),
    (0xb7a0_914b, "SetPlayerWantedLevel", "snn", "void"),
    (0x54ea_5bcc, "ClearPlayerWantedLevel", "s", "void"),
    (0x5244_1c34, "GetPlayerRoutingBucket", "s", "int32"),
    (0x526f_ee31, "NetworkGetEntityOwner", "n", "int32"),
    (0x1e54_6224, "NetworkGetFirstEntityOwner", "n", "int32"),
    (0x5b91_2c3f, "NetworkGetEntityFromNetworkId", "n", "int32"),
    (0x9e35_dab6, "NetworkGetNetworkIdFromEntity", "n", "int32"),
    (0x6504_eb38, "SetPlayerRoutingBucket", "sn", "void"),
    (0x635e_5289, "SetEntityRoutingBucket", "nn", "void"),
    (
        0xa0f2_201f,
        "SetRoutingBucketEntityLockdownMode",
        "ns",
        "void",
    ),
    (
        0xce51_ac2c,
        "SetRoutingBucketPopulationEnabled",
        "nn",
        "void",
    ),
    (0xdf70_b41b, "SetEntityCoords", "nnnnnnnn", "void"),
    (0xe0ff_064d, "SetEntityHeading", "nn", "void"),
    (0x0a34_5efe, "SetEntityRotation", "nnnnnn", "void"),
    (0xff5a_1988, "SetEntityVelocity", "nnnn", "void"),
    (0x65c1_6d57, "FreezeEntityPosition", "nn", "void"),
    (
        super::entity_rpc::PED_DECORATION_HASH,
        "AddPedDecorationFromHashes",
        "nnn",
        "void",
    ),
    (0xa23f_e32c, "SetPedHairTint", "nnn", "void"),
    (0x2d23_d743, "ClearPedProp", "nn", "void"),
    (0xd4f7_b05c, "SetPedComponentVariation", "nnnnn", "void"),
    (0xc866_a984, "SetPedDefaultComponentVariation", "n", "void"),
    (0xec09_db1b, "SetPedEyeColor", "nn", "void"),
    (0x6c8d_4458, "SetPedFaceFeature", "nnn", "void"),
    (0x6074_6b88, "SetPedHeadBlendData", "nnnnnnnnnnn", "void"),
    (0xd28d_ba90, "SetPedHeadOverlay", "nnnn", "void"),
    (0x7893_5a27, "SetPedHeadOverlayColor", "nnnnn", "void"),
    (0x0829_f2e2, "SetPedPropIndex", "nnnnn", "void"),
    (0x4111_ba46, "SetPedRandomComponentVariation", "nn", "void"),
    (0xe331_8e0e, "SetPedRandomProps", "n", "void"),
    (0x3e1e_286d, "GiveWeaponComponentToPed", "nnn", "void"),
    (0xc4d8_8a85, "GiveWeaponToPed", "nnnnn", "void"),
    (0xa44c_e817, "RemoveAllPedWeapons", "nn", "void"),
    (0x412a_a00d, "RemoveWeaponComponentFromPed", "nnn", "void"),
    (0x9c37_f220, "RemoveWeaponFromPed", "nn", "void"),
    (0xb827_8882, "SetCurrentPedWeapon", "nnn", "void"),
    (0xbf90_df1a, "SetPedAmmo", "nnn", "void"),
    (0xde33_16ab, "ClearPedTasks", "n", "void"),
    (0xbc04_5625, "ClearPedTasksImmediately", "n", "void"),
    (0xa635_f451, "ClearPedSecondaryTask", "n", "void"),
    (0x4e3a_0cc4, "SetPedArmour", "nn", "void"),
    (0xcf13_84c4, "SetPedCanRagdoll", "nn", "void"),
    (0x9cfb_e10d, "SetPedConfigFlag", "nnn", "void"),
    (0xcff6_ff66, "SetPedResetFlag", "nnn", "void"),
    (0x0750_0c79, "SetPedIntoVehicle", "nnn", "void"),
    (0x65d4_a35d, "TaskWarpPedIntoVehicle", "nnn", "void"),
    (0xb868_9b4e, "TaskEnterVehicle", "nnnnnnn", "void"),
    (0xdbdd_79fa, "TaskLeaveAnyVehicle", "nnn", "void"),
    (0x7b11_41c6, "TaskLeaveVehicle", "nnn", "void"),
    (0xc197_1f30, "TaskEveryoneLeaveVehicle", "n", "void"),
    (0xc1c0_855a, "ApplyForceToEntity", "nnnnnnnnnnnnnn", "void"),
    (0x83cb_5052, "SetPedToRagdoll", "nnnnnnn", "void"),
    (
        0xfa12_e286,
        "SetPedToRagdollWithFall",
        "nnnnnnnnnnnnnn",
        "void",
    ),
    (0x80a9_e7a7, "TaskGoStraightToCoord", "nnnnnnnn", "void"),
    (0xf91d_f93b, "TaskGoToCoordAnyMeans", "nnnnnnnnn", "void"),
    (0x3748_27c2, "TaskGoToEntity", "nnnnnnn", "void"),
    (0x8dcc_19c5, "TaskHandsUp", "nnnnn", "void"),
    (0xcb0d_8932, "TaskCombatPed", "nnnn", "void"),
    (0x2b84_d1c4, "TaskDriveBy", "nnnnnnnnnn", "void"),
    (0x8a63_2bd8, "TaskReactAndFleePed", "nn", "void"),
    (0x601c_22e3, "TaskShootAtCoord", "nnnnnn", "void"),
    (0xac06_31c9, "TaskShootAtEntity", "nnnn", "void"),
    (0x2487_7d84, "SetVehicleAlarm", "nn", "void"),
    (0x920c_2517, "SetVehicleBodyHealth", "nn", "void"),
    (0xa557_aead, "SetVehicleColourCombination", "nn", "void"),
    (0x57f2_4253, "SetVehicleColours", "nnn", "void"),
    (0x8df9_f9bc, "SetVehicleCustomPrimaryColour", "nnnn", "void"),
    (
        0x9d77_259e,
        "SetVehicleCustomSecondaryColour",
        "nnnn",
        "void",
    ),
    (0x2b39_128b, "SetVehicleDirtLevel", "nn", "void"),
    (0x8147_fea7, "SetVehicleDoorBroken", "nnn", "void"),
    (0x4cdd_35d0, "SetVehicleDoorsLocked", "nn", "void"),
    (
        super::entity_rpc::VEHICLE_PLATE_HASH,
        "SetVehicleNumberPlateText",
        "ns",
        "void",
    ),
    (
        super::entity_rpc::PLAY_ANIMATION_HASH,
        "TaskPlayAnim",
        "nssnnnnnnnn",
        "void",
    ),
    (
        super::entity_rpc::PLAY_ADVANCED_ANIMATION_HASH,
        "TaskPlayAnimAdvanced",
        "nssnnnnnnnnnnnnn",
        "void",
    ),
    (0x6228_f159, "AddBlipForArea", "nnnnn", "int32"),
    (0xc6f4_3d0e, "AddBlipForCoord", "nnn", "int32"),
    (0x3082_2554, "AddBlipForEntity", "n", "int32"),
    (0x4626_756c, "AddBlipForRadius", "nnnn", "int32"),
    (0x72ff_2e73, "GetBlipSprite", "n", "int32"),
    (0x8dbb_b0b9, "SetBlipSprite", "nn", "void"),
    (0xd8c3_c1cd, "RemoveBlip", "P", "void"),
    (0x2f7a_a05c, "CreateObject", "nnnnnnn", "int32"),
    (0x5804_0420, "CreateObjectNoOffset", "ifffnnn", "int32"),
    (0x6ae5_1d4b, "CreateVehicleServerSetter", "isffff", "int32"),
    (0x0389_ef71, "CreatePed", "nnnnnnnn", "int32"),
    (0x3000_f092, "CreatePedInsideVehicle", "nnnnnn", "int32"),
    (0xdd75_460a, "CreateVehicle", "iffffnn", "int32"),
    (
        super::state_bags::ADD_HANDLER,
        "AddStateBagChangeHandler",
        "sss",
        "int32",
    ),
    (0xd36b_e661, "RemoveStateBagChangeHandler", "n", "void"),
    (0x4bdf_1867, "GetEntityFromStateBagName", "s", "int32"),
    (0x8d50_e33a, "SetStateBagValue", "sssnn", "void"),
    (0x0012_a330, "StateBagHasKey", "ss", "int32"),
    (0x3bb7_8f05, "EnsureEntityStateBag", "n", "void"),
    (0xfa29_d35d, "CancelEvent", "", "void"),
    (0xb9c5_ac6d, "CreateColshapeCircle", "nnn", "int32"),
    (0x79ae_8777, "CreateColshapeCuboid", "nnnnnn", "int32"),
    (0x59ad_59ac, "CreateColshapeCylinder", "nnnnn", "int32"),
    (0x1b05_5f04, "CreateColshapePolygon", "nnsn", "int32"),
    (0x58c3_f669, "CreateColshapeRectangle", "nnnnnn", "int32"),
    (0xb671_0acb, "CreateColshapeSphere", "nnnn", "int32"),
    (0x16b9_f12b, "DeleteColshape", "n", "void"),
    (0x1e86_f206, "DeleteFunctionReference", "s", "void"),
    (0x7389_b5df, "DeleteResourceKvp", "s", "int32"),
    (0x0415_2c90, "DeleteResourceKvpNoSync", "s", "int32"),
    (0x9a2e_c46d, "DoesColshapeExist", "n", "int32"),
    (0x1203_8599, "DoesPlayerExist", "s", "int32"),
    (0xf4e2_079d, "DuplicateFunctionReference", "s", "string"),
    (0xf97b_1c93, "EnableEnhancedHostSupport", "n", "int32"),
    (0xb321_0203, "EndFindKvp", "n", "int32"),
    (0xbd7b_ebc5, "FindKvp", "n", "string"),
    (0x561c_060b, "ExecuteCommand", "s", "void"),
    (0xe574_29fa, "GetConsoleBuffer", "", "string"),
    (
        super::administration::CONSOLE_LISTENER,
        "RegisterConsoleListener",
        "s",
        "void",
    ),
    (0xe27c_97a0, "FlushResourceKvp", "", "int32"),
    (0xd70c_3bca, "FormatStackTrace", "sn", "string"),
    (0x1dc0_d547, "GetColshapeCircleData", "nppp", "int32"),
    (0x9d0b_c07c, "GetColshapeCuboidData", "npppppp", "int32"),
    (0x83b7_9cda, "GetColshapeCylinderData", "nppppp", "int32"),
    (0xcd8b_fe8d, "GetColshapePolygonData", "npp", "int32"),
    (0xed8b_05df, "GetColshapeRectangleData", "npppppp", "int32"),
    (0xff94_c6db, "GetColshapeSphereData", "npppp", "int32"),
    (0x6ccd_2564, "GetConvar", "ss", "string"),
    (0x7e8e_bfe5, "GetConvarBool", "sn", "int32"),
    (0x009e_666d, "GetConvarFloat", "sn", "float_bits"),
    (0x935c_0ab2, "GetConvarInt", "sn", "int32"),
    (0xe5e9_ebbb, "GetCurrentResourceName", "", "string"),
    (0x804b_9f7b, "GetGameBuildNumber", "", "int32"),
    (0xe8ea_a18b, "GetGameName", "", "string"),
    (0xa4ea_0691, "GetGameTimer", "", "int64"),
    (0x98ef_f6f1, "GetHashKey", "s", "int32"),
    (super::players::HOST_ID_HASH, "GetHostId", "", "string"),
    (0x9f1c_4383, "GetInstanceId", "", "int32"),
    (0x4d52_fe5b, "GetInvokingResource", "", "string"),
    (
        super::structured_trace::HASH,
        "PrintStructuredTrace",
        "s",
        "void",
    ),
    (0xc795_a4a9, "ProfilerEnterScope", "s", "void"),
    (0xb39c_a35c, "ProfilerExitScope", "", "void"),
    (0xf8b7_d7bb, "ProfilerIsRecording", "", "int32"),
    (
        super::outbound_http::JSON_HASH,
        "PerformHttpRequestInternal",
        "sn",
        "int32",
    ),
    (
        super::outbound_http::OBJECT_HASH,
        "PerformHttpRequestInternalEx",
        "sn",
        "int32",
    ),
    (
        super::players::NUM_IDENTIFIERS_HASH,
        "GetNumPlayerIdentifiers",
        "s",
        "int32",
    ),
    (0x63d1_3184, "GetNumPlayerIndices", "", "int32"),
    (0x0776_e864, "GetNumResourceMetadata", "ss", "int32"),
    (0x0863_f27b, "GetNumResources", "", "int32"),
    (0x2347_3ea4, "GetPasswordHash", "s", "string"),
    (0xc8a9_ce08, "GetPlayerFromIndex", "n", "string"),
    (
        super::players::PLAYER_FROM_BAG_HASH,
        "GetPlayerFromStateBagName",
        "s",
        "int32",
    ),
    (
        super::players::ENDPOINT_HASH,
        "GetPlayerEndpoint",
        "s",
        "string",
    ),
    (super::players::GUID_HASH, "GetPlayerGuid", "s", "string"),
    (
        super::players::IDENTIFIER_HASH,
        "GetPlayerIdentifier",
        "sn",
        "string",
    ),
    (
        super::players::IDENTIFIER_BY_TYPE_HASH,
        "GetPlayerIdentifierByType",
        "ss",
        "string",
    ),
    (
        super::players::LAST_MESSAGE_HASH,
        "GetPlayerLastMsg",
        "s",
        "int32",
    ),
    (0x406b_4b20, "GetPlayerName", "s", "string"),
    (super::players::DROP_PLAYER_HASH, "DropPlayer", "ss", "void"),
    (
        super::players::SET_PLAYER_NAME_HASH,
        "SetPlayerName",
        "ss",
        "int32",
    ),
    (super::players::PING_HASH, "GetPlayerPing", "s", "int32"),
    (
        super::players::PEER_STATISTICS_HASH,
        "GetPlayerPeerStatistics",
        "sn",
        "int32",
    ),
    (
        super::players::TIME_ONLINE_HASH,
        "GetPlayerTimeOnline",
        "s",
        "int32",
    ),
    (0x3872_46b7, "GetResourceByFindIndex", "n", "string"),
    (0x35bd_ceea, "GetResourceKvpFloat", "s", "float"),
    (0x557b_586a, "GetResourceKvpInt", "s", "int32"),
    (0x5240_da5a, "GetResourceKvpString", "s", "string"),
    (0x964b_ab1d, "GetResourceMetadata", "ssn", "string"),
    (0x61dc_f017, "GetResourcePath", "s", "string"),
    (0x4039_b485, "GetResourceState", "s", "string"),
    (
        super::resources::TICK_HASH,
        "ScheduleResourceTick",
        "s",
        "void",
    ),
    (0xaaeb_581a, "IsColshapeCircle", "n", "int32"),
    (0x7ebb_9929, "IsAceAllowed", "s", "int32"),
    (0xdeda_e23d, "IsPlayerAceAllowed", "ss", "int32"),
    (0x37cf_52ce, "IsPrincipalAceAllowed", "ss", "int32"),
    (0x80a7_b8df, "IsColshapeCuboid", "n", "int32"),
    (0xa9cc_9f3d, "IsColshapeCylinder", "n", "int32"),
    (0xb5b2_2c62, "IsColshapeEntityTypeSet", "nn", "int32"),
    (0x91e0_1b1e, "IsColshapePolygon", "n", "int32"),
    (0xae0f_25ea, "IsColshapeRectangle", "n", "int32"),
    (0xc53e_0758, "IsColshapeSphere", "n", "int32"),
    (0xcf24_c52e, "IsDuplicityVersion", "", "int32"),
    (0x324d_cfa6, "IsPointInsideColshape", "nnnn", "int32"),
    (0x2626_63c5, "MumbleCreateChannel", "n", "void"),
    (0x1d5d_50c2, "MumbleIsPlayerMuted", "n", "int32"),
    (0xcc6c_2eb1, "MumbleSetPlayerMuted", "nn", "void"),
    (0x76a9_ee1f, "LoadResourceFile", "ss", "string"),
    (
        super::resource_files::REGISTER_ASSET,
        "RegisterResourceAsset",
        "ss",
        "string",
    ),
    (0xd233_a168, "RegisterResourceAsEventHandler", "s", "void"),
    (
        super::administration::REGISTER,
        "RegisterCommand",
        "ssn",
        "void",
    ),
    (
        super::build_tasks::HASH,
        "RegisterResourceBuildTaskFactory",
        "ss",
        "void",
    ),
    (0xeac4_9841, "RemoveConvarChangeListener", "n", "void"),
    (0xa09e_7e7b, "SaveResourceFile", "sssn", "int32"),
    (0xb3a4_d128, "SetColshapeEntityType", "nnn", "void"),
    (0x341b_16d2, "SetConvar", "ss", "int32"),
    (0x9338_d547, "SetConvarServerInfo", "ss", "int32"),
    (0xf292_858c, "SetConvarReplicated", "ss", "int32"),
    (0xf90b_7469, "SetGameType", "s", "int32"),
    (super::http::HASH, "SetHttpHandler", "s", "void"),
    (0xb7ba_82dc, "SetMapName", "s", "int32"),
    (0x21c7_a35b, "SetResourceKvp", "ss", "int32"),
    (0x9add_2938, "SetResourceKvpFloat", "sn", "int32"),
    (0x3517_bfbe, "SetResourceKvpFloatNoSync", "sn", "int32"),
    (0x06a2_b1e8, "SetResourceKvpInt", "sn", "int32"),
    (0x26ae_b707, "SetResourceKvpIntNoSync", "sn", "int32"),
    (0x0cf9_a2ff, "SetResourceKvpNoSync", "ss", "int32"),
    (0xdd37_9006, "StartFindKvp", "s", "int32"),
    (0x2f7a_49e6, "TriggerClientEventInternal", "sssn", "void"),
    (
        0x70b3_5890,
        "TriggerLatentClientEventInternal",
        "sssnn",
        "void",
    ),
    (0x9131_0870, "TriggerEventInternal", "ssn", "void"),
    (0x2e31_0acd, "VerifyPasswordHash", "ss", "int32"),
    (0x5838_2a19, "WasEventCanceled", "", "int32"),
];

fn bindings() -> impl Iterator<Item = (i64, &'static str, &'static str, &'static str)> {
    let colours = super::entities::VEHICLE_COLOURS
        .iter()
        .map(|&(hash, name, args, _)| (i64::from(hash), name, args, "void"));
    let commerce = super::deprecated_commerce::BINDINGS
        .iter()
        .map(|&(hash, name, args, _)| (hash, name, args, "int32"));
    BINDINGS.iter().copied().chain(colours).chain(commerce)
}

pub(in crate::scripting) fn node_bindings()
-> impl Iterator<Item = (i64, &'static str, &'static str)> {
    bindings().filter_map(|(hash, name, args, result)| {
        (!args.contains(['p', 'P'])
            && !matches!(
                name,
                "AddStateBagChangeHandler"
                    | "AddConvarChangeListener"
                    | "GetConvar"
                    | "GetConvarBool"
                    | "GetConvarFloat"
                    | "GetConvarInt"
                    | "RegisterCommand"
                    | "RegisterConsoleListener"
                    | "RegisterResourceBuildTaskFactory"
                    | "SetHttpHandler"
            ))
        .then_some((hash, name, result))
    })
}

pub(in crate::scripting) fn supports_hash(hash: u64) -> bool {
    i64::try_from(hash).is_ok_and(|hash| bindings().any(|binding| binding.0 == hash))
}

struct ResultMarker;

impl UserData for ResultMarker {}

fn invoker_chunk(lua: &Lua) -> mlua::Result<Function> {
    static BYTECODE: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();
    const NAME: &str = "Startup native invoker";
    let bytes = if let Some(bytes) = BYTECODE.get() {
        bytes
    } else {
        let compiler = Lua::new_with(mlua::StdLib::STRING, mlua::LuaOptions::default())?;
        let chunk = compiler
            .load(include_str!("invoke.lua"))
            .set_name(NAME)
            .into_function()?;
        let strings: Table = compiler.globals().raw_get("string")?;
        let dump: Function = strings.raw_get("dump")?;
        let bytes: mlua::LuaString = dump.call(chunk)?;
        BYTECODE.get_or_init(|| bytes.as_bytes().to_vec().into_boxed_slice())
    };
    lua.load(bytes.as_ref())
        .set_mode(mlua::chunk::ChunkMode::Binary)
        .set_name(NAME)
        .into_function()
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    direct_bindings: &[(i64, Function)],
    float_word: FloatWordBindings,
    raw_bindings: &[(i64, Function)],
) -> mlua::Result<()> {
    let count = BINDINGS.len()
        + super::entities::VEHICLE_COLOURS.len()
        + super::deprecated_commerce::BINDINGS.len();
    let natives = lua.create_table_with_capacity(0, count)?;
    let signatures = lua.create_table_with_capacity(0, count)?;
    let mut layouts = HashMap::new();
    let fast = lua.create_table_with_capacity(0, count)?;
    let markers = lua.create_sequence_from(
        (0..7)
            .map(|_| lua.create_userdata(ResultMarker))
            .collect::<mlua::Result<Vec<_>>>()?,
    )?;
    for (hash, name, argument_types, result_type) in bindings() {
        let binding = if result_type == "float_bits" {
            float_word.wrapped.clone()
        } else if let Some((_, handler)) = raw_bindings.iter().find(|(key, _)| *key == hash) {
            handler.clone()
        } else {
            globals.raw_get::<Function>(name)?
        };
        let direct = direct_bindings.iter().find(|(key, _)| *key == hash);
        let shape = match argument_types {
            "" => Some(0),
            "s" => Some(1),
            "ss" => Some(2),
            "sn" if direct.is_some() => Some(2 | 4),
            _ => None,
        };
        let result = match result_type {
            "int32" => Some(0),
            "float" | "float_bits" => Some(8),
            "string" => Some(16),
            _ => None,
        };
        if let (Some(shape), Some(result)) = (shape, result) {
            let handler = direct.map_or(&binding, |(_, function)| function);
            let key = hash * 32 + shape;
            fast.raw_set(key + result, handler)?;
            if result_type == "float_bits" {
                fast.raw_set(key, &float_word.direct)?;
                fast.raw_set(key + 24, &float_word.direct)?;
            } else {
                fast.raw_set(key + 24, handler)?;
            }
        }
        let layout: &Table = match layouts.entry((argument_types, result_type)) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                entry.insert(lua.create_sequence_from([argument_types, result_type])?)
            }
        };
        signatures.raw_set(hash, layout)?;
        natives.raw_set(hash, binding)?;
    }
    let make_dispatch = unsafe { lua.create_c_function(fxserver_new_native_dispatch)? };
    let make_pointer = lua.create_function(|lua, ()| lua.create_userdata(ResultMarker))?;
    let vector_components = lua.create_function(|_, data: mlua::AnyUserData| {
        let Ok(vector) = data.borrow::<super::vectors::Vector>() else {
            return Ok(mlua::MultiValue::new());
        };
        Ok(vector
            .components()
            .map(|value| mlua::Value::Number(f64::from(value)))
            .collect())
    })?;
    let citizen: Table = invoker_chunk(lua)?.call((
        natives,
        markers,
        data_metafield(lua)?,
        make_dispatch,
        fast,
        make_pointer,
        vector_components,
        signatures,
    ))?;
    globals.raw_set("Citizen", citizen)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use anyhow::{Context, Result, ensure};

    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    use super::bindings;

    #[test]
    fn invokes_startup_natives_by_hash_with_stock_lua_results() -> Result<()> {
        let inventory = include_str!("../../../docs/server-native-inventory.csv");
        let mut hashes = std::collections::BTreeSet::new();
        for (hash, name, _, _) in bindings() {
            ensure!(
                hashes.insert(hash),
                "duplicate hash 0x{hash:08X} for {name}"
            );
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
