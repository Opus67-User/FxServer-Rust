use std::{sync::Arc, time::Instant};

use tokio::sync::mpsc;

use super::event_limits::{Bucket, Limit};
use crate::config::{SharedStartupState, StartupState};

use super::{PlayerSnapshot, ScriptEntity, Sessions, onesync::Hit};

pub(crate) const MAX_EVENT_NAME: usize = 1024;
pub(crate) const MAX_EVENT_PAYLOAD: usize = 384 * 1024;
pub(crate) const MAX_LATENT_EVENT_PAYLOAD: usize = 8 * 1024 * 1024;
pub(crate) const MAX_SENT_EVENT_PAYLOAD: usize =
    rusty_enet::consts::HOST_DEFAULT_MAXIMUM_PACKET_SIZE as usize - 4096;

pub(crate) struct ClientEvent {
    pub(crate) source: u16,
    pub(crate) name: Vec<u8>,
    pub(crate) payload: Vec<u8>,
}

pub(crate) enum IncomingEvent {
    Resource(ClientEvent),
    NucleusConnected(String),
    ServerNotices(Vec<u8>),
    Connecting(ConnectionRequest),
    CardSubmission {
        source: u32,
        data: String,
    },
    PlayerJoining {
        source: u16,
        previous: u32,
    },
    PlayerDropped(PlayerDrop),
    Game {
        name: &'static [u8],
        arguments: Vec<u8>,
        relay: GameEventRelay,
    },
    ShotThroughWall {
        shooter: PlayerSnapshot,
        arguments: Vec<u8>,
    },
}

pub(crate) struct PlayerDrop {
    sessions: Sessions,
    player: PlayerSnapshot,
    pub(crate) ped: Option<Arc<ScriptEntity>>,
    pub(crate) reason: String,
    pub(crate) resource: &'static str,
    pub(crate) code: u32,
}

impl PlayerDrop {
    pub(super) fn new(
        sessions: Sessions,
        player: PlayerSnapshot,
        ped: Option<Arc<ScriptEntity>>,
        reason: String,
        resource: &'static str,
        code: u32,
    ) -> Self {
        Self {
            sessions,
            player,
            ped,
            reason,
            resource,
            code,
        }
    }

    pub(crate) fn source(&self) -> Option<u16> {
        self.player.id()
    }

    pub(crate) fn net_id(&self) -> u16 {
        self.player.net_id()
    }
}

impl Drop for PlayerDrop {
    fn drop(&mut self) {
        self.sessions.disconnect_snapshot(&self.player);
    }
}

pub(crate) struct ConnectionRequest {
    pub(crate) source: u32,
    pub(crate) name: String,
    pub(crate) notices: mpsc::Sender<ConnectionNotice>,
    pub(crate) finish: mpsc::OwnedPermit<ConnectionNotice>,
}

pub(crate) enum ConnectionNotice {
    Frame(serde_json::Value),
    Finished(Result<serde_json::Map<String, serde_json::Value>, String>),
}

pub(crate) struct GameEventRelay {
    pub(crate) source: PlayerSnapshot,
    pub(super) targets: Vec<PlayerSnapshot>,
    pub(super) hits: Vec<(PlayerSnapshot, Hit)>,
    pub(super) takeovers: Vec<(PlayerSnapshot, u16)>,
    pub(super) name: &'static str,
    pub(super) event: Vec<u8>,
}

pub(crate) struct ResourceChange {
    pub(crate) name: String,
    pub(crate) started: bool,
}

pub(crate) enum ServerEvent {
    RelayGame(GameEventRelay),
    Resource {
        target: Option<u16>,
        name: Vec<u8>,
        payload: Vec<u8>,
    },
    Latent {
        target: Option<u16>,
        name: Vec<u8>,
        payload: Vec<u8>,
        bps: i32,
    },
    EntityRpc(EntityRpc),
    PlayerRpc {
        target: PlayerSnapshot,
        resource: u32,
        operation: PlayerRpcOperation,
    },
    Blip(BlipRpc),
    CreateEntity(EntityCreationRpc),
    Disconnect(u16),
}

pub(crate) enum PlayerRpcOperation {
    Control(u8, i32),
    Invincible(u8),
    Model(i32),
    WantedLevel(i32, u8),
    ClearWantedLevel,
}

