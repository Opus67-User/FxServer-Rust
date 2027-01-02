use std::{
    cell::OnceCell,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, atomic, mpsc},
};

use anyhow::Result;

use crate::config::{MAX_BIG_CLIENTS, MAX_LOCAL_ONESYNC_CLIENTS, SharedStartupState, StartupState};
use crate::hash::rage_hash;

use super::{
    RpcTarget, ScriptEntity, ScriptWorld,
    codec::{self, Ack, ClientClone, ClientPacket, ServerClone},
    control::{self, SERVER_OBJECT_SLOT},
    population::Population,
    state_bags::{BagId, BagUpdate, SentBags, ingress::StateBagPacket},
    world::{CameraFocus, PlayerCamera, ServerSpawn, SpawnKind, World, is_ped, is_vehicle},
};

use super::world::{
    BOAT_TYPE, Coordinates, EntityAdmissionError, EntityData, EntityFlags, EntityOrigin, Health,
    OBJECT_TYPE, PLAYER_TYPE, PlayerSync, TRAIN_TYPE, TrainState, VehicleAppearance, VehicleSeat,
};

use bits::{BitOutput, Bits};
pub(crate) use collision::pack_fog_of_war;
use id_map::IdMap;
use motion::{Footing, Motion, Sighting, Turn};
use schemas::{
    AUTOMOBILE_TREE, BIKE_TREE, BOAT_TREE, DOOR_TREE, HELICOPTER_TREE, OBJECT_TREE, PED_TREE,
    PICKUP_PLACEMENT_TREE, PICKUP_TREE, PLANE_TREE, SUBMARINE_TREE, TRAIN_TREE,
};

mod aircraft;
mod appearance;
mod bits;
mod clones;
mod collision;
mod decoy;
mod entity_data;
mod frames;
mod health;
mod id_map;
mod motion;
mod ownership;
mod ped_state;
mod ped_tasks;
mod player_sync;
mod player_wanted;
mod redm;
mod reports;
mod schemas;
mod scope;
mod spatial;
pub(super) use spatial::SpatialIndex;
mod server_spawns;
mod shot_check;
pub(super) use decoy::Outcome;
pub(super) use server_spawns::spawn_rotation;
pub(in crate::server) use shot_check::ShotThroughWall;
mod sync_tree;
mod train_state;
mod vehicle_state;

const CREATE: u8 = 1;
const UPDATE: u8 = 2;
const MAX_TREE_BITS: usize = 4000 * 8;
const ARQ_HISTORY_FRAMES: u64 = 64;
const RETRY_FRAMES: u64 = 10;
const CREATE_REPEAT_FRAMES: u64 = 50;
const CREATE_REPEATS: u8 = 2;
const RECENT_LOSS_FRAMES: u64 = 500;
const ARQ_RETRY_MILLIS: u64 = 50;
const REMOVAL_RETRY_FRAMES: u64 = 6;
const REMOVAL_SEND_ATTEMPTS: usize = 3;
const REMOVAL_LIFETIME_FRAMES: u64 = 1800;
const MAX_REMOVALS_PER_FRAME: usize = 32;
const MAX_OWNED_ENTITIES: usize = 256;
const MAX_PENDING_REMOVALS: usize = 8191;
const MAX_FRAME_PAYLOAD: usize = 12_000;
pub(super) const STREAM_IN_DISTANCE: f32 = 424.0;
const STREAM_OUT_DISTANCE: f32 = 480.0;
const NEAR_DISTANCE: f32 = 120.0;
const STALE_OWNER_MILLIS: u64 = 10_000;
const PREVIOUS_OWNER_MILLIS: u64 = 1_000;

#[derive(Clone, Copy)]
pub(super) struct ReplicationSettings {
    pub(super) arq: bool,
    distance_culling: bool,
    vehicle_culling: bool,
    pub(super) fog_of_war: bool,
    pub(super) shot_check: bool,
    map_natives: bool,
    decoy_learning: bool,
    random_tests: bool,
    radius_frequency: bool,
    force_migration: bool,
    protect_server_entities: bool,
    pub(super) threads: usize,
    fog_padding: f32,
}

impl Default for ReplicationSettings {
    fn default() -> Self {
        Self {
            arq: false,
            distance_culling: true,
            vehicle_culling: false,
            fog_of_war: false,
            shot_check: false,
            map_natives: false,
            decoy_learning: false,
            random_tests: false,
            radius_frequency: true,
            force_migration: true,
            protect_server_entities: false,
            threads: 1,
            fog_padding: collision::DEFAULT_PADDING,
        }
    }
}

impl ReplicationSettings {
    fn from_state(state: &StartupState) -> Self {
        let enabled = |name| state.convar(name) == Some(b"true");
        Self {
            arq: enabled(b"onesync_automaticresend"),
            distance_culling: enabled(b"onesync_distanceculling"),
            vehicle_culling: enabled(b"onesync_distancecullvehicles"),
            fog_of_war: enabled(b"sv_enablefogofwar"),
            shot_check: enabled(b"sv_shotcheck"),
            map_natives: enabled(b"sv_mapnatives"),
            decoy_learning: enabled(b"sv_decoylearning"),
            random_tests: enabled(b"sv_randomwhtest"),
            radius_frequency: enabled(b"onesync_radiusfrequency"),
            force_migration: enabled(b"onesync_forcemigration"),
            protect_server_entities: enabled(b"sv_protectserverentities"),
            threads: sync_threads(state),
            fog_padding: fog_padding(state),
        }
    }
}

