use std::{collections::BTreeSet, rc::Rc, sync::Once};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, Value};

use super::{
    arguments::{c_string, scalar_argument, string_argument},
    players::player_id,
    vectors::Vector,
};
use crate::{
    hash::rage_hash,
    scripting::{ScriptResources, administration::invalid_argument},
    server::{OrphanMode, ScriptEntity, ScriptWorld, ServerEvent, SpawnKind},
};

pub(super) const ENTITIES_IN_RADIUS: u32 = 0xdffb_a12f;
pub(super) const VEHICLE_LIGHTS: u32 = 0x7c27_8621;
pub(super) const VEHICLE_EXTRA: u32 = 0x0420_98b5;
pub(super) const VEHICLE_NEON: u32 = 0x684b_dbf2;

type ColourQuery = fn(ScriptEntity) -> [i32; 3];

pub(super) const VEHICLE_COLOURS: &[(u32, &str, &str, ColourQuery)] = &[
    (0x40d8_2d88, "GetVehicleColours", "nPP", |entity| {
        let [primary, secondary] = entity.appearance.paint.map(i32::from);
        [primary, secondary, 0]
    }),
    (0x80e4_659b, "GetVehicleExtraColours", "nPP", |entity| {
        let [pearl, wheel] = entity.appearance.extras.map(i32::from);
        [pearl, wheel, 0]
    }),
    (
        0x1c2b_9fef,
        "GetVehicleCustomPrimaryColour",
        "nPPP",
        |entity| {
            entity
                .appearance
                .primary_rgb
                .unwrap_or_default()
                .map(i32::from)
        },
    ),
    (
        0x3ff2_47a2,
        "GetVehicleCustomSecondaryColour",
        "nPPP",
        |entity| {
            entity
                .appearance
                .secondary_rgb
                .unwrap_or_default()
                .map(i32::from)
        },
    ),
    (0xccff_3b6e, "GetVehicleInteriorColour", "nP", |entity| {
        [i32::from(entity.appearance.interior), 0, 0]
    }),
    (0xa0db_d08d, "GetVehicleDashboardColour", "nP", |entity| {
        [i32::from(entity.appearance.dashboard), 0, 0]
    }),
    (0x7528_0015, "GetVehicleTyreSmokeColor", "nPPP", |entity| {
        entity.appearance.smoke.map(i32::from)
    }),
    (0xd931_9dcb, "GetVehicleNeonColour", "nPPP", |entity| {
        entity
            .appearance
            .neon
            .map_or([-1; 3], |rgb| rgb.map(i32::from))
    }),
];

fn entity(world: Option<&ScriptWorld>, handle: i32) -> mlua::Result<Option<ScriptEntity>> {
    match (world, handle) {
        (Some(world), handle) if handle != 0 => world
            .entity_for_handle(handle)
            .map(Some)
            .ok_or_else(|| Error::runtime(format!("Tried to access invalid entity: {handle}"))),
        _ => Ok(None),
    }
}

