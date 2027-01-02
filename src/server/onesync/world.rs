mod bags;
mod decoys;
mod entities;
mod ownership;
mod players;
mod queries;
mod routing;
mod rpc;
mod spawning;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard},
    time::{Duration, Instant},
};

use tokio::sync::Notify;

use super::{
    control::ObjectIds,
    state_bags::{BagId, BagUpdate, Bags, SentBags},
};

use crate::config::{EntityLockdown, SharedStartupState, StartupState};

#[cfg(test)]
pub(super) use decoys::DecoyReport;
pub(super) use decoys::DecoySupport;
pub(crate) use decoys::{
    DecoyAction, DecoyAnim, DecoyBehavior, DecoyChange, DecoyPose, DecoyResult, DecoyShot,
    DecoyWeapon, NEEDS_ONESYNC as DECOY_NEEDS_ONESYNC, in_world,
};

const FIRST_HANDLE: i32 = 0x2_0000;
const MAX_PENDING_EVENTS: usize = 8192;
const MAX_PENDING_CLIENT_BAG_WRITES: usize = 256;
const EVENTS_PER_TICK: usize = 64;
const MAX_PENDING_CREATIONS: usize = 128;
const CREATION_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const TRAIN_TYPE: u8 = 13;
pub(super) const PLAYER_TYPE: u8 = 11;
pub(super) const ANIMAL_TYPE: u8 = 14;
const DRAFT_VEHICLE_TYPE: u8 = 15;
pub(super) const HORSE_TYPE: u8 = 21;
const PROJECTILE_TYPE: u8 = 23;
const REDM_TRAIN_TYPE: u8 = 30;
pub(super) const REDM_TYPES: u8 = 30;

pub(super) fn redm_type(number: u8) -> Option<u8> {
    match number {
        0 => Some(ANIMAL_TYPE),
        14 => Some(REDM_TRAIN_TYPE),
        1..=13 => Some(number - 1),
        15..REDM_TYPES => Some(number),
        _ => None,
    }
}

pub(super) fn redm_number(entity_type: u8) -> u8 {
    match entity_type {
        ANIMAL_TYPE => 0,
        REDM_TRAIN_TYPE => 14,
        0..=12 => entity_type + 1,
        _ => entity_type,
    }
}

pub(super) fn is_ped(entity_type: u8) -> bool {
    matches!(entity_type, 6 | PLAYER_TYPE | ANIMAL_TYPE | HORSE_TYPE)
}

pub(super) const BOAT_TYPE: u8 = 2;
pub(super) const OBJECT_TYPE: u8 = 5;

#[derive(Clone, Default)]
pub(crate) struct ScriptWorld(Arc<SharedWorld>);

#[derive(Default)]
pub(crate) struct ObjectIdCounts {
    pub(crate) used: usize,
    pub(crate) sent: usize,
}

#[derive(Default)]
struct SharedWorld {
    data: RwLock<World>,
    changed: Notify,
    objects: Arc<Mutex<ObjectIds>>,
    config: Option<SharedStartupState>,
    decoys: Mutex<decoys::Decoys>,
    map: Mutex<Option<Box<dyn MapAnswers>>>,
}

pub(super) trait MapAnswers: Send + Sync {
    fn line_of_sight(&self, from: [f32; 3], to: [f32; 3]) -> bool;
    fn ground(&self, point: [f32; 3]) -> Option<f32>;
}

pub(super) struct World {
    redm: bool,
    pub(super) radius_revision: u64,
    next_handle: i32,
    next_creation: u64,
    next_blip_token: u32,
    live_blips: BTreeSet<u32>,
    removed_blips: BTreeMap<u32, u32>,
    blip_sprites: BTreeMap<u32, i32>,
    entities: BTreeMap<u16, Entity>,
    handles: BTreeMap<i32, u16>,
    pending_creations: PendingCreations,
    vehicle_seats: BTreeMap<VehicleSeat, SeatOccupants>,
    server_spawns: BTreeMap<u16, ServerSpawn>,
    next_uniqifier: u16,
    players: BTreeMap<u16, Player>,
    hidden_players: BTreeSet<u16>,
    disabled_population: BTreeSet<i32>,
    lockdown: BTreeMap<i32, EntityLockdown>,
    pending_removed_handles: BTreeSet<i32>,
    events: VecDeque<WorldEvent>,
    removing: Option<Box<RemovedEntity>>,
    departing: Option<Arc<Entity>>,
    dropped_players: BTreeMap<u16, DroppedPlayer>,
    pending_client_bag_writes: usize,
    next_player_generation: u64,
    pending_script_deletions: Vec<i32>,
    rejected: Vec<u16>,
    disowned: BTreeSet<u16>,
    bags: Bags,
}