fn fog_padding(state: &StartupState) -> f32 {
    state
        .convar(b"sv_fogofwarpadding")
        .and_then(|value| std::str::from_utf8(value).ok()?.trim().parse::<f32>().ok())
        .filter(|padding| padding.is_finite())
        .map_or(collision::DEFAULT_PADDING, |padding| {
            padding.clamp(0.0, collision::MAX_PADDING)
        })
}

fn sync_threads(state: &StartupState) -> usize {
    static AVAILABLE: std::sync::LazyLock<usize> =
        std::sync::LazyLock::new(|| std::thread::available_parallelism().map_or(1, usize::from));
    state
        .convar(b"sv_syncthreads")
        .and_then(crate::config::console_decimal)
        .and_then(|threads| usize::try_from(threads).ok())
        .unwrap_or(DEFAULT_SYNC_THREADS)
        .clamp(1, *AVAILABLE)
}

#[derive(Default)]
pub(super) struct Replication {
    pub(super) big: bool,
    pub(super) names: BTreeMap<u16, Arc<str>>,
    pub(super) settings: ReplicationSettings,
    collision: Option<collision::CollisionMap>,
    map_collisions: Option<mpsc::Receiver<collision::MapLayers>>,
    maps_loading: Arc<atomic::AtomicBool>,
    maps_changed: bool,
    players: BTreeMap<u16, Player>,
    entities: BTreeMap<u16, Entity>,
    decoys: BTreeMap<u16, decoy::Decoy>,
    learner: decoy::Learner,
    random_tests: decoy::RandomTests,
    decoys_pause: u64,
    trace_enabled: bool,
    script_world: Option<ScriptWorld>,
    retired_server_ids: BTreeSet<u16>,
    extended_ids: bool,
    pub(super) redm: bool,
    frame_work: std::time::Duration,
    shot_work: shot_check::ShotWork,
}

pub(in crate::server) struct SlotEvent {
    pub(in crate::server) player: u16,
    pub(in crate::server) name: Arc<str>,
    pub(in crate::server) slot: u8,
    pub(in crate::server) entered: bool,
}

#[derive(Default)]
struct Player {
    fog_camera: Option<scope::FogCamera>,
    latency: u64,
    footing: Option<Footing>,
    turn: Option<Turn>,
    shots: shot_check::ShotRecord,
    arq_frames: Option<BTreeMap<u64, Vec<SentEntity>>>,
    slot: u16,
    assigned_slots: u128,
    slot_events: Vec<SlotEvent>,
    timestamp: u32,
    client_frame: Option<u32>,
    ack_frame: Option<u32>,
    server_frame: u64,
    last_loss: Option<u64>,
    entity_id: Option<u16>,
    owned: BTreeSet<u16>,
    culled_owned: BTreeSet<u16>,
    removed_clones: BTreeMap<u16, (u32, u16)>,
    visible: IdMap<Visibility>,
    pending_removals: BTreeMap<(u16, u16), PendingRemoval>,
    traced: BTreeSet<(u8, &'static str)>,
}

struct PreviousOwner {
    id: u16,
    migrated_at: u64,
    last_update: Option<u32>,
}

const DEFAULT_SYNC_THREADS: usize = 4;

#[derive(Clone, Copy)]
enum OwnerFrame {
    AtTransfer(u32),
    Received(u32),
}

struct Entity {
    owner: u16,
    owner_frame: Option<OwnerFrame>,
    previous_owner: Option<PreviousOwner>,
    entity_type: u8,
    uniqifier: u16,
    token: u32,
    timestamp: u32,
    revision: u64,
    node_revisions: Option<Box<[u64]>>,
    awaiting_owner: bool,
    last_received: u64,
    server_slot: bool,
    motion: Option<Motion>,
    tree: SyncTree,
}

struct View {
    yaw: (f32, f32),
    pitch: (f32, f32),
}

struct Recipient {
    id: u16,
    bucket: i32,
    focus: Option<[f32; 3]>,
    camera_position: Option<[f32; 3]>,
    view: View,
    custom_radius: bool,
    radius: Option<f32>,
    bypasses_fog: bool,
    hidden: Vec<u16>,
    fog_cameras: [Option<[f32; 3]>; 2],
    fog_origin: OnceCell<[f32; 3]>,
    fog_ahead: OnceCell<Option<[f32; 3]>>,
    fog_turned: Option<[f32; 3]>,
    motion: Option<Motion>,
    settled: bool,
    vehicle: Option<u16>,
}

struct StreamScope<'a> {
    entities: &'a BTreeMap<u16, Entity>,
    big: bool,
    settings: ReplicationSettings,
    collision: Option<collision::MapView<'a>>,
    world: Option<&'a World>,
    population: Option<&'a Population>,
    occupied: &'a BTreeSet<u16>,
    index: Option<&'a SpatialIndex>,
    now_millis: u64,
}