impl PlayerRpcOperation {
    pub(super) fn encode(self, resource: u32, target: u16) -> Vec<u8> {
        let hash: u64 = match self {
            Self::Control(..) => 0x8d32_347d_6d4c_40a2,
            Self::Invincible(_) => 0x2395_28ea_cdc3_e7de,
            Self::Model(_) => 0x00a1_cadd_0010_8836,
            Self::WantedLevel(..) => 0x39ff_19c6_4ef7_da5b,
            Self::ClearWantedLevel => 0xb302_5405_9788_5499,
        };
        let mut data = Vec::with_capacity(19);
        data.extend(hash.to_le_bytes());
        data.extend(resource.to_le_bytes());
        data.extend(target.to_le_bytes());
        match self {
            Self::Control(enabled, flags) => {
                data.push(enabled);
                data.extend(flags.to_le_bytes());
            }
            Self::Invincible(enabled) => data.push(enabled),
            Self::Model(model) => data.extend(model.to_le_bytes()),
            Self::WantedLevel(level, delayed) => {
                data.extend(level.to_le_bytes());
                data.push(delayed);
            }
            Self::ClearWantedLevel => {}
        }
        data
    }
}

pub(crate) struct EntityCreationRpc {
    pub(crate) target: Option<u16>,
    pub(crate) resource: u32,
    pub(crate) token: u32,
    pub(crate) model: u32,
    pub(crate) operation: EntityCreation,
}

pub(crate) enum EntityCreation {
    Vehicle {
        transform: [f32; 4],
        flags: [bool; 2],
    },
    Object {
        position: [i32; 3],
        flags: [bool; 3],
    },
    PedInsideVehicle {
        vehicle: u32,
        ped_type: i32,
        seat: i32,
        flags: [bool; 2],
    },
}

impl EntityCreationRpc {
    pub(super) fn encode(&self) -> Vec<u8> {
        let hash: u64 = match self.operation {
            EntityCreation::Vehicle { .. } => 0xaf35_d0d2_5830_51b0,
            EntityCreation::Object { .. } => 0x509d_5878_eb39_e842,
            EntityCreation::PedInsideVehicle { .. } => 0x7dd9_5987_4c1f_d534,
        };
        let mut data = Vec::with_capacity(38);
        data.extend(hash.to_le_bytes());
        data.extend(self.resource.to_le_bytes());
        data.extend(self.token.to_le_bytes());
        match self.operation {
            EntityCreation::Vehicle { transform, flags } => {
                data.extend(self.model.to_le_bytes());
                data.extend(transform.into_iter().flat_map(f32::to_le_bytes));
                data.extend(flags.map(u8::from));
            }
            EntityCreation::Object { position, flags } => {
                data.extend(self.model.to_le_bytes());
                data.extend(position.into_iter().flat_map(i32::to_le_bytes));
                data.extend(flags.map(u8::from));
            }
            EntityCreation::PedInsideVehicle {
                vehicle,
                ped_type,
                seat,
                flags,
            } => {
                data.extend(vehicle.to_le_bytes());
                data.extend(ped_type.to_le_bytes());
                data.extend(self.model.to_le_bytes());
                data.extend(seat.to_le_bytes());
                data.extend(flags.map(u8::from));
            }
        }
        data
    }
}

pub(crate) const BLIP_HANDLE_BASE: u32 = 0x100_0000;
pub(crate) const MAX_BLIP_ENTRIES: usize = 8192;
pub(crate) const MAX_BLIP_TOKEN: u32 = 0xff_ffff;

pub(crate) struct BlipRpc {
    pub(crate) resource: u32,
    pub(crate) token: u32,
    pub(crate) operation: BlipOperation,
}

pub(crate) enum BlipOperation {
    Area([i32; 5]),
    Coordinate([i32; 3]),
    Entity { context: u32, handle: i32 },
    Radius([i32; 4]),
    Sprite(i32),
    Remove,
}

