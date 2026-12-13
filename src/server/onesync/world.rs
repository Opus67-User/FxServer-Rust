use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use tokio::sync::Notify;

use super::{
    control::{ObjectIds, SERVER_OBJECT_SLOT},
    state_bags::{BagId, BagUpdate, Bags, SentBags, ingress::StateBagPacket},
};

use crate::{
    config::{EntityLockdown, SharedStartupState, StartupState},
    server::script_events::MAX_BLIP_ENTRIES,
};

const FIRST_HANDLE: i32 = 0x2_0000;
const MAX_PENDING_EVENTS: usize = 8192;
const MAX_PENDING_CLIENT_BAG_WRITES: usize = 256;
const EVENTS_PER_TICK: usize = 64;
const MAX_PENDING_CREATIONS: usize = 128;
const CREATION_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const TRAIN_TYPE: u8 = 13;

pub(super) const BOAT_TYPE: u8 = 2;

#[derive(Clone, Default)]
pub(crate) struct ScriptWorld(Arc<SharedWorld>);

#[derive(Default)]
pub(crate) struct ObjectIdCounts {
    pub(crate) used: usize,
    pub(crate) sent: usize,
}

#[derive(Default)]
struct SharedWorld {
    data: Mutex<World>,
    changed: Notify,
    objects: Arc<Mutex<ObjectIds>>,
    config: Option<SharedStartupState>,
}

pub(super) struct World {
    next_handle: i32,
    next_creation: u64,
    next_blip_token: usize,
    blip_sprites: BTreeMap<u32, i32>,
    entities: BTreeMap<u16, Entity>,
    handles: BTreeMap<i32, u16>,
    pending_creations: BTreeMap<u32, PendingCreation>,
    vehicle_seats: BTreeMap<VehicleSeat, SeatOccupants>,
    server_spawns: BTreeMap<u16, ServerSpawn>,
    next_uniqifier: u16,
    players: BTreeMap<u16, Player>,
    disabled_population: BTreeSet<i32>,
    lockdown: BTreeMap<i32, EntityLockdown>,
    pending_removed_handles: BTreeSet<i32>,
    events: VecDeque<WorldEvent>,
    removing: Option<Box<RemovedEntity>>,
    pending_client_bag_writes: usize,
    next_player_generation: u64,
    pending_script_deletions: Vec<i32>,
    rejected: Vec<u16>,
    bags: Bags,
}

