use mlua::{Function, Lua, LuaString, MultiValue, Table, Value};
use tokio::sync::mpsc;

use super::{
    arguments::{ScalarArgument, c_string, string_argument},
    vectors::Vector,
};
use crate::server::{EntityRpc, EntityRpcOperation, ScriptWorld, ServerEvent};

pub(super) const PED_DECORATION_HASH: i64 = 0x7055_9ac7;
pub(super) const VEHICLE_PLATE_HASH: i64 = 0x400f_9556;

const FIRST_ENTITY_HANDLE: i32 = 0x2_0000;
pub(super) const MAX_RPC_WORDS: usize = 14;
pub(super) const PLAY_ANIMATION_HASH: i64 = 0x5ab5_52c6;
pub(super) const PLAY_ADVANCED_ANIMATION_HASH: i64 = 0x3dde_b0e6;

#[derive(Clone, Copy)]
enum Binding {
    Coordinates,
    Heading,
    Rotation,
    Velocity,
    Freeze,
    ApplyForce,
    Ragdoll,
    RagdollWithFall,
    PedDecoration,
    PedHairTint,
    ClearPedProp,
    PedComponentVariation,
    PedDefaultComponentVariation,
    PedEyeColor,
    PedFaceFeature,
    PedHeadBlendData,
    PedHeadOverlay,
    PedHeadOverlayColor,
    PedPropIndex,
    PedRandomComponentVariation,
    PedRandomProps,
    GiveWeaponComponent,
    GiveWeapon,
    RemoveAllWeapons,
    RemoveWeaponComponent,
    RemoveWeapon,
    SetCurrentWeapon,
    SetAmmo,
    ClearPedTasks,
    ClearPedTasksImmediately,
    ClearPedSecondaryTask,
    PedArmour,
    PedCanRagdoll,
    PedConfigFlag,
    PedResetFlag,
    PedIntoVehicle,
    WarpPedIntoVehicle,
    EnterVehicle,
    LeaveAnyVehicle,
    LeaveVehicle,
    EveryoneLeaveVehicle,
    GoStraightToCoord,
    GoToCoordAnyMeans,
    GoToEntity,
    HandsUp,
    CombatPed,
    DriveBy,
    ReactAndFlee,
    ShootAtCoord,
    ShootAtEntity,
    VehicleAlarm,
    VehicleBodyHealth,
    VehicleColourCombination,
    VehicleColours,
    VehicleCustomPrimaryColour,
    VehicleCustomSecondaryColour,
    VehicleDirtLevel,
    VehicleDoorBroken,
    VehicleDoorsLocked,
}