impl BlipRpc {
    pub(super) fn encode(&self) -> Vec<u8> {
        let hash: u64 = match self.operation {
            BlipOperation::Area(_) => 0xce5d_0e5e_315d_b238,
            BlipOperation::Coordinate(_) => 0x5a03_9bb0_bca6_04b6,
            BlipOperation::Entity { .. } => 0x5cde_92c7_02a8_fce7,
            BlipOperation::Radius(_) => 0x4681_8d79_b1f7_499a,
            BlipOperation::Sprite(_) => 0xdf73_5600_a469_6daf,
            BlipOperation::Remove => 0x86a6_5257_0e5f_25dd,
        };
        let mut data = Vec::with_capacity(36);
        data.extend(hash.to_le_bytes());
        data.extend(self.resource.to_le_bytes());
        data.extend(self.token.to_le_bytes());
        let words: &[i32] = match &self.operation {
            BlipOperation::Area(values) => values,
            BlipOperation::Coordinate(values) => values,
            BlipOperation::Radius(values) => values,
            BlipOperation::Sprite(value) => std::slice::from_ref(value),
            BlipOperation::Entity { context, .. } => {
                data.extend(context.to_le_bytes());
                &[]
            }
            BlipOperation::Remove => &[],
        };
        data.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        data
    }
}

pub(crate) struct EntityRpc {
    pub(crate) handle: i32,
    pub(crate) resource: u32,
    pub(crate) operation: EntityRpcOperation,
}

pub(crate) enum EntityRpcOperation {
    Coordinates([f32; 3], [bool; 4]),
    Heading(f32),
    Rotation([f32; 3], i32, bool),
    Velocity([f32; 3]),
    Freeze(bool),
    ApplyForce {
        force_type: i32,
        force: [f32; 3],
        offset: [f32; 3],
        component: i32,
        flags: [u8; 5],
    },
    Ragdoll([i32; 3], [u8; 3]),
    RagdollWithFall {
        times_and_type: [i32; 3],
        direction: [f32; 3],
        ground_height: f32,
        first_grab: [f32; 3],
        second_grab: [f32; 3],
    },
    PedDecoration([i32; 2]),
    PedHairTint([i32; 2]),
    ClearPedProp(i32),
    PedComponentVariation([i32; 4]),
    PedDefaultComponentVariation,
    PedEyeColor(i32),
    PedFaceFeature(i32, f32),
    PedHeadBlendData {
        shapes: [i32; 3],
        skins: [i32; 3],
        mixes: [f32; 3],
        is_parent: bool,
    },
    PedHeadOverlay([i32; 2], f32),
    PedHeadOverlayColor([i32; 4]),
    PedPropIndex([i32; 3], bool),
    PedRandomComponentVariation(i32),
    PedRandomProps,
    GiveWeaponComponent([i32; 2]),
    GiveWeapon([i32; 2], [u8; 2]),
    RemoveAllWeapons(u8),
    RemoveWeaponComponent([i32; 2]),
    RemoveWeapon(i32),
    SetCurrentWeapon(i32, u8),
    SetAmmo([i32; 2]),
    ClearPedTasks,
    ClearPedTasksImmediately,
    ClearPedSecondaryTask,
    PedArmour(i32),
    PedCanRagdoll(u8),
    PedConfigFlag(i32, u8),
    PedResetFlag(i32, u8),
    PedIntoVehicle(u32, i32),
    WarpPedIntoVehicle(u32, i32),
    EnterVehicle(u32, i32, i32, f32, i32, i32),
    LeaveAnyVehicle([i32; 2]),
    LeaveVehicle(u32, i32),
    EveryoneLeaveVehicle,
    GoStraightToCoord {
        position: [f32; 3],
        speed: f32,
        timeout: i32,
        heading: f32,
        slide_distance: f32,
    },
    GoToCoordAnyMeans {
        position: [f32; 3],
        move_blend_ratio: f32,
        vehicle: u32,
        long_range_pathing: u8,
        driving_flags: i32,
        max_shooting_range: f32,
    },
    GoToEntity {
        target: u32,
        duration: i32,
        movement: [f32; 3],
        extra: i32,
    },
    HandsUp {
        duration: i32,
        facing_ped: u32,
        turn_timeout: i32,
        extra: u8,
    },
    CombatPed(u32, [i32; 2]),
    DriveBy {
        target_ped: u32,
        target_vehicle: u32,
        position: [f32; 3],
        distance: f32,
        accuracy: i32,
        extra: u8,
        pattern: u32,
    },
    ReactAndFlee(u32),
    ShootAtCoord([f32; 3], i32, u32),
    ShootAtEntity(u32, i32, u32),
    VehicleAlarm(bool),
    VehicleBodyHealth(f32),
    VehicleColourCombination(i32),
    VehicleColours([i32; 2]),
    VehicleCustomPrimaryColour([i32; 3]),
    VehicleCustomSecondaryColour([i32; 3]),
    VehicleDirtLevel(f32),
    VehicleDoorBroken(i32, bool),
    VehicleDoorsLocked(i32),
    VehicleNumberPlateText(Vec<u8>),
    PlayAnimation([Vec<u8>; 2], [i32; 5], [u8; 3]),
    PlayAdvancedAnimation([Vec<u8>; 2], [i32; 13]),
}