impl Entity {
    fn accepts_owner_frame(&self, frame: Option<u32>, stale: bool) -> bool {
        match (frame, self.owner_frame) {
            (Some(next), Some(OwnerFrame::AtTransfer(last))) => is_newer(next, last),
            (Some(next), Some(OwnerFrame::Received(last))) => next == last || is_newer(next, last),
            _ => !stale,
        }
    }

    fn needs_owner_update(&self) -> bool {
        self.awaiting_owner
            || self
                .previous_owner
                .as_ref()
                .and_then(|owner| owner.last_update)
                .is_some_and(|timestamp| !is_newer(self.timestamp, timestamp))
    }

    fn position_3d(&self) -> Option<[f32; 3]> {
        self.tree
            .decoded_position(self.entity_type)
            .or_else(|| self.position().map(|[x, y]| [x, y, 0.0]))
    }

    fn position(&self) -> Option<[f32; 2]> {
        if let Some(tree) = self.tree.redm {
            return self.tree.redm_position(tree).map(|[x, y, _]| [x, y]);
        }
        match self.entity_type {
            3 => self.tree.door_position(),
            5 => self.tree.object_position(),
            7 => {
                let [x, y, _] = self.tree.coordinates(7, 512.0);
                Some([x, y])
            }
            8 => self
                .tree
                .pickup_placement_position()
                .map(|[x, y, _]| [x, y]),
            vehicle if is_vehicle(vehicle) => self.tree.position(16, 17, false),
            6 => self.tree.position(27, 28, false),
            PLAYER_TYPE => self.tree.position(28, 29, true),
            _ => None,
        }
    }
}

struct SentEntity {
    object_id: u16,
    uniqifier: u16,
    revision: u64,
}

#[derive(Default)]
struct Visibility {
    owner_notice: bool,
    slot: Option<u8>,
    uniqifier: u16,
    sent_frame: u32,
    sent_revision: u32,
    base_frame: u32,
    last_response: u32,
    acknowledged_revision: Option<u32>,
    last_sync_millis: Option<u32>,
    create_frame: Option<u32>,
    create_repeats: u8,
    sighting: Option<Sighting>,
}

impl Visibility {
    fn synced_within(&self, millis: u64, now: u64) -> bool {
        self.last_sync_millis
            .is_some_and(|sent| u64::from((now as u32).wrapping_sub(sent)) < millis)
    }

    fn stays_in_sight(
        &mut self,
        position: Option<[f32; 3]>,
        now: u64,
        in_sight: impl FnOnce() -> bool,
    ) -> bool {
        match (&mut self.sighting, position) {
            (Some(sighting), Some(position)) => sighting.stays(position, now, in_sight),
            (sighting, position) => {
                let seen = in_sight();
                *sighting = position
                    .filter(|_| seen)
                    .map(|position| Sighting::new(position, now));
                seen
            }
        }
    }

    fn reset_delivery(&mut self) {
        self.last_response = self.last_response.max(self.sent_frame);
        self.sent_frame = 0;
        self.acknowledged_revision = None;
    }

    fn baseline(&self, arq: bool) -> Option<(u64, u64)> {
        if self.sent_frame == 0 || self.sent_frame == self.create_frame? {
            return None;
        }
        let (frame, revision) = if arq {
            (self.last_response, self.acknowledged_revision?)
        } else {
            (self.sent_frame, self.sent_revision)
        };
        Some((frame.into(), revision.into()))
    }
}

struct PendingRemoval {
    culled_type: Option<u8>,
    last_sent: Option<u64>,
    last_sent_millis: u64,
    recent_sends: [u64; REMOVAL_SEND_ATTEMPTS],
    retry_now: bool,
    expires: u64,
}

impl PendingRemoval {
    fn awaits_send(&self) -> bool {
        self.retry_now
            || self.last_sent.is_none()
            || (!self.culled_type.is_some_and(is_vehicle)
                && self.recent_sends[REMOVAL_SEND_ATTEMPTS - 1] == 0)
    }

    fn blocks_creation(&self, frame: u64) -> bool {
        if self.culled_type.is_some() {
            return self.retry_now || self.last_sent.is_none();
        }
        self.awaits_send()
            || self
                .last_sent
                .is_some_and(|last| frame - last < REMOVAL_RETRY_FRAMES)
    }

    fn record_send(&mut self, frame: u64, now_millis: u64) {
        self.last_sent_millis = now_millis;
        self.last_sent = Some(frame);
        self.recent_sends.rotate_right(1);
        self.recent_sends[0] = frame;
        self.retry_now = false;
    }
}

impl Player {
    fn can_receive_entities(&self, count: usize) -> bool {
        self.entity_id.is_some() && self.owned.len() + count <= MAX_OWNED_ENTITIES
    }

    fn already_removed(&self, id: u16, generation: u16, frame: Option<u32>) -> bool {
        let (Some(frame), Some(&(removed, previous))) = (frame, self.removed_clones.get(&id))
        else {
            return false;
        };
        if frame == removed {
            generation == previous
        } else {
            !is_newer(frame, removed)
        }
    }