impl Default for World {
    fn default() -> Self {
        Self {
            next_handle: FIRST_HANDLE,
            next_creation: 0,
            next_blip_token: 0,
            blip_sprites: BTreeMap::new(),
            entities: BTreeMap::new(),
            handles: BTreeMap::new(),
            pending_creations: BTreeMap::new(),
            vehicle_seats: BTreeMap::new(),
            server_spawns: BTreeMap::new(),
            next_uniqifier: 1,
            players: BTreeMap::new(),
            disabled_population: BTreeSet::new(),
            lockdown: BTreeMap::new(),
            pending_removed_handles: BTreeSet::new(),
            events: VecDeque::new(),
            removing: None,
            pending_client_bag_writes: 0,
            next_player_generation: 0,
            pending_script_deletions: Vec::new(),
            rejected: Vec::new(),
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
}

#[derive(Default)]
struct Player {
    generation: u64,
    initial_bag_revision: u64,
    bucket: i32,
    ped: Option<u16>,
    culling_radius_squared: f32,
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
            Self::Ped => entity_type == 6,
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
    matches!(entity_type, 0..=2 | 4 | 9 | 10 | 12 | 13)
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

#[derive(Default)]
pub(super) struct EntityData {
    pub(super) coordinates: Coordinates,
    pub(super) exiting_vehicle: Option<u16>,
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
    Scope {
        observer: u16,
        player: u16,
        entered: bool,
    },
    StateBagWrite(ClientStateBagWrite),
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
    fn player_focus_position(&self, player: u16) -> Option<[f32; 3]> {
        let entity = self.entity(self.players.get(&player)?.ped?)?;
        let sync = entity.player_sync;
        let position = || {
            sync.vehicle
                .and_then(|vehicle| self.entity(vehicle))
                .filter(|entity| entity.kind != 1 && entity.state != CloneState::Removed)
                .map_or(sync.position, |vehicle| vehicle.coordinates.position)
        };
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
    ) {
        if previous != current
            && let Some(previous) = previous
            && let Some(known) = self.vehicle_seats.get_mut(&previous)
            && known.current == Some(ped)
        {
            known.current = None;
        }
        if let Some(current) = current
            && self
                .entities
                .get(&current.vehicle)
                .is_some_and(|entity| entity.kind == 2)
        {
            let slot = self.vehicle_seats.entry(current).or_default();
            if slot.current.is_none() {
                slot.current = Some(ped);
                slot.last = Some(ped);
            }
        }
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
        self.live_entity(handle)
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
        self.removing_bag(id)
            .map_or(&self.bags, |removed| &removed.bags)
    }

    fn rpc_entity(&self, handle: i32) -> Option<Entity> {
        self.live_entity(handle).copied()
    }

    fn rpc_pending_creation(&self, handle: i32) -> Option<(u32, &PendingCreation)> {
        self.pending_creations.iter().find_map(|(&token, pending)| {
            (pending.handle == handle && pending.expires > Instant::now())
                .then_some((token, pending))
        })
    }

    pub(super) fn entity(&self, object_id: u16) -> Option<Entity> {
        self.entities.get(&object_id).copied()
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
        visible: impl Fn(BagId) -> bool,
    ) -> Vec<BagUpdate> {
        let limit = initial_player_bags_for.map_or(u64::MAX, |id| {
            self.players
                .get(&id)
                .map_or(0, |player| player.initial_bag_revision)
        });
        self.bags.updates(sent, limit, visible)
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
        Self(Arc::new(SharedWorld {
            objects,
            config: Some(config),
            ..SharedWorld::default()
        }))
    }

    pub(super) fn read(&self) -> MutexGuard<'_, World> {
        self.0.data.lock().expect("OneSync world lock")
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

    pub(super) fn add_player(&self, id: u16) {
        let mut world = self.read();
        let generation = world.next_player_generation;
        let initial_bag_revision = world.bags.revision();
        if let std::collections::btree_map::Entry::Vacant(entry) = world.players.entry(id) {
            entry.insert(Player {
                generation,
                initial_bag_revision,
                ..Player::default()
            });
            world.next_player_generation += 1;
        }
    }

    pub(super) fn remove_player(&self, id: u16) {
        let mut world = self.read();
        world.players.remove(&id);
        for entity in world.entities.values_mut() {
            if entity.first_owner == Some(id) {
                entity.first_owner = None;
            }
        }
        world.bags.remove(BagId::Player(id));
        world
            .pending_creations
            .retain(|_, pending| pending.owner != Some(id));
    }

    pub(super) fn note_first_owner_drop(&self, owner: u16) {
        let mut world = self.read();
        let mut deleted = Vec::new();
        for entity in world.entities.values_mut() {
            if entity.first_owner == Some(owner) {
                entity.first_owner = None;
                entity.first_owner_dropped = true;
                if entity.orphan_mode == OrphanMode::DeleteOnFirstOwnerDrop {
                    deleted.push(entity.object_id);
                }
            }
        }
        for id in deleted {
            world.mark_removed(id);
        }
    }

    pub(crate) fn reserve_vehicle(&self, position: [f32; 3]) -> Option<(u32, i32, u16)> {
        let (token, handle, target) = self.reserve_near(CreationKind::Vehicle, position)?;
        Some((token, handle, target?))
    }

    pub(crate) fn reserve_object(&self, position: [f32; 3]) -> Option<(u32, i32, Option<u16>)> {
        self.reserve_near(CreationKind::Object, position)
    }

    fn reserve_near(
        &self,
        kind: CreationKind,
        [x, y, z]: [f32; 3],
    ) -> Option<(u32, i32, Option<u16>)> {
        self.reserve_creation(kind, |world| {
            world.players.keys().copied().min_by(|first, second| {
                let distance = |id| {
                    world
                        .player_focus_position(id)
                        .map_or(f32::INFINITY, |[a, b, c]| {
                            (x - a).powi(2) + (y - b).powi(2) + (z - c).powi(2)
                        })
                };
                distance(*first).total_cmp(&distance(*second))
            })
        })
    }

    pub(crate) fn reserve_ped_rpc(&self) -> Option<(u32, i32, Option<u16>)> {
        self.reserve_creation(CreationKind::Ped, |world| {
            world
                .players
                .iter()
                .find(|(_, player)| player.ped.is_some())
                .map(|(&id, _)| id)
        })
    }

    fn reserve_creation(
        &self,
        kind: CreationKind,
        select: impl FnOnce(&World) -> Option<u16>,
    ) -> Option<(u32, i32, Option<u16>)> {
        let mut world = self.read();
        let now = Instant::now();
        world
            .pending_creations
            .retain(|_, pending| pending.expires > now);
        if world.pending_creations.len() >= MAX_PENDING_CREATIONS {
            return None;
        }
        let target = select(&world);
        if target.is_none() && !matches!(kind, CreationKind::Ped) {
            return None;
        }
        let token = getrandom::u32().ok()? & 0x7fff_ffff;
        if token == 0 || world.pending_creations.contains_key(&token) {
            return None;
        }
        let handle = world.next_handle;
        world.next_handle = handle.checked_add(1)?;
        world.pending_creations.insert(
            token,
            PendingCreation {
                kind,
                handle,
                owner: target,
                expires: now + CREATION_TIMEOUT,
            },
        );
        Some((token, handle, target))
    }

    pub(crate) fn release_creation(&self, token: u32) {
        self.read().pending_creations.remove(&token);
    }

    pub(crate) fn spawn(
        &self,
        model: u32,
        kind: SpawnKind,
        transform: [f32; 4],
        resource: u32,
    ) -> Option<i32> {
        let [x, y, z, heading] = transform;
        if !(-27648.0..27648.0).contains(&x)
            || !(-27648.0..27648.0).contains(&y)
            || !(-1700.0..2716.0).contains(&z)
            || !heading.is_finite()
        {
            return None;
        }
        let mut world = self.read();
        if world.events.len() >= MAX_PENDING_EVENTS {
            return None;
        }
        let handle = world.next_handle;
        let next_handle = handle.checked_add(1)?;
        let random_seed = getrandom::u32().ok()? as u16;
        let object_id = self
            .0
            .objects
            .lock()
            .expect("OneSync object ID lock")
            .reserve_server(|id| world.entities.contains_key(&id))?;
        let uniqifier = world.next_uniqifier;
        world.next_uniqifier = uniqifier.wrapping_add(1);
        world.next_handle = next_handle;
        let creation = world.next_creation;
        world.next_creation += 1;
        world.entities.insert(
            object_id,
            Entity {
                handle,
                object_id,
                owner: 0,
                kind: match kind {
                    SpawnKind::Object { .. } => 3,
                    SpawnKind::Ped => 1,
                    _ => 2,
                },
                bucket: 0,
                player: false,
                first_owner: None,
                first_owner_dropped: false,
                server_created: true,
                net_type: kind.wire_type(),
                model,
                population: if matches!(kind, SpawnKind::Object { .. }) {
                    0
                } else {
                    7
                },
                velocity: [0.0; 3],
                angular_velocity: [0.0; 3],
                rotation: [0.0, 0.0, heading],
                desired_heading: if matches!(kind, SpawnKind::Ped) {
                    heading
                } else {
                    0.0
                },
                health: Health::default(),
                flags: EntityFlags {
                    script_hash: Some(resource),
                    ..EntityFlags::default()
                },
                appearance: VehicleAppearance::default(),
                train: (kind.wire_type() == TRAIN_TYPE).then(TrainState::default),
                coordinates: Coordinates {
                    has_position: true,
                    position: [x, y, z],
                    seat: None,
                },
                player_sync: PlayerSync::default(),
                last_vehicle: None,
                creation,
                culling_radius_squared: 0.0,
                orphan_mode: OrphanMode::Default,
                remote_scene_permission: 0,
                ignores_control_filter: false,
                state: CloneState::Visible,
                created_at: Instant::now(),
                script_delete_requested: false,
            },
        );
        world.handles.insert(handle, object_id);
        world.server_spawns.insert(
            object_id,
            ServerSpawn {
                object_id,
                model,
                kind,
                transform,
                resource,
                uniqifier,
                random_seed,
            },
        );
        world.events.push_back(WorldEvent::ServerCreated(handle));
        self.0.changed.notify_one();
        Some(handle)
    }

    pub(super) fn take_server_spawns(&self) -> Vec<ServerSpawn> {
        std::mem::take(&mut self.read().server_spawns)
            .into_values()
            .collect()
    }

    pub(crate) fn request_entity_deletion(&self, handle: i32) {
        let mut world = self.read();
        world.request_entity_deletion(handle);
    }

    pub(crate) fn clear_area(&self, [x1, y1, x2, y2]: [f32; 4]) {
        let mut world = self.read();
        let matches: Vec<_> = world
            .entities
            .values()
            .filter(|entity| !entity.player && entity.state != CloneState::Removed)
            .filter_map(|entity| {
                let [x, y, _] = world.entity_position(entity);
                (x >= x1 && y >= y1 && x < x2 && y < y2).then_some(entity.handle)
            })
            .collect();
        for handle in matches {
            world.request_entity_deletion(handle);
        }
    }

    pub(crate) fn object_id_counts(&self) -> (ObjectIdCounts, BTreeMap<u16, ObjectIdCounts>) {
        let world = self.read();
        let objects = self.0.objects.lock().expect("OneSync object ID lock");
        let mut global = ObjectIdCounts {
            used: world.entities.len(),
            sent: 0,
        };
        let mut clients: BTreeMap<u16, ObjectIdCounts> = BTreeMap::new();
        for (id, reservation) in objects.reservations() {
            let entity = world.entities.get(&id);
            let owner = if reservation == SERVER_OBJECT_SLOT {
                let Some(entity) = entity else {
                    continue;
                };
                entity.owner
            } else {
                reservation
            };
            global.sent += 1;
            if owner != 0 {
                let counts = clients.entry(owner).or_default();
                counts.sent += 1;
                counts.used += usize::from(entity.is_some());
            }
        }
        (global, clients)
    }

    pub(crate) fn delete_train(&self, handle: i32) {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return;
        };
        let Some(initial) = world.entity(id) else {
            return;
        };
        world.mark_removed(id);
        let Some(state) = initial.train else {
            return;
        };
        let next = if state.is_engine {
            state.backward
        } else {
            state.engine
        };
        if !state.is_engine && next == id {
            return;
        }
        let mut visited = BTreeSet::new();
        let mut cursor = next;
        while cursor != 0 && visited.insert(cursor) {
            let Some(carriage) = world
                .entity(cursor)
                .filter(|entity| entity.net_type == TRAIN_TYPE)
            else {
                break;
            };
            world.mark_removed(cursor);
            cursor = carriage.train.map_or(0, |train| train.backward);
        }
    }

    pub(crate) fn set_entity_orphan_mode(&self, handle: i32, mode: OrphanMode) {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return;
        };
        if let Some(entity) = world.entities.get_mut(&id) {
            entity.orphan_mode = mode;
            if mode == OrphanMode::DeleteOnFirstOwnerDrop && entity.first_owner_dropped {
                world.mark_removed(id);
            }
        }
    }

    pub(crate) fn set_remote_scene_permission(&self, handle: i32, permission: u8) -> bool {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return false;
        };
        let Some(entity) = world.entities.get_mut(&id) else {
            return false;
        };
        if entity.state == CloneState::Removed {
            return false;
        }
        entity.remote_scene_permission = permission;
        true
    }