impl EntityRpcOperation {
    pub(super) fn encode(self, resource: u32, context: u32) -> Vec<u8> {
        let hash: u64 = match self {
            Self::Coordinates(..) => 0x0684_3da7_060a_026b,
            Self::Heading(_) => 0x8e25_30aa_8ada_980e,
            Self::Rotation(..) => 0x8524_a8b0_171d_5e07,
            Self::Velocity(_) => 0x1c99_bb7b_6e96_d16f,
            Self::Freeze(_) => 0x428c_a6db_d109_4446,
            Self::ApplyForce { .. } => 0xc5f6_8be9_613e_2d18,
            Self::Ragdoll(..) => 0xae99_fb95_5581_844a,
            Self::RagdollWithFall { .. } => 0xd766_32d9_9e49_66c8,
            Self::PedDecoration(_) => 0x5f5d_1665_e352_a839,
            Self::PedHairTint(_) => 0x4cff_c654_54c9_3a49,
            Self::ClearPedProp(_) => 0x0943_e5b8_e078_e76e,
            Self::PedComponentVariation(_) => 0x262b_14f4_8d29_de80,
            Self::PedDefaultComponentVariation => 0x45ee_e615_8080_6d63,
            Self::PedEyeColor(_) => 0x50b5_6988_b170_afdf,
            Self::PedFaceFeature(..) => 0x71a5_c1db_a060_049e,
            Self::PedHeadBlendData { .. } => 0x9414_e18b_9434_c2fe,
            Self::PedHeadOverlay(..) => 0x48f4_4967_fa05_cc1e,
            Self::PedHeadOverlayColor(_) => 0x497b_f74a_7b9c_b952,
            Self::PedPropIndex(..) => 0x9337_6b65_a266_eb5f,
            Self::PedRandomComponentVariation(_) => 0xc8a9_481a_01e6_3c28,
            Self::PedRandomProps => 0xc44a_a053_45c9_92c6,
            Self::GiveWeaponComponent(_) => 0xd966_d51a_a5b2_8bb9,
            Self::GiveWeapon(..) => 0xbf0f_d6e5_6c96_4fcb,
            Self::RemoveAllWeapons(_) => 0xf25d_f915_fa38_c5f3,
            Self::RemoveWeaponComponent(_) => 0x1e8b_e90c_74fb_4c09,
            Self::RemoveWeapon(_) => 0x4899_cb08_8edf_59b8,
            Self::SetCurrentWeapon(..) => 0xadf6_92b2_5497_7c0c,
            Self::SetAmmo(_) => 0x14e5_6bc5_b5db_6a19,
            Self::ClearPedTasks => 0xe1ef_3c12_16af_f2cd,
            Self::ClearPedTasksImmediately => 0xaaa3_4f8a_7cb3_2098,
            Self::ClearPedSecondaryTask => 0x176c_ecf6_f920_d707,
            Self::PedArmour(_) => 0xcea0_4d83_1352_64cc,
            Self::PedCanRagdoll(_) => 0xb128_3770_56a5_4e2a,
            Self::PedConfigFlag(..) => 0x1913_fe4c_bf41_c463,
            Self::PedResetFlag(..) => 0xc1e8_a365_bf3b_29f2,
            Self::PedIntoVehicle(..) => 0xf75b_0d62_9e1c_063d,
            Self::WarpPedIntoVehicle(..) => 0x9a7d_0914_11c5_f684,
            Self::EnterVehicle(..) => 0xc20e_50aa_46d0_9ca8,
            Self::LeaveAnyVehicle(..) => 0x504d_54df_3f6f_2247,
            Self::LeaveVehicle(..) => 0xd3db_ce61_a490_be02,
            Self::EveryoneLeaveVehicle => 0x7f93_691a_b4b9_2272,
            Self::GoStraightToCoord { .. } => 0xd76b_57b4_4f1e_6f8b,
            Self::GoToCoordAnyMeans { .. } => 0x5bc4_48cb_78fa_3e88,
            Self::GoToEntity { .. } => 0x6a07_1245_eb0d_1882,
            Self::HandsUp { .. } => 0xf2ea_b319_79a7_f910,
            Self::CombatPed(..) => 0xf166_e484_07ba_c484,
            Self::DriveBy { .. } => 0x2f8a_f0e8_2773_a171,
            Self::ReactAndFlee(_) => 0x72c8_9646_4915_d1b1,
            Self::ShootAtCoord(..) => 0x46a6_cc01_e082_6106,
            Self::ShootAtEntity(..) => 0x08da_95e8_298a_e772,
            Self::VehicleAlarm(_) => 0xcde5_e70c_1ddb_954c,
            Self::VehicleBodyHealth(_) => 0xb77d_05ac_8c78_aadb,
            Self::VehicleColourCombination(_) => 0x33e8_cd33_22e2_fe31,
            Self::VehicleColours(_) => 0x4f1d_4be3_a7f2_4601,
            Self::VehicleCustomPrimaryColour(_) => 0x7141_766f_91d1_5bea,
            Self::VehicleCustomSecondaryColour(_) => 0x36ce_d73b_fed8_9754,
            Self::VehicleDirtLevel(_) => 0x79d3_b596_fe44_ee8b,
            Self::VehicleDoorBroken(..) => 0xd4d4_f6a4_ab57_5a33,
            Self::VehicleDoorsLocked(_) => 0xb664_292e_aecf_7fa6,
            Self::PlayAnimation(..) => 0xea47_fe37_1916_5b94,
            Self::PlayAdvancedAnimation(..) => 0x83cd_b10e_a29b_370b,
            Self::VehicleNumberPlateText(_) => 0x95a8_8f0b_409c_da47,
        };
        let mut data = Vec::with_capacity(53);
        data.extend(hash.to_le_bytes());
        data.extend(resource.to_le_bytes());
        data.extend(context.to_le_bytes());

        match self {
            Self::Coordinates(position, flags) => {
                data.extend(position.into_iter().flat_map(f32::to_le_bytes));
                data.extend(flags.map(u8::from));
            }
            Self::Heading(value)
            | Self::VehicleBodyHealth(value)
            | Self::VehicleDirtLevel(value) => data.extend(value.to_le_bytes()),
            Self::Rotation(euler, order, check) => {
                data.extend(euler.into_iter().flat_map(f32::to_le_bytes));
                data.extend(order.to_le_bytes());
                data.push(u8::from(check));
            }
            Self::Velocity(velocity) => {
                data.extend(velocity.into_iter().flat_map(f32::to_le_bytes))
            }
            Self::Freeze(value) | Self::VehicleAlarm(value) => data.push(u8::from(value)),
            Self::ApplyForce {
                force_type,
                force,
                offset,
                component,
                flags,
            } => {
                data.extend(force_type.to_le_bytes());
                data.extend(force.into_iter().chain(offset).flat_map(f32::to_le_bytes));
                data.extend(component.to_le_bytes());
                data.extend(flags);
            }
            Self::Ragdoll(times_and_type, flags) => {
                data.extend(times_and_type.into_iter().flat_map(i32::to_le_bytes));
                data.extend(flags);
            }
            Self::RagdollWithFall {
                times_and_type,
                direction,
                ground_height,
                first_grab,
                second_grab,
            } => {
                data.extend(times_and_type.into_iter().flat_map(i32::to_le_bytes));
                data.extend(direction.into_iter().flat_map(f32::to_le_bytes));
                data.extend(ground_height.to_le_bytes());
                data.extend(
                    first_grab
                        .into_iter()
                        .chain(second_grab)
                        .flat_map(f32::to_le_bytes),
                );
            }
            Self::RemoveAllWeapons(value) | Self::PedCanRagdoll(value) => data.push(value),
            Self::PedDefaultComponentVariation
            | Self::PedRandomProps
            | Self::ClearPedTasks
            | Self::ClearPedTasksImmediately
            | Self::ClearPedSecondaryTask
            | Self::EveryoneLeaveVehicle => {}
            Self::ClearPedProp(value)
            | Self::PedArmour(value)
            | Self::PedEyeColor(value)
            | Self::PedRandomComponentVariation(value)
            | Self::RemoveWeapon(value) => {
                data.extend(value.to_le_bytes());
            }
            Self::PedComponentVariation(values) | Self::PedHeadOverlayColor(values) => {
                data.extend(values.into_iter().flat_map(i32::to_le_bytes));
            }
            Self::PedFaceFeature(index, scale) => {
                data.extend(index.to_le_bytes());
                data.extend(scale.to_le_bytes());
            }
            Self::PedHeadBlendData {
                shapes,
                skins,
                mixes,
                is_parent,
            } => {
                data.extend(shapes.into_iter().chain(skins).flat_map(i32::to_le_bytes));
                data.extend(mixes.into_iter().flat_map(f32::to_le_bytes));
                data.push(u8::from(is_parent));
            }
            Self::PedHeadOverlay(indices, opacity) => {
                data.extend(indices.into_iter().flat_map(i32::to_le_bytes));
                data.extend(opacity.to_le_bytes());
            }
            Self::PedPropIndex(indices, attach) => {
                data.extend(indices.into_iter().flat_map(i32::to_le_bytes));
                data.push(u8::from(attach));
            }
            Self::PedDecoration(values)
            | Self::PedHairTint(values)
            | Self::GiveWeaponComponent(values)
            | Self::RemoveWeaponComponent(values)
            | Self::SetAmmo(values)
            | Self::VehicleColours(values)
            | Self::LeaveAnyVehicle(values) => {
                data.extend(values.into_iter().flat_map(i32::to_le_bytes));
            }
            Self::GiveWeapon(values, flags) => {
                data.extend(values.into_iter().flat_map(i32::to_le_bytes));
                data.extend(flags);
            }
            Self::VehicleColourCombination(value) | Self::VehicleDoorsLocked(value) => {
                data.extend(value.to_le_bytes())
            }
            Self::VehicleCustomPrimaryColour(values)
            | Self::VehicleCustomSecondaryColour(values) => {
                data.extend(values.into_iter().flat_map(i32::to_le_bytes));
            }
            Self::PedConfigFlag(index, active)
            | Self::PedResetFlag(index, active)
            | Self::SetCurrentWeapon(index, active) => {
                data.extend(index.to_le_bytes());
                data.push(active);
            }
            Self::PedIntoVehicle(vehicle, seat_or_flags)
            | Self::WarpPedIntoVehicle(vehicle, seat_or_flags)
            | Self::LeaveVehicle(vehicle, seat_or_flags) => {
                data.extend(vehicle.to_le_bytes());
                data.extend(seat_or_flags.to_le_bytes());
            }
            Self::EnterVehicle(vehicle, timeout, seat, speed, flags, extra) => {
                data.extend(vehicle.to_le_bytes());
                data.extend(timeout.to_le_bytes());
                data.extend(seat.to_le_bytes());
                data.extend(speed.to_le_bytes());
                data.extend(flags.to_le_bytes());
                data.extend(extra.to_le_bytes());
            }
            Self::GoStraightToCoord {
                position,
                speed,
                timeout,
                heading,
                slide_distance,
            } => {
                data.extend(position.into_iter().flat_map(f32::to_le_bytes));
                data.extend(speed.to_le_bytes());
                data.extend(timeout.to_le_bytes());
                data.extend(heading.to_le_bytes());
                data.extend(slide_distance.to_le_bytes());
            }
            Self::GoToCoordAnyMeans {
                position,
                move_blend_ratio,
                vehicle,
                long_range_pathing,
                driving_flags,
                max_shooting_range,
            } => {
                data.extend(position.into_iter().flat_map(f32::to_le_bytes));
                data.extend(move_blend_ratio.to_le_bytes());
                data.extend(vehicle.to_le_bytes());
                data.push(long_range_pathing);
                data.extend(driving_flags.to_le_bytes());
                data.extend(max_shooting_range.to_le_bytes());
            }
            Self::GoToEntity {
                target,
                duration,
                movement,
                extra,
            } => {
                data.extend(target.to_le_bytes());
                data.extend(duration.to_le_bytes());
                data.extend(movement.into_iter().flat_map(f32::to_le_bytes));
                data.extend(extra.to_le_bytes());
            }
            Self::HandsUp {
                duration,
                facing_ped,
                turn_timeout,
                extra,
            } => {
                data.extend(duration.to_le_bytes());
                data.extend(facing_ped.to_le_bytes());
                data.extend(turn_timeout.to_le_bytes());
                data.push(extra);
            }
            Self::CombatPed(target, flags) => {
                data.extend(target.to_le_bytes());
                data.extend(flags.into_iter().flat_map(i32::to_le_bytes));
            }
            Self::DriveBy {
                target_ped,
                target_vehicle,
                position,
                distance,
                accuracy,
                extra,
                pattern,
            } => {
                data.extend(target_ped.to_le_bytes());
                data.extend(target_vehicle.to_le_bytes());
                data.extend(position.into_iter().flat_map(f32::to_le_bytes));
                data.extend(distance.to_le_bytes());
                data.extend(accuracy.to_le_bytes());
                data.push(extra);
                data.extend(pattern.to_le_bytes());
            }
            Self::ReactAndFlee(target) => data.extend(target.to_le_bytes()),
            Self::ShootAtCoord(position, duration, pattern) => {
                data.extend(position.into_iter().flat_map(f32::to_le_bytes));
                data.extend(duration.to_le_bytes());
                data.extend(pattern.to_le_bytes());
            }
            Self::ShootAtEntity(target, duration, pattern) => {
                data.extend(target.to_le_bytes());
                data.extend(duration.to_le_bytes());
                data.extend(pattern.to_le_bytes());
            }
            Self::VehicleDoorBroken(door, detach) => {
                data.extend(door.to_le_bytes());
                data.push(u8::from(detach));
            }
            Self::VehicleNumberPlateText(text) => {
                write_rpc_string(&mut data, &text);
            }
            Self::PlayAnimation(clips, words, locks) => {
                for clip in clips {
                    write_rpc_string(&mut data, &clip);
                }
                data.extend(words.into_iter().flat_map(i32::to_le_bytes));
                data.extend(locks);
            }
            Self::PlayAdvancedAnimation(clips, words) => {
                for clip in clips {
                    write_rpc_string(&mut data, &clip);
                }
                data.extend(words.into_iter().flat_map(i32::to_le_bytes));
            }
        }
        data
    }
}