    fn leave_scope(&mut self, object: u16, owner: u16, names: &BTreeMap<u16, Arc<str>>) -> bool {
        let Some(known) = self.visible.remove(&object) else {
            return false;
        };
        self.release_slot(known.slot, owner, names);
        true
    }

    fn release_slot(&mut self, slot: Option<u8>, owner: u16, names: &BTreeMap<u16, Arc<str>>) {
        if let Some(slot) = slot {
            self.assigned_slots &= !(1_u128 << slot);
            self.slot_events.push(SlotEvent {
                player: owner,
                name: names[&owner].clone(),
                slot,
                entered: false,
            });
        }
    }

    fn is_blocking(&self, removal: &PendingRemoval) -> bool {
        self.arq_frames.is_some() || removal.blocks_creation(self.server_frame)
    }

    fn has_pending_removal(&self, id: u16) -> bool {
        self.pending_removals
            .range((id, 0)..=(id, u16::MAX))
            .any(|(_, removal)| self.is_blocking(removal))
    }

    fn blocked_objects(&self) -> Vec<u16> {
        self.pending_removals
            .iter()
            .filter(|(_, removal)| self.is_blocking(removal))
            .map(|(&(id, _), _)| id)
            .collect()
    }

    fn queue_removal(&mut self, object_id: u16, uniqifier: u16, culled_type: Option<u8>) {
        self.pending_removals.insert(
            (object_id, uniqifier),
            PendingRemoval {
                culled_type,
                last_sent: None,
                last_sent_millis: 0,
                recent_sends: [0; REMOVAL_SEND_ATTEMPTS],
                retry_now: false,
                expires: self.server_frame + REMOVAL_LIFETIME_FRAMES,
            },
        );
    }
}

pub(super) struct CloneAckBatch {
    pub(super) frame: Option<u32>,
    pub(super) acks: Vec<Ack>,
    pub(super) transfers: Vec<(u16, u16)>,
}

impl Replication {
    pub(super) fn initialize_settings(&mut self, state: &mut StartupState) -> Result<()> {
        super::event_log::configure(state);
        self.redm = state.game_name() == "rdr3";
        let mut settings = ReplicationSettings::from_state(state);
        if self.redm && settings.fog_of_war {
            settings.fog_of_war = false;
            state.set_convar(b"sv_enableFogOfWar", b"false");
            crate::console::error!("Fog of War needs the GTA V map and stays off for RedM.");
        }
        if self.redm && settings.shot_check {
            settings.shot_check = false;
            state.set_convar(b"sv_shotCheck", b"false");
            crate::console::error!("The shot check needs the GTA V map and stays off for RedM.");
        }
        if self.redm && settings.map_natives {
            settings.map_natives = false;
            state.set_convar(b"sv_mapNatives", b"false");
            crate::console::error!(
                "HasLineOfSight and GetGroundZ need the GTA V map and stay off for RedM."
            );
        }
        if settings.fog_of_war || settings.shot_check || settings.map_natives {
            match collision::CollisionMap::load(&state.server_root) {
                Ok(map) => self.collision = Some(map),
                Err(error) => {
                    settings.fog_of_war = false;
                    settings.shot_check = false;
                    settings.map_natives = false;
                    for name in ["sv_enableFogOfWar", "sv_shotCheck", "sv_mapNatives"] {
                        state.set_convar(name.as_bytes(), b"false");
                    }
                    self.update_settings(settings);
                    return Err(error);
                }
            }
        }
        self.update_settings(settings);
        Ok(())
    }

    pub(super) fn watch_maps(
        &mut self,
        server_root: PathBuf,
    ) -> Option<mpsc::Sender<Vec<PathBuf>>> {
        self.collision.as_ref()?;
        let (resources, changes) = mpsc::channel::<Vec<PathBuf>>();
        let (loaded, updates) = mpsc::channel();
        let loading = Arc::clone(&self.maps_loading);
        let worker = std::thread::Builder::new()
            .name("fog-maps".into())
            .spawn(move || {
                let mut maps = collision::MapCollision::default();
                while let Ok(change) = changes.recv() {
                    loading.store(true, atomic::Ordering::Release);
                    let latest = changes.try_iter().last().unwrap_or(change);
                    if let Some(layers) = maps.update(&server_root, &latest)
                        && loaded.send(layers).is_err()
                    {
                        return;
                    }
                    loading.store(false, atomic::Ordering::Release);
                }
            });
        if let Err(error) = worker {
            crate::console::error!("Fog of War cannot load resource maps: {error}");
            return None;
        }
        self.map_collisions = Some(updates);
        Some(resources)
    }

    pub(super) fn receive_maps(&mut self) {
        if let Some(updates) = &self.map_collisions
            && let Some(layers) = updates.try_iter().last()
            && let Some(map) = &mut self.collision
        {
            map.set_layers(layers);
            self.maps_changed = true;
            for (&object_id, entity) in &self.entities {
                if let Some(position) = entity.map_prop_position() {
                    map.displace_prop(object_id, position);
                }
            }
        }
    }