impl Binding {
    fn operation(
        self,
        world: &ScriptWorld,
        words: [i32; MAX_RPC_WORDS],
    ) -> Option<EntityRpcOperation> {
        let entity_argument = |value| world.rpc_entity_argument(entity_handle(world, value)?);
        let [_, x, y, z, a, b, c, d, e, f, g, h, i, j] = words;
        let float = |word| f32::from_bits(word as u32);
        let floats = |values: [i32; 3]| {
            let floats = values.map(float);
            floats
                .iter()
                .all(|value| value.is_finite())
                .then_some(floats)
        };
        let boolean = |word| word as u8 != 0;
        Some(match self {
            Self::Coordinates => {
                EntityRpcOperation::Coordinates(floats([x, y, z])?, [a, b, c, d].map(boolean))
            }
            Self::Heading => EntityRpcOperation::Heading(floats([x, 0, 0])?[0]),
            Self::Rotation => EntityRpcOperation::Rotation(floats([x, y, z])?, a, boolean(b)),
            Self::Velocity => EntityRpcOperation::Velocity(floats([x, y, z])?),
            Self::Freeze => EntityRpcOperation::Freeze(boolean(x)),
            Self::ApplyForce => EntityRpcOperation::ApplyForce {
                force_type: x,
                force: [y, z, a].map(float),
                offset: [b, c, d].map(float),
                component: e,
                flags: [f, g, h, i, j].map(|word| word as u8),
            },
            Self::Ragdoll => {
                EntityRpcOperation::Ragdoll([x, y, z], [a, b, c].map(|word| word as u8))
            }
            Self::RagdollWithFall => EntityRpcOperation::RagdollWithFall {
                times_and_type: [x, y, z],
                direction: [a, b, c].map(float),
                ground_height: float(d),
                first_grab: [e, f, g].map(float),
                second_grab: [h, i, j].map(float),
            },
            Self::PedDecoration => EntityRpcOperation::PedDecoration([x, y]),
            Self::PedHairTint => EntityRpcOperation::PedHairTint([x, y]),
            Self::ClearPedProp => EntityRpcOperation::ClearPedProp(x),
            Self::PedComponentVariation => EntityRpcOperation::PedComponentVariation([x, y, z, a]),
            Self::PedDefaultComponentVariation => EntityRpcOperation::PedDefaultComponentVariation,
            Self::PedEyeColor => EntityRpcOperation::PedEyeColor(x),
            Self::PedFaceFeature => EntityRpcOperation::PedFaceFeature(x, float(y)),
            Self::PedHeadBlendData => EntityRpcOperation::PedHeadBlendData {
                shapes: [x, y, z],
                skins: [a, b, c],
                mixes: [d, e, f].map(float),
                is_parent: boolean(g),
            },
            Self::PedHeadOverlay => EntityRpcOperation::PedHeadOverlay([x, y], float(z)),
            Self::PedHeadOverlayColor => EntityRpcOperation::PedHeadOverlayColor([x, y, z, a]),
            Self::PedPropIndex => EntityRpcOperation::PedPropIndex([x, y, z], boolean(a)),
            Self::PedRandomComponentVariation => EntityRpcOperation::PedRandomComponentVariation(x),
            Self::PedRandomProps => EntityRpcOperation::PedRandomProps,
            Self::GiveWeaponComponent => EntityRpcOperation::GiveWeaponComponent([x, y]),
            Self::GiveWeapon => EntityRpcOperation::GiveWeapon([x, y], [z as u8, a as u8]),
            Self::RemoveAllWeapons => EntityRpcOperation::RemoveAllWeapons(x as u8),
            Self::RemoveWeaponComponent => EntityRpcOperation::RemoveWeaponComponent([x, y]),
            Self::RemoveWeapon => EntityRpcOperation::RemoveWeapon(x),
            Self::SetCurrentWeapon => EntityRpcOperation::SetCurrentWeapon(x, y as u8),
            Self::SetAmmo => EntityRpcOperation::SetAmmo([x, y]),
            Self::ClearPedTasks => EntityRpcOperation::ClearPedTasks,
            Self::ClearPedTasksImmediately => EntityRpcOperation::ClearPedTasksImmediately,
            Self::ClearPedSecondaryTask => EntityRpcOperation::ClearPedSecondaryTask,
            Self::PedArmour => EntityRpcOperation::PedArmour(x),
            Self::PedCanRagdoll => EntityRpcOperation::PedCanRagdoll(x as u8),
            Self::PedConfigFlag => EntityRpcOperation::PedConfigFlag(x, y as u8),
            Self::PedResetFlag => EntityRpcOperation::PedResetFlag(x, y as u8),
            Self::PedIntoVehicle => EntityRpcOperation::PedIntoVehicle(entity_argument(x)?, y),
            Self::WarpPedIntoVehicle => {
                EntityRpcOperation::WarpPedIntoVehicle(entity_argument(x)?, y)
            }
            Self::EnterVehicle => {
                EntityRpcOperation::EnterVehicle(entity_argument(x)?, y, z, float(a), b, c)
            }
            Self::LeaveAnyVehicle => EntityRpcOperation::LeaveAnyVehicle([x, y]),
            Self::LeaveVehicle => EntityRpcOperation::LeaveVehicle(entity_argument(x)?, y),
            Self::EveryoneLeaveVehicle => EntityRpcOperation::EveryoneLeaveVehicle,
            Self::GoStraightToCoord => EntityRpcOperation::GoStraightToCoord {
                position: [x, y, z].map(float),
                speed: float(a),
                timeout: b,
                heading: float(c),
                slide_distance: float(d),
            },
            Self::GoToCoordAnyMeans => EntityRpcOperation::GoToCoordAnyMeans {
                position: [x, y, z].map(float),
                move_blend_ratio: float(a),
                vehicle: entity_argument(b)?,
                long_range_pathing: c as u8,
                driving_flags: d,
                max_shooting_range: float(e),
            },
            Self::GoToEntity => EntityRpcOperation::GoToEntity {
                target: entity_argument(x)?,
                duration: y,
                movement: [z, a, b].map(float),
                extra: c,
            },
            Self::HandsUp => EntityRpcOperation::HandsUp {
                duration: x,
                facing_ped: entity_argument(y)?,
                turn_timeout: z,
                extra: a as u8,
            },
            Self::CombatPed => EntityRpcOperation::CombatPed(entity_argument(x)?, [y, z]),
            Self::DriveBy => EntityRpcOperation::DriveBy {
                target_ped: entity_argument(x)?,
                target_vehicle: entity_argument(y)?,
                position: [z, a, b].map(float),
                distance: float(c),
                accuracy: d,
                extra: e as u8,
                pattern: f as u32,
            },
            Self::ReactAndFlee => EntityRpcOperation::ReactAndFlee(entity_argument(x)?),
            Self::ShootAtCoord => {
                EntityRpcOperation::ShootAtCoord([x, y, z].map(float), a, b as u32)
            }
            Self::ShootAtEntity => {
                EntityRpcOperation::ShootAtEntity(entity_argument(x)?, y, z as u32)
            }
            Self::VehicleAlarm => EntityRpcOperation::VehicleAlarm(boolean(x)),
            Self::VehicleBodyHealth => {
                EntityRpcOperation::VehicleBodyHealth(f32::from_bits(x as u32))
            }
            Self::VehicleColourCombination => EntityRpcOperation::VehicleColourCombination(x),
            Self::VehicleColours => EntityRpcOperation::VehicleColours([x, y]),
            Self::VehicleCustomPrimaryColour => {
                EntityRpcOperation::VehicleCustomPrimaryColour([x, y, z])
            }
            Self::VehicleCustomSecondaryColour => {
                EntityRpcOperation::VehicleCustomSecondaryColour([x, y, z])
            }
            Self::VehicleDirtLevel => {
                EntityRpcOperation::VehicleDirtLevel(f32::from_bits(x as u32))
            }
            Self::VehicleDoorBroken => EntityRpcOperation::VehicleDoorBroken(x, boolean(y)),
            Self::VehicleDoorsLocked => EntityRpcOperation::VehicleDoorsLocked(x),
        })
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
    resource: u32,
    send: Option<&mpsc::Sender<ServerEvent>>,
    raw: &mut Vec<(i64, Function)>,
) -> mlua::Result<()> {
    for (name, hash, binding, limit) in [
        ("SetEntityCoords", 0xdf70_b41b, Binding::Coordinates, 8),
        ("SetEntityHeading", 0xe0ff_064d, Binding::Heading, 2),
        ("SetEntityRotation", 0x0a34_5efe, Binding::Rotation, 6),
        ("SetEntityVelocity", 0xff5a_1988, Binding::Velocity, 4),
        ("FreezeEntityPosition", 0x65c1_6d57, Binding::Freeze, 2),
        ("ApplyForceToEntity", 0xc1c0_855a, Binding::ApplyForce, 14),
        ("SetPedToRagdoll", 0x83cb_5052, Binding::Ragdoll, 7),
        (
            "SetPedToRagdollWithFall",
            0xfa12_e286,
            Binding::RagdollWithFall,
            14,
        ),
        (
            "AddPedDecorationFromHashes",
            PED_DECORATION_HASH as u32,
            Binding::PedDecoration,
            3,
        ),
        ("SetPedHairTint", 0xa23f_e32c, Binding::PedHairTint, 3),
        ("ClearPedProp", 0x2d23_d743, Binding::ClearPedProp, 2),
        (
            "SetPedComponentVariation",
            0xd4f7_b05c,
            Binding::PedComponentVariation,
            5,
        ),
        (
            "SetPedDefaultComponentVariation",
            0xc866_a984,
            Binding::PedDefaultComponentVariation,
            1,
        ),
        ("SetPedEyeColor", 0xec09_db1b, Binding::PedEyeColor, 2),
        ("SetPedFaceFeature", 0x6c8d_4458, Binding::PedFaceFeature, 3),
        (
            "SetPedHeadBlendData",
            0x6074_6b88,
            Binding::PedHeadBlendData,
            11,
        ),
        ("SetPedHeadOverlay", 0xd28d_ba90, Binding::PedHeadOverlay, 4),
        (
            "SetPedHeadOverlayColor",
            0x7893_5a27,
            Binding::PedHeadOverlayColor,
            5,
        ),
        ("SetPedPropIndex", 0x0829_f2e2, Binding::PedPropIndex, 5),
        (
            "SetPedRandomComponentVariation",
            0x4111_ba46,
            Binding::PedRandomComponentVariation,
            2,
        ),
        ("SetPedRandomProps", 0xe331_8e0e, Binding::PedRandomProps, 1),
        (
            "GiveWeaponComponentToPed",
            0x3e1e_286d,
            Binding::GiveWeaponComponent,
            3,
        ),
        ("GiveWeaponToPed", 0xc4d8_8a85, Binding::GiveWeapon, 5),
        (
            "RemoveAllPedWeapons",
            0xa44c_e817,
            Binding::RemoveAllWeapons,
            2,
        ),
        (
            "RemoveWeaponComponentFromPed",
            0x412a_a00d,
            Binding::RemoveWeaponComponent,
            3,
        ),
        ("RemoveWeaponFromPed", 0x9c37_f220, Binding::RemoveWeapon, 2),
        (
            "SetCurrentPedWeapon",
            0xb827_8882,
            Binding::SetCurrentWeapon,
            3,
        ),
        ("SetPedAmmo", 0xbf90_df1a, Binding::SetAmmo, 3),
        ("ClearPedTasks", 0xde33_16ab, Binding::ClearPedTasks, 1),
        (
            "ClearPedTasksImmediately",
            0xbc04_5625,
            Binding::ClearPedTasksImmediately,
            1,
        ),
        (
            "ClearPedSecondaryTask",
            0xa635_f451,
            Binding::ClearPedSecondaryTask,
            1,
        ),
        ("SetPedArmour", 0x4e3a_0cc4, Binding::PedArmour, 2),
        ("SetPedCanRagdoll", 0xcf13_84c4, Binding::PedCanRagdoll, 2),
        ("SetPedConfigFlag", 0x9cfb_e10d, Binding::PedConfigFlag, 3),
        ("SetPedResetFlag", 0xcff6_ff66, Binding::PedResetFlag, 3),
        ("SetPedIntoVehicle", 0x0750_0c79, Binding::PedIntoVehicle, 3),
        (
            "TaskWarpPedIntoVehicle",
            0x65d4_a35d,
            Binding::WarpPedIntoVehicle,
            3,
        ),
        ("TaskEnterVehicle", 0xb868_9b4e, Binding::EnterVehicle, 7),
        (
            "TaskLeaveAnyVehicle",
            0xdbdd_79fa,
            Binding::LeaveAnyVehicle,
            3,
        ),
        ("TaskLeaveVehicle", 0x7b11_41c6, Binding::LeaveVehicle, 3),
        (
            "TaskEveryoneLeaveVehicle",
            0xc197_1f30,
            Binding::EveryoneLeaveVehicle,
            1,
        ),
        (
            "TaskGoStraightToCoord",
            0x80a9_e7a7,
            Binding::GoStraightToCoord,
            8,
        ),
        (
            "TaskGoToCoordAnyMeans",
            0xf91d_f93b,
            Binding::GoToCoordAnyMeans,
            9,
        ),
        ("TaskGoToEntity", 0x3748_27c2, Binding::GoToEntity, 7),
        ("TaskHandsUp", 0x8dcc_19c5, Binding::HandsUp, 5),
        ("TaskCombatPed", 0xcb0d_8932, Binding::CombatPed, 4),
        ("TaskDriveBy", 0x2b84_d1c4, Binding::DriveBy, 10),
        ("TaskReactAndFleePed", 0x8a63_2bd8, Binding::ReactAndFlee, 2),
        ("TaskShootAtCoord", 0x601c_22e3, Binding::ShootAtCoord, 6),
        ("TaskShootAtEntity", 0xac06_31c9, Binding::ShootAtEntity, 4),
        ("SetVehicleAlarm", 0x2487_7d84, Binding::VehicleAlarm, 2),
        (
            "SetVehicleBodyHealth",
            0x920c_2517,
            Binding::VehicleBodyHealth,
            2,
        ),
        (
            "SetVehicleColourCombination",
            0xa557_aead,
            Binding::VehicleColourCombination,
            2,
        ),
        ("SetVehicleColours", 0x57f2_4253, Binding::VehicleColours, 3),
        (
            "SetVehicleCustomPrimaryColour",
            0x8df9_f9bc,
            Binding::VehicleCustomPrimaryColour,
            4,
        ),
        (
            "SetVehicleCustomSecondaryColour",
            0x9d77_259e,
            Binding::VehicleCustomSecondaryColour,
            4,
        ),
        (
            "SetVehicleDirtLevel",
            0x2b39_128b,
            Binding::VehicleDirtLevel,
            2,
        ),
        (
            "SetVehicleDoorBroken",
            0x8147_fea7,
            Binding::VehicleDoorBroken,
            3,
        ),
        (
            "SetVehicleDoorsLocked",
            0x4cdd_35d0,
            Binding::VehicleDoorsLocked,
            2,
        ),
    ] {
        let script_world = world.clone();
        let send = send.cloned();
        let scalar = ScalarArgument::new(lua, hash)?;
        let mut function = lua.create_function(move |_, args: MultiValue| {
            let words = words(args, &scalar, limit)?;
            if let (Some(world), Some(send)) = (&script_world, &send)
                && let Some(handle) = entity_handle(world, words[0])
                && let Some(operation) = binding.operation(world, words)
            {
                let _ = send.try_send(ServerEvent::EntityRpc(EntityRpc {
                    handle,
                    resource,
                    operation,
                }));
            }
            Ok(false)
        })?;
        match binding {
            Binding::PedDecoration => {
                raw.push((PED_DECORATION_HASH, function.clone()));
                function = crate::scripting::builtin::load!(
                    lua,
                    "AddPedDecorationFromHashes",
                    r#"
local dispatch = ...
local globals = _G
local function hash(value)
    if globals.type(value) == 'string' then
        return globals.GetHashKey(value)
    end
    return value
end
return function(ped, collection, overlay)
    return dispatch(ped, hash(collection), hash(overlay))
end
"#
                )?
                .call(function)?;
                globals.raw_set("ApplyPedOverlay", function.clone())?;
                globals.raw_set("SetPedDecoration", function.clone())?;
            }
            Binding::PedHairTint => globals.raw_set("SetPedHairColor", function.clone())?,
            _ => {}
        }
        globals.raw_set(name, function)?;
    }

    raw.push((
        VEHICLE_PLATE_HASH,
        register_plate_rpc(lua, world, resource, send)?,
    ));

    for (hash, advanced) in [
        (PLAY_ANIMATION_HASH, false),
        (PLAY_ADVANCED_ANIMATION_HASH, true),
    ] {
        raw.push((
            hash,
            register_animation_rpc(lua, world, resource, send, hash, advanced)?,
        ));
    }

    Ok(())
}

pub(super) fn register_hash_argument_wrappers(
    lua: &Lua,
    globals: &Table,
    citizen: &Table,
) -> mlua::Result<()> {
    crate::scripting::builtin::load!(lua, "Named ped RPCs with hash arguments", r#"
local globals, invoke = ...

local function native_hash(value)
    if globals.type(value) == 'string' then
        return globals.GetHashKey(value)
    end
    return value
end

local function bind_component(native)
    return function(ped, weapon, component)
        return invoke(native, ped, native_hash(weapon), native_hash(component))
    end
end

globals.GiveWeaponComponentToPed = bind_component(0x3e1e286d)
globals.RemoveWeaponComponentFromPed = bind_component(0x412aa00d)
globals.GiveWeaponToPed = function(ped, weapon, ammo, hidden, equip)
    return invoke(0xc4d88a85, ped, native_hash(weapon), ammo, hidden, equip)
end
globals.RemoveAllPedWeapons = function(ped, flag)
    return invoke(0xa44ce817, ped, flag)
end
globals.RemoveWeaponFromPed = function(ped, weapon)
    return invoke(0x9c37f220, ped, native_hash(weapon))
end
globals.SetCurrentPedWeapon = function(ped, weapon, equip)
    return invoke(0xb8278882, ped, native_hash(weapon), equip)
end
globals.SetPedAmmo = function(ped, weapon, ammo)
    return invoke(0xbf90df1a, ped, native_hash(weapon), ammo)
end
globals.TaskDriveBy = function(ped, target_ped, vehicle, x, y, z, distance, accuracy, extra, pattern)
    return invoke(0x2b84d1c4, ped, target_ped, vehicle, x, y, z, distance, accuracy, extra, native_hash(pattern))
end
globals.TaskShootAtCoord = function(ped, x, y, z, duration, pattern)
    return invoke(0x601c22e3, ped, x, y, z, duration, native_hash(pattern))
end
globals.TaskShootAtEntity = function(ped, target, duration, pattern)
    return invoke(0xac0631c9, ped, target, duration, native_hash(pattern))
end
"#)?
    .call((
        globals.clone(),
        citizen.raw_get::<Function>("InvokeNative")?,
    ))
}

pub(super) fn register_animation_wrappers(
    lua: &Lua,
    globals: &Table,
    citizen: &Table,
) -> mlua::Result<()> {
    for (name, hash, arguments) in [
        (
            "TaskPlayAnim",
            PLAY_ANIMATION_HASH,
            "blend_in, blend_out, duration, flags, playback, lock_x, lock_y, lock_z",
        ),
        (
            "TaskPlayAnimAdvanced",
            PLAY_ADVANCED_ANIMATION_HASH,
            "x, y, z, rot_x, rot_y, rot_z, blend_in, blend_out, duration, flags, time, p14, p15",
        ),
    ] {
        let source = format!(
            "local invoke, hash, stringify = ...; return function(ped, dictionary, clip, {arguments})              return invoke(hash, ped, stringify(dictionary), stringify(clip), {arguments}) end"
        );
        let wrapper = lua.load(source).set_name(name).call::<Function>((
            citizen.raw_get::<Function>("InvokeNative")?,
            hash,
            string_argument(lua)?,
        ))?;
        globals.raw_set(name, wrapper)?;
    }
    Ok(())
}

fn register_animation_rpc(
    lua: &Lua,
    world: &Option<ScriptWorld>,
    resource: u32,
    send: Option<&mpsc::Sender<ServerEvent>>,
    hash: i64,
    advanced: bool,
) -> mlua::Result<Function> {
    let world = world.clone();
    let send = send.cloned();
    let scalar = ScalarArgument::new(lua, hash as u32)?;
    let dispatch = lua.create_function(move |_, mut args: MultiValue| {
        let handle = scalar.word(args.pop_front().unwrap_or(Value::Nil))?;
        let (Some(world), Some(send)) = (&world, &send) else {
            return Ok(None);
        };
        let Some(handle) =
            entity_handle(world, handle).filter(|handle| world.has_rpc_context(*handle))
        else {
            return Ok(None);
        };
        let mut clips = [Vec::new(), Vec::new()];
        for (index, clip) in clips.iter_mut().enumerate() {
            let Some(Value::String(text)) = args.pop_front() else {
                return Ok(Some(index + 1));
            };
            let bytes = text.as_bytes();
            let text = c_string(&bytes);
            clip.extend_from_slice(&text[..usize::from(text.len() as u16)]);
        }
        let words = words(args, &scalar, if advanced { 13 } else { 8 })?;
        let operation = if advanced {
            let [animation @ .., _] = words;
            EntityRpcOperation::PlayAdvancedAnimation(clips, animation)
        } else {
            let [blend_in, blend_out, duration, flags, rate, x, y, z, ..] = words;
            EntityRpcOperation::PlayAnimation(
                clips,
                [blend_in, blend_out, duration, flags, rate],
                [x, y, z].map(|value| value as u8),
            )
        };
        let _ = send.try_send(ServerEvent::EntityRpc(EntityRpc {
            handle,
            resource,
            operation,
        }));
        Ok(None)
    })?;
    crate::scripting::builtin::load!(
        lua,
        "Ped animation RPC",
        r#"
local dispatch, hash = ...
local fail, format = error, string.format
return function(...)
    local index = dispatch(...)
    if index then
        fail(format("native %016x: Argument at index %d was null.", hash, index), 0)
    end
    return false
end
"#
    )?
    .call((dispatch, hash))
}

pub(super) fn register_plate_wrapper(
    lua: &Lua,
    globals: &Table,
    citizen: &Table,
) -> mlua::Result<()> {
    let wrapper: Function = crate::scripting::builtin::load!(
        lua,
        "SetVehicleNumberPlateText",
        r#"
local invoke, hash, stringify = ...
return function(vehicle, text)
    return invoke(hash, vehicle, stringify(text))
end
"#
    )?
    .call((
        citizen.raw_get::<Function>("InvokeNative")?,
        VEHICLE_PLATE_HASH,
        string_argument(lua)?,
    ))?;
    globals.raw_set("SetVehicleNumberPlateText", wrapper)
}

fn register_plate_rpc(
    lua: &Lua,
    world: &Option<ScriptWorld>,
    resource: u32,
    send: Option<&mpsc::Sender<ServerEvent>>,
) -> mlua::Result<Function> {
    let world = world.clone();
    let send = send.cloned();
    let scalar = ScalarArgument::new(lua, VEHICLE_PLATE_HASH as u32)?;
    let dispatch = lua.create_function(move |_, (handle, text): (Value, Option<LuaString>)| {
        let handle = scalar.word(handle)?;
        let (Some(world), Some(send)) = (&world, &send) else {
            return Ok(false);
        };
        let Some(handle) =
            entity_handle(world, handle).filter(|handle| world.has_rpc_context(*handle))
        else {
            return Ok(false);
        };
        let Some(text) = text else {
            return Ok(true);
        };
        if let Ok(permit) = send.try_reserve() {
            let bytes = text.as_bytes();
            let text = c_string(&bytes);
            let length = usize::from(text.len() as u16);
            permit.send(ServerEvent::EntityRpc(EntityRpc {
                handle,
                resource,
                operation: EntityRpcOperation::VehicleNumberPlateText(text[..length].to_vec()),
            }));
        }
        Ok(false)
    })?;
    crate::scripting::builtin::load!(
        lua,
        "SetVehicleNumberPlateText RPC",
        r#"
local dispatch, hash = ...
local fail, format = error, string.format
return function(vehicle, text)
    if dispatch(vehicle, text) then
        fail(format("native %016x: Argument at index 1 was null.", hash), 0)
    end
    return false
end
"#
    )?
    .call((dispatch, VEHICLE_PLATE_HASH))
}

pub(super) fn entity_handle(world: &ScriptWorld, handle: i32) -> Option<i32> {
    if handle >= FIRST_ENTITY_HANDLE {
        Some(handle)
    } else {
        world.player_ped(u16::try_from(handle).ok()?)
    }
}

pub(super) fn words(
    args: MultiValue,
    scalar: &ScalarArgument,
    limit: usize,
) -> mlua::Result<[i32; MAX_RPC_WORDS]> {
    let mut output = [0; MAX_RPC_WORDS];
    let mut slots = output[..limit].iter_mut();
    for argument in args.into_iter().take(limit) {
        if slots.len() == 0 {
            break;
        }
        if let Value::UserData(data) = &argument
            && let Ok(vector) = data.borrow::<Vector>()
        {
            for (component, slot) in vector.components().zip(slots.by_ref()) {
                *slot = component.to_bits() as i32;
            }
        } else if let Some(slot) = slots.next() {
            *slot = scalar.word(argument)?;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use anyhow::{Context, Result};

    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::ScriptRuntime,
        server::SpawnKind,
    };

    use super::*;

    #[test]
    fn reports_stock_vehicle_plate_argument_errors() -> Result<()> {
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/onesync-vehicle-rpc");
        let catalog = ResourceCatalog::discover(&fixtures)?;
        let mut config = ServerConfig::default();
        config.start_resources.push("native_vehicle_rpc".to_owned());
        let world = ScriptWorld::default();
        let vehicle = world
            .spawn(1, SpawnKind::Automobile, [0.0; 4], 0)
            .context("server vehicle handle")?;
        let (send, mut outgoing) = mpsc::channel(16);
        let runtime = ScriptRuntime::start_with_state(
            &catalog,
            &config,
            StartupState::new(&config),
            None,
            Some(send),
            Some(world),
        )?;
        let resource = runtime
            .lifecycle
            .resources
            .borrow()
            .first()
            .cloned()
            .context("vehicle probe")?;
        let lua = resource.test_lua();
        lua.globals().set("vehicle", vehicle)?;
        for (call, expected) in [
            (
                "return SetVehicleNumberPlateText(vehicle)",
                "native 00000000400f9556: Argument at index 1 was null.",
            ),
            (
                "return Citizen.InvokeNative(0x400f9556, vehicle, 125)",
                "native 00000000400f9556: arg[1]: expected pointer, got non-zero integer",
            ),
            (
                "return Citizen.InvokeNative(0x400f9556, 0, 125)",
                "native 00000000400f9556: arg[1]: expected pointer, got non-zero integer",
            ),
        ] {
            let error = lua.load(call).eval::<Value>().unwrap_err();
            let mlua::Error::RuntimeError(actual) = error else {
                panic!("{error}");
            };
            assert_eq!(actual.lines().next(), Some(expected));
        }
        assert!(outgoing.try_recv().is_err());
        Ok(())
    }
}