    pub(crate) fn set_control_filter_override(&self, handle: i32, ignore: bool) -> bool {
        let mut world = self.read();
        let Some(id) = world.handles.get(&handle).copied() else {
            return false;
        };
        let Some(entity) = world.entities.get_mut(&id) else {
            return false;
        };
        if entity.state == CloneState::Removed {
            return false;
        }
        entity.ignores_control_filter = ignore;
        true
    }

    pub(super) fn allows_control_request(
        &self,
        sender: u16,
        id: u16,
        filter: RequestControlFilter,
        settle_ms: i32,
        lockdown: EntityLockdown,
    ) -> bool {
        let world = self.read();
        let Some(entity) = world.entities.get(&id) else {
            return false;
        };
        if entity.state != CloneState::Visible
            || entity.player
            || world.player_bucket(sender) != Some(entity.bucket)
        {
            return false;
        }
        if entity.ignores_control_filter {
            return true;
        }
        if world.control_requests_locked(entity.bucket, lockdown) {
            return false;
        }
        let player_occupied = is_vehicle(entity.net_type)
            && world
                .vehicle_seats
                .range(
                    VehicleSeat {
                        vehicle: id,
                        index: 0,
                    }..=VehicleSeat {
                        vehicle: id,
                        index: u8::MAX,
                    },
                )
                .any(|(_, occupants)| {
                    occupants
                        .current
                        .and_then(|handle| world.handles.get(&handle))
                        .and_then(|object| world.entities.get(object))
                        .is_some_and(|ped| ped.player && ped.state == CloneState::Visible)
                });
        let settled = entity.created_at.elapsed() >= Duration::from_millis(settle_ms.max(0) as u64);
        filter.allows(player_occupied, settled)
    }

    pub(super) fn allows_scene_entities(
        &self,
        sender: u16,
        mut participants: impl Iterator<Item = u16>,
    ) -> bool {
        let world = self.read();
        participants.all(|id| {
            world.entities.get(&id).is_none_or(|entity| {
                entity.owner == 0 || entity.owner == sender || entity.remote_scene_permission != 0
            })
        })
    }