impl Default for World {
    fn default() -> Self {
        Self {
            redm: false,
            radius_revision: 0,
            next_handle: FIRST_HANDLE,
            next_creation: 0,
            next_blip_token: 0,
            live_blips: BTreeSet::new(),
            removed_blips: BTreeMap::new(),
            blip_sprites: BTreeMap::new(),
            entities: BTreeMap::new(),
            handles: BTreeMap::new(),
            pending_creations: PendingCreations::default(),
            vehicle_seats: BTreeMap::new(),
            server_spawns: BTreeMap::new(),
            next_uniqifier: 1,
            players: BTreeMap::new(),
            hidden_players: BTreeSet::new(),
            disabled_population: BTreeSet::new(),
            lockdown: BTreeMap::new(),
            pending_removed_handles: BTreeSet::new(),
            events: VecDeque::new(),
            removing: None,
            departing: None,
            dropped_players: BTreeMap::new(),
            pending_client_bag_writes: 0,
            next_player_generation: 0,
            pending_script_deletions: Vec::new(),
            rejected: Vec::new(),
            disowned: BTreeSet::new(),
            bags: Bags::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestControlFilter {
    Off,
    SettledPlayer,
    Player,
    PlayerOrSettled,
    All,
}

impl RequestControlFilter {
    pub(super) fn from_convar(value: i32) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::SettledPlayer,
            3 => Self::PlayerOrSettled,
            4 => Self::All,
            _ => Self::Player,
        }
    }

    fn allows(self, player_occupied: bool, settled: bool) -> bool {
        match self {
            Self::Off => true,
            Self::SettledPlayer => !(player_occupied && settled),
            Self::Player => !player_occupied,
            Self::PlayerOrSettled => !(player_occupied || settled),
            Self::All => false,
        }
    }
}

#[derive(Debug)]
pub(super) enum EntityAdmissionError {
    Unavailable,
    Lockdown,
    BlockedModel,
}

#[derive(Default)]
struct DroppedPlayer {
    bucket: i32,
    bags: Bags,
}

#[derive(Default)]
struct Player {
    generation: u64,
    initial_bag_revision: u64,
    bucket: i32,
    bypass_fow: bool,
    script_bypass_fow: bool,
    ped: Option<u16>,
    last_ped: Option<Arc<Entity>>,
    culling_radius_squared: f32,
}

#[derive(Default)]
struct PendingCreations {
    by_token: BTreeMap<u32, PendingCreation>,
    by_handle: BTreeMap<i32, u32>,
}

impl PendingCreations {
    fn len(&self) -> usize {
        self.by_token.len()
    }

    fn contains_key(&self, token: &u32) -> bool {
        self.by_token.contains_key(token)
    }

    fn get(&self, token: &u32) -> Option<&PendingCreation> {
        self.by_token.get(token)
    }

    fn insert(&mut self, token: u32, pending: PendingCreation) {
        let handle = pending.handle;
        if let Some(previous) = self.by_token.insert(token, pending) {
            self.by_handle.remove(&previous.handle);
        }
        self.by_handle.insert(handle, token);
    }

    fn remove(&mut self, token: &u32) {
        if let Some(pending) = self.by_token.remove(token) {
            self.by_handle.remove(&pending.handle);
        }
    }