    pub(super) fn refresh_settings(&mut self, state: &SharedStartupState) {
        super::event_log::configure(&StartupState::read(state));
        let mut settings = ReplicationSettings::from_state(&StartupState::read(state));
        if settings.fog_of_war && self.collision.is_none() {
            settings.fog_of_war = false;
            StartupState::write(state).set_convar(b"sv_enableFogOfWar", b"false");
            crate::console::error!(
                "No collision map loaded. Start with sv_enableFogOfWar true before toggling it live."
            );
        }
        if settings.shot_check && self.collision.is_none() {
            settings.shot_check = false;
            StartupState::write(state).set_convar(b"sv_shotCheck", b"false");
            crate::console::error!(
                "No collision map loaded. Start with sv_shotCheck true before toggling it live."
            );
        }
        if settings.map_natives && self.collision.is_none() {
            settings.map_natives = false;
            StartupState::write(state).set_convar(b"sv_mapNatives", b"false");
            crate::console::error!(
                "No collision map loaded. Start with sv_mapNatives true before toggling it live."
            );
        }
        self.update_settings(settings);
    }

    pub(in crate::server::onesync) fn new(extended_ids: bool) -> Self {
        Self {
            extended_ids,
            ..Self::default()
        }
    }

    pub(in crate::server::onesync) fn set_script_world(&mut self, world: ScriptWorld) {
        let map = self.collision.as_ref();
        world.set_map(map.map(|map| Box::new(map.answers()) as _));
        self.script_world = Some(world);
    }

    pub(in crate::server::onesync) fn player_slot(&self, player: u16) -> Option<u16> {
        self.players.get(&player).map(|peer| peer.slot)
    }

    pub(in crate::server::onesync) fn player_bucket(&self, player: u16) -> Option<i32> {
        self.players.contains_key(&player).then(|| {
            self.script_world
                .as_ref()
                .and_then(|world| world.player_bucket(player))
                .unwrap_or_default()
        })
    }

    pub(in crate::server::onesync) fn active_buckets(&self) -> BTreeSet<i32> {
        let world = self.script_world.as_ref().map(ScriptWorld::shared);
        self.players
            .keys()
            .map(|&player| {
                world
                    .as_ref()
                    .and_then(|world| world.player_bucket(player))
                    .unwrap_or_default()
            })
            .collect()
    }

    pub(super) fn script_world(&self) -> Option<&ScriptWorld> {
        self.script_world.as_ref()
    }

    pub(super) fn snapshot_player_ped(&self, player: u16) -> Option<Arc<ScriptEntity>> {
        self.script_world.as_ref()?.snapshot_player_ped(player)
    }

    pub(in crate::server::onesync) fn player_ped(&self, player: u16) -> Option<i32> {
        self.script_world.as_ref()?.player_ped(player)
    }

    pub(in crate::server::onesync) fn rpc_target(&self, handle: i32) -> Option<RpcTarget> {
        let target = self.script_world.as_ref()?.rpc_target(handle)?;
        if let RpcTarget::Peer { context, .. } = target
            && let Ok(object_id) = u16::try_from(context)
            && self
                .entities
                .get(&object_id)
                .is_some_and(|entity| entity.awaiting_owner)
        {
            return Some(RpcTarget::Ownerless);
        }
        Some(target)
    }

    pub(in crate::server::onesync) fn peers_share_bucket(&self, sender: u16, target: u16) -> bool {
        self.script_world.as_ref().is_none_or(|world| {
            let world = world.shared();
            world.player_bucket(sender) == world.player_bucket(target)
        })
    }

    pub(in crate::server::onesync) fn player_entity_id(&self, id: u16) -> Option<u16> {
        self.players.get(&id)?.entity_id
    }

    pub(in crate::server::onesync) fn owns(&self, player: u16, id: u16) -> bool {
        self.entities
            .get(&id)
            .is_some_and(|entity| entity.owner == player)
    }

    pub(in crate::server::onesync) fn player_relevant_to(&self, sender: u16, target: u16) -> bool {
        let Some(entity_id) = self.player_entity_id(sender) else {
            return false;
        };
        self.players
            .get(&target)
            .is_some_and(|player| player.visible.contains_key(&entity_id))
    }

    pub(in crate::server::onesync) fn unseen_player_in_range(
        &self,
        sender: u16,
        target: u16,
    ) -> bool {
        let world = self.script_world.as_ref().map(ScriptWorld::shared);
        let concealed = self.settings.fog_of_war
            || world
                .as_deref()
                .is_some_and(|world| world.player_hidden(sender));
        if !concealed || !self.players.contains_key(&target) {
            return false;
        }
        let Some((object, entity)) = self
            .player_entity_id(sender)
            .and_then(|id| Some((id, self.entities.get(&id)?)))
        else {
            return false;
        };
        let occupied = BTreeSet::new();
        let scope = StreamScope {
            entities: &self.entities,
            big: self.big,
            settings: self.settings,
            collision: None,
            world: world.as_deref(),
            population: None,
            occupied: &occupied,
            index: None,
            now_millis: 0,
        };
        let recipient = self.recipient(target, world.as_deref(), 0);
        !self.big
            || !self.settings.distance_culling
            || scope.position_allows(
                &recipient,
                &recipient.spot(scope.position(object, entity)),
                scope.radius(&recipient, object),
                true,
            )
    }