    pub(super) fn add_entity(
        &self,
        object_id: u16,
        owner: u16,
        entity_type: u8,
        creation_token: u32,
        data: EntityData,
    ) -> Result<(), EntityAdmissionError> {
        let default_lockdown = self
            .0
            .config
            .as_ref()
            .map_or_else(EntityLockdown::default, |config| {
                StartupState::read(config).entity_lockdown()
            });
        let mut world = self.read();
        if world.events.len() >= MAX_PENDING_EVENTS {
            return Err(EntityAdmissionError::Unavailable);
        }
        let bucket = world
            .player_bucket(owner)
            .ok_or(EntityAdmissionError::Unavailable)?;
        let reserved = world
            .pending_creations
            .get(&creation_token)
            .filter(|pending| pending.expires > Instant::now());
        let player = entity_type == 11;
        if !player && reserved.is_none() {
            match world.entity_lockdown(bucket, default_lockdown) {
                EntityLockdown::Strict => return Err(EntityAdmissionError::Lockdown),
                EntityLockdown::Relaxed if !(1..=5).contains(&data.population) => {
                    return Err(EntityAdmissionError::Lockdown);
                }
                _ => {}
            }
        }
        let handle = match reserved {
            Some(pending)
                if pending.owner.is_none_or(|target| target == owner)
                    && pending.kind.accepts(entity_type) =>
            {
                let handle = pending.handle;
                world.pending_creations.remove(&creation_token);
                handle
            }
            Some(_) => return Err(EntityAdmissionError::Unavailable),
            None => {
                let handle = world.next_handle;
                world.next_handle = handle
                    .checked_add(1)
                    .ok_or(EntityAdmissionError::Unavailable)?;
                handle
            }
        };
        let kind = match entity_type {
            6 | 11 => 1,
            3 | 5 | 7 => 3,
            vehicle if is_vehicle(vehicle) => 2,
            _ => 0,
        };
        let creation = world.next_creation;
        world.next_creation += 1;
        world.entities.insert(
            object_id,
            Entity {
                handle,
                object_id,
                owner,
                first_owner: Some(owner),
                kind,
                net_type: entity_type,
                bucket,
                model: data.model,
                population: data.population,
                velocity: data.velocity,
                angular_velocity: data.angular_velocity,
                rotation: data.rotation,
                desired_heading: data.desired_heading,
                health: data.health,
                flags: data.flags,
                appearance: data.appearance,
                train: data.train,
                player,
                culling_radius_squared: 0.0,
                first_owner_dropped: false,
                server_created: false,
                orphan_mode: OrphanMode::Default,
                remote_scene_permission: 0,
                ignores_control_filter: false,
                state: CloneState::Pending,
                script_delete_requested: false,
                creation,
                created_at: Instant::now(),
                coordinates: data.coordinates,
                player_sync: data.player_sync,
                last_vehicle: data.exiting_vehicle,
            },
        );
        world.update_seat(handle, None, data.coordinates.seat);
        world.handles.insert(handle, object_id);
        if player && let Some(state) = world.players.get_mut(&owner) {
            state.ped = Some(object_id);
        }
        world.events.push_back(WorldEvent::Creating(handle));
        self.0.changed.notify_one();
        Ok(())
    }

    pub(super) fn update_entity(&self, object_id: u16, data: EntityData) {
        let mut world = self.read();
        if let Some(entity) = world.entities.get_mut(&object_id) {
            let previous = entity.coordinates.seat;
            let current = data.coordinates.seat;
            if current.is_none() {
                entity.last_vehicle = data
                    .exiting_vehicle
                    .or(previous.map(|seat| seat.vehicle))
                    .or(entity.last_vehicle);
            }
            entity.coordinates = data.coordinates;
            entity.model = data.model;
            entity.population = data.population;
            entity.velocity = data.velocity;
            entity.angular_velocity = data.angular_velocity;
            entity.rotation = data.rotation;
            entity.desired_heading = data.desired_heading;
            entity.health = data.health;
            entity.flags = data.flags;
            entity.appearance = data.appearance;
            entity.player_sync = data.player_sync;
            entity.train = data.train;
            let handle = entity.handle;
            world.update_seat(handle, previous, current);
        }
    }

    pub(crate) fn entity_coordinates(&self, handle: i32) -> Option<[f32; 3]> {
        let world = self.read();
        let entity = world.script_entity(handle)?;
        Some(world.entity_position(entity))
    }

    pub(crate) fn entities_in_radius(
        &self,
        origin: [f32; 3],
        radius: f32,
        kind: i32,
        sort_by_distance: bool,
        models: &BTreeSet<i32>,
    ) -> Vec<i32> {
        if !(1..=3).contains(&kind) {
            return Vec::new();
        }
        let world = self.read();
        let limit = radius * radius;
        let [ox, oy, oz] = origin;
        let mut matches: Vec<_> = world
            .entities
            .values()
            .filter(|entity| {
                i32::from(entity.kind) == kind
                    && entity.state != CloneState::Removed
                    && (models.is_empty() || models.contains(&(entity.model as i32)))
            })
            .filter_map(|entity| {
                let [x, y, z] = world.entity_position(entity);
                let [dx, dy, dz] = [x - ox, y - oy, z - oz];
                let distance = dx * dx + dy * dy + dz * dz;
                if distance >= limit {
                    return None;
                }
                Some((entity.creation, entity.handle, distance))
            })
            .collect();
        matches.sort_unstable_by_key(|&(creation, _, _)| creation);
        if sort_by_distance {
            matches.sort_by(|left, right| left.2.total_cmp(&right.2));
        }
        matches.into_iter().map(|(_, handle, _)| handle).collect()
    }

    pub(crate) fn colshape_samples(&self) -> Vec<(i32, u8, [f32; 3])> {
        self.read()
            .entities
            .values()
            .filter(|entity| entity.state == CloneState::Visible && entity.coordinates.has_position)
            .map(|entity| (entity.handle, entity.net_type, entity.coordinates.position))
            .collect()
    }

    pub(super) fn transfer_entity(&self, object_id: u16, owner: u16) {
        if let Some(entity) = self.read().entities.get_mut(&object_id) {
            entity.owner = owner;
        }
    }

    pub(super) fn remove_entity(&self, object_id: u16) {
        let mut world = self.read();
        world.server_spawns.remove(&object_id);
        if let Some(mut entity) = world.entities.remove(&object_id) {
            entity.coordinates.position = world.entity_position(&entity);
            world.update_seat(entity.handle, entity.coordinates.seat, None);
            if entity.kind == 2 {
                world
                    .vehicle_seats
                    .retain(|seat, _| seat.vehicle != object_id);
                for ped in world
                    .entities
                    .values_mut()
                    .filter(|entity| entity.kind == 1)
                {
                    if ped
                        .coordinates
                        .seat
                        .is_some_and(|seat| seat.vehicle == object_id)
                    {
                        ped.coordinates.seat = None;
                    }
                    if ped.last_vehicle == Some(object_id) {
                        ped.last_vehicle = None;
                    }
                }
            }
            world.handles.remove(&entity.handle);
            if let Some(player) = world.players.get_mut(&entity.owner)
                && player.ped == Some(object_id)
            {
                player.ped = None;
            }
            if world.events.len() < MAX_PENDING_EVENTS {
                if entity.state == CloneState::Removed {
                    world.pending_removed_handles.insert(entity.handle);
                }
                let bags = world.bags.detach(BagId::Entity(object_id));
                world
                    .events
                    .push_back(WorldEvent::Removed(Box::new(RemovedEntity {
                        entity,
                        bags,
                    })));
                self.0.changed.notify_one();
            } else {
                world.bags.remove(BagId::Entity(object_id));
            }
        }
    }

