use std::sync::Once;

use mlua::{Lua, Table, Value};

use super::super::arguments::ScalarArgument;
use super::super::vectors::Vector;
use super::entity;
use crate::server::{ScriptEntity, ScriptWorld};

pub(super) fn register_integers(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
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
        let handle_slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = handle_slot.word(handle)?;
                Ok(entity(world.as_ref(), handle, &handle_slot)?.map_or(0, query))
            })?,
        )?;
    }
    Ok(())
}

pub(super) fn register_flags(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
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
        ("IsPedOnMount", 0x4310_3006, |entity| {
            entity.mount_seat().is_some()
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
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.word(handle)?;
                let result = entity(read.as_ref(), handle, &slot)?.is_some_and(query);
                Ok(if result {
                    Value::Integer(1)
                } else {
                    Value::Boolean(false)
                })
            })?,
        )?;
    }
    Ok(())
}

pub(super) fn register_vectors_and_floats(
    lua: &Lua,
    globals: &Table,
    world: &Option<ScriptWorld>,
) -> mlua::Result<()> {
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
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.word(handle)?;
                let components = entity(read.as_ref(), handle, &slot)?.map_or([0.0; 3], query);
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
        let slot = ScalarArgument::new(lua, hash)?;
        globals.raw_set(
            name,
            lua.create_function(move |_, handle: Value| {
                let handle = slot.word(handle)?;
                Ok(entity(read.as_ref(), handle, &slot)?.map_or(0.0, query))
            })?,
        )?;
    }
    Ok(())
}

fn deprecated_tail_rotor_health(entity: ScriptEntity) -> f32 {
    static WARNING: Once = Once::new();
    WARNING.call_once(|| {
        crate::console::error!("Warning: [natives] GET_HELI_TAIL_ROTOR_HEALTH is deprecated because there is no tail motor. Use GET_HELI_REAR_ROTOR_HEALTH instead.");
    });
    entity.health.heli.rear_rotor as f32
}

fn heading(value: f32) -> f32 {
    if value < 0.0 { value + 360.0 } else { value }
}