pub(super) fn register(
    lua: &Lua,
    globals: &Table,
    resources: &Rc<ScriptResources>,
    resource: &str,
) -> mlua::Result<Vec<(i64, Function)>> {
    let world = &resources.world;
    let events = &resources.events;
    let send = resources.server_events.clone();
    let read = world.clone();
    let slot = scalar_argument(lua, VEHICLE_LIGHTS)?;
    let vehicle_lights = lua.create_function(move |_, handle: Value| {
        let handle = slot.call::<i32>(handle)?;
        Ok(match entity(read.as_ref(), handle)? {
            Some(entity) => {
                let [lights, high_beams] = entity.flags.lights.map(i32::from);
                (1, Some(lights), Some(high_beams))
            }
            None => (0, None, None),
        })
    })?;
    let lights = vehicle_lights.clone();
    globals.raw_set(
        "GetVehicleLightsState",
        lua.create_function(move |_, handle: Value| {
            let (result, on, high): (i32, Option<i32>, Option<i32>) = lights.call(handle)?;
            let result = if result == 0 {
                Value::Boolean(false)
            } else {
                int(result)
            };
            Ok((result, on.unwrap_or_default(), high.unwrap_or_default()))
        })?,
    )?;
    let mut raw = vec![(i64::from(VEHICLE_LIGHTS), vehicle_lights)];
    raw.push((
        i64::from(ENTITIES_IN_RADIUS),
        register_radius_query(lua, globals, world)?,
    ));
    for &(hash, name, arguments, query) in VEHICLE_COLOURS {
        let read = world.clone();
        let slot = scalar_argument(lua, hash)?;
        let count = arguments.len() - 1;
        let read_colour = lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let colour = entity(read.as_ref(), handle)?.map(query);
            let mut values = MultiValue::new();
            values.push_back(int(i32::from(colour.is_some())));
            for index in 0..count {
                values.push_back(colour.map_or(Value::Nil, |values| int(values[index])));
            }
            Ok(values)
        })?;
        let named = read_colour.clone();
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let mut values = named.call::<MultiValue>(handle)?;
                values.pop_front();
                for value in values.iter_mut() {
                    if value.is_nil() {
                        *value = int(0);
                    }
                }
                Ok(values)
            })?,
        )?;
        raw.push((i64::from(hash), read_colour));
    }
    register_vehicle_light_queries(lua, globals, world.as_ref())?;
    for (name, hash, query) in [
        (
            "GetEntityType",
            0x0b1b_d08d,
            (|entity: ScriptEntity| i32::from(entity.kind)) as fn(ScriptEntity) -> i32,
        ),
        ("GetEntityOrphanMode", 0xd16e_a02f, |entity| {
            entity.orphan_mode as i32
        }),
        ("GetEntityRoutingBucket", 0xed4b_0486, |entity| {
            entity.bucket
        }),
        ("NetworkGetEntityOwner", 0x526f_ee31, |entity| {
            if entity.owner == 0 {
                -1
            } else {
                i32::from(entity.owner)
            }
        }),
        ("NetworkGetFirstEntityOwner", 0x1e54_6224, |entity| {
            entity.first_owner.map_or(-1, i32::from)
        }),
        ("GetEntityModel", 0xdafc_b3ec, |entity| entity.model as i32),
        ("GetEntityPopulationType", 0xfc30_ddff, |entity| {
            i32::from(entity.population)
        }),
        ("GetEntityHealth", 0x8e32_22b7, |entity| {
            entity.health.current
        }),
        ("GetEntityMaxHealth", 0xc7ae_6aa1, |entity| {
            entity.health.maximum
        }),
        ("GetPedRelationshipGroupHash", 0x354f_283c, |entity| {
            entity.flags.ped_relationship_group
        }),
        ("GetPedMaxHealth", 0xa45b_6c8d, |entity| {
            entity.health.maximum
        }),
        ("GetPedArmour", 0x2ce3_11a7, |entity| entity.health.armour),
        ("GetCurrentPedWeapon", 0xb023_7302, |entity| {
            entity.flags.current_weapon as i32
        }),
        ("GetSelectedPedWeapon", 0xd240_123e, |entity| {
            entity.flags.current_weapon as i32
        }),
        ("GetPedScriptTaskCommand", 0x084f_e084, |entity| {
            entity.ped_script_task().command
        }),
        ("GetPedScriptTaskStage", 0x44b0_e5e2, |entity| {
            i32::from(entity.ped_script_task().stage)
        }),
        ("GetPedCauseOfDeath", 0x6345_8c27, |entity| {
            entity.health.cause_of_death
        }),
        ("GetTrainCarriageIndex", 0x4b82_85cf, |entity| {
            entity
                .train
                .map_or(-1, |train| i32::from(train.carriage_index))
        }),
        ("GetTrainState", 0x81b5_0033, |entity| {
            entity.train.map_or(-1, |train| i32::from(train.state))
        }),
        ("GetTrainTrackIndex", 0x09aa_339d, |entity| {
            entity
                .train
                .map_or(-1, |train| i32::from(train.track_index))
        }),
        ("GetVehicleRadioStationIndex", 0x5703_7960, |entity| {
            i32::from(entity.flags.radio_station)
        }),
        ("GetVehicleDoorLockStatus", 0x0d72_cef2, |entity| {
            i32::from(entity.flags.doors.lock)
        }),
        ("GetVehicleDoorsLockedForPlayer", 0x1dc5_0247, |entity| {
            i32::from(entity.flags.doors.locked_for_all)
        }),
        ("GetVehicleLivery", 0xec82_a51d, |entity| {
            i32::from(entity.appearance.livery)
        }),
        ("GetVehicleRoofLivery", 0x0872_cf42, |entity| {
            i32::from(entity.appearance.roof_livery)
        }),
        ("GetVehicleWheelType", 0xda58_d7ae, |entity| {
            i32::from(entity.appearance.wheel)
        }),
        ("GetVehicleWindowTint", 0x13d5_3892, |entity| {
            match entity.appearance.tint {
                255 => -1,
                tint => i32::from(tint),
            }
        }),
        ("GetVehicleNumberPlateTextIndex", 0x4997_47b6, |entity| {
            entity.appearance.plate_index
        }),
        ("GetVehicleHornType", 0xdea4_9773, |entity| {
            entity.appearance.horn
        }),
        ("GetVehicleHeadlightsColour", 0xd714_7656, |_| 0),
        ("GetVehicleHomingLockonState", 0xfbde_9fd8, |entity| {
            i32::from(entity.flags.aircraft_lock_on.state)
        }),
        ("GetLandingGearState", 0xa6f0_2670, |entity| {
            i32::from(entity.flags.aircraft.landing_gear)
        }),
        ("GetHeliBodyHealth", 0xa886_495d, |entity| {
            if entity.net_type == 4 {
                entity.health.heli.body
            } else {
                1000
            }
        }),
        ("GetHeliGasTankHealth", 0xd4ec_7858, |entity| {
            if entity.net_type == 4 {
                entity.health.heli.gas_tank
            } else {
                1000
            }
        }),
        ("GetHeliEngineHealth", 0xa0fa_0354, |entity| {
            if entity.net_type == 4 {
                entity.health.heli.engine
            } else {
                1000
            }
        }),
        ("GetVehicleTotalRepairs", 0x9963_d5f9, |entity| {
            i32::from(entity.health.repairs)
        }),
        ("NetworkGetNetworkIdFromEntity", 0x9e35_dab6, |entity| {
            i32::from(entity.object_id)
        }),
    ] {
        let world = world.clone();
        let handle_slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = handle_slot.call::<i32>(handle)?;
                Ok(entity(world.as_ref(), handle)?.map_or(0, query))
            })?,
        )?;
    }

    for (name, hash, query) in [
        (
            "IsEntityVisible",
            0x120b_4ed5,
            (|entity: ScriptEntity| entity.flags.visible) as fn(ScriptEntity) -> bool,
        ),
        ("GetEntityCollisionDisabled", 0xe8c0_c629, |entity| {
            !entity.flags.uses_collision
        }),
        ("IsEntityPositionFrozen", 0xedbe_6add, |entity| {
            entity.flags.frozen
        }),
        ("GetIsVehicleEngineRunning", 0x7dc6_d022, |entity| {
            entity.flags.engine_running
        }),
        ("IsVehicleEngineStarting", 0xbb34_0d04, |entity| {
            entity.flags.engine_starting
        }),
        ("GetVehicleHandbrake", 0x483b_013c, |entity| {
            entity.flags.handbrake
        }),
        ("HasVehicleBeenOwnedByPlayer", 0xe4e8_3a5b, |entity| {
            entity.flags.owned_by_player
        }),
        ("IsPedAPlayer", 0x4047_94ca, |entity| entity.player),
        ("GetPedStealthMovement", 0x4032_1b83, |entity| {
            entity.flags.stealth_movement
        }),
        ("IsPedStrafing", 0xefee_d13c, |entity| entity.flags.strafing),
        ("IsPedUsingActionMode", 0x5ae7_eda2, |entity| {
            entity.flags.action_mode
        }),
        ("IsPedHandcuffed", 0x2586_5633, |entity| {
            entity.flags.handcuffed
        }),
        ("IsPedRagdoll", 0xc833_bbe1, |entity| entity.flags.ragdoll),
        ("GetTrainDirection", 0x8daf_79b6, |entity| {
            entity.train.is_some_and(|train| train.direction)
        }),
        ("IsTrainCaboose", 0xfa93_36e5, |entity| {
            entity.train.is_some_and(|train| train.is_caboose)
        }),
        ("DoesTrainStopAtStations", 0x77cc_80dc, |entity| {
            entity.train.is_some_and(|train| train.stop_at_stations)
        }),
        (
            "GetHeliDisableExplodeFromBodyDamage",
            0x82af_c0a3,
            |entity| entity.health.heli.disable_body_explosion,
        ),
        ("GetIsHeliEngineRunning", 0x3efe_38d1, |entity| {
            entity.net_type == 4 && !entity.flags.aircraft.engine_off
        }),
        ("IsHeliTailBoomBreakable", 0x23e4_6bd7, |entity| {
            entity.health.heli.boom_breakable
        }),
        ("IsHeliTailBoomBroken", 0x2c59_f987, |entity| {
            entity.health.heli.boom_broken
        }),
        ("IsFlashLightOn", 0x7687_6154, |entity| {
            entity.flags.flashlight
        }),
        ("DoesBoatSinkWhenWrecked", 0x43f1_5989, |entity| {
            entity
                .boat_condition()
                .is_none_or(|boat| boat.wrecked_action == 2)
        }),
        ("IsBoatAnchoredAndFrozen", 0xd5c3_9ee6, |entity| {
            entity.boat_condition().is_some_and(|boat| boat.anchored)
        }),
        ("IsBoatWrecked", 0x9049_db44, |entity| {
            entity
                .boat_condition()
                .is_some_and(|boat| !boat.sink_timer_or_resistance_active)
        }),
        ("IsVehicleSirenOn", 0x25eb_5873, |entity| {
            entity.flags.doors.siren
        }),
        ("HasVehicleBeenDamagedByBullets", 0xb8af_3137, |entity| {
            entity.flags.vehicle_damage.damaged_by_bullets
        }),
        ("GetIsVehiclePrimaryColourCustom", 0xd7ec_8760, |entity| {
            entity.appearance.primary_rgb.is_some()
        }),
        ("GetIsVehicleSecondaryColourCustom", 0x288a_d228, |entity| {
            entity.appearance.secondary_rgb.is_some()
        }),
    ] {
        let read = world.clone();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.call::<i32>(handle)?;
                let result = entity(read.as_ref(), handle)?.is_some_and(query);
                Ok(if result {
                    Value::Integer(1)
                } else {
                    Value::Boolean(false)
                })
            })?,
        )?;
    }

    for (name, hash, carriage) in [
        (
            "GetTrainBackwardCarriage",
            0x0456_e34a,
            (|entity: ScriptEntity| {
                let train = entity.train?;
                (!train.is_caboose).then_some(train.backward)
            }) as fn(ScriptEntity) -> Option<u16>,
        ),
        ("GetTrainCarriageEngine", 0x0950_70fa, |entity| {
            entity.train.map(|train| train.engine)
        }),
        ("GetTrainForwardCarriage", 0x24dc_88d9, |entity| {
            let train = entity.train?;
            (!train.is_engine).then_some(train.forward)
        }),
    ] {
        let world = world.clone();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.call::<i32>(handle)?;
                let linked = entity(world.as_ref(), handle)?
                    .and_then(carriage)
                    .and_then(|id| world.as_ref()?.entity_for_object(id));
                Ok(linked.map_or(0, |entity| entity.handle))
            })?,
        )?;
    }

    let read = world.clone();
    let slot = scalar_argument(lua, 0xafe9_2319)?;
    globals.raw_set(
        "GetVehiclePedIsIn",
        lua.create_function(move |_, (handle, last): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let last = slot.call::<i32>(last)? != 0;
            Ok(entity(read.as_ref(), handle)?
                .and_then(|ped| read.as_ref()?.ped_vehicle(ped, last))
                .unwrap_or_default())
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x57b7_8c17)?;
    globals.raw_set(
        "GetSeatPedIsUsing",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            Ok(entity(read.as_ref(), handle)?.map_or(0, |ped| ped.vehicle_seat().unwrap_or(-3)))
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x3b01_71ee)?;
    globals.raw_set(
        "IsPedInAnyVehicle",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            Ok(
                match entity(read.as_ref(), handle)?.and_then(ScriptEntity::vehicle_seat) {
                    Some(_) => Value::Integer(1),
                    None => Value::Boolean(false),
                },
            )
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x7da6_bc83)?;
    globals.raw_set(
        "IsPedInVehicle",
        lua.create_function(move |_, (handle, vehicle): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let vehicle = slot.call::<i32>(vehicle)?;
            let current = entity(read.as_ref(), handle)?
                .and_then(|ped| read.as_ref()?.ped_vehicle(ped, false));
            Ok(if current == Some(vehicle) {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    for (name, hash, last) in [
        ("GetPedInVehicleSeat", 0x388f_de9a, false),
        ("GetLastPedInVehicleSeat", 0xf7c6_792d, true),
    ] {
        let read = world.clone();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, (handle, seat): (Value, Value)| {
                let handle = slot.call::<i32>(handle)?;
                let seat = slot.call::<i32>(seat)?;
                let seat = seat.checked_add(2).and_then(|seat| u8::try_from(seat).ok());
                let occupant = entity(read.as_ref(), handle)?
                    .and_then(|vehicle| read.as_ref()?.seat_ped(vehicle, seat?, last));
                Ok(occupant.unwrap_or_default())
            })?,
        )?;
    }

    let read = world.clone();
    let slot = scalar_argument(lua, 0x6e35_c49c)?;
    globals.raw_set(
        "GetVehicleDoorStatus",
        lua.create_function(move |_, (handle, index): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let index = if index.is_nil() {
                -1
            } else {
                slot.call::<i32>(index)?
            };
            let position = entity(read.as_ref(), handle)?
                .filter(|entity| entity.flags.doors.open != 0)
                .and_then(|entity| entity.flags.doors.positions.get(index as usize).copied())
                .unwrap_or_default();
            Ok(i32::from(position))
        })?,
    )?;

    let registry = Rc::clone(resources);
    let slot = scalar_argument(lua, 0xb7f7_0784)?;
    globals.raw_set(
        "GetEntityScript",
        lua.create_function(move |lua, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let script = entity(registry.world.as_ref(), handle)?
                .and_then(|entity| entity.flags.script_hash)
                .and_then(|hash| registry.name_for_script_hash(hash));
            script
                .map(|name| lua.create_string(name.as_bytes()))
                .transpose()
        })?,
    )?;

    for (name, hash, query) in [
        (
            "GetEntityVelocity",
            0xc14c_9b6b,
            (|entity: ScriptEntity| entity.velocity) as fn(ScriptEntity) -> [f32; 3],
        ),
        ("GetEntityRotationVelocity", 0x9bf8_a73f, |entity| {
            entity.angular_velocity
        }),
        ("GetEntityRotation", 0x8ff4_5b04, |entity| entity.rotation),
    ] {
        let read = world.clone();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.call::<i32>(handle)?;
                let components = entity(read.as_ref(), handle)?.map_or([0.0; 3], query);
                Ok(Vector::xyz(components))
            })?,
        )?;
    }

    for (name, hash, query) in [
        (
            "GetEntitySpeed",
            0x9e1e_4798,
            (|entity: ScriptEntity| {
                let [x, y, z] = entity.velocity.map(f64::from);
                (x * x + y * y + z * z).sqrt() as f32
            }) as fn(ScriptEntity) -> f32,
        ),
        ("GetEntityHeading", 0x972c_c383, |entity| {
            heading(entity.rotation[2])
        }),
        ("GetPedDesiredHeading", 0xc182_f76e, |entity| {
            heading(entity.desired_heading)
        }),
        ("GetTrainCruiseSpeed", 0xa492_1ef5, |entity| {
            entity.train.map_or(0.0, |train| train.cruise_speed)
        }),
        ("GetVehicleEngineHealth", 0x8880_038a, |entity| {
            entity.health.engine as f32
        }),
        ("GetVehiclePetrolTankHealth", 0xe415_95ce, |entity| {
            entity.health.petrol_tank as f32
        }),
        ("GetHeliPitchControl", 0x1944_ac95, |entity| {
            entity.flags.aircraft.pitch
        }),
        ("GetHeliRollControl", 0x1294_8de9, |entity| {
            entity.flags.aircraft.roll
        }),
        ("GetHeliThrottleControl", 0x8e86_238d, |entity| {
            entity.flags.aircraft.throttle
        }),
        ("GetHeliYawControl", 0x8fdc_0768, |entity| {
            entity.flags.aircraft.yaw
        }),
        ("GetThrusterSideRcsThrottle", 0x1c93_9e87, |entity| {
            entity.flags.aircraft.side_rcs_throttle
        }),
        ("GetThrusterThrottle", 0x94e2_4c96, |entity| {
            entity.flags.aircraft.thruster_throttle
        }),
        ("GetVehicleFlightNozzlePosition", 0xad40_ad55, |entity| {
            entity.flags.aircraft.flight_nozzle_position
        }),
        ("GetHeliMainRotorHealth", 0xf01e_2aab, |entity| {
            entity.health.heli.main_rotor as f32
        }),
        ("GetHeliRearRotorHealth", 0x33ee_6e2b, |entity| {
            entity.health.heli.rear_rotor as f32
        }),
        (
            "GetHeliTailRotorHealth",
            0xa41b_c13d,
            deprecated_tail_rotor_health,
        ),
        ("GetHeliMainRotorDamageScale", 0x0c37_d668, |entity| {
            entity.health.heli.main_damage
        }),
        ("GetHeliRearRotorDamageScale", 0xc401_61e2, |entity| {
            entity.health.heli.rear_damage
        }),
        ("GetHeliTailRotorDamageScale", 0x2223_9130, |entity| {
            entity.health.heli.tail_damage
        }),
        ("GetVehicleBodyHealth", 0x2b2f_cc28, |entity| {
            entity.health.body as f32
        }),
        ("GetVehicleDirtLevel", 0xfd15_c065, |entity| {
            f32::from(entity.appearance.dirt)
        }),
        ("GetVehicleSteeringAngle", 0x1382_fcea, |entity| {
            entity.flags.steering_angle
        }),
    ] {
        let read = world.clone();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.call::<i32>(handle)?;
                Ok(entity(read.as_ref(), handle)?.map_or(0.0, query))
            })?,
        )?;
    }

    let read = world.clone();
    let slot = scalar_argument(lua, 0xe852_2d58)?;
    globals.raw_set(
        "GetVehicleNumberPlateText",
        lua.create_function(move |lua, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            entity(read.as_ref(), handle)?
                .map(|entity| lua.create_string(c_string(&entity.appearance.plate)))
                .transpose()
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0xfe15_89f9)?;
    globals.raw_set(
        "GetEntityAttachedTo",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let target = entity(read.as_ref(), handle)?
                .and_then(|entity| entity.flags.attachment_target)
                .and_then(|object| read.as_ref()?.entity_for_object(object));
            Ok(target.map_or(0, |entity| entity.handle))
        })?,
    )?;

    for (name, hash, only_dead) in [
        ("GetPedSourceOfDamage", 0x535d_b43f, false),
        ("GetPedSourceOfDeath", 0x84ad_f9eb, true),
    ] {
        let read = world.clone();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.call::<i32>(handle)?;
                let result = entity(read.as_ref(), handle)?
                    .filter(|entity| !only_dead || entity.health.current <= 0)
                    .and_then(|entity| {
                        read.as_ref()?
                            .entity_for_object(entity.health.damage_source)
                    });
                Ok(result.map_or(0, |entity| entity.handle))
            })?,
        )?;
    }

    let read = world.clone();
    let slot = scalar_argument(lua, 0xac4e_f23d)?;
    globals.raw_set(
        "IsVehicleWindowIntact",
        lua.create_function(move |_, (handle, index): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let index = slot.call::<i32>(index)?;
            let intact = entity(read.as_ref(), handle)?.is_some_and(|entity| {
                entity.kind == 2
                    && (0..8).contains(&index)
                    && entity.flags.vehicle_damage.broken_windows & (1 << index) == 0
            });
            Ok(if intact {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x7f45_63d3)?;
    globals.raw_set(
        "GetPedSpecificTaskType",
        lua.create_function(move |_, (handle, index): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let index = slot.call::<i32>(index)?;
            Ok(entity(read.as_ref(), handle)?
                .map_or(0, |entity| entity.ped_script_task().specific_type(index)))
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x48c8_0210)?;
    globals.raw_set(
        "IsVehicleTyreBurst",
        lua.create_function(
            move |_, (handle, index, completely): (Value, Value, Value)| {
                let handle = slot.call::<i32>(handle)?;
                let index = slot.call::<i32>(index)?;
                let completely = slot.call::<i32>(completely)? != 0;
                let expected = if completely { 2 } else { 1 };
                let burst = entity(read.as_ref(), handle)?.is_some_and(|entity| {
                    !entity.health.tyres_fine
                        && usize::try_from(index)
                            .ok()
                            .and_then(|index| entity.health.tyres.get(index))
                            .is_some_and(|&status| status == expected)
                });
                Ok(if burst {
                    Value::Integer(1)
                } else {
                    Value::Boolean(false)
                })
            },
        )?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x1647_f1cb)?;
    globals.raw_set(
        "GetEntityCoords",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let position = if handle == 0 {
                [0.0; 3]
            } else {
                read.as_ref()
                    .and_then(|world| world.entity_coordinates(handle))
                    .ok_or_else(|| {
                        Error::runtime(format!("Tried to access invalid entity: {handle}"))
                    })?
            };
            Ok(Vector::xyz(position))
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x23b2_a641)?;
    globals.raw_set(
        "GetNetTypeFromEntity",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call(handle)?;
            Ok(entity(read.as_ref(), handle)?.map_or(-1, |entity| i32::from(entity.net_type)))
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0xa273_060e)?;
    globals.raw_set(
        "GetVehicleType",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call(handle)?;
            Ok(
                match entity(read.as_ref(), handle)?.map(|entity| entity.net_type) {
                    Some(0) => Some("automobile"),
                    Some(1) => Some("bike"),
                    Some(2) => Some("boat"),
                    Some(4) => Some("heli"),
                    Some(9) => Some("plane"),
                    Some(10) => Some("submarine"),
                    Some(12) => Some("trailer"),
                    Some(13) => Some("train"),
                    _ => None,
                },
            )
        })?,
    )?;

    for (name, kind) in [
        ("GetAllPeds", 1),
        ("GetAllVehicles", 2),
        ("GetAllObjects", 3),
    ] {
        let world = world.clone();
        globals.raw_set(
            name,
            lua.create_function(move |lua, ()| {
                lua.create_sequence_from(
                    world
                        .as_ref()
                        .map_or_else(Vec::new, |world| world.entity_pool(kind)),
                )
            })?,
        )?;
    }

    let read = world.clone();
    let string = string_argument(lua)?;
    globals.raw_set(
        "GetGamePool",
        lua.create_function(move |lua, name: Value| {
            let name = string
                .call::<Option<LuaString>>(name)?
                .ok_or_else(|| invalid_argument(0x2b9d_4f50, 0))?;
            let kind = match c_string(&name.as_bytes()) {
                b"CPed" => 1,
                b"CVehicle" => 2,
                b"CObject" | b"CNetObject" => 3,
                _ => 0,
            };
            lua.create_sequence_from(
                read.as_ref()
                    .map_or_else(Vec::new, |world| world.entity_pool(kind)),
            )
        })?,
    )?;

    let read = world.clone();
    let handle_slot = scalar_argument(lua, 0x3ac9_0869)?;
    globals.raw_set(
        "DoesEntityExist",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.call::<i32>(handle)?;
            let exists = read
                .as_ref()
                .and_then(|world| world.entity_for_handle(handle))
                .is_some();
            Ok(if exists {
                Value::Integer(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x4a55_7117)?;
    globals.raw_set(
        "GetVehicleLockOnTarget",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let target = entity(read.as_ref(), handle)?
                .and_then(|entity| {
                    let target = entity.flags.aircraft_lock_on.target;
                    (target != 0).then_some(target)
                })
                .and_then(|target| read.as_ref()?.entity_for_object(target));
            Ok(target.map_or(0, |entity| entity.handle))
        })?,
    )?;

    let read = world.clone();
    let id_slot = scalar_argument(lua, 0x5b91_2c3f)?;
    globals.raw_set(
        "NetworkGetEntityFromNetworkId",
        lua.create_function(move |_, id: Value| {
            let id = id_slot.call::<i32>(id)?;
            Ok(u16::try_from(id)
                .ok()
                .and_then(|id| read.as_ref()?.entity_for_object(id))
                .map_or(0, |entity| entity.handle))
        })?,
    )?;

    for (name, query) in [
        (
            "GetPlayerPed",
            ScriptWorld::player_ped as fn(&ScriptWorld, u16) -> Option<i32>,
        ),
        ("GetPlayerRoutingBucket", ScriptWorld::player_bucket),
    ] {
        let read = world.clone();
        let stringify = string_argument(lua)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, id: Value| {
                let text = stringify.call::<Option<LuaString>>(id)?;
                Ok(text
                    .as_ref()
                    .and_then(|text| player_id(&text.as_bytes()))
                    .and_then(|id| query(read.as_ref()?, id))
                    .unwrap_or_default())
            })?,
        )?;
    }

    let write = world.clone();
    let bus = Rc::clone(events);
    let stringify = string_argument(lua)?;
    let bucket_slot = scalar_argument(lua, 0x6504_eb38)?;
    globals.raw_set(
        "SetPlayerRoutingBucket",
        lua.create_function(move |_, (id, bucket): (Value, Value)| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            let bucket = bucket_slot.call::<i32>(bucket)?;
            if let Some(text) = text
                && let Some(id) = player_id(&text.as_bytes())
                && let Some(world) = &write
                && bucket >= 0
                && let Some(previous) = world.set_player_bucket(id, bucket)
            {
                bus.trigger_args(
                    b"onPlayerBucketChange",
                    [Value::String(text), int(bucket), int(previous)],
                )?;
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let bus = Rc::clone(events);
    let value_slot = scalar_argument(lua, 0x635e_5289)?;
    globals.raw_set(
        "SetEntityRoutingBucket",
        lua.create_function(move |_, (handle, bucket): (Value, Value)| {
            let handle = value_slot.call::<i32>(handle)?;
            let bucket = value_slot.call::<i32>(bucket)?;
            let found = entity(write.as_ref(), handle)?;
            if let (Some(world), Some(found)) = (&write, found) {
                if bucket >= 0 {
                    world.set_entity_bucket(handle, bucket);
                }
                bus.trigger_args(
                    b"onEntityBucketChange",
                    [int(handle), int(bucket), int(found.bucket)],
                )?;
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let radius_slot = scalar_argument(lua, 0x8a2f_bad4)?;
    let player_radius =
        lua.create_function(move |_, (id, radius): (Option<LuaString>, Value)| {
            let radius = f32::from_bits(radius_slot.call::<i32>(radius)? as u32);
            let Some(id) = id.and_then(|text| player_id(&text.as_bytes())) else {
                return Ok(0);
            };
            Ok(i32::from(write.as_ref().is_some_and(|world| {
                world.set_player_culling_radius(id, radius)
            })))
        })?;
    raw.push((0x8a2f_bad4, player_radius.clone()));
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "SetPlayerCullingRadius",
        lua.create_function(move |_, (id, radius): (Value, Value)| {
            let text = stringify.call::<Option<LuaString>>(id)?;
            player_radius.call::<()>((text, radius))
        })?,
    )?;

    let write = world.clone();
    let value_slot = scalar_argument(lua, 0xd3a1_83a3)?;
    let entity_radius = lua.create_function(move |_, (handle, radius): (Value, Value)| {
        let handle = value_slot.call::<i32>(handle)?;
        let radius = f32::from_bits(value_slot.call::<i32>(radius)? as u32);
        if let Some(world) = &write
            && entity(Some(world), handle)?.is_some()
        {
            world.set_entity_culling_radius(handle, radius);
            return Ok(1);
        }
        Ok(0)
    })?;
    raw.push((0xd3a1_83a3, entity_radius.clone()));
    globals.raw_set(
        "SetEntityDistanceCullingRadius",
        lua.create_function(move |_, args: (Value, Value)| entity_radius.call::<()>(args))?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x9f7f_8d36)?;
    let override_control_filter =
        lua.create_function(move |_, (handle, ignore): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let ignore = slot.call::<i32>(ignore)? as u8 != 0;
            let Some(world) = &write else { return Ok(0) };
            if handle == 0 {
                return Ok(0);
            }
            if !world.set_control_filter_override(handle, ignore) {
                return Err(Error::runtime(format!(
                    "native 000000009f7f8d36: Tried to access invalid entity: {handle}"
                )));
            }
            Ok(1)
        })?;
    let write = override_control_filter.clone();
    globals.raw_set(
        "SetEntityIgnoreRequestControlFilter",
        lua.create_function(move |_, (handle, ignore): (Value, Value)| {
            Ok(if write.call::<i32>((handle, ignore))? == 0 {
                Value::Boolean(false)
            } else {
                Value::Integer(0x7fed_cafe)
            })
        })?,
    )?;
    raw.push((0x9f7f_8d36, override_control_filter));

    let write = world.clone();
    let bucket_slot = scalar_argument(lua, 0xce51_ac2c)?;
    globals.raw_set(
        "SetRoutingBucketPopulationEnabled",
        lua.create_function(move |_, (bucket, enabled): (Value, Value)| {
            let bucket = bucket_slot.call::<i32>(bucket)?;
            let enabled = bucket_slot.call::<i32>(enabled)? != 0;
            if let Some(world) = &write
                && bucket >= 0
            {
                world.set_population(bucket, enabled);
            }
            Ok(())
        })?,
    )?;
    let write = world.clone();
    let bucket_slot = scalar_argument(lua, 0xa0f2_201f)?;
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "SetRoutingBucketEntityLockdownMode",
        lua.create_function(move |_, (bucket, mode): (Value, Value)| {
            let bucket = bucket_slot.call::<i32>(bucket)?;
            let mode = stringify
                .call::<Option<LuaString>>(mode)?
                .ok_or_else(|| invalid_argument(0xa0f2_201f, 1))?;
            if let Some(world) = &write {
                world.set_lockdown(bucket, c_string(&mode.as_bytes()));
            }
            Ok(())
        })?,
    )?;
    let read = world.clone();
    let slot = scalar_argument(lua, 0x9c9a_3be0)?;
    globals.raw_set(
        "HasEntityBeenMarkedAsNoLongerNeeded",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            let marked = match (read.as_ref(), handle) {
                (Some(world), handle) if handle != 0 => world
                    .entity_marked_as_no_longer_needed(handle)
                    .ok_or_else(|| {
                        Error::runtime(format!("Tried to access invalid entity: {handle}"))
                    })?,
                _ => false,
            };
            Ok(if marked {
                int(1)
            } else {
                Value::Boolean(false)
            })
        })?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x523b_a3da)?;
    globals.raw_set(
        "DeleteTrain",
        lua.create_function(move |_, handle: Value| {
            let handle = slot.call::<i32>(handle)?;
            if entity(write.as_ref(), handle)?.is_some()
                && let Some(world) = &write
            {
                world.delete_train(handle);
            }
            Ok(Value::Boolean(false))
        })?,
    )?;
    let write = world.clone();
    let handle_slot = scalar_argument(lua, 0xfaa3_d236)?;
    globals.raw_set(
        "DeleteEntity",
        lua.create_function(move |_, handle: Value| {
            let handle = handle_slot.call::<i32>(handle)?;
            if entity(write.as_ref(), handle)?.is_some()
                && let Some(world) = &write
            {
                world.request_entity_deletion(handle);
            }
            Ok(())
        })?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x489e_9162)?;
    globals.raw_set(
        "SetEntityOrphanMode",
        lua.create_function(move |_, (handle, mode): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let mode = slot.call::<i32>(mode)?;
            if handle != 0 && let Some(world) = &write {
                entity(Some(world), handle)?;
                let policy = OrphanMode::from_raw(mode).ok_or_else(|| {
                    Error::runtime(format!(
                        "Tried to set entities ({handle}) orphan mode to an invalid orphan mode: {mode}"
                    ))
                })?;
                world.set_entity_orphan_mode(handle, policy);
            }
            Ok(())
        })?,
    )?;

    let read = world.clone();
    let slot = scalar_argument(lua, 0x91b3_8fb6)?;
    let read_remote_scene_permission = lua.create_function(move |_, handle: Value| {
        let handle = slot.call::<i32>(handle)?;
        Ok(entity(read.as_ref(), handle)?.map_or(0, |entity| entity.remote_scene_permission))
    })?;
    let read = read_remote_scene_permission.clone();
    globals.raw_set(
        "GetEntityRemoteSyncedScenesAllowed",
        lua.create_function(move |_, handle: Value| {
            let permission = read.call::<u8>(handle)?;
            Ok(if permission == 0 {
                Value::Boolean(false)
            } else {
                Value::Integer(i64::from(permission))
            })
        })?,
    )?;
    raw.push((0x91b3_8fb6, read_remote_scene_permission));

    let write = world.clone();
    let slot = scalar_argument(lua, 0xd3fc_9d88)?;
    let write_remote_scene_permission =
        lua.create_function(move |_, (handle, allow): (Value, Value)| {
            let handle = slot.call::<i32>(handle)?;
            let permission = slot.call::<i32>(allow)? as u8;
            let Some(world) = &write else { return Ok(0) };
            if handle == 0 {
                return Ok(0);
            }
            if !world.set_remote_scene_permission(handle, permission) {
                return Err(Error::runtime(format!(
                    "Tried to access invalid entity: {handle}"
                )));
            }
            Ok(1)
        })?;
    let write = write_remote_scene_permission.clone();
    globals.raw_set(
        "SetEntityRemoteSyncedScenesAllowed",
        lua.create_function(move |_, (handle, allow): (Value, Value)| {
            Ok(if write.call::<i32>((handle, allow))? == 0 {
                Value::Boolean(false)
            } else {
                Value::Integer(0x7fed_cafe)
            })
        })?,
    )?;
    raw.push((0xd3fc_9d88, write_remote_scene_permission));

    let resource = rage_hash(resource.bytes().map(|byte| byte.to_ascii_lowercase()));
    let write = world.clone();
    let model_slot = scalar_argument(lua, 0x6ae5_1d4b)?;
    let stringify = string_argument(lua)?;
    globals.raw_set(
        "CreateVehicleServerSetter",
        lua.create_function(
            move |_,
                  (model, kind, x, y, z, heading): (
                Value,
                Value,
                Option<f32>,
                Option<f32>,
                Option<f32>,
                Option<f32>,
            )| {
                let model = model_hash(&model_slot, model)?;
                let kind = stringify.call::<Option<LuaString>>(kind)?.ok_or_else(|| {
                    Error::runtime("native 000000006ae51d4b: Argument at index 1 was null.")
                })?;
                let kind_bytes = kind.as_bytes();
                let kind = c_string(&kind_bytes);
                let kind = match kind {
                    b"automobile" => SpawnKind::Automobile,
                    b"bike" => SpawnKind::Bike,
                    b"boat" => SpawnKind::Boat,
                    b"heli" => SpawnKind::Helicopter,
                    b"plane" => SpawnKind::Plane,
                    b"submarine" => SpawnKind::Submarine,
                    b"trailer" => SpawnKind::Trailer,
                    b"train" => SpawnKind::Train,
                    other => {
                        let name = String::from_utf8_lossy(other);
                        return Err(Error::runtime(format!(
                            "CREATE_VEHICLE_SERVER_SETTER: Invalid entity type {name}"
                        )));
                    }
                };
                let transform = [
                    x.unwrap_or_default(),
                    y.unwrap_or_default(),
                    z.unwrap_or_default(),
                    heading.unwrap_or_default(),
                ];
                Ok(write
                    .as_ref()
                    .and_then(|world| world.spawn(model, kind, transform, resource))
                    .unwrap_or(0))
            },
        )?,
    )?;

    let write = world.clone();
    let slot = scalar_argument(lua, 0x5804_0420)?;
    globals.raw_set(
        "CreateObjectNoOffset",
        lua.create_function(
            move |_,
                  (model, x, y, z, _, _, dynamic): (
                Value,
                Option<f32>,
                Option<f32>,
                Option<f32>,
                Value,
                Value,
                Value,
            )| {
                let model = model_hash(&slot, model)?;
                let transform = [
                    x.unwrap_or_default(),
                    y.unwrap_or_default(),
                    z.unwrap_or_default(),
                    0.0,
                ];
                let dynamic = slot.call::<i32>(dynamic)? != 0;
                let kind = SpawnKind::Object { dynamic };
                Ok(write
                    .as_ref()
                    .and_then(|world| world.spawn(model, kind, transform, resource))
                    .unwrap_or(0))
            },
        )?,
    )?;
    super::entity_rpc::register(lua, globals, world, resource, send.as_ref(), &mut raw)?;
    super::blips::register(lua, globals, world, resource, send.as_ref(), &mut raw)?;
    super::entity_creation::register(lua, globals, world, resource, send.as_ref(), &mut raw)?;

    let world = world.clone();
    let slot = scalar_argument(lua, 0xdd75_460a)?;
    globals.raw_set(
        "CreateVehicle",
        lua.create_function(
            move |_,
                  (model, x, y, z, heading, networked, mission): (
                Value,
                f32,
                f32,
                f32,
                f32,
                Value,
                Value,
            )| {
                let (Some(world), Some(send)) = (&world, &send) else {
                    return Ok(0);
                };
                let transform = [x, y, z, heading];
                if !transform.iter().all(|coordinate| coordinate.is_finite()) {
                    return Ok(0);
                }
                let model = model_hash(&slot, model)?;
                let networked = slot.call::<i32>(networked)? != 0;
                let mission = slot.call::<i32>(mission)? != 0;
                let Some((token, handle, target)) = world.reserve_vehicle([x, y]) else {
                    return Ok(0);
                };
                if send
                    .try_send(ServerEvent::CreateEntity(
                        crate::server::EntityCreationRpc {
                            target: Some(target),
                            resource,
                            token,
                            model,
                            operation: crate::server::EntityCreation::Vehicle {
                                transform,
                                flags: [networked, mission],
                            },
                        },
                    ))
                    .is_err()
                {
                    world.release_creation(token);
                    return Ok(0);
                }
                Ok(handle)
            },
        )?,
    )?;
    Ok(raw)
}

type RadiusArguments = (Value, Value, Value, Value, Value, Value);

fn register_radius_query(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<Function> {
    let slot = scalar_argument(lua, ENTITIES_IN_RADIUS)?;
    let named_slot = slot.clone();
    let read = world.clone();
    globals.raw_set(
        "GetEntitiesInRadius",
        lua.create_function(
            move |lua,
                  (x, y, z, radius, kind, sort, models): (
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
                Value,
            )| {
                let models = radius_models_from_table(models)?;
                let handles = radius_query(
                    read.as_ref(),
                    &named_slot,
                    (x, y, z, radius, kind, sort),
                    &models,
                )?;
                lua.create_sequence_from(handles)
            },
        )?,
    )?;

    let read = world.clone();
    lua.create_function(
        move |lua,
              (x, y, z, radius, kind, sort, bytes, length): (
            Value,
            Value,
            Value,
            Value,
            Value,
            Value,
            Option<LuaString>,
            Value,
        )| {
            let length = slot.call::<i32>(length)? as u32 as usize;
            let models = bytes.as_ref().and_then(|bytes| {
                let bytes = bytes.as_bytes();
                let data = bytes.get(..length)?;
                let size = match data {
                    [tag @ 0x90..=0x9f, ..] => (tag & 0x0f) as usize,
                    [0xdc, hi, lo, ..] => u16::from_be_bytes([*hi, *lo]) as usize,
                    [0xdd, a, b, c, d, ..] => u32::from_be_bytes([*a, *b, *c, *d]) as usize,
                    _ => return None,
                };
                if size >= data.len() {
                    return None;
                }
                rmp_serde::from_slice::<Vec<i32>>(data).ok()
            });
            let models = models.unwrap_or_default().into_iter().collect();
            let handles =
                radius_query(read.as_ref(), &slot, (x, y, z, radius, kind, sort), &models)?;
            lua.create_sequence_from(handles)
        },
    )
}

fn radius_models_from_table(value: Value) -> mlua::Result<BTreeSet<i32>> {
    let Value::Table(models) = value else {
        return Ok(BTreeSet::new());
    };
    let length = models.raw_len();
    let mut hashes = BTreeSet::new();
    let mut count = 0;
    for pair in models.pairs::<Value, Value>() {
        let (Value::Integer(index), Value::Integer(model)) = pair? else {
            return Ok(BTreeSet::new());
        };
        let Ok(model) = i32::try_from(model) else {
            return Ok(BTreeSet::new());
        };
        if !(1..=length).contains(&(index as usize)) {
            return Ok(BTreeSet::new());
        }
        hashes.insert(model);
        count += 1;
    }
    Ok(if count == length {
        hashes
    } else {
        BTreeSet::new()
    })
}

fn radius_query(
    world: Option<&ScriptWorld>,
    convert: &Function,
    (x, y, z, radius, kind, sort): RadiusArguments,
    models: &BTreeSet<i32>,
) -> mlua::Result<Vec<i32>> {
    let float = |value| {
        convert
            .call::<i32>(value)
            .map(|bits| f32::from_bits(bits as u32))
    };
    let origin = [float(x)?, float(y)?, float(z)?];
    let radius = float(radius)?;
    let kind = convert.call::<i32>(kind)?;
    let sort = convert.call::<i32>(sort)? as u8 != 0;
    Ok(world.map_or_else(Vec::new, |world| {
        world.entities_in_radius(origin, radius, kind, sort, models)
    }))
}

fn model_hash(slot: &mlua::Function, model: Value) -> mlua::Result<u32> {
    Ok(match model {
        Value::String(name) => rage_hash(
            name.as_bytes()
                .iter()
                .copied()
                .map(|byte| byte.to_ascii_lowercase()),
        ),
        other => slot.call::<i32>(other)? as u32,
    })
}

fn register_vehicle_light_queries(
    lua: &Lua,
    globals: &Table,
    world: Option<&ScriptWorld>,
) -> mlua::Result<()> {
    for (name, hash, query) in [
        (
            "GetVehicleNeonEnabled",
            VEHICLE_NEON,
            (|_, _| false) as fn(ScriptEntity, i32) -> bool,
        ),
        ("IsVehicleExtraTurnedOn", VEHICLE_EXTRA, |vehicle, index| {
            let bit = 1u32.wrapping_shl(index.wrapping_add(1) as u32);
            vehicle.kind == 2 && u32::from(vehicle.appearance.disabled_extras) & bit == 0
        }),
    ] {
        let read = world.cloned();
        let slot = scalar_argument(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, (handle, index): (Value, Value)| {
                let handle = slot.call::<i32>(handle)?;
                let index = slot.call::<i32>(index)?;
                let enabled =
                    entity(read.as_ref(), handle)?.is_some_and(|entity| query(entity, index));
                Ok(if enabled {
                    int(1)
                } else {
                    Value::Boolean(false)
                })
            })?,
        )?;
    }
    Ok(())
}

fn deprecated_tail_rotor_health(entity: ScriptEntity) -> f32 {
    static WARNING: Once = Once::new();
    WARNING.call_once(|| {
        eprintln!("Warning: [natives] GET_HELI_TAIL_ROTOR_HEALTH is deprecated because there is no tail motor. Use GET_HELI_REAR_ROTOR_HEALTH instead.");
    });
    entity.health.heli.rear_rotor as f32
}

fn int(value: i32) -> Value {
    Value::Integer(i64::from(value))
}

fn heading(value: f32) -> f32 {
    if value < 0.0 { value + 360.0 } else { value }
}