    pub(in crate::server::onesync) fn can_request_control(
        &self,
        sender: u16,
        owner: u16,
        id: u16,
    ) -> bool {
        self.entities.get(&id).is_some_and(|entity| {
            entity.owner == owner
                && entity.entity_type != PLAYER_TYPE
                && self.has_seen_entity(sender, id)
                && self.script_world.as_ref().is_none_or(|world| {
                    let world = world.shared();
                    world.player_bucket(sender).is_some_and(|bucket| {
                        world.player_bucket(owner) == Some(bucket)
                            && world.entity_in_scope(id, bucket)
                    })
                })
        })
    }

    pub(in crate::server::onesync) fn can_take_over(
        &self,
        sender: u16,
        owner: u16,
        id: u16,
    ) -> bool {
        self.can_request_control(sender, owner, id)
            && is_vehicle(self.entities[&id].entity_type)
            && !self
                .players
                .keys()
                .any(|&player| player != sender && self.player_vehicle(player) == Some(id))
    }

    fn has_seen_entity(&self, player: u16, id: u16) -> bool {
        self.players.get(&player).is_some_and(|player| {
            !player.has_pending_removal(id)
                && player.visible.get(&id).is_some_and(|visibility| {
                    visibility.create_frame.is_some()
                        && self
                            .entities
                            .get(&id)
                            .is_some_and(|entity| entity.uniqifier == visibility.uniqifier)
                })
        })
    }

    pub(in crate::server::onesync) fn can_forward_control_request(
        &self,
        sender: u16,
        recipient: u16,
        id: u16,
        filter: super::world::RequestControlFilter,
        settle_ms: i32,
        lockdown: crate::config::EntityLockdown,
    ) -> bool {
        if filter == super::world::RequestControlFilter::Off {
            return self.can_request_control(sender, recipient, id);
        }
        self.entities
            .get(&id)
            .is_some_and(|entity| entity.owner == recipient)
            && self.has_seen_entity(sender, id)
            && self.script_world.as_ref().is_some_and(|world| {
                world.allows_control_request(sender, id, filter, settle_ms, lockdown)
            })
    }

    pub(in crate::server::onesync) fn allows_scene_entities(
        &self,
        sender: u16,
        mut participants: impl Iterator<Item = u16>,
    ) -> bool {
        if let Some(world) = &self.script_world {
            world.allows_scene_entities(sender, participants)
        } else {
            participants.all(|id| {
                self.entities
                    .get(&id)
                    .is_none_or(|entity| entity.owner == 0 || entity.owner == sender)
            })
        }
    }

    pub(in crate::server::onesync) fn player_position(&self, player: u16) -> Option<[f32; 2]> {
        let id = self.players.get(&player)?.entity_id?;
        self.entities.get(&id)?.position()
    }