    fn retain(&mut self, keep: impl Fn(&u32, &PendingCreation) -> bool) {
        self.by_token.retain(|token, pending| {
            let retained = keep(token, pending);
            if !retained {
                self.by_handle.remove(&pending.handle);
            }
            retained
        });
    }
}

struct PendingCreation {
    kind: CreationKind,
    handle: i32,
    owner: Option<u16>,
    expires: Instant,
}

#[derive(Clone, Copy)]
pub(crate) enum CreationKind {
    Vehicle,
    Object,
    Ped,
}

impl CreationKind {
    fn accepts(self, entity_type: u8) -> bool {
        match self {
            Self::Vehicle => is_vehicle(entity_type),
            Self::Object => entity_type == 5,
            Self::Ped => entity_type != PLAYER_TYPE && is_ped(entity_type),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum SpawnKind {
    Automobile,
    Bike,
    Boat,
    Helicopter,
    Plane,
    Submarine,
    Trailer,
    Train,
    Object { dynamic: bool },
    Ped,
}

impl SpawnKind {
    pub(super) fn wire_type(self) -> u8 {
        match self {
            Self::Automobile => 0,
            Self::Bike => 1,
            Self::Boat => BOAT_TYPE,
            Self::Helicopter => 4,
            Self::Object { .. } => 5,
            Self::Ped => 6,
            Self::Plane => 9,
            Self::Submarine => 10,
            Self::Trailer => 12,
            Self::Train => TRAIN_TYPE,
        }
    }
}

pub(super) fn is_vehicle(entity_type: u8) -> bool {
    matches!(
        entity_type,
        0..=2 | 4 | 9 | 10 | 12 | TRAIN_TYPE | DRAFT_VEHICLE_TYPE | REDM_TRAIN_TYPE
    )
}

pub(super) struct ServerSpawn {
    pub(super) object_id: u16,
    pub(super) model: u32,
    pub(super) kind: SpawnKind,
    pub(super) transform: [f32; 4],
    pub(super) resource: u32,
    pub(super) uniqifier: u16,
    pub(super) random_seed: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrphanMode {
    Default = 0,
    DeleteOnFirstOwnerDrop = 1,
    Keep = 2,
}

impl OrphanMode {
    pub(crate) fn from_raw(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Default),
            1 => Some(Self::DeleteOnFirstOwnerDrop),
            2 => Some(Self::Keep),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Entity {
    pub(crate) handle: i32,
    pub(crate) object_id: u16,
    pub(crate) owner: u16,
    pub(crate) first_owner: Option<u16>,
    pub(crate) kind: u8,
    pub(crate) net_type: u8,
    pub(crate) wire_type: u8,
    mount: Option<VehicleSeat>,
    pub(crate) bucket: i32,
    pub(crate) model: u32,
    pub(crate) population: u8,
    pub(crate) velocity: [f32; 3],
    pub(crate) angular_velocity: [f32; 3],
    pub(crate) rotation: [f32; 3],
    pub(crate) desired_heading: f32,
    pub(crate) health: Health,
    pub(crate) flags: EntityFlags,
    pub(crate) appearance: VehicleAppearance,
    pub(crate) train: Option<TrainState>,
    pub(crate) player: bool,
    pub(crate) orphan_mode: OrphanMode,
    pub(crate) remote_scene_permission: u8,
    ignores_control_filter: bool,
    pub(super) server_created: bool,
    first_owner_dropped: bool,
    culling_radius_squared: f32,
    state: CloneState,
    script_delete_requested: bool,
    creation: u64,
    created_at: Instant,
    coordinates: Coordinates,
    player_sync: PlayerSync,
    last_vehicle: Option<u16>,
}

impl Entity {
    pub(crate) fn vehicle_seat(self) -> Option<i32> {
        self.coordinates.seat.map(|seat| i32::from(seat.index) - 2)
    }

    pub(crate) fn mount_seat(self) -> Option<i32> {
        self.mount.map(|seat| i32::from(seat.index) - 2)
    }

    pub(super) fn scope(&self) -> (Option<i32>, Option<f32>) {
        (
            (self.state == CloneState::Visible).then_some(self.bucket),
            Some(self.culling_radius_squared).filter(|&radius| radius != 0.0),
        )
    }

    pub(crate) fn boat_condition(&self) -> Option<BoatCondition> {
        (self.net_type == BOAT_TYPE).then_some(self.flags.boat)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Coordinates {
    pub(super) has_position: bool,
    pub(super) position: [f32; 3],
    pub(super) seat: Option<VehicleSeat>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct VehicleSeat {
    pub(super) vehicle: u16,
    pub(super) index: u8,
}

#[derive(Default)]
struct SeatOccupants {
    current: Option<i32>,
    last: Option<i32>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct DisplacedPed {
    pub(super) object_id: u16,
    pub(super) vehicle: u16,
}

#[derive(Default)]
pub(super) struct EntityData {
    pub(super) coordinates: Coordinates,
    pub(super) exiting_vehicle: Option<u16>,
    pub(super) mount: Option<VehicleSeat>,
    pub(super) model: u32,
    pub(super) population: u8,
    pub(super) velocity: [f32; 3],
    pub(super) angular_velocity: [f32; 3],
    pub(super) rotation: [f32; 3],
    pub(super) desired_heading: f32,
    pub(super) health: Health,
    pub(super) flags: EntityFlags,
    pub(super) appearance: VehicleAppearance,
    pub(super) train: Option<TrainState>,
    pub(super) player_sync: PlayerSync,
    pub(super) origin: EntityOrigin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct EntityOrigin {
    pub(super) map_object_destroyed: Option<bool>,
    pub(super) parachute_owner: Option<u16>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PlayerSync {
    pub(super) camera: PlayerCamera,
    pub(super) voice: [f32; 3],
    pub(super) protection: PlayerProtection,
    pub(super) modifiers: PlayerModifiers,
    pub(super) position: [f32; 3],
    pub(super) vehicle: Option<u16>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PlayerProtection {
    pub(crate) invincible: bool,
    pub(crate) max_armour: i32,
    pub(crate) max_health: i32,
    pub(crate) team: i32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PlayerModifiers {
    pub(crate) air_drag: f32,
    pub(crate) melee_damage: f32,
    pub(crate) weapon_damage: f32,
    pub(crate) weapon_defense: f32,
    pub(crate) weapon_defense_secondary: f32,
    pub(crate) super_jump: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PlayerCamera {
    pub(super) rotation: [f32; 3],
    pub(super) focus: CameraFocus,
}

#[derive(Clone, Copy, Default)]
pub(super) enum CameraFocus {
    #[default]
    Player,
    Absolute([f32; 3]),
    Offset([f32; 3]),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TrainState {
    pub(crate) engine: u16,
    pub(crate) backward: u16,
    pub(crate) forward: u16,
    pub(crate) carriage_index: u8,
    pub(crate) track_index: u8,
    pub(crate) cruise_speed: f32,
    pub(crate) state: u8,
    pub(crate) is_engine: bool,
    pub(crate) is_caboose: bool,
    pub(crate) direction: bool,
    pub(crate) stop_at_stations: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct VehicleAppearance {
    pub(crate) paint: [u8; 2],
    pub(crate) extras: [u8; 2],
    pub(crate) disabled_extras: u16,
    pub(crate) interior: u8,
    pub(crate) dashboard: u8,
    pub(crate) primary_rgb: Option<[u8; 3]>,
    pub(crate) secondary_rgb: Option<[u8; 3]>,
    pub(crate) dirt: u8,
    pub(crate) livery: i8,
    pub(crate) roof_livery: i8,
    pub(crate) wheel: u8,
    pub(crate) tint: u8,
    pub(crate) smoke: [u8; 3],
    pub(crate) plate: [u8; 8],
    pub(crate) plate_index: i32,
    pub(crate) horn: i32,
    pub(crate) neon: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct EntityFlags {
    pub(crate) attachment_target: Option<u16>,
    pub(crate) script_hash: Option<u32>,
    pub(crate) visible: bool,
    pub(crate) uses_collision: bool,
    pub(crate) frozen: bool,
    pub(crate) stealth_movement: bool,
    pub(crate) strafing: bool,
    pub(crate) action_mode: bool,
    pub(crate) handcuffed: bool,
    pub(crate) ragdoll: bool,
    pub(crate) current_weapon: u32,
    pub(crate) flashlight: bool,
    pub(crate) radio_station: u8,
    pub(crate) engine_running: bool,
    pub(crate) engine_starting: bool,
    pub(crate) aircraft: AircraftControls,
    pub(crate) aircraft_lock_on: AircraftLockOn,
    pub(crate) handbrake: bool,
    pub(crate) owned_by_player: bool,
    pub(crate) steering_angle: f32,
    pub(crate) doors: VehicleDoors,
    pub(crate) lights: [bool; 2],
    pub(super) wanted: PlayerWanted,
    pub(super) ped_script_task: PedScriptTask,
    pub(crate) ped_relationship_group: i32,
    pub(crate) vehicle_damage: VehicleDamage,
    pub(super) boat: BoatCondition,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct BoatCondition {
    pub(crate) anchored: bool,
    pub(crate) wrecked_action: u8,
    pub(crate) sink_timer_or_resistance_active: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct AircraftLockOn {
    pub(crate) state: u8,
    pub(crate) target: u16,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct AircraftControls {
    pub(crate) pitch: f32,
    pub(crate) roll: f32,
    pub(crate) throttle: f32,
    pub(crate) yaw: f32,
    pub(crate) engine_off: bool,
    pub(crate) landing_gear: u8,
    pub(crate) side_rcs_throttle: f32,
    pub(crate) thruster_throttle: f32,
    pub(crate) flight_nozzle_position: f32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct VehicleDamage {
    pub(crate) damaged_by_bullets: bool,
    pub(crate) broken_windows: u8,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PedScriptTask {
    pub(crate) command: i32,
    pub(crate) stage: u8,
    pub(super) specific: [u16; 8],
}

impl PedScriptTask {
    const NO_SPECIFIC_TASK: u16 = 531;

    pub(super) fn no_task() -> Self {
        Self {
            command: 0x811e_343c_u32 as i32,
            stage: 3,
            specific: [Self::NO_SPECIFIC_TASK; 8],
        }
    }

    pub(crate) fn specific_type(self, index: i32) -> i32 {
        i32::from(
            self.specific
                .get(index as usize)
                .copied()
                .unwrap_or(Self::NO_SPECIFIC_TASK),
        )
    }
}

impl Entity {
    pub(crate) fn ped_script_task(self) -> PedScriptTask {
        if self.kind == 1 {
            self.flags.ped_script_task
        } else {
            PedScriptTask::no_task()
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PlayerWanted {
    pub(crate) level: u8,
    pub(crate) fake_level: u8,
    pub(crate) centre: [f32; 3],
    pub(crate) duration: i32,
    pub(crate) last_duration: i32,
    pub(crate) evading: bool,
}

impl Default for PlayerWanted {
    fn default() -> Self {
        Self {
            level: 0,
            fake_level: 0,
            centre: [0.0; 3],
            duration: -1,
            last_duration: -1,
            evading: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct VehicleDoors {
    pub(crate) siren: bool,
    pub(crate) lock: u8,
    pub(crate) open: u8,
    pub(crate) positions: [u8; 7],
    pub(crate) locked_for_all: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Health {
    pub(crate) current: i32,
    pub(crate) maximum: i32,
    pub(crate) armour: i32,
    pub(crate) cause_of_death: i32,
    pub(crate) damage_source: u16,
    pub(crate) engine: i32,
    pub(crate) body: i32,
    pub(crate) petrol_tank: i32,
    pub(crate) tyres_fine: bool,
    pub(crate) tyres: [u8; 16],
    pub(crate) repairs: u8,
    pub(crate) heli: HeliHealth,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct HeliHealth {
    pub(crate) body: i32,
    pub(crate) gas_tank: i32,
    pub(crate) engine: i32,
    pub(crate) main_rotor: i32,
    pub(crate) rear_rotor: i32,
    pub(crate) main_damage: f32,
    pub(crate) rear_damage: f32,
    pub(crate) tail_damage: f32,
    pub(crate) boom_breakable: bool,
    pub(crate) boom_broken: bool,
    pub(crate) disable_body_explosion: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloneState {
    Pending,
    Visible,
    Removed,
}

#[derive(Clone, Copy)]
pub(in crate::server) enum RpcTarget {
    Peer { owner: u16, context: u32 },
    Ownerless,
}

pub(crate) struct RemovedEntity {
    entity: Entity,
    bags: Bags,
}

pub(crate) enum WorldEvent {
    Creating(i32),
    ServerCreated(i32),
    Removed(Box<RemovedEntity>),
    PedHealth(PedHealthChange),
    Scope {
        observer: u16,
        player: u16,
        entered: bool,
        departing: Option<Arc<Entity>>,
    },
    StateBagWrite(ClientStateBagWrite),
    DecoyFinished(DecoyResult),
    DecoyShot(u16, DecoyShot),
}

pub(crate) struct PedHealthChange {
    pub(crate) ped: i32,
    pub(crate) old_health: i32,
    pub(crate) health: i32,
    pub(crate) old_armour: i32,
    pub(crate) armour: i32,
    pub(crate) damage_source: u16,
    pub(crate) weapon: i32,
}

pub(crate) struct ClientStateBagWrite {
    player: u16,
    bag: BagId,
    stamp: (u64, Option<i32>),
    pub(crate) slot: u16,
    pub(crate) name: String,
    pub(crate) key: Vec<u8>,
    pub(crate) value: Vec<u8>,
}

impl World {
    fn player_entity(&self, player: u16) -> Option<&Entity> {
        self.departing
            .as_deref()
            .filter(|ped| ped.owner == player)
            .or_else(|| self.entities.get(&self.players.get(&player)?.ped?))
    }

    fn freeze_ped(&self, mut ped: Entity) -> Entity {
        ped.coordinates.position = self.entity_position(&ped);
        ped.coordinates.seat = None;
        ped.player_sync.position = self.player_sync_position(&ped);
        ped.player_sync.vehicle = None;
        ped
    }

    fn player_sync_position(&self, entity: &Entity) -> [f32; 3] {
        let sync = entity.player_sync;
        sync.vehicle
            .and_then(|vehicle| self.entity(vehicle))
            .filter(|entity| entity.kind != 1 && entity.state != CloneState::Removed)
            .map_or(sync.position, |vehicle| vehicle.coordinates.position)
    }

    fn player_focus_position(&self, player: u16) -> Option<[f32; 3]> {
        let entity = self.player_entity(player)?;
        let sync = entity.player_sync;
        let position = || self.player_sync_position(entity);
        Some(match sync.camera.focus {
            CameraFocus::Player => position(),
            CameraFocus::Absolute(point) => point,
            CameraFocus::Offset(offset) => {
                let [x, y, z] = position();
                [x + offset[0], y + offset[1], z + offset[2]]
            }
        })
    }

    fn update_seat(
        &mut self,
        ped: i32,
        previous: Option<VehicleSeat>,
        current: Option<VehicleSeat>,
    ) -> Option<DisplacedPed> {
        if previous != current
            && let Some(previous) = previous
            && let Some(known) = self.vehicle_seats.get_mut(&previous)
            && known.current == Some(ped)
        {
            known.current = None;
        }
        let current = current?;
        let vehicle = self.entities.get(&current.vehicle)?;
        if vehicle.kind != 2 || vehicle.state == CloneState::Removed {
            return None;
        }
        let claimant = self.entities.get(self.handles.get(&ped)?)?;
        if claimant.bucket != vehicle.bucket {
            if let Some(slot) = self.vehicle_seats.get_mut(&current)
                && slot.current == Some(ped)
            {
                slot.current = None;
            }
            let claimant = self.entities.get_mut(self.handles.get(&ped)?)?;
            claimant.coordinates.seat = None;
            claimant.player_sync.vehicle = None;
            return None;
        }
        let slot = self.vehicle_seats.entry(current).or_default();
        if slot.current == Some(ped) {
            return None;
        }
        slot.last = Some(ped);
        let displaced = slot.current.replace(ped)?;
        let entity = self.entities.get_mut(self.handles.get(&displaced)?)?;
        if entity.coordinates.seat != Some(current) {
            return None;
        }
        entity.coordinates.seat = None;
        entity.player_sync.vehicle = None;
        entity.last_vehicle = Some(current.vehicle);
        Some(DisplacedPed {
            object_id: entity.object_id,
            vehicle: current.vehicle,
        })
    }

    fn request_entity_deletion(&mut self, handle: i32) {
        if let Some(id) = self.handles.get(&handle).copied()
            && let Some(entity) = self.entities.get_mut(&id)
            && !entity.player
            && entity.state != CloneState::Removed
            && !entity.script_delete_requested
        {
            entity.script_delete_requested = true;
            self.pending_script_deletions.push(handle);
        }
    }

    fn mark_removed(&mut self, object_id: u16) {
        let Some(entity) = self.entities.get_mut(&object_id) else {
            return;
        };
        if !entity.player && entity.state != CloneState::Removed {
            entity.state = CloneState::Removed;
            self.rejected.push(object_id);
        }
    }

    pub(super) fn kept_entity(&self, object_id: u16) -> bool {
        self.entities.get(&object_id).is_some_and(|entity| {
            entity.state != CloneState::Removed
                && !entity.player
                && (entity.server_created || entity.orphan_mode == OrphanMode::Keep)
        })
    }

    pub(super) fn player_bucket(&self, player: u16) -> Option<i32> {
        self.players.get(&player).map(|state| state.bucket)
    }

    pub(super) fn bypasses_fog(&self, observer: u16) -> bool {
        self.players
            .get(&observer)
            .is_some_and(|player| player.bypass_fow || player.script_bypass_fow)
    }

    pub(super) fn script_bypasses_fog(&self, observer: u16) -> bool {
        self.players
            .get(&observer)
            .is_some_and(|player| player.script_bypass_fow)
    }

    pub(super) fn player_hidden(&self, id: u16) -> bool {
        self.hidden_players.contains(&id)
    }

    pub(super) fn hidden_players(&self) -> impl Iterator<Item = u16> + '_ {
        self.hidden_players.iter().copied()
    }

    fn entity_position(&self, entity: &Entity) -> [f32; 3] {
        entity
            .coordinates
            .seat
            .and_then(|seat| self.entities.get(&seat.vehicle))
            .filter(|vehicle| vehicle.kind == 2 && vehicle.state != CloneState::Removed)
            .map_or(entity.coordinates.position, |vehicle| {
                vehicle.coordinates.position
            })
    }

    fn script_entity(&self, handle: i32) -> Option<&Entity> {
        if let Some(removed) = &self.removing
            && removed.entity.handle == handle
        {
            return Some(&removed.entity);
        }
        self.departing
            .as_deref()
            .filter(|ped| ped.handle == handle)
            .or_else(|| self.live_entity(handle))
    }

    fn live_entity(&self, handle: i32) -> Option<&Entity> {
        self.entities
            .get(self.handles.get(&handle)?)
            .filter(|entity| entity.state != CloneState::Removed)
    }

    fn removing_bag(&self, id: BagId) -> Option<&RemovedEntity> {
        self.removing
            .as_deref()
            .filter(|removed| id == BagId::Entity(removed.entity.object_id))
    }

    fn script_bags(&self, id: BagId) -> &Bags {
        if let BagId::Player(player) = id
            && let Some(dropped) = self.dropped_players.get(&player)
        {
            return &dropped.bags;
        }
        self.removing_bag(id)
            .map_or(&self.bags, |removed| &removed.bags)
    }

    fn rpc_entity(&self, handle: i32) -> Option<Entity> {
        self.live_entity(handle).copied()
    }

    fn rpc_pending_creation(&self, handle: i32) -> Option<(u32, &PendingCreation)> {
        let token = *self.pending_creations.by_handle.get(&handle)?;
        let pending = self.pending_creations.get(&token)?;
        (pending.expires > Instant::now()).then_some((token, pending))
    }

    pub(super) fn entity(&self, object_id: u16) -> Option<&Entity> {
        self.entities.get(&object_id)
    }

    pub(super) fn entities_in_order<'a>(&'a self) -> impl FnMut(u16) -> Option<&'a Entity> {
        let mut entities = self.entities.iter().peekable();
        move |object| {
            while entities.next_if(|&(&id, _)| id < object).is_some() {}
            let (_, entity) = entities.next_if(|&(&id, _)| id == object)?;
            Some(entity)
        }
    }

    pub(super) fn custom_entity_radius(&self, object: u16) -> bool {
        self.entities
            .get(&object)
            .is_some_and(|entity| entity.culling_radius_squared != 0.0)
    }

    pub(super) fn custom_player_radius(&self, player: u16) -> bool {
        self.players
            .get(&player)
            .is_some_and(|player| player.culling_radius_squared != 0.0)
    }

    pub(super) fn player_radius_squared(&self, player: u16) -> Option<f32> {
        self.players
            .get(&player)
            .map(|player| player.culling_radius_squared)
            .filter(|&radius| radius != 0.0)
    }

    pub(super) fn culling_radius_squared(&self, player: u16, object_id: u16) -> Option<f32> {
        let entity = self.entities.get(&object_id)?;
        if entity.culling_radius_squared != 0.0 {
            return Some(entity.culling_radius_squared);
        }
        let radius = self.players.get(&player)?.culling_radius_squared;
        (radius != 0.0).then_some(radius)
    }

    pub(super) fn entity_in_scope(&self, object_id: u16, bucket: i32) -> bool {
        self.entities
            .get(&object_id)
            .is_some_and(|entity| entity.bucket == bucket && entity.state == CloneState::Visible)
    }

    pub(super) fn state_bag_updates(
        &self,
        sent: &mut SentBags,
        initial_player_bags_for: Option<u16>,
        scope: &[BagId],
    ) -> Vec<BagUpdate> {
        let limit = initial_player_bags_for.map_or(u64::MAX, |id| {
            self.players
                .get(&id)
                .map_or(0, |player| player.initial_bag_revision)
        });
        self.bags.updates_in(sent, limit, scope)
    }

    pub(super) fn state_bags(&self) -> &Bags {
        &self.bags
    }

    fn has_bag(&self, id: BagId) -> bool {
        if self.removing_bag(id).is_some() {
            return false;
        }
        match id {
            BagId::Global => true,
            BagId::Player(player) => self.players.contains_key(&player),
            BagId::Entity(id) => self
                .entities
                .get(&id)
                .is_some_and(|entity| entity.state != CloneState::Removed),
        }
    }

    fn client_bag_stamp(&self, player: u16, bag: BagId) -> Option<(u64, Option<i32>)> {
        let generation = self.players.get(&player)?.generation;
        match bag {
            BagId::Player(id) if id == player => Some((generation, None)),
            BagId::Entity(id) => {
                let entity = self.entity(id)?;
                (entity.owner == player && entity.state != CloneState::Removed)
                    .then_some((generation, Some(entity.handle)))
            }
            _ => None,
        }
    }

    fn entity_lockdown(&self, bucket: i32, default: EntityLockdown) -> EntityLockdown {
        self.lockdown.get(&bucket).copied().unwrap_or(default)
    }

    fn admits(&self, lockdown: EntityLockdown, data: &EntityData, requested: bool) -> bool {
        let ambient = (1..=5).contains(&data.population);
        let origin = data.origin;
        match (lockdown, origin.map_object_destroyed) {
            (EntityLockdown::Inactive, _) | (_, Some(true)) => true,
            (EntityLockdown::NoDummy, map_object) => map_object.is_none(),
            (EntityLockdown::Relaxed, _) if ambient => true,
            _ => {
                requested
                    || origin
                        .parachute_owner
                        .is_some_and(|owner| self.entity(owner).is_some())
            }
        }
    }

    fn control_requests_locked(&self, bucket: i32, default: EntityLockdown) -> bool {
        self.disabled_population.contains(&bucket)
            || self.entity_lockdown(bucket, default) == EntityLockdown::Strict
    }
}

impl ScriptWorld {
    pub(super) fn with_object_ids(
        objects: Arc<Mutex<ObjectIds>>,
        config: SharedStartupState,
    ) -> Self {
        let redm = StartupState::read(&config).game_name() == "rdr3";
        Self(Arc::new(SharedWorld {
            data: RwLock::new(World {
                redm,
                ..World::default()
            }),
            objects,
            config: Some(config),
            ..SharedWorld::default()
        }))
    }

    fn default_lockdown(&self) -> EntityLockdown {
        self.0
            .config
            .as_ref()
            .map_or_else(EntityLockdown::default, |config| {
                StartupState::read(config).entity_lockdown()
            })
    }

    pub(crate) fn set_default_lockdown(&self, mode: &[u8]) {
        if let Some(config) = &self.0.config
            && EntityLockdown::from_bucket_mode(mode).is_some()
        {
            StartupState::write(config).set_convar(b"sv_entityLockdown", mode);
        }
    }

    pub(super) fn read(&self) -> RwLockWriteGuard<'_, World> {
        self.0.data.write().expect("OneSync world lock")
    }

    pub(super) fn shared(&self) -> RwLockReadGuard<'_, World> {
        self.0.data.read().expect("OneSync world lock")
    }

    pub(crate) async fn changed(&self) {
        self.0.changed.notified().await;
    }

    #[cfg(test)]
    pub(super) fn object_ids(&self) -> Arc<Mutex<ObjectIds>> {
        Arc::clone(&self.0.objects)
    }

    pub(super) fn release_server_slot(&self, id: u16) {
        self.0
            .objects
            .lock()
            .expect("OneSync object ID lock")
            .release_server(id);
    }

    pub(crate) fn events(&self) -> Vec<WorldEvent> {
        let mut world = self.read();
        let count = world.events.len().min(EVENTS_PER_TICK);
        let events: Vec<_> = world.events.drain(..count).collect();
        for event in &events {
            match event {
                WorldEvent::StateBagWrite(_) => world.pending_client_bag_writes -= 1,
                WorldEvent::Removed(removed) => world.bags.release(&removed.bags),
                _ => {}
            }
        }
        if !world.events.is_empty() {
            self.0.changed.notify_one();
        }
        events
    }

    pub(super) fn notify_scope(&self, observer: u16, player: u16, entered: bool) {
        let mut world = self.read();
        if world.events.len() < MAX_PENDING_EVENTS {
            let departing = if entered {
                None
            } else {
                world
                    .players
                    .get(&player)
                    .and_then(|state| state.last_ped.clone())
            };
            world.events.push_back(WorldEvent::Scope {
                observer,
                player,
                entered,
                departing,
            });
            self.0.changed.notify_one();
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pending_rpc_66;