fn write_rpc_string(data: &mut Vec<u8>, text: &[u8]) {
    data.extend((text.len() as u16).to_le_bytes());
    data.extend(text);
}

pub(super) struct GameEvents {
    pub(super) incoming: mpsc::Sender<IncomingEvent>,
    pub(super) outgoing: mpsc::Receiver<ServerEvent>,
    pub(super) state: SharedStartupState,
}

const GAME_EVENT: Limit = Limit {
    rate: 200.0,
    burst: 300.0,
};
const COMMAND: Limit = Limit {
    rate: 7.0,
    burst: 14.0,
};
const COMMAND_FLOOD: Limit = Limit {
    rate: 25.0,
    burst: 45.0,
};
const COMMAND_SIZE: Limit = Limit {
    rate: 1024.0,
    burst: 8.0 * 1024.0,
};

pub(super) fn game_event_limit(state: Option<&StartupState>) -> Limit {
    state.map_or(GAME_EVENT, |state| {
        GAME_EVENT.with_convars(
            state,
            b"ratelimiter_netgameevent_rate",
            b"ratelimiter_netgameevent_burst",
        )
    })
}

pub(super) fn split_client_event(body: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = body.split_first_chunk::<2>()?;
    let (name, payload) = rest.split_at_checked(usize::from(u16::from_le_bytes(*length)))?;
    let name = name.strip_suffix(&[0])?;
    (!name.is_empty()
        && name.len() <= MAX_EVENT_NAME
        && !name.contains(&0)
        && payload.len() <= MAX_EVENT_PAYLOAD)
        .then_some((name, payload))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ResourceEventDecision {
    Accept,
    Throttle,
    Flood,
    ByteLimit,
}

const EVENT_COUNT: Limit = Limit {
    rate: 50.0,
    burst: 200.0,
};
const EVENT_FLOOD: Limit = Limit {
    rate: 75.0,
    burst: 300.0,
};
const EVENT_SIZE: Limit = Limit {
    rate: 128.0 * 1024.0,
    burst: MAX_EVENT_PAYLOAD as f64,
};

#[derive(Default)]
pub(super) struct EventBudget {
    events: Bucket,
    overflow: Bucket,
    bytes: Bucket,
}

#[derive(Clone, Copy)]
pub(super) struct EventLimits {
    count: Limit,
    flood: Limit,
    size: Limit,
}

impl EventLimits {
    pub(super) fn read(state: Option<&StartupState>) -> Self {
        let limit = |default: Limit, rate: &[u8], burst: &[u8]| {
            state.map_or(default, |state| default.with_convars(state, rate, burst))
        };
        let count = limit(
            EVENT_COUNT,
            b"ratelimiter_netevent_rate",
            b"ratelimiter_netevent_burst",
        );
        let flood = limit(
            EVENT_FLOOD,
            b"ratelimiter_neteventflood_rate",
            b"ratelimiter_neteventflood_burst",
        );
        let size = limit(
            EVENT_SIZE,
            b"ratelimiter_neteventsize_rate",
            b"ratelimiter_neteventsize_burst",
        );
        Self { count, flood, size }
    }

    pub(super) fn commands(state: Option<&StartupState>) -> Self {
        let limit = |default: Limit, rate: &[u8], burst: &[u8]| {
            state.map_or(default, |state| default.with_convars(state, rate, burst))
        };
        let count = limit(
            COMMAND,
            b"ratelimiter_netcommand_rate",
            b"ratelimiter_netcommand_burst",
        );
        let flood = limit(
            COMMAND_FLOOD,
            b"ratelimiter_netcommandflood_rate",
            b"ratelimiter_netcommandflood_burst",
        );
        let size = limit(
            COMMAND_SIZE,
            b"ratelimiter_netcommandsize_rate",
            b"ratelimiter_netcommandsize_burst",
        );
        Self { count, flood, size }
    }
}

impl EventBudget {
    pub(super) fn consume(
        &mut self,
        now: Instant,
        length: Option<usize>,
        limits: EventLimits,
    ) -> ResourceEventDecision {
        if !self.events.consume(limits.count, 1.0, now) {
            return if self.overflow.consume(limits.flood, 1.0, now) {
                ResourceEventDecision::Throttle
            } else {
                ResourceEventDecision::Flood
            };
        }
        if let Some(length) = length
            && !self.bytes.consume(limits.size, length as f64, now)
        {
            return ResourceEventDecision::ByteLimit;
        }
        ResourceEventDecision::Accept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn resource_byte_rate_refills_separately_from_event_counts() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let mut settings = StartupState::write(&state);
        settings.set_convar(b"rateLimiter_netEventSize_burst", b"8");
        settings.set_convar(b"rateLimiter_netEventSize_rate", b"2");
        let limits = EventLimits::read(Some(&settings));
        let mut budget = EventBudget::default();
        let now = Instant::now();
        assert_eq!(
            budget.consume(now, Some(8), limits),
            ResourceEventDecision::Accept
        );
        assert_eq!(
            budget.consume(now, None, limits),
            ResourceEventDecision::Accept
        );
        assert_eq!(
            budget.consume(now + Duration::from_millis(499), Some(1), limits),
            ResourceEventDecision::ByteLimit
        );
        assert_eq!(
            budget.consume(now + Duration::from_millis(500), Some(1), limits),
            ResourceEventDecision::Accept
        );
        settings.set_convar(b"rateLimiter_netEventSize_burst", b"1");
        assert_eq!(
            budget.consume(now + Duration::from_secs(2), Some(2), limits),
            ResourceEventDecision::Accept
        );
        assert_eq!(
            budget.consume(
                now + Duration::from_secs(2),
                Some(2),
                EventLimits::read(Some(&settings))
            ),
            ResourceEventDecision::ByteLimit
        );
    }

    #[test]
    fn distinguishes_resource_event_throttling_flood_and_size_rejection() {
        let limits = EventLimits::read(None);
        let mut budget = EventBudget::default();
        let now = Instant::now();
        for _ in 0..200 {
            assert_eq!(
                budget.consume(now, Some(4), limits),
                ResourceEventDecision::Accept
            );
        }
        for _ in 0..300 {
            assert_eq!(
                budget.consume(now, Some(4), limits),
                ResourceEventDecision::Throttle
            );
        }
        assert_eq!(
            budget.consume(now, Some(4), limits),
            ResourceEventDecision::Flood
        );
        let refill = now + Duration::from_secs(1);
        assert_eq!(
            budget.consume(refill, Some(4), limits),
            ResourceEventDecision::Accept
        );

        let mut budget = EventBudget::default();
        let now = Instant::now();
        assert_eq!(
            budget.consume(now, Some(MAX_EVENT_PAYLOAD), limits),
            ResourceEventDecision::Accept
        );
        assert_eq!(
            budget.consume(now, Some(4), limits),
            ResourceEventDecision::ByteLimit
        );
        assert_eq!(
            budget.consume(now + Duration::from_secs(1), Some(4), limits),
            ResourceEventDecision::Accept
        );
    }
}