    pub(in crate::server::onesync) fn population_positions(
        &self,
    ) -> impl Iterator<Item = (u16, i32, [f32; 2])> + '_ {
        self.players.keys().filter_map(|&id| {
            Some((
                id,
                self.player_bucket(id)?,
                self.focus_position(id, self.player_vehicle(id))?,
            ))
        })
    }

    fn focus_position(&self, player: u16, vehicle: Option<u16>) -> Option<[f32; 2]> {
        vehicle
            .and_then(|id| self.entities.get(&id))
            .and_then(Entity::position)
            .or_else(|| self.player_position(player))
    }

    pub(in crate::server::onesync) fn set_trace(&mut self, enabled: bool) {
        self.trace_enabled = enabled;
    }

    fn update_settings(&mut self, settings: ReplicationSettings) {
        if self.settings.fog_of_war
            && !settings.fog_of_war
            && let Some(map) = self.collision.as_mut()
        {
            map.clear_cache();
            for player in self.players.values_mut() {
                player.fog_camera = None;
                player.footing = None;
                player.turn = None;
            }
        }
        if self.settings.shot_check && !settings.shot_check {
            for player in self.players.values_mut() {
                player.shots.forget_positions();
            }
            if !settings.fog_of_war
                && let Some(map) = self.collision.as_mut()
            {
                map.clear_cache();
            }
        }
        if self.settings.arq != settings.arq {
            for player in self.players.values_mut() {
                player.arq_frames = settings.arq.then(BTreeMap::new);
                for known in player.visible.values_mut() {
                    known.reset_delivery();
                }
            }
        }
        if let Some(map) = &mut self.collision {
            map.set_padding(settings.fog_padding);
        }
        self.settings = settings;
    }

    #[cfg(test)]
    pub(in crate::server::onesync) fn add_peer(&mut self, net_id: u16) {
        self.add_peer_at(net_id, u16::MAX - net_id);
    }

    pub(in crate::server::onesync) fn add_peer_at(&mut self, net_id: u16, slot: u16) {
        let limit = if self.big {
            MAX_BIG_CLIENTS
        } else {
            MAX_LOCAL_ONESYNC_CLIENTS
        };
        if self.players.len() < usize::from(limit) {
            self.players.entry(net_id).or_insert_with(|| Player {
                slot,
                arq_frames: self.settings.arq.then(BTreeMap::new),
                ..Player::default()
            });
            if let Some(world) = &self.script_world {
                world.add_player(net_id);
            }
        }
    }

    pub(in crate::server::onesync) fn take_slot_events(&mut self, net_id: u16) -> Vec<SlotEvent> {
        self.players
            .get_mut(&net_id)
            .map(|p| std::mem::take(&mut p.slot_events))
            .unwrap_or_default()
    }

    fn player_vehicle(&self, player: u16) -> Option<u16> {
        let id = self.players.get(&player)?.entity_id?;
        self.entities.get(&id)?.seated_in(&self.entities)
    }

    pub(in crate::server::onesync) fn id_is_pending(&self, id: u16) -> bool {
        self.players
            .values()
            .any(|player| player.has_pending_removal(id))
    }

    pub(in crate::server::onesync) fn reap_state_bags<'a>(
        &self,
        recipients: impl Iterator<Item = &'a SentBags>,
    ) {
        if let Some(world) = &self.script_world {
            world.reap_state_bags(recipients);
        }
    }

    pub(in crate::server::onesync) fn queue_state_bag_write(
        &self,
        player: u16,
        slot: u16,
        packet: StateBagPacket<'_>,
    ) {
        if let Some(world) = &self.script_world {
            world.queue_client_state_bag_write(player, slot, packet);
        }
    }

    #[cfg(test)]
    pub(in crate::server::onesync) fn state_bag_updates(
        &self,
        player: u16,
        sent: &mut SentBags,
    ) -> Vec<BagUpdate> {
        self.state_bag_updates_from(&self.bag_holders(), player, sent)
    }

    pub(in crate::server::onesync) fn state_bag_updates_from(
        &self,
        holders: &BagHolders,
        player: u16,
        sent: &mut SentBags,
    ) -> Vec<BagUpdate> {
        let (Some(world), Some(client)) = (&self.script_world, self.players.get(&player)) else {
            return Vec::new();
        };
        let world = world.shared();
        let scope = self.state_bag_scope(holders, player, client, &world);
        world.state_bag_updates(sent, (!self.big).then_some(player), &scope)
    }

    pub(in crate::server::onesync) fn bag_holders(&self) -> BagHolders {
        let mut holders = BagHolders::default();
        let Some(world) = &self.script_world else {
            return holders;
        };
        let world = world.shared();
        let bags = world.state_bags();
        if bags.only_global() {
            return holders;
        }
        let mut states = world.entities_in_order();
        for (&object, entity) in &self.entities {
            let entity_bag = bags.contains(BagId::Entity(object));
            let player_bag = entity.entity_type == PLAYER_TYPE
                && self
                    .players
                    .get(&entity.owner)
                    .is_some_and(|owner| owner.entity_id == Some(object))
                && bags.contains(BagId::Player(entity.owner));
            if (entity_bag || player_bag)
                && let Some((Some(bucket), _)) = states(object).map(ScriptEntity::scope)
            {
                holders
                    .slots
                    .resize(usize::from(object) + 1, BagHolders::NONE);
                holders.slots[usize::from(object)] = holders.entries.len() as u16;
                holders.entries.push(BagHolder {
                    bucket,
                    owner: entity.owner,
                    server_slot: entity.server_slot,
                    entity_bag,
                    player_bag,
                });
            }
        }
        holders
    }

    fn state_bag_scope(
        &self,
        holders: &BagHolders,
        player: u16,
        client: &Player,
        world: &World,
    ) -> Vec<BagId> {
        let bags = world.state_bags();
        let mut scope = Vec::new();
        scope.extend(bags.contains(BagId::Global).then_some(BagId::Global));
        if bags.only_global() {
            return scope;
        }
        let mut players = Vec::new();
        players.extend(bags.contains(BagId::Player(player)).then_some(player));
        if !self.big && !self.settings.fog_of_war {
            players.extend(bags.players());
        }
        let mut entities = Vec::with_capacity(client.visible.len() + client.owned.len());
        let bucket = world.player_bucket(player).unwrap_or_default();
        for (object, record) in client.visible.iter() {
            if let Some(holder) = holders.get(object)
                && holder.bucket == bucket
                && (record.create_frame.is_some() || holder.held_by(player))
            {
                players.extend(holder.player_bag.then_some(holder.owner));
                entities.extend(holder.entity_bag.then_some(object));
            }
        }
        for &object in &client.owned {
            if let Some(holder) = holders.get(object)
                && holder.bucket == bucket
                && holder.held_by(player)
            {
                players.extend(holder.player_bag.then_some(holder.owner));
                if holder.entity_bag
                    && let Err(index) = entities.binary_search(&object)
                {
                    entities.insert(index, object);
                }
            }
        }
        players.sort_unstable();
        players.dedup();
        scope.reserve(players.len() + entities.len());
        scope.extend(players.into_iter().map(BagId::Player));
        scope.extend(entities.into_iter().map(BagId::Entity));
        scope
    }
}

#[derive(Default)]
pub(in crate::server) struct BagHolders {
    slots: Vec<u16>,
    entries: Vec<BagHolder>,
}

struct BagHolder {
    bucket: i32,
    owner: u16,
    server_slot: bool,
    entity_bag: bool,
    player_bag: bool,
}

impl BagHolder {
    fn held_by(&self, player: u16) -> bool {
        self.owner == player && !self.server_slot
    }
}