    pub(crate) fn with_removed_entity<T>(
        &self,
        removed: Box<RemovedEntity>,
        dispatch: impl FnOnce(i32) -> T,
    ) -> T {
        let handle = removed.entity.handle;
        let previous = {
            let mut world = self.read();
            world.pending_removed_handles.remove(&handle);
            world.removing.replace(removed)
        };
        let result = dispatch(handle);
        self.read().removing = previous;
        result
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
            world.events.push_back(WorldEvent::Scope {
                observer,
                player,
                entered,
            });
            self.0.changed.notify_one();
        }
    }

    pub(crate) fn resolve_creation(&self, handle: i32, allowed: bool) -> bool {
        let mut world = self.read();
        let Some(object) = world.handles.get(&handle).copied() else {
            return false;
        };
        let entity = world
            .entities
            .get_mut(&object)
            .expect("mapped OneSync entity");
        if entity.state != CloneState::Pending {
            return false;
        }
        entity.state = if allowed || entity.player {
            CloneState::Visible
        } else {
            CloneState::Removed
        };
        if entity.state == CloneState::Removed {
            world.rejected.push(object);
        }
        allowed
    }

    pub(super) fn take_script_removals(&self) -> Vec<u16> {
        let mut world = self.read();
        for handle in std::mem::take(&mut world.pending_script_deletions) {
            if let Some(id) = world.handles.get(&handle).copied() {
                world.mark_removed(id);
            }
        }
        std::mem::take(&mut world.rejected)
            .into_iter()
            .filter(|id| {
                world
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.state == CloneState::Removed)
            })
            .collect()
    }

    pub(crate) fn entity_marked_as_no_longer_needed(&self, handle: i32) -> Option<bool> {
        let world = self.read();
        if world.pending_removed_handles.contains(&handle) {
            return Some(true);
        }
        let entity = world
            .script_entity(handle)
            .or_else(|| world.entities.get(world.handles.get(&handle)?))?;
        Some(entity.state == CloneState::Removed || entity.population == 5)
    }

    pub(crate) fn entity_for_handle(&self, handle: i32) -> Option<Entity> {
        self.read().rpc_entity(handle)
    }

    pub(crate) fn script_entity(&self, handle: i32) -> Option<Entity> {
        self.read().script_entity(handle).copied()
    }

    pub(crate) fn ped_vehicle(&self, ped: Entity, last: bool) -> Option<i32> {
        let id = if last {
            ped.last_vehicle?
        } else {
            ped.coordinates.seat?.vehicle
        };
        let vehicle = self.entity_for_object(id)?;
        (vehicle.kind == 2).then_some(vehicle.handle)
    }

    pub(crate) fn seat_ped(&self, vehicle: Entity, seat: u8, last: bool) -> Option<i32> {
        let world = self.read();
        let occupants = world.vehicle_seats.get(&VehicleSeat {
            vehicle: vehicle.object_id,
            index: seat,
        })?;
        let ped_handle = if last {
            occupants.last
        } else {
            occupants.current
        }?;
        let ped = world.entities.get(world.handles.get(&ped_handle)?)?;
        (ped.kind == 1 && ped.state != CloneState::Removed).then_some(ped.handle)
    }

    pub(crate) fn entity_for_object(&self, object_id: u16) -> Option<Entity> {
        self.read()
            .entity(object_id)
            .filter(|entity| entity.state != CloneState::Removed)
    }

    pub(crate) fn entity_pool(&self, kind: u8) -> Vec<i32> {
        let mut entries: Vec<_> = self
            .read()
            .entities
            .values()
            .filter(|entity| entity.kind == kind && entity.state != CloneState::Removed)
            .map(|entity| (entity.creation, entity.handle))
            .collect();
        entries.sort_unstable();
        entries.into_iter().map(|(_, handle)| handle).collect()
    }

    pub(crate) fn has_rpc_context(&self, handle: i32) -> bool {
        self.rpc_target(handle).is_some()
    }

    pub(crate) fn rpc_entity_argument(&self, handle: i32) -> Option<u32> {
        let world = self.read();
        if let Some(entity) = world.rpc_entity(handle) {
            return Some(u32::from(entity.object_id));
        }
        let (token, _) = world.rpc_pending_creation(handle)?;
        Some(token | 0x8000_0000)
    }

    pub(super) fn rpc_target(&self, handle: i32) -> Option<RpcTarget> {
        let world = self.read();
        if let Some(entity) = world.rpc_entity(handle) {
            return Some(if entity.owner == 0 {
                RpcTarget::Ownerless
            } else {
                RpcTarget::Peer {
                    owner: entity.owner,
                    context: u32::from(entity.object_id),
                }
            });
        }

        let (token, pending) = world.rpc_pending_creation(handle)?;
        Some(RpcTarget::Peer {
            owner: pending.owner?,
            context: token | 0x8000_0000,
        })
    }

    pub(crate) fn blip_entity_context(&self, handle: i32) -> Option<u32> {
        let world = self.read();
        if let Some(entity) = world.handles.get(&handle).and_then(|id| world.entity(*id))
            && entity.state != CloneState::Removed
        {
            return Some(u32::from(entity.object_id));
        }
        let (token, _) = world.rpc_pending_creation(handle)?;
        Some(token | 0x8000_0000)
    }

    pub(crate) fn reserve_blip_token(&self) -> Option<u32> {
        let mut world = self.read();
        if world.next_blip_token == MAX_BLIP_ENTRIES {
            return None;
        }
        world.next_blip_token += 1;
        Some(world.next_blip_token as u32)
    }

    pub(crate) fn set_blip_sprite(&self, token: u32, sprite: i32) {
        let mut world = self.read();
        if world.blip_sprites.len() < MAX_BLIP_ENTRIES
            || (1..=MAX_BLIP_ENTRIES as u32).contains(&token)
            || world.blip_sprites.contains_key(&token)
        {
            world.blip_sprites.insert(token, sprite);
        }
    }

    pub(crate) fn blip_sprite(&self, token: u32) -> i32 {
        self.read().blip_sprites.get(&token).copied().unwrap_or(0)
    }

    pub(crate) fn player_ped(&self, player: u16) -> Option<i32> {
        let world = self.read();
        Some(world.entity(world.players.get(&player)?.ped?)?.handle)
    }

    pub(crate) fn player_protection(&self, player: u16) -> Option<PlayerProtection> {
        let world = self.read();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.protection)
    }

    pub(crate) fn player_modifiers(&self, player: u16) -> Option<PlayerModifiers> {
        let world = self.read();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.modifiers)
    }

    pub(crate) fn player_uses_free_camera(&self, player: u16) -> bool {
        let world = self.read();
        world
            .players
            .get(&player)
            .and_then(|player| world.entity(player.ped?))
            .is_some_and(|entity| !matches!(entity.player_sync.camera.focus, CameraFocus::Player))
    }

    pub(crate) fn player_camera_rotation(&self, player: u16) -> Option<[f32; 3]> {
        let world = self.read();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.camera.rotation)
    }

    pub(crate) fn player_voice_proximity_override(&self, player: u16) -> Option<[f32; 3]> {
        let world = self.read();
        let entity = world.entity(world.players.get(&player)?.ped?)?;
        Some(entity.player_sync.voice)
    }

    pub(crate) fn player_focus_position(&self, player: u16) -> Option<[f32; 3]> {
        self.read().player_focus_position(player)
    }

    pub(crate) fn player_bucket(&self, player: u16) -> Option<i32> {
        self.read().player_bucket(player)
    }

    pub(crate) fn player_wanted(&self, player: u16) -> Option<PlayerWanted> {
        let world = self.read();
        let ped = world.players.get(&player)?.ped?;
        Some(world.entity(ped)?.flags.wanted)
    }

    pub(crate) fn set_player_bucket(&self, player: u16, bucket: i32) -> Option<i32> {
        let mut world = self.read();
        let state = world.players.get_mut(&player)?;
        let before = std::mem::replace(&mut state.bucket, bucket);
        if let Some(id) = state.ped
            && let Some(entity) = world.entities.get_mut(&id)
        {
            entity.bucket = bucket;
        }
        Some(before)
    }

    pub(crate) fn set_player_culling_radius(&self, player: u16, radius: f32) -> bool {
        let mut world = self.read();
        let Some(state) = world.players.get_mut(&player) else {
            return false;
        };
        if radius >= 0.0 {
            state.culling_radius_squared = radius * radius;
        }
        true
    }

    pub(crate) fn set_entity_culling_radius(&self, handle: i32, radius: f32) {
        let mut world = self.read();
        if let Some(&id) = world.handles.get(&handle)
            && let Some(entity) = world.entities.get_mut(&id)
            && entity.state != CloneState::Removed
        {
            entity.culling_radius_squared = radius * radius;
        }
    }

    pub(crate) fn set_entity_bucket(&self, handle: i32, bucket: i32) -> Option<i32> {
        let mut world = self.read();
        let object_id = *world.handles.get(&handle)?;
        let entity = world.entities.get_mut(&object_id)?;
        if entity.state == CloneState::Removed {
            return None;
        }
        let before = std::mem::replace(&mut entity.bucket, bucket);
        Some(before)
    }

    pub(super) fn reap_state_bags<'a>(&self, recipients: impl Iterator<Item = &'a SentBags>) {
        self.read().bags.reap_deletions(recipients);
    }

    pub(crate) fn state_bag_value(&self, name: &[u8], key: &[u8]) -> Option<Vec<u8>> {
        let id = BagId::parse(name)?;
        self.read().script_bags(id).get(id, key).map(<[u8]>::to_vec)
    }

    pub(crate) fn state_bag_keys(&self, name: &[u8]) -> Vec<Vec<u8>> {
        BagId::parse(name).map_or_else(Vec::new, |id| self.read().script_bags(id).keys(id))
    }

    pub(crate) fn entity_from_state_bag_name(&self, name: &[u8]) -> Option<Entity> {
        let id = crate::config::console_decimal(name.strip_prefix(b"entity:")?)?;
        let id = u16::try_from(id).ok()?;
        let world = self.read();
        world
            .removing_bag(BagId::Entity(id))
            .map(|removed| removed.entity)
            .or_else(|| {
                world
                    .entity(id)
                    .filter(|entity| entity.state != CloneState::Removed)
            })
    }

    pub(crate) fn can_set_state_bag(&self, name: &[u8], key: &[u8], value: &[u8]) -> bool {
        Bags::valid_write(key, value)
            && BagId::parse(name).is_some_and(|id| self.read().has_bag(id))
    }

    pub(crate) fn set_state_bag(
        &self,
        name: &[u8],
        key: &[u8],
        value: &[u8],
        replicated: bool,
    ) -> bool {
        let Some(id) = BagId::parse(name) else {
            return false;
        };
        let mut world = self.read();
        world.has_bag(id) && world.bags.set(id, key, value, replicated)
    }

    pub(super) fn queue_client_state_bag_write(
        &self,
        player: u16,
        slot: u16,
        packet: StateBagPacket<'_>,
    ) {
        if !Bags::valid_write(packet.key, packet.value) {
            return;
        }
        let Some(bag) = BagId::parse(packet.name) else {
            return;
        };
        let mut world = self.read();
        let Some(stamp) = world.client_bag_stamp(player, bag) else {
            return;
        };
        if world.events.len() >= MAX_PENDING_EVENTS
            || world.pending_client_bag_writes >= MAX_PENDING_CLIENT_BAG_WRITES
        {
            return;
        }
        let name = bag.name();
        if name.as_bytes() != packet.name {
            return;
        }
        world.pending_client_bag_writes += 1;
        world
            .events
            .push_back(WorldEvent::StateBagWrite(ClientStateBagWrite {
                player,
                bag,
                stamp,
                slot,
                name,
                key: packet.key.to_vec(),
                value: packet.value.to_vec(),
            }));
        self.0.changed.notify_one();
    }

    pub(crate) fn can_apply_client_state_bag_write(&self, update: &ClientStateBagWrite) -> bool {
        self.read().client_bag_stamp(update.player, update.bag) == Some(update.stamp)
    }

    pub(crate) fn apply_client_state_bag_write(&self, update: &ClientStateBagWrite) -> bool {
        let mut world = self.read();
        world.client_bag_stamp(update.player, update.bag) == Some(update.stamp)
            && world.bags.set(update.bag, &update.key, &update.value, true)
    }

    pub(crate) fn set_population(&self, bucket: i32, enabled: bool) {
        let mut world = self.read();
        if enabled {
            world.disabled_population.remove(&bucket);
        } else {
            world.disabled_population.insert(bucket);
        }
    }

    pub(crate) fn set_lockdown(&self, bucket: i32, mode: &[u8]) {
        if let Some(mode) = EntityLockdown::from_bucket_mode(mode) {
            self.read().lockdown.insert(bucket, mode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_area_preserves_players_and_excludes_upper_edges() {
        let world = ScriptWorld::default();
        world.add_player(1);
        for (id, kind, position) in [
            (1, 11, [1.0, 2.0, 0.0]),
            (2, 5, [1.0, 2.5, 0.0]),
            (3, 5, [1.5, 2.0, 100.0]),
            (4, 5, [3.0, 2.5, 0.0]),
            (5, 5, [1.5, 4.0, 0.0]),
            (6, 5, [0.5, 3.0, 0.0]),
            (7, 5, [2.0, 3.0, 0.0]),
        ] {
            let data = EntityData {
                coordinates: Coordinates {
                    has_position: true,
                    position,
                    seat: None,
                },
                ..EntityData::default()
            };
            world.add_entity(id, 1, kind, 0, data).unwrap();
            let entity = world.entity_for_object(id).unwrap();
            assert!(world.resolve_creation(entity.handle, true));
        }
        assert_eq!(
            world.set_entity_bucket(world.entity_for_object(7).unwrap().handle, 2),
            Some(0)
        );

        world.clear_area([1.0, 2.0, 3.0, 4.0]);
        world.clear_area([1.0, 2.0, 3.0, 4.0]);
        let mut removed = world.take_script_removals();
        removed.sort_unstable();
        assert_eq!(removed, [2, 3, 7]);
    }

    #[test]
    fn object_id_dump_tracks_grants_client_clones_and_server_slots() {
        let world = ScriptWorld::default();
        world.add_player(1);
        world.add_player(2);
        let objects = world.object_ids();
        let mut ids = objects.lock().unwrap();
        ids.grant(1, 3, |_| false);
        ids.grant(2, 2, |_| false);
        drop(ids);

        let snapshot = || {
            let (global, clients) = world.object_id_counts();
            let pair = |counts: &ObjectIdCounts| (counts.used, counts.sent);
            (pair(&global), pair(&clients[&1]), pair(&clients[&2]))
        };
        assert_eq!(snapshot(), ((0, 5), (0, 3), (0, 2)));

        world.add_entity(1, 1, 5, 0, EntityData::default()).unwrap();
        assert_eq!(snapshot(), ((1, 5), (1, 3), (0, 2)));
        world.remove_entity(1);
        assert_eq!(snapshot(), ((0, 5), (0, 3), (0, 2)));

        let handle = world
            .spawn(1, SpawnKind::Object { dynamic: true }, [0.0; 4], 0)
            .unwrap();
        let id = world.entity_for_handle(handle).unwrap().object_id;
        assert_eq!(snapshot(), ((1, 6), (0, 3), (0, 2)));
        world.transfer_entity(id, 2);
        assert_eq!(snapshot(), ((1, 6), (0, 3), (1, 3)));
        world.remove_entity(id);
        assert_eq!(snapshot(), ((0, 5), (0, 3), (0, 2)));
    }

    #[test]
    fn control_request_policy_tracks_occupants_settlement_and_entity_lifetime() {
        let world = ScriptWorld::default();
        world.add_player(1);
        world.add_player(2);
        let player = EntityData {
            coordinates: Coordinates {
                seat: Some(VehicleSeat {
                    vehicle: 3,
                    index: 1,
                }),
                ..Coordinates::default()
            },
            ..EntityData::default()
        };
        for (id, kind, data) in [
            (3, 0, EntityData::default()),
            (4, 0, EntityData::default()),
            (5, 11, player),
        ] {
            world.add_entity(id, 1, kind, 0, data).unwrap();
            let entity = world.entity_for_object(id).unwrap();
            assert!(world.resolve_creation(entity.handle, true));
        }
        let allows = |id, filter, settle| {
            world.allows_control_request(2, id, filter, settle, EntityLockdown::Inactive)
        };
        assert!(allows(3, RequestControlFilter::SettledPlayer, i32::MAX));
        assert!(!allows(3, RequestControlFilter::SettledPlayer, 0));
        assert!(!allows(3, RequestControlFilter::Player, 0));
        assert!(allows(4, RequestControlFilter::Player, 0));
        let allows_under_global_strict = || {
            world.allows_control_request(
                2,
                4,
                RequestControlFilter::Player,
                0,
                EntityLockdown::Strict,
            )
        };
        assert!(!allows_under_global_strict());
        world.set_lockdown(0, b"inactive");
        assert!(allows_under_global_strict());
        world.set_population(0, false);
        assert!(!allows(4, RequestControlFilter::Player, 0));
        let handle = world.entity_for_object(3).unwrap().handle;
        assert!(world.set_control_filter_override(handle, true));
        assert!(allows(3, RequestControlFilter::All, 0));
        world.set_population(0, true);
        assert!(!allows(4, RequestControlFilter::All, 0));
        assert!(!allows(5, RequestControlFilter::All, 0));
        world.remove_entity(3);
        assert!(!world.set_control_filter_override(handle, true));
        world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
        let replacement = world.entity_for_object(3).unwrap();
        assert!(world.resolve_creation(replacement.handle, true));
        assert!(!allows(3, RequestControlFilter::All, 0));
    }

    #[test]
    fn rpc_creation_tokens_keep_owner_and_type_after_rejected_creates() {
        let world = ScriptWorld::default();
        for (player, altitude) in [(1, 200.0), (2, 20.0)] {
            world.add_player(player);
            world
                .add_entity(
                    player,
                    player,
                    11,
                    0,
                    EntityData {
                        player_sync: PlayerSync {
                            position: [10.0, 10.0, altitude],
                            ..PlayerSync::default()
                        },
                        ..EntityData::default()
                    },
                )
                .unwrap();
        }
        assert_eq!(world.reserve_vehicle([10.0, 10.0, 25.0]).unwrap().2, 2);
        assert_eq!(world.reserve_vehicle([10.0, 10.0, 195.0]).unwrap().2, 1);
        let (token, handle, target) = world.reserve_object([10.0, 10.0, 25.0]).unwrap();
        assert_eq!(target, Some(2));
        assert!(world.entity_for_handle(handle).is_none());
        world.set_lockdown(0, b"strict");
        assert!(
            world
                .add_entity(3, 1, 5, token, EntityData::default())
                .is_err()
        );
        assert!(
            world
                .add_entity(3, 2, 6, token, EntityData::default())
                .is_err()
        );
        world
            .add_entity(3, 2, 5, token, EntityData::default())
            .unwrap();
        assert_eq!(world.entity_for_handle(handle).unwrap().object_id, 3);

        let (token, handle, target) = world.reserve_ped_rpc().unwrap();
        assert_eq!(target, Some(1));
        world.remove_player(1);
        assert!(world.rpc_entity_argument(handle).is_none());
        assert!(
            world
                .add_entity(4, 2, 6, token, EntityData::default())
                .is_err()
        );
    }

    #[test]
    fn remote_scene_permissions_follow_owner_and_reset_on_entity_replacement() {
        let world = ScriptWorld::default();
        world.add_player(1);
        world.add_player(2);
        world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
        world.add_entity(4, 1, 6, 0, EntityData::default()).unwrap();
        assert!(world.allows_scene_entities(1, [3, 4].into_iter()));
        assert!(world.allows_scene_entities(2, [9].into_iter()));
        assert!(!world.allows_scene_entities(2, [3, 4].into_iter()));
        let automobile = world.entity_for_object(3).unwrap();
        let ped = world.entity_for_object(4).unwrap();
        assert!(world.set_remote_scene_permission(automobile.handle, 1));
        assert!(!world.allows_scene_entities(2, [3, 4].into_iter()));
        assert!(world.set_remote_scene_permission(ped.handle, 2));
        assert!(world.allows_scene_entities(2, [3, 4].into_iter()));
        world.remove_entity(4);
        assert!(!world.set_remote_scene_permission(ped.handle, 1));
        assert!(world.allows_scene_entities(2, [3, 4].into_iter()));
        world.add_entity(4, 1, 6, 0, EntityData::default()).unwrap();
        assert!(!world.allows_scene_entities(2, [3, 4].into_iter()));
    }

    #[test]
    fn deletion_flag_survives_detachment_until_its_own_removal_callback() {
        let world = ScriptWorld::default();
        world.add_player(1);
        world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
        let handle = world.entity_for_object(3).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
        world.events();
        let marked = || world.entity_marked_as_no_longer_needed(handle);
        world.request_entity_deletion(handle);
        assert_eq!(marked(), Some(false));
        assert_eq!(world.take_script_removals(), [3]);
        assert_eq!(marked(), Some(true));
        world.remove_entity(3);
        assert!(world.rpc_target(handle).is_none());
        assert!(world.script_entity(handle).is_none());
        assert_eq!(marked(), Some(true));
        let WorldEvent::Removed(snapshot) = world.events().remove(0) else {
            panic!("missing removal");
        };
        world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
        let new = world.entity_for_object(3).unwrap().handle;
        assert_eq!(world.entity_marked_as_no_longer_needed(new), Some(false));
        assert_eq!(marked(), Some(true));
        world.with_removed_entity(snapshot, |_| assert_eq!(marked(), Some(true)));
        assert_eq!(marked(), None);
    }

    #[test]
    fn removal_callback_reads_only_the_old_generation_of_a_reused_network_id() {
        let world = ScriptWorld::default();
        world.add_player(1);
        let create = || {
            world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
            let entity = world.entity_for_object(3).unwrap();
            assert!(world.resolve_creation(entity.handle, true));
            entity.handle
        };
        let old = create();
        world.events();
        let bag = b"entity:3";
        assert!(world.set_state_bag(bag, b"old", b"before", true));
        world.remove_entity(3);
        let new = create();
        assert_ne!(old, new);
        assert!(world.set_state_bag(bag, b"new", b"after", true));
        let WorldEvent::Removed(snapshot) = world.events().remove(0) else {
            panic!("expected removal first");
        };
        assert!(world.script_entity(old).is_none());
        world.with_removed_entity(snapshot, |handle| {
            assert_eq!(handle, old);
            assert!(world.entity_for_handle(old).is_none());
            assert!(world.rpc_target(old).is_none());
            assert_eq!(world.entity_for_object(3).unwrap().handle, new);
            assert_eq!(world.script_entity(old).unwrap().object_id, 3);
            assert_eq!(world.entity_from_state_bag_name(bag).unwrap().handle, old);
            assert_eq!(world.state_bag_keys(bag), [b"old".to_vec()]);
            assert_eq!(world.state_bag_value(bag, b"old").unwrap(), b"before");
            assert!(world.state_bag_value(bag, b"new").is_none());
            assert!(!world.set_state_bag(bag, b"new", b"overwrite", true));
        });
        assert!(world.script_entity(old).is_none());
        assert_eq!(world.entity_from_state_bag_name(bag).unwrap().handle, new);
        assert_eq!(world.state_bag_keys(bag), [b"new".to_vec()]);
        assert_eq!(world.state_bag_value(bag, b"new").unwrap(), b"after");
    }

    #[test]
    fn client_state_bag_writes_follow_current_ownership_and_entity_lifetime() {
        let world = ScriptWorld::default();
        world.add_player(1);
        world.add_player(2);
        world.add_entity(3, 1, 0, 0, EntityData::default()).unwrap();
        let entity = world.entity_for_object(3).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
        world.events();

        let queue = |player, name| {
            world.queue_client_state_bag_write(
                player,
                129 - player,
                StateBagPacket {
                    name,
                    key: b"test",
                    value: b"\xc3",
                },
            );
        };
        queue(2, b"entity:3");
        queue(1, b"global");
        queue(1, b"player:2");
        queue(1, b"entity:03");
        assert!(world.events().is_empty());

        queue(1, b"entity:3");
        world.transfer_entity(3, 2);
        queue(1, b"entity:3");
        queue(2, b"entity:3");
        let events = world.events();
        let [
            WorldEvent::StateBagWrite(stale),
            WorldEvent::StateBagWrite(current),
        ] = events.as_slice()
        else {
            panic!("expected the previous and current owner writes");
        };
        assert!(!world.can_apply_client_state_bag_write(stale));
        assert!(!world.apply_client_state_bag_write(stale));
        assert!(world.apply_client_state_bag_write(current));
        assert_eq!(
            world.state_bag_value(b"entity:3", b"test"),
            Some(vec![0xc3])
        );
        world.remove_entity(3);
        world.add_entity(3, 2, 0, 0, EntityData::default()).unwrap();
        assert!(!world.apply_client_state_bag_write(current));
        assert_eq!(world.state_bag_value(b"entity:3", b"test"), None);
        world.events();

        queue(2, b"player:2");
        let events = world.events();
        let [WorldEvent::StateBagWrite(previous_session)] = events.as_slice() else {
            panic!("expected one player bag write");
        };
        world.remove_player(2);
        world.add_player(2);
        assert!(!world.apply_client_state_bag_write(previous_session));
        assert_eq!(world.state_bag_value(b"player:2", b"test"), None);
    }
}