impl BagHolders {
    const NONE: u16 = u16::MAX;

    fn get(&self, object: u16) -> Option<&BagHolder> {
        let &slot = self.slots.get(usize::from(object))?;
        self.entries.get(usize::from(slot))
    }
}

fn is_newer(value: u32, previous: u32) -> bool {
    value != previous && value.wrapping_sub(previous) < 1 << 31
}

struct SyncTree {
    schema: &'static Node,
    redm: Option<&'static redm::Tree>,
    nodes: Box<[Option<NodeData>]>,
    health: Health,
    flags: EntityFlags,
    appearance: VehicleAppearance,
    player_sync: PlayerSync,
    train: TrainState,
    extended_ids: bool,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct NodeData {
    bits: Vec<u8>,
    len: usize,
}

struct Node {
    modes: u8,
    gate: u8,
    additional: bool,
    kind: NodeKind,
}

enum NodeKind {
    Group(&'static [Node]),
    Data(usize),
}

const fn group(modes: u8, gate: u8, children: &'static [Node]) -> Node {
    Node {
        modes,
        gate,
        additional: false,
        kind: NodeKind::Group(children),
    }
}

const fn script_group(modes: u8, gate: u8, children: &'static [Node]) -> Node {
    Node {
        additional: true,
        ..group(modes, gate, children)
    }
}

const fn field(modes: u8, gate: u8, additional: bool, index: usize) -> Node {
    Node {
        modes,
        gate,
        additional,
        kind: NodeKind::Data(index),
    }
}

const BOTH: u8 = CREATE | UPDATE;

const GTA_NODES: usize = 32;

#[derive(Clone, Copy)]
struct Schema {
    root: &'static Node,
    redm: Option<&'static redm::Tree>,
}

impl From<&'static Node> for Schema {
    fn from(root: &'static Node) -> Self {
        Self { root, redm: None }
    }
}

fn entity_schema(entity_type: u8, redm: bool) -> Option<Schema> {
    if redm {
        return redm::tree(entity_type).map(|tree| Schema {
            root: tree.root(),
            redm: Some(tree),
        });
    }
    let root = match entity_type {
        0 | 12 => Some(&AUTOMOBILE_TREE),
        1 => Some(&BIKE_TREE),
        BOAT_TYPE => Some(&BOAT_TREE),
        3 => Some(&DOOR_TREE),
        4 => Some(&HELICOPTER_TREE),
        5 => Some(&OBJECT_TREE),
        6 => Some(&PED_TREE),
        7 => Some(&PICKUP_TREE),
        8 => Some(&PICKUP_PLACEMENT_TREE),
        9 => Some(&PLANE_TREE),
        10 => Some(&SUBMARINE_TREE),
        PLAYER_TYPE => Some(&PLAYER_TREE),
        TRAIN_TYPE => Some(&TRAIN_TREE),
        _ => None,
    };
    root.map(Schema::from)
}

const PLAYER_TREE: Node = group(
    BOTH,
    0,
    &[
        group(CREATE, 0, &[field(CREATE, 0, false, 0)]),
        group(
            BOTH,
            UPDATE,
            &[
                group(
                    BOTH,
                    BOTH,
                    &[
                        group(
                            BOTH,
                            BOTH,
                            &[
                                field(BOTH, BOTH, false, 1),
                                field(BOTH, BOTH, false, 2),
                                field(BOTH, BOTH, false, 3),
                                field(BOTH, BOTH, false, 4),
                                field(BOTH, BOTH, false, 5),
                            ],
                        ),
                        group(
                            BOTH,
                            BOTH,
                            &[field(BOTH, BOTH, true, 6), field(BOTH, BOTH, false, 7)],
                        ),
                    ],
                ),
                field(BOTH, BOTH, true, 8),
                field(BOTH, BOTH, false, 9),
                field(BOTH, BOTH, false, 10),
                field(BOTH, BOTH, true, 11),
                field(BOTH, BOTH, false, 12),
                field(UPDATE, UPDATE, false, 13),
                field(UPDATE, UPDATE, false, 14),
                field(UPDATE, UPDATE, false, 15),
                field(UPDATE, UPDATE, false, 16),
            ],
        ),
        group(
            BOTH,
            UPDATE,
            &[
                field(BOTH, BOTH, false, 17),
                field(BOTH, BOTH, false, 18),
                group(
                    BOTH,
                    BOTH,
                    &[
                        field(BOTH, BOTH, false, 19),
                        field(BOTH, BOTH, false, 20),
                        field(BOTH, BOTH, false, 21),
                        field(BOTH, BOTH, false, 22),
                        field(BOTH, BOTH, false, 23),
                        field(BOTH, BOTH, false, 24),
                        field(BOTH, BOTH, false, 25),
                        field(BOTH, BOTH, false, 26),
                        field(BOTH, BOTH, false, 27),
                    ],
                ),
                field(BOTH, BOTH, false, 28),
                field(BOTH, BOTH, false, 29),
                field(UPDATE, UPDATE, false, 30),
                field(UPDATE, UPDATE, false, 31),
            ],
        ),
    ],
);

#[cfg(test)]
mod tests;
