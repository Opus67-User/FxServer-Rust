use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    sync::Arc,
};

use crate::config::{MAX_BIG_CLIENTS, MAX_LOCAL_ONESYNC_CLIENTS, StartupState};
use crate::hash::rage_hash;

use super::{
    RpcTarget, ScriptWorld,
    codec::{self, Ack, ClientClone, ClientPacket, ServerClone},
    control::{self, SERVER_OBJECT_SLOT},
    population::Population,
    state_bags::{BagId, BagUpdate, SentBags, ingress::StateBagPacket},
    world::{CameraFocus, ServerSpawn, SpawnKind, World, is_vehicle},
};

mod aircraft;
mod appearance;
mod health;
mod ped_state;
mod ped_tasks;
mod player_sync;
mod player_wanted;
mod schemas;
mod vehicle_state;
use super::world::{
    BOAT_TYPE, Coordinates, EntityAdmissionError, EntityData, EntityFlags, Health, PlayerSync,
    TRAIN_TYPE, TrainState, VehicleAppearance, VehicleSeat,
};
mod server_spawns;
mod train_state;
use schemas::{
    AUTOMOBILE_TREE, BIKE_TREE, BOAT_TREE, DOOR_TREE, HELICOPTER_TREE, OBJECT_TREE, PED_TREE,
    PICKUP_PLACEMENT_TREE, PICKUP_TREE, PLANE_TREE, SUBMARINE_TREE, TRAIN_TREE,
};

const PLAYER_TYPE: u8 = 11;
const CREATE: u8 = 1;
const UPDATE: u8 = 2;
const NODE_COUNT: usize = 32;
const MAX_TREE_BITS: usize = 4000 * 8;
const ARQ_HISTORY_FRAMES: u64 = 64;
const RETRY_FRAMES: u64 = 10;
const ARQ_RETRY_MILLIS: u64 = 50;
const REMOVAL_RETRY_FRAMES: u64 = 6;
const REMOVAL_SEND_ATTEMPTS: usize = 3;
const REMOVAL_LIFETIME_FRAMES: u64 = 1800;
const MAX_REMOVALS_PER_FRAME: usize = 32;
const MAX_OWNED_ENTITIES: usize = 256;
const MAX_PENDING_REMOVALS: usize = 8191;
const MAX_FRAME_PAYLOAD: usize = 12_000;
const STREAM_IN_DISTANCE: f32 = 424.0;
const STREAM_OUT_DISTANCE: f32 = 480.0;
const NEAR_DISTANCE: f32 = 120.0;
const STALE_OWNER_MILLIS: u64 = 10_000;
const PREVIOUS_OWNER_MILLIS: u64 = 1_000;

#[derive(Clone, Copy)]
pub(super) struct ReplicationSettings {
    pub(super) arq: bool,
    distance_culling: bool,
    vehicle_culling: bool,
    radius_frequency: bool,
    force_migration: bool,
    protect_server_entities: bool,
}

impl Default for ReplicationSettings {
    fn default() -> Self {
        Self {
            arq: false,
            distance_culling: true,
            vehicle_culling: false,
            radius_frequency: true,
            force_migration: true,
            protect_server_entities: false,
        }
    }
}

impl ReplicationSettings {
    pub(super) fn from_state(state: &StartupState) -> Self {
        let enabled = |name| state.convar(name) == Some(b"true");
        Self {
            arq: enabled(b"onesync_automaticresend"),
            distance_culling: enabled(b"onesync_distanceculling"),
            vehicle_culling: enabled(b"onesync_distancecullvehicles"),
            radius_frequency: enabled(b"onesync_radiusfrequency"),
            force_migration: enabled(b"onesync_forcemigration"),
            protect_server_entities: enabled(b"sv_protectserverentities"),
        }
    }
}

#[derive(Default)]
pub(super) struct Replication {
    pub(super) big: bool,
    pub(super) names: BTreeMap<u16, Arc<str>>,
    pub(super) settings: ReplicationSettings,
    players: BTreeMap<u16, Player>,
    entities: BTreeMap<u16, Entity>,
    trace_enabled: bool,
    script_world: Option<ScriptWorld>,
    retired_server_ids: BTreeSet<u16>,
    extended_ids: bool,
}

pub(in crate::server) struct SlotEvent {
    pub(in crate::server) player: u16,
    pub(in crate::server) name: Arc<str>,
    pub(in crate::server) slot: u8,
    pub(in crate::server) entered: bool,
}

#[derive(Default)]
struct Player {
    arq_frames: Option<BTreeMap<u64, Vec<SentEntity>>>,
    slot: u16,
    assigned_slots: u128,
    slot_events: Vec<SlotEvent>,
    timestamp: u32,
    client_frame: Option<u32>,
    server_frame: u64,
    entity_id: Option<u16>,
    owned: BTreeSet<u16>,
    culled_owned: BTreeSet<u16>,
    visible: BTreeMap<u16, Visibility>,
    pending_removals: BTreeMap<(u16, u16), PendingRemoval>,
    traced: BTreeSet<(u8, &'static str)>,
}

struct PreviousOwner {
    id: u16,
    migrated_at: u64,
    last_update: Option<u32>,
}

struct Entity {
    owner: u16,
    previous_owner: Option<PreviousOwner>,
    entity_type: u8,
    uniqifier: u16,
    token: u32,
    timestamp: u32,
    revision: u64,
    node_revisions: Option<Box<[u64; NODE_COUNT]>>,
    awaiting_owner: bool,
    last_received: u64,
    server_slot: bool,
    tree: SyncTree,
}

#[derive(Clone, Copy)]
struct Recipient {
    id: u16,
    bucket: i32,
    focus: Option<[f32; 3]>,
    camera_position: Option<[f32; 3]>,
    camera_rotation: Option<[f32; 3]>,
}

impl Recipient {
    fn distance_squared(self, position: [f32; 3], dimensions: usize) -> Option<f32> {
        [self.focus, self.camera_position]
            .into_iter()
            .flatten()
            .map(|focus| {
                (0..dimensions)
                    .map(|axis| (focus[axis] - position[axis]).powi(2))
                    .sum::<f32>()
            })
            .min_by(f32::total_cmp)
    }

    fn sees(self, position: [f32; 3], radius: f32) -> bool {
        let [x, y, z] = self.camera_position.unwrap_or_default();
        let [pitch, _, yaw] = self.camera_rotation.unwrap_or_default();
        let (sin_yaw, cos_yaw) = yaw.sin_cos();
        let (sin_pitch, cos_pitch) = pitch.sin_cos();
        let [dx, dy, dz] = [position[0] - x, position[1] - y, position[2] - z];
        let horizontal = cos_yaw * dx + sin_yaw * dy;
        let vertical = -sin_yaw * dx + cos_yaw * dy;
        let forward = sin_pitch * vertical - cos_pitch * dz;
        let up = cos_pitch * vertical + sin_pitch * dz;
        let projection = 1.0 / 45.0_f32.tan();

        up.abs() * projection <= forward + radius
            && horizontal.abs() * projection / (4.0 / 3.0) <= forward + radius
            && forward * (2000.0 / 999.9) >= 200.0 / 999.9 - radius
            && forward * (0.2 / 999.9) <= 200.0 / 999.9 + radius
    }
}

struct StreamScope<'a> {
    big: bool,
    settings: ReplicationSettings,
    world: Option<&'a World>,
    population: Option<&'a Population>,
    occupied: &'a BTreeSet<u16>,
}

impl StreamScope<'_> {
    fn bucket_allows(&self, recipient: Recipient, object: u16) -> bool {
        self.world
            .is_none_or(|world| world.entity_in_scope(object, recipient.bucket))
    }

    fn position_allows(
        &self,
        recipient: Recipient,
        object: u16,
        position: Option<[f32; 3]>,
        known: bool,
    ) -> bool {
        let Some([x, y, z]) = position else {
            return true;
        };
        let limit = if known {
            STREAM_OUT_DISTANCE
        } else {
            STREAM_IN_DISTANCE
        };
        let radius = self
            .world
            .and_then(|world| world.culling_radius_squared(recipient.id, object));
        recipient
            .distance_squared([x, y, z], 2)
            .is_none_or(|distance| match radius {
                Some(radius) => distance.partial_cmp(&radius) == Some(Ordering::Less),
                None => distance <= limit.powi(2),
            })
            || self.population.is_some_and(|population| {
                population.owns_sector(recipient.id, recipient.bucket, [x, y])
            })
    }

    fn relevant(
        &self,
        recipient: Recipient,
        object: u16,
        entity: &Entity,
        position: Option<[f32; 3]>,
        known: bool,
    ) -> Option<bool> {
        if !self.bucket_allows(recipient, object) {
            return None;
        }
        if !self.settings.distance_culling
            || self.position_allows(recipient, object, position, known)
            || recipient.id == entity.owner && entity.entity_type == PLAYER_TYPE
        {
            return Some(false);
        }
        let player = entity.entity_type == PLAYER_TYPE;
        let occupied = self.occupied.contains(&object);
        (!self.big && (player || occupied && !self.settings.vehicle_culling)).then_some(true)
    }

    fn sync_delay(
        &self,
        recipient: Recipient,
        entity: &Entity,
        position: Option<[f32; 3]>,
        player_or_vehicle: bool,
    ) -> u64 {
        let mut delay = 50;
        let Some(position) = position else {
            return delay;
        };
        let distance = recipient.distance_squared(position, 3);
        if !player_or_vehicle && self.settings.radius_frequency {
            let radius = match entity.entity_type {
                6 | PLAYER_TYPE => 2.5,
                BOAT_TYPE | 4 | 9 => 15.0,
                _ => 5.0,
            };
            if !recipient.sees(position, radius) {
                delay = 150;
            }
            if distance.is_some_and(|distance| distance > 500.0_f32.powi(2)) {
                return 500;
            }
            if distance.is_some_and(|distance| distance > 250.0_f32.powi(2)) {
                return 250;
            }
        }
        if (player_or_vehicle || self.settings.radius_frequency)
            && distance.is_some_and(|distance| distance < 35.0_f32.powi(2))
        {
            delay /= 4;
        }
        delay
    }
}

impl Entity {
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
    sent_frame: u64,
    sent_revision: u64,
    base_frame: u64,
    last_response: u64,
    acknowledged_revision: Option<u64>,
    last_sync_millis: Option<u64>,
    create_frame: Option<u64>,
}

impl Visibility {
    fn reset_delivery(&mut self) {
        self.last_response = self.last_response.max(self.sent_frame);
        self.sent_frame = 0;
        self.acknowledged_revision = None;
    }

    fn baseline(&self, arq: bool) -> Option<(u64, u64)> {
        if self.sent_frame == 0 || self.sent_frame == self.create_frame? {
            return None;
        }
        if arq {
            Some((self.last_response, self.acknowledged_revision?))
        } else {
            Some((self.sent_frame, self.sent_revision))
        }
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
        self.awaits_send()
            || (!self.culled_type.is_some_and(is_vehicle)
                && self
                    .last_sent
                    .is_some_and(|last| frame - last < REMOVAL_RETRY_FRAMES))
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
    fn leave_scope(&mut self, object: u16, owner: u16, names: &BTreeMap<u16, Arc<str>>) -> bool {
        let Some(known) = self.visible.remove(&object) else {
            return false;
        };
        if let Some(slot) = known.slot {
            self.assigned_slots &= !(1_u128 << slot);
            self.slot_events.push(SlotEvent {
                player: owner,
                name: names[&owner].clone(),
                slot,
                entered: false,
            });
        }
        true
    }

    fn has_pending_removal(&self, id: u16) -> bool {
        self.pending_removals
            .range((id, 0)..=(id, u16::MAX))
            .any(|(_, removal)| {
                self.arq_frames.is_some() || removal.blocks_creation(self.server_frame)
            })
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
    pub(super) fn new(extended_ids: bool) -> Self {
        Self {
            extended_ids,
            ..Self::default()
        }
    }

    pub(super) fn set_script_world(&mut self, world: ScriptWorld) {
        self.script_world = Some(world);
    }

    pub(super) fn player_slot(&self, player: u16) -> Option<u16> {
        self.players.get(&player).map(|peer| peer.slot)
    }

    pub(super) fn player_bucket(&self, player: u16) -> Option<i32> {
        self.players.contains_key(&player).then(|| {
            self.script_world
                .as_ref()
                .and_then(|world| world.player_bucket(player))
                .unwrap_or_default()
        })
    }

    pub(super) fn active_buckets(&self) -> BTreeSet<i32> {
        let world = self.script_world.as_ref().map(ScriptWorld::read);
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

    pub(super) fn player_ped(&self, player: u16) -> Option<i32> {
        self.script_world.as_ref()?.player_ped(player)
    }

    pub(super) fn rpc_target(&self, handle: i32) -> Option<RpcTarget> {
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

    pub(super) fn peers_share_bucket(&self, sender: u16, target: u16) -> bool {
        self.script_world.as_ref().is_none_or(|world| {
            let world = world.read();
            world.player_bucket(sender) == world.player_bucket(target)
        })
    }

    pub(super) fn player_entity_id(&self, id: u16) -> Option<u16> {
        self.players.get(&id)?.entity_id
    }

    pub(super) fn player_relevant_to(&self, sender: u16, target: u16) -> bool {
        let Some(entity_id) = self.player_entity_id(sender) else {
            return false;
        };
        self.players.get(&target).is_some_and(|player| {
            player
                .visible
                .get(&entity_id)
                .is_some_and(|scope| scope.create_frame.is_some())
        })
    }

    pub(super) fn can_request_control(&self, sender: u16, owner: u16, id: u16) -> bool {
        self.entities.get(&id).is_some_and(|entity| {
            entity.owner == owner
                && entity.entity_type != PLAYER_TYPE
                && self.has_seen_entity(sender, id)
                && self.script_world.as_ref().is_none_or(|world| {
                    let world = world.read();
                    world.player_bucket(sender).is_some_and(|bucket| {
                        world.player_bucket(owner) == Some(bucket)
                            && world.entity_in_scope(id, bucket)
                    })
                })
        })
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

    pub(super) fn can_forward_control_request(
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

    pub(super) fn allows_scene_entities(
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

    pub(super) fn player_position(&self, player: u16) -> Option<[f32; 2]> {
        let id = self.players.get(&player)?.entity_id?;
        self.entities.get(&id)?.position()
    }

    pub(super) fn population_positions(&self) -> impl Iterator<Item = (u16, i32, [f32; 2])> + '_ {
        self.players.keys().filter_map(|&id| {
            Some((
                id,
                self.player_bucket(id)?,
                self.focus_position(id, self.player_vehicle(id))?,
            ))
        })
    }

    fn recipient(&self, id: u16, bucket: i32) -> Recipient {
        let player = self.players[&id]
            .entity_id
            .and_then(|object| self.entities.get(&object));
        let focus = self
            .player_vehicle(id)
            .and_then(|vehicle| self.entities.get(&vehicle))
            .and_then(Entity::position_3d)
            .or_else(|| player.and_then(Entity::position_3d));
        let camera = player.and_then(|entity| {
            let node = entity.tree.nodes[30].as_ref()?;
            player_sync::camera(node.reader())
        });
        let camera_position = camera.and_then(|camera| match camera.focus {
            CameraFocus::Player => focus,
            CameraFocus::Absolute(point) => Some(point),
            CameraFocus::Offset([x, y, z]) => focus.map(|[a, b, c]| [a + x, b + y, c + z]),
        });
        Recipient {
            id,
            bucket,
            focus,
            camera_position,
            camera_rotation: camera.map(|camera| camera.rotation),
        }
    }

    fn occupied_vehicles(&self) -> BTreeSet<u16> {
        self.players
            .keys()
            .filter_map(|&id| self.player_vehicle(id))
            .collect()
    }

    fn focus_position(&self, player: u16, vehicle: Option<u16>) -> Option<[f32; 2]> {
        vehicle
            .and_then(|id| self.entities.get(&id))
            .and_then(Entity::position)
            .or_else(|| self.player_position(player))
    }

    pub(super) fn set_trace(&mut self, enabled: bool) {
        self.trace_enabled = enabled;
    }

    pub(super) fn update_settings(&mut self, settings: ReplicationSettings) {
        if self.settings.arq != settings.arq {
            for player in self.players.values_mut() {
                player.arq_frames = settings.arq.then(BTreeMap::new);
                for known in player.visible.values_mut() {
                    known.reset_delivery();
                }
            }
        }
        self.settings = settings;
    }

    #[cfg(test)]
    pub(super) fn add_peer(&mut self, net_id: u16) {
        self.add_peer_at(net_id, u16::MAX - net_id);
    }

    pub(super) fn add_peer_at(&mut self, net_id: u16, slot: u16) {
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

    pub(super) fn take_slot_events(&mut self, net_id: u16) -> Vec<SlotEvent> {
        self.players
            .get_mut(&net_id)
            .map(|p| std::mem::take(&mut p.slot_events))
            .unwrap_or_default()
    }

    pub(super) fn remove_peer(&mut self, net_id: u16) -> Vec<(u16, u16)> {
        self.apply_script_removals();
        if let Some(world) = &self.script_world {
            world.note_first_owner_drop(net_id);
        }
        self.apply_script_removals();
        let mut transferred = Vec::new();
        let owned = self
            .players
            .get(&net_id)
            .map(|player| player.owned.clone())
            .unwrap_or_default();
        for id in owned {
            if let Some(target) = self.migration_target(net_id, id) {
                transferred.extend(self.transfer_entity(net_id, target, id));
            }
        }
        if let Some(player) = self.players.remove(&net_id) {
            for object_id in player.owned {
                let kept = self
                    .script_world
                    .as_ref()
                    .is_some_and(|world| world.read().kept_entity(object_id));
                if kept {
                    let entity = self.entities.get_mut(&object_id).expect("owned clone");
                    if !entity.server_slot {
                        entity.server_slot = true;
                        transferred.push((object_id, SERVER_OBJECT_SLOT));
                    }
                    entity.owner = 0;
                    entity.previous_owner = None;
                    entity.awaiting_owner = false;
                    if let Some(world) = &self.script_world {
                        world.transfer_entity(object_id, 0);
                    }
                } else {
                    self.remove_entity(object_id);
                }
            }
        }
        for entity in self.entities.values_mut() {
            if entity
                .previous_owner
                .as_ref()
                .is_some_and(|previous| previous.id == net_id)
            {
                entity.previous_owner = None;
            }
        }
        if let Some(world) = &self.script_world {
            world.remove_player(net_id);
        }
        transferred
    }

    fn closest_candidate(
        &self,
        position: Option<[f32; 3]>,
        candidates: impl Iterator<Item = Recipient>,
    ) -> Option<u16> {
        let mut candidates: Vec<_> = candidates.collect();
        candidates.sort_unstable_by_key(|peer| Reverse(self.players[&peer.id].slot));
        let distance = |recipient: &Recipient| {
            position
                .filter(|point| point[0] != 0.0)
                .zip(recipient.focus)
                .map_or(f32::INFINITY, |(position, focus)| {
                    position
                        .into_iter()
                        .zip(focus)
                        .map(|(a, b)| (a - b).powi(2))
                        .sum()
                })
        };
        candidates
            .into_iter()
            .take(5)
            .min_by(|left, right| distance(left).total_cmp(&distance(right)))
            .map(|peer| peer.id)
    }

    fn migration_target(&self, owner: u16, object: u16) -> Option<u16> {
        let entity = self.entities.get(&object)?;
        let position = entity.position_3d();
        if entity.entity_type == PLAYER_TYPE
            || entity.entity_type == 8 && position.is_none_or(|[x, y, _]| x == 0.0 && y == 0.0)
        {
            return None;
        }
        let group = self.transfer_group(owner, object)?;
        let candidates = self
            .players
            .keys()
            .copied()
            .filter(|&id| self.can_receive_group(id, owner, &group))
            .map(|id| self.recipient(id, 0));
        self.closest_candidate(position, candidates)
    }

    fn player_vehicle(&self, player: u16) -> Option<u16> {
        let id = self.players.get(&player)?.entity_id?;
        let vehicle = self.entities.get(&id)?.tree.player_vehicle()?;
        is_vehicle(self.entities.get(&vehicle)?.entity_type).then_some(vehicle)
    }

    pub(super) fn id_is_pending(&self, id: u16) -> bool {
        self.players
            .values()
            .any(|player| player.has_pending_removal(id))
    }

    pub(super) fn handle(
        &mut self,
        net_id: u16,
        packet: ClientPacket,
        owns_id: impl Fn(u16) -> bool,
    ) -> Option<CloneAckBatch> {
        match packet {
            ClientPacket::Clones(records) => {
                self.handle_clones(net_id, records, owns_id, control::clock_millis())
            }
            ClientPacket::Acks(acks) => {
                let player = self.players.get_mut(&net_id)?;
                for ack in acks {
                    match ack {
                        Ack::Create {
                            object_id,
                            uniqifier,
                        } => {
                            if let Some(known) = player.visible.get_mut(&object_id)
                                && known.uniqifier == uniqifier
                                && known.sent_frame != 0
                            {
                                if known.create_frame.is_none() {
                                    known.create_frame = Some(known.sent_frame);
                                    if self.settings.arq {
                                        known.reset_delivery();
                                    }
                                }
                                if let Some(entity) = self.entities.get_mut(&object_id)
                                    && entity.uniqifier == uniqifier
                                    && entity.owner == net_id
                                {
                                    entity.awaiting_owner = false;
                                }
                            }
                        }
                        Ack::Remove {
                            object_id,
                            uniqifier,
                        } => {
                            let key = (object_id, uniqifier);
                            if player
                                .pending_removals
                                .get(&key)
                                .is_some_and(|pending| pending.last_sent.is_some())
                            {
                                player.pending_removals.remove(&key);
                            }
                        }
                        _ => {}
                    }
                }
                None
            }
        }
    }

    fn handle_clones(
        &mut self,
        net_id: u16,
        records: Vec<ClientClone>,
        owns_id: impl Fn(u16) -> bool,
        now: u64,
    ) -> Option<CloneAckBatch> {
        let previous = self.players.get(&net_id)?.client_frame;
        let frame = records.iter().find_map(|record| match record {
            ClientClone::Frame(value) => Some(*value),
            _ => None,
        });
        let mut acks = Vec::new();
        let mut transfers = Vec::new();
        let is_stale = frame
            .zip(previous)
            .is_some_and(|(next, previous)| next != previous && !is_newer(next, previous));
        if let Some(frame) = frame.filter(|_| !is_stale) {
            self.players.get_mut(&net_id)?.client_frame = Some(frame);
        }

        let can_create = self
            .players
            .values()
            .all(|player| player.pending_removals.len() < MAX_PENDING_REMOVALS);
        for record in records {
            match record {
                ClientClone::Timestamp(value) => {
                    let timestamp = &mut self.players.get_mut(&net_id)?.timestamp;
                    if *timestamp == 0 || is_newer(value, *timestamp) {
                        *timestamp = value;
                    }
                    acks.push(Ack::Timestamp(value));
                }
                ClientClone::Create {
                    object_id,
                    uniqifier,
                    entity_type,
                    creation_token,
                    payload,
                } => {
                    let player = self.players.get_mut(&net_id)?;
                    let result = if !((1..=control::max_object_id(self.extended_ids))
                        .contains(&object_id)
                        && owns_id(object_id))
                    {
                        Err("ungranted ID")
                    } else if !can_create {
                        Err("pending removals full")
                    } else if player
                        .pending_removals
                        .contains_key(&(object_id, uniqifier))
                    {
                        Err("pending removal")
                    } else if (entity_type == PLAYER_TYPE && player.entity_id.is_some())
                        || self.entities.contains_key(&object_id)
                    {
                        Err("duplicate")
                    } else if player.owned.len() == MAX_OWNED_ENTITIES {
                        Err("entity limit")
                    } else if let Some(schema) = entity_schema(entity_type) {
                        SyncTree::new(schema, &payload, self.extended_ids).ok_or("invalid tree")
                    } else {
                        Err("unsupported type")
                    };
                    let result = result.and_then(|mut tree| {
                        if let Some(world) = &self.script_world
                            && let Err(error) = world.add_entity(
                                object_id,
                                net_id,
                                entity_type,
                                creation_token,
                                tree.entity_data(entity_type),
                            )
                        {
                            return match error {
                                EntityAdmissionError::Lockdown => {
                                    player.queue_removal(object_id, uniqifier, None);
                                    Err("bucket lockdown")
                                }
                                EntityAdmissionError::Unavailable => {
                                    Err("script entity unavailable")
                                }
                            };
                        }
                        Ok(tree)
                    });
                    let status = match result {
                        Ok(tree) => {
                            self.entities.insert(
                                object_id,
                                Entity {
                                    owner: net_id,
                                    entity_type,
                                    uniqifier,
                                    token: creation_token,
                                    previous_owner: None,
                                    timestamp: player.timestamp,
                                    revision: 1,
                                    node_revisions: (is_vehicle(entity_type)
                                        || entity_type == PLAYER_TYPE)
                                        .then(|| Box::new([1; NODE_COUNT])),
                                    awaiting_owner: false,
                                    last_received: now,
                                    server_slot: false,
                                    tree,
                                },
                            );
                            player.owned.insert(object_id);
                            if entity_type == PLAYER_TYPE {
                                player.entity_id = Some(object_id);
                            }
                            "accepted"
                        }
                        Err(status) => status,
                    };
                    if self.trace_enabled && player.traced.insert((entity_type, status)) {
                        eprintln!(
                            "OneSync clone create: player={net_id} object={object_id} type={entity_type} bytes={} result={status}",
                            payload.len()
                        );
                    }
                    acks.push(Ack::Create {
                        object_id,
                        uniqifier,
                    });
                }
                ClientClone::Sync {
                    object_id,
                    uniqifier,
                    payload,
                } => {
                    let late = !is_stale
                        && self.entities.get(&object_id).is_some_and(|entity| {
                            entity.uniqifier == uniqifier
                                && entity.previous_owner.as_ref().is_some_and(|previous| {
                                    previous.id == net_id
                                        && now.saturating_sub(previous.migrated_at)
                                            <= PREVIOUS_OWNER_MILLIS
                                })
                                && self.can_request_control(net_id, entity.owner, object_id)
                        });
                    let player = self.players.get_mut(&net_id)?;
                    let (status, revision) = if is_stale {
                        ("stale sync", 0)
                    } else if !player.culled_owned.contains(&object_id)
                        && let Some(entity) = self.entities.get_mut(&object_id)
                        && entity.uniqifier == uniqifier
                        && (late
                            || (entity.owner == net_id
                                && (entity.server_slot || owns_id(object_id))))
                    {
                        let status = if payload.is_empty() {
                            "empty sync"
                        } else if let Some(mut changed) = entity.tree.apply(UPDATE, &payload) {
                            entity.timestamp = player.timestamp;
                            entity.revision += 1;
                            if let Some(nodes) = &mut entity.node_revisions {
                                while changed != 0 {
                                    nodes[changed.trailing_zeros() as usize] = entity.revision;
                                    changed &= changed - 1;
                                }
                            }
                            if let Some(world) = &self.script_world {
                                world.update_entity(
                                    object_id,
                                    entity.tree.entity_data(entity.entity_type),
                                );
                            }
                            "accepted sync"
                        } else {
                            "invalid sync tree"
                        };
                        if status != "invalid sync tree" {
                            entity.last_received = now;
                            if late {
                                if let Some(previous) = &mut entity.previous_owner {
                                    previous.last_update = Some(player.timestamp);
                                }
                            } else {
                                entity.awaiting_owner = false;
                            }
                        }
                        (status, entity.revision)
                    } else {
                        ("unowned sync", 0)
                    };
                    if self.trace_enabled && player.traced.insert((u8::MAX, status)) {
                        eprintln!(
                            "OneSync clone sync: player={net_id} object={object_id} bytes={} timestamp={} revision={revision} result={status}",
                            payload.len(),
                            player.timestamp
                        );
                    }
                    acks.push(Ack::Sync {
                        object_id,
                        uniqifier,
                    });
                }
                ClientClone::Remove {
                    object_id,
                    uniqifier,
                } => {
                    if !is_stale
                        && !self.players.get(&net_id)?.culled_owned.contains(&object_id)
                        && self.entities.get(&object_id).is_some_and(|entity| {
                            (entity.server_slot || owns_id(object_id))
                                && !(entity.server_slot && self.settings.protect_server_entities)
                                && entity.owner == net_id
                                && entity.uniqifier == uniqifier
                        })
                    {
                        self.remove_entity(object_id);
                    }
                    acks.push(Ack::Remove {
                        object_id,
                        uniqifier,
                    });
                }
                ClientClone::Takeover {
                    object_id,
                    client_id,
                } => {
                    if !is_stale
                        && !self.players.get(&net_id)?.culled_owned.contains(&object_id)
                        && (owns_id(object_id)
                            || self
                                .entities
                                .get(&object_id)
                                .is_some_and(|entity| entity.server_slot))
                    {
                        transfers.extend(self.transfer_entity(net_id, client_id, object_id));
                    }
                }
                ClientClone::Frame(_) => {}
            }
        }
        Some(CloneAckBatch {
            frame,
            acks,
            transfers,
        })
    }

    fn transfer_group(&self, owner: u16, id: u16) -> Option<Vec<u16>> {
        let entity = self.entities.get(&id)?;
        if entity.owner != owner || entity.entity_type == PLAYER_TYPE {
            return None;
        }
        if entity.entity_type != TRAIN_TYPE || entity.server_slot {
            return Some(vec![id]);
        }
        let world = self.script_world.as_ref()?;
        let state = world.entity_for_object(id)?;
        let train = state.train?;
        let engine = if train.is_engine { id } else { train.engine };
        let group = self.owned_train_chain(world, engine, owner, state.bucket)?;
        group.contains(&id).then_some(group)
    }

    fn can_receive_group(&self, target: u16, owner: u16, group: &[u16]) -> bool {
        target != owner
            && self.players.get(&target).is_some_and(|player| {
                player.owned.len() + group.len() <= MAX_OWNED_ENTITIES
                    && group
                        .iter()
                        .all(|&id| self.can_request_control(target, owner, id))
            })
    }

    fn transfer_entity(&mut self, owner: u16, target: u16, id: u16) -> Vec<(u16, u16)> {
        let Some(group) = self.transfer_group(owner, id) else {
            return Vec::new();
        };
        if !self.can_receive_group(target, owner, &group) {
            return Vec::new();
        }
        group
            .into_iter()
            .map(|object| {
                self.transfer_visible_entity(owner, target, object);
                (object, target)
            })
            .collect()
    }

    fn transfer_visible_entity(&mut self, owner: u16, target: u16, id: u16) {
        self.set_owner(id, owner, target);
        if self.trace_enabled {
            eprintln!("OneSync entity transferred: object={id} previous={owner} owner={target}");
        }
    }

    fn set_owner(&mut self, id: u16, owner: u16, target: u16) {
        let entity = self.entities.get_mut(&id).expect("transferred clone");
        if let Some(next) = self.players.get_mut(&target) {
            next.owned.insert(id);
        }
        if let Some(previous) = self.players.get_mut(&owner) {
            previous.owned.remove(&id);
            if !previous.culled_owned.remove(&id) {
                previous.visible.entry(id).or_insert_with(|| Visibility {
                    uniqifier: entity.uniqifier,
                    create_frame: Some(previous.server_frame),
                    ..Visibility::default()
                });
            }
        }
        entity.previous_owner = (owner != 0 && target != 0).then(|| PreviousOwner {
            id: owner,
            migrated_at: control::clock_millis(),
            last_update: None,
        });
        entity.owner = target;
        entity.awaiting_owner = target != 0;
        entity.revision += 1;
        for (&peer, player) in &mut self.players {
            if let Some(known) = player.visible.get_mut(&id) {
                known.reset_delivery();
                known.owner_notice = peer == target;
            }
        }
        if let Some(nodes) = &mut entity.node_revisions {
            nodes.fill(entity.revision);
        }
        if let Some(world) = &self.script_world {
            world.transfer_entity(id, target);
        }
    }

    fn remove_entity(&mut self, object_id: u16) {
        let Some(entity) = self.entities.remove(&object_id) else {
            return;
        };
        if entity.server_slot {
            self.retired_server_ids.insert(object_id);
        }
        if let Some(owner) = self.players.get_mut(&entity.owner) {
            owner.owned.remove(&object_id);
            owner.culled_owned.remove(&object_id);
            if owner.entity_id == Some(object_id) {
                owner.entity_id = None;
            }
        }
        if let Some(world) = &self.script_world {
            world.remove_entity(object_id);
        }
        let notify_exit = self.big
            && entity.entity_type == PLAYER_TYPE
            && self.players.contains_key(&entity.owner);
        for (&observer, player) in &mut self.players {
            if player.leave_scope(object_id, entity.owner, &self.names) {
                player.queue_removal(object_id, entity.uniqifier, None);
                if notify_exit && let Some(world) = &self.script_world {
                    world.notify_scope(observer, entity.owner, false);
                }
            }
        }
    }

    pub(super) fn reap_state_bags<'a>(&self, recipients: impl Iterator<Item = &'a SentBags>) {
        if let Some(world) = &self.script_world {
            world.reap_state_bags(recipients);
        }
    }

    pub(super) fn queue_state_bag_write(&self, player: u16, slot: u16, packet: StateBagPacket<'_>) {
        if let Some(world) = &self.script_world {
            world.queue_client_state_bag_write(player, slot, packet);
        }
    }

    pub(super) fn state_bag_updates(&self, player: u16, sent: &mut SentBags) -> Vec<BagUpdate> {
        let (Some(world), Some(client)) = (&self.script_world, self.players.get(&player)) else {
            return Vec::new();
        };
        let world = world.read();
        let in_scope = |object| {
            world.entity_in_scope(object, world.player_bucket(player).unwrap_or_default())
                && self.entities.get(&object).is_some_and(|entity| {
                    (entity.owner == player && !entity.server_slot)
                        || client
                            .visible
                            .get(&object)
                            .is_some_and(|record| record.create_frame.is_some())
                })
        };
        world.state_bag_updates(sent, (!self.big).then_some(player), |bag| match bag {
            BagId::Global => true,
            BagId::Player(id) if !self.big || id == player => true,
            BagId::Player(id) => self
                .players
                .get(&id)
                .and_then(|state| state.entity_id)
                .is_some_and(in_scope),
            BagId::Entity(object) => in_scope(object),
        })
    }

    #[cfg(test)]
    fn frame(&mut self, net_id: u16, now_millis: u64) -> Option<Vec<Vec<u8>>> {
        self.frame_with_population(net_id, now_millis, None)
    }

    pub(super) fn frame_with_population(
        &mut self,
        net_id: u16,
        now_millis: u64,
        population: Option<&Population>,
    ) -> Option<Vec<Vec<u8>>> {
        let world = self.script_world.as_ref().map(ScriptWorld::read);
        let bucket = world
            .as_ref()
            .and_then(|world| world.player_bucket(net_id))
            .unwrap_or_default();
        let occupied = self.occupied_vehicles();
        let recipient = self.recipient(net_id, bucket);
        let scope = StreamScope {
            big: self.big,
            settings: self.settings,
            world: world.as_deref(),
            population,
            occupied: &occupied,
        };
        let player = self.players.get_mut(&net_id)?;
        let frame = player.server_frame + 1;
        let mut records = vec![ServerClone::Timestamp(now_millis)];
        player
            .pending_removals
            .retain(|_, pending| pending.expires >= frame);
        let mut candidates = Vec::new();
        let mut scope_events = Vec::new();
        for (&object_id, entity) in &self.entities {
            if player.entity_id.is_none() || player.has_pending_removal(object_id) {
                continue;
            }
            if entity.owner == net_id
                && entity.entity_type != PLAYER_TYPE
                && scope.world.is_some_and(|world| {
                    world
                        .entity(object_id)
                        .is_some_and(|state| state.bucket != recipient.bucket)
                })
            {
                if player.pending_removals.len() < MAX_PENDING_REMOVALS
                    && player.culled_owned.insert(object_id)
                {
                    player.leave_scope(object_id, entity.owner, &self.names);
                    player.queue_removal(object_id, entity.uniqifier, Some(entity.entity_type));
                }
                continue;
            }
            let known = player.visible.get_mut(&object_id);
            let owner_notice = entity.owner == net_id
                && (player.culled_owned.contains(&object_id)
                    || known.as_ref().is_some_and(|entry| entry.owner_notice));
            if entity.owner == net_id && !owner_notice && !entity.needs_owner_update() {
                continue;
            }
            let position = entity.position_3d();
            let relevant = scope.relevant(recipient, object_id, entity, position, known.is_some());
            let player_or_vehicle = match relevant {
                Some(player_or_vehicle) if entity.owner != 0 => player_or_vehicle,
                _ if (owner_notice || entity.needs_owner_update())
                    && entity.owner == net_id
                    && scope.bucket_allows(recipient, object_id) =>
                {
                    false
                }
                _ => {
                    if known.is_some() && player.pending_removals.len() < MAX_PENDING_REMOVALS {
                        player.leave_scope(object_id, entity.owner, &self.names);
                        player.queue_removal(object_id, entity.uniqifier, Some(entity.entity_type));
                        if self.big && entity.entity_type == PLAYER_TYPE {
                            scope_events.push((entity.owner, false));
                        }
                    }
                    continue;
                }
            };
            let (last_frame, creating) = if let Some(known) = known {
                let creating = known.create_frame.is_none();
                if known.sent_frame != 0 {
                    let delay = scope.sync_delay(recipient, entity, position, player_or_vehicle);
                    let deltas = !self.settings.arq && entity.node_revisions.is_some();
                    let unchanged = known.sent_revision == entity.revision;
                    if !creating
                        && known
                            .last_sync_millis
                            .is_some_and(|sent| now_millis.saturating_sub(sent) < delay)
                    {
                        continue;
                    }
                    if deltas {
                        if unchanged && known.create_frame != Some(known.sent_frame) {
                            known.last_sync_millis = Some(now_millis);
                            continue;
                        }
                    } else if self.settings.arq {
                        if known.acknowledged_revision == Some(entity.revision)
                            || ((creating || unchanged)
                                && known.last_sync_millis.is_some_and(|sent| {
                                    now_millis.saturating_sub(sent) < ARQ_RETRY_MILLIS
                                }))
                        {
                            continue;
                        }
                    } else if frame - known.sent_frame < RETRY_FRAMES && (creating || unchanged) {
                        continue;
                    }
                }
                (known.sent_frame, creating)
            } else {
                (0, true)
            };
            let distance_squared =
                position.and_then(|position| recipient.distance_squared(position, 2));
            let priority = match entity.entity_type {
                _ if owner_notice || entity.needs_owner_update() => 20,
                PLAYER_TYPE => 12,
                vehicle if is_vehicle(vehicle) => {
                    if occupied.contains(&object_id) {
                        10
                    } else {
                        4
                    }
                }
                _ => 0,
            } + u64::from(
                distance_squared.is_some_and(|distance| distance <= NEAR_DISTANCE.powi(2)),
            ) * 3;
            candidates.push((
                last_frame.saturating_sub(priority),
                Reverse(priority),
                object_id,
                entity,
                creating,
            ));
        }
        let mut removals: Vec<_> = player
            .pending_removals
            .iter()
            .filter_map(|(&key, pending)| {
                (pending.retry_now
                    || ((self.settings.arq || pending.awaits_send())
                        && pending.last_sent.is_none_or(|sent| {
                            if self.settings.arq {
                                now_millis.saturating_sub(pending.last_sent_millis)
                                    >= ARQ_RETRY_MILLIS
                            } else {
                                frame - sent >= REMOVAL_RETRY_FRAMES
                            }
                        })))
                .then_some((
                    pending.last_sent,
                    key,
                    pending.culled_type.is_some(),
                ))
            })
            .collect();
        removals.sort_unstable();
        removals.truncate(MAX_REMOVALS_PER_FRAME);
        for &(_, (object_id, uniqifier), still_alive) in &removals {
            records.push(ServerClone::Remove {
                object_id,
                uniqifier,
                still_alive,
            });
        }
        candidates.sort_unstable_by_key(|&(last_frame, priority, id, _, creating)| {
            (last_frame, priority, !creating, id)
        });
        let mut free_slots = !player.assigned_slots & !(1_u128 << control::RESERVED_SLOT);
        let mut written = Vec::new();
        let mut payload_size = 0;
        for (_, _, object_id, entity, creating) in candidates {
            let create = creating
                .then(|| entity.tree.encode(CREATE, false))
                .flatten();
            let baseline = player
                .visible
                .get(&object_id)
                .filter(|_| entity.node_revisions.is_some() && !entity.awaiting_owner)
                .and_then(|known| known.baseline(self.settings.arq));
            let update = if entity.owner == net_id && !creating {
                Some(Vec::new())
            } else if let (Some((_, acknowledged)), Some(nodes)) =
                (baseline, &entity.node_revisions)
            {
                let mut selected = 0;
                for (index, &revision) in nodes.iter().enumerate() {
                    if revision > acknowledged {
                        selected |= 1 << index;
                    }
                }
                entity.tree.encode_nodes(UPDATE, false, selected)
            } else {
                entity
                    .tree
                    .encode(UPDATE, creating)
                    .or_else(|| (!creating && entity.awaiting_owner).then(Vec::new))
            };
            let size = create.as_ref().map_or(0, Vec::len) + update.as_ref().map_or(0, Vec::len);
            if payload_size + size > MAX_FRAME_PAYLOAD {
                continue;
            }
            if create.is_none() && update.is_none() {
                continue;
            }
            let slot = if self.big
                && entity.entity_type == PLAYER_TYPE
                && !player.visible.contains_key(&object_id)
            {
                if create.is_none() || free_slots == 0 || !self.names.contains_key(&entity.owner) {
                    continue;
                }
                let slot = (127 - free_slots.leading_zeros()) as u8;
                free_slots &= !(1_u128 << slot);
                Some(slot)
            } else {
                None
            };
            payload_size += size;
            written.push((
                object_id,
                entity,
                create,
                update,
                slot,
                baseline.map_or(0, |(frame, _)| frame),
            ));
            if written.len() == 16 {
                break;
            }
        }
        for (object_id, entity, create, update, _, dependent_frame) in &written {
            if let Some(payload) = create {
                records.push(ServerClone::Create {
                    object_id: *object_id,
                    client_id: entity.owner,
                    uniqifier: entity.uniqifier,
                    entity_type: entity.entity_type,
                    creation_token: entity.token,
                    dependent_frame: 0,
                    timestamp: now_millis as u32,
                    payload,
                });
            }
            if let Some(payload) = update {
                let (uniqifier, timestamp) = if create.is_some() {
                    (!entity.uniqifier, (now_millis as u32).wrapping_add(1))
                } else {
                    (entity.uniqifier, entity.timestamp)
                };
                records.push(ServerClone::Sync {
                    object_id: *object_id,
                    client_id: entity.owner,
                    uniqifier,
                    dependent_frame: *dependent_frame,
                    timestamp,
                    payload,
                });
            }
        }

        let fragments = codec::encode_clones(frame, &records, self.extended_ids)?;
        player.server_frame = frame;
        for (_, key, _) in removals {
            if let Some(pending) = player.pending_removals.get_mut(&key) {
                pending.record_send(frame, now_millis);
            }
        }
        if let Some(history) = &mut player.arq_frames {
            history.remove(&frame.saturating_sub(ARQ_HISTORY_FRAMES));
            if !written.is_empty() {
                history.insert(
                    frame,
                    written
                        .iter()
                        .map(|(object_id, entity, ..)| SentEntity {
                            object_id: *object_id,
                            uniqifier: entity.uniqifier,
                            revision: entity.revision,
                        })
                        .collect(),
                );
            }
        }
        for (object_id, entity, create, _, slot, dependency) in written {
            if let Some(slot) = slot {
                player.assigned_slots |= 1_u128 << slot;
                player.slot_events.push(SlotEvent {
                    player: entity.owner,
                    name: self.names[&entity.owner].clone(),
                    slot,
                    entered: true,
                });
            }
            let (known, entered_scope) = match player.visible.entry(object_id) {
                Entry::Occupied(entry) => (entry.into_mut(), false),
                Entry::Vacant(entry) => (
                    entry.insert(Visibility {
                        slot,
                        uniqifier: entity.uniqifier,
                        ..Visibility::default()
                    }),
                    true,
                ),
            };
            if create.is_some() {
                if player.culled_owned.remove(&object_id) {
                    known.owner_notice = true;
                }
                let prior = player
                    .pending_removals
                    .range((object_id, 0)..=(object_id, u16::MAX))
                    .map(|(&key, _)| key)
                    .collect::<Vec<_>>();
                for key in prior {
                    player.pending_removals.remove(&key);
                }
                if self.big && entity.entity_type == PLAYER_TYPE && entered_scope {
                    scope_events.push((entity.owner, true));
                }
                if !self.settings.arq {
                    known.create_frame = Some(frame);
                }
            }
            if dependency == 0 {
                known.base_frame = frame;
            }
            if !self.settings.arq {
                known.owner_notice = false;
            }
            known.sent_frame = frame;
            known.sent_revision = entity.revision;
            known.last_sync_millis = (self.settings.arq || create.is_none()).then_some(now_millis);
        }
        drop(world);
        if let Some(world) = &self.script_world {
            for (player, entered) in scope_events {
                world.notify_scope(net_id, player, entered);
            }
        }
        Some(fragments)
    }

    #[cfg(test)]
    fn process_world(&mut self, now: u64) {
        self.process_world_with_population(now, None);
    }

    pub(super) fn process_world_with_population(
        &mut self,
        now: u64,
        population: Option<&Population>,
    ) -> Vec<(u16, u16, u16)> {
        let Some(world) = self.script_world.clone() else {
            return self.update_ownership(now, population);
        };
        for spawn in world.take_server_spawns() {
            let id = spawn.object_id;
            self.entities.insert(
                id,
                Entity {
                    owner: 0,
                    entity_type: spawn.kind.wire_type(),
                    uniqifier: spawn.uniqifier,
                    token: now as u32,
                    previous_owner: None,
                    timestamp: now as u32,
                    revision: 1,
                    node_revisions: None,
                    awaiting_owner: false,
                    last_received: now,
                    server_slot: true,
                    tree: SyncTree::server_spawn(&spawn, now as u32, self.extended_ids),
                },
            );
        }
        self.apply_script_removals();
        let releasable: Vec<_> = self
            .retired_server_ids
            .iter()
            .copied()
            .filter(|&id| {
                self.players.values().all(|player| {
                    player
                        .pending_removals
                        .range((id, 0)..=(id, u16::MAX))
                        .next()
                        .is_none()
                })
            })
            .collect();
        for id in releasable {
            self.retired_server_ids.remove(&id);
            world.release_server_slot(id);
        }
        let mut transfers = self.reassign_trains_outside_owner_bucket();
        transfers.extend(self.update_ownership(now, population));
        transfers
    }

    fn reassign_trains_outside_owner_bucket(&mut self) -> Vec<(u16, u16, u16)> {
        let Some(world) = self.script_world.clone() else {
            return Vec::new();
        };
        let mut transfers = Vec::new();
        let engines: Vec<_> = self
            .entities
            .iter()
            .filter_map(|(&id, entity)| {
                if entity.entity_type != TRAIN_TYPE || entity.server_slot || entity.owner == 0 {
                    return None;
                }
                let state = world.entity_for_object(id)?;
                (state.train.is_some_and(|train| train.is_engine)
                    && world
                        .player_bucket(entity.owner)
                        .is_some_and(|bucket| bucket != state.bucket))
                .then_some((id, entity.owner, state.bucket))
            })
            .collect();
        for (engine, owner, bucket) in engines {
            let Some(chain) = self.owned_train_chain(&world, engine, owner, bucket) else {
                continue;
            };
            let target = self.players.iter().find_map(|(&id, player)| {
                (world.player_bucket(id) == Some(bucket)
                    && player.owned.len() + chain.len() <= MAX_OWNED_ENTITIES
                    && chain.iter().all(|&car| {
                        self.has_seen_entity(id, car) && !player.has_pending_removal(car)
                    }))
                .then_some(id)
            });
            let Some(target) = target else {
                continue;
            };
            for id in chain {
                self.transfer_visible_entity(owner, target, id);
                transfers.push((id, owner, target));
            }
        }
        transfers
    }

    fn owned_train_chain(
        &self,
        world: &ScriptWorld,
        engine: u16,
        owner: u16,
        bucket: i32,
    ) -> Option<Vec<u16>> {
        let world = world.read();
        let mut chain = Vec::new();
        let mut visited = BTreeSet::new();
        let mut id = engine;
        while id != 0 {
            if !visited.insert(id) || !world.entity_in_scope(id, bucket) {
                return None;
            }
            let clone = self.entities.get(&id)?;
            let train = world.entity(id)?.train?;
            if clone.entity_type != TRAIN_TYPE
                || clone.server_slot
                || clone.owner != owner
                || (id == engine && !train.is_engine)
                || (id != engine && (train.engine != engine || train.is_engine))
            {
                return None;
            }
            chain.push(id);
            id = train.backward;
        }
        Some(chain)
    }

    fn apply_script_removals(&mut self) {
        let Some(world) = self.script_world.clone() else {
            return;
        };
        for id in world.take_script_removals() {
            if let Some(entity) = self.entities.get(&id) {
                if let Some(owner) = self.players.get_mut(&entity.owner) {
                    owner.queue_removal(id, entity.uniqifier, None);
                }
                self.remove_entity(id);
            } else {
                world.remove_entity(id);
                world.release_server_slot(id);
            }
        }
    }

    fn update_ownership(
        &mut self,
        now: u64,
        population: Option<&Population>,
    ) -> Vec<(u16, u16, u16)> {
        let world = self.script_world.as_ref().map(ScriptWorld::read);
        let occupied = self.occupied_vehicles();
        let scope = StreamScope {
            big: self.big,
            settings: self.settings,
            world: world.as_deref(),
            population,
            occupied: &occupied,
        };
        let peers: BTreeMap<_, _> = self
            .players
            .iter()
            .filter(|(_, player)| player.entity_id.is_some())
            .map(|(&id, _)| {
                let bucket = world.as_ref().and_then(|world| world.player_bucket(id));
                (id, self.recipient(id, bucket.unwrap_or_default()))
            })
            .collect();
        let mut assignments = Vec::new();
        let mut stale_clones = Vec::new();
        for (&id, entity) in &self.entities {
            if entity.entity_type == PLAYER_TYPE
                || entity.entity_type == TRAIN_TYPE && !entity.server_slot && entity.owner != 0
            {
                continue;
            }
            let position = entity.position_3d();
            let relevant = |peer: Recipient, known: bool| {
                scope.relevant(peer, id, entity, position, known).is_some()
            };
            let owner_relevant = peers
                .get(&entity.owner)
                .is_some_and(|&recipient| relevant(recipient, true));
            let stale = (self.settings.force_migration || self.big)
                && entity.owner != 0
                && now.saturating_sub(entity.last_received) > STALE_OWNER_MILLIS;
            if stale {
                stale_clones.push(id);
            }
            if owner_relevant && !stale {
                continue;
            }
            if entity.entity_type == 8 && position.is_some_and(|[x, y, _]| x == 0.0 && y == 0.0) {
                continue;
            }
            let mut candidates = peers.iter().filter(|&(&peer, &recipient)| {
                let player = &self.players[&peer];
                (peer == entity.owner || player.owned.len() < MAX_OWNED_ENTITIES)
                    && !player.has_pending_removal(id)
                    && relevant(
                        recipient,
                        peer == entity.owner || player.visible.contains_key(&id),
                    )
            });
            let target = if stale {
                self.closest_candidate(position, candidates.map(|(_, &recipient)| recipient))
            } else {
                candidates.next().map(|(&id, _)| id)
            };
            if let Some(target) = target {
                if target != entity.owner {
                    assignments.push((id, entity.owner, target));
                }
            } else if entity.owner != 0
                && (entity.server_slot
                    || (stale && world.as_ref().is_some_and(|world| world.kept_entity(id))))
            {
                assignments.push((id, entity.owner, 0));
            }
        }
        drop(world);

        for id in stale_clones {
            self.entities
                .get_mut(&id)
                .expect("stale clone")
                .last_received = now;
        }
        let mut transfers = Vec::new();
        for (id, owner, target) in assignments {
            if self
                .players
                .get(&target)
                .is_some_and(|player| player.owned.len() >= MAX_OWNED_ENTITIES)
            {
                continue;
            }
            let entity = self.entities.get_mut(&id).expect("managed clone");
            if !entity.server_slot {
                if target == 0 {
                    entity.server_slot = true;
                    transfers.push((id, owner, SERVER_OBJECT_SLOT));
                } else {
                    transfers.push((id, owner, target));
                }
            }
            self.set_owner(id, owner, target);
        }
        transfers
    }

    pub(super) fn handle_ack(&mut self, net_id: u16, raw: &[u8]) -> bool {
        let Some(player) = self.players.get_mut(&net_id) else {
            return false;
        };
        let Some(history) = &mut player.arq_frames else {
            return false;
        };
        let Some((frame, ignored, recreate)) = read_ack(raw) else {
            return false;
        };
        let Some(objects) = history.remove(&frame) else {
            return false;
        };
        for sent in objects {
            let Some(known) = player.visible.get_mut(&sent.object_id) else {
                continue;
            };
            if sent.uniqifier != known.uniqifier
                || known.sent_frame == 0
                || frame <= known.last_response
                || known.create_frame.is_none_or(|created| frame <= created)
            {
                continue;
            }
            if recreate.contains(&sent.object_id) {
                known.create_frame = None;
                known.reset_delivery();
            } else if ignored.contains(&sent.object_id) {
                known.reset_delivery();
            } else {
                known.owner_notice = false;
                known.last_response = frame;
                known.acknowledged_revision = Some(sent.revision);
            }
        }
        true
    }

    pub(super) fn handle_nak(&mut self, net_id: u16, raw: &[u8]) -> bool {
        if self.settings.arq {
            return false;
        }
        let Some(player) = self.players.get_mut(&net_id) else {
            return false;
        };
        let Some(nak) = read_nak(raw) else {
            return false;
        };
        if nak.frame > player.server_frame {
            return false;
        }

        for (&object_id, known) in &mut player.visible {
            let lost_create = known.create_frame.is_some_and(|created| {
                (nak.recreate.contains(&object_id) && created <= nak.frame)
                    || nak
                        .missing
                        .is_some_and(|(first, last)| (first..=last).contains(&created))
            });
            if lost_create
                || (known.sent_frame <= nak.frame && nak.ignore.contains(&object_id))
                || nak.missing.is_some_and(|(first, last)| {
                    first <= known.sent_frame && last >= known.base_frame
                })
            {
                if lost_create {
                    known.create_frame = None;
                }
                known.owner_notice = self
                    .entities
                    .get(&object_id)
                    .is_some_and(|entity| entity.owner == net_id);
                known.sent_frame = 0;
            }
        }
        if let Some((first, last)) = nak.missing {
            for pending in player.pending_removals.values_mut() {
                if pending
                    .recent_sends
                    .iter()
                    .any(|sent| *sent != 0 && (first..=last).contains(sent))
                {
                    pending.retry_now = true;
                }
            }
        }
        true
    }
}

fn is_newer(value: u32, previous: u32) -> bool {
    value != previous && value.wrapping_sub(previous) < 1 << 31
}

struct Nak {
    frame: u64,
    missing: Option<(u64, u64)>,
    ignore: Vec<u16>,
    recreate: Vec<u16>,
}

fn read_ack(raw: &[u8]) -> Option<(u64, Vec<u16>, Vec<u16>)> {
    let (kind, body) = raw.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*kind) != rage_hash(b"gameStateAck".iter().copied()) {
        return None;
    }
    let (frame, rest) = read_u64(body)?;
    let (ignored, rest) = read_report_ids(rest, 10)?;
    let (recreate, rest) = read_report_ids(rest, 2)?;
    rest.is_empty().then_some((frame, ignored, recreate))
}

fn read_nak(raw: &[u8]) -> Option<Nak> {
    let (kind, body) = raw.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*kind) != rage_hash(b"gameStateNAck".iter().copied()) {
        return None;
    }
    let (&flags, rest) = body.split_first()?;
    if flags & !0xf != 0 || flags & 8 == 0 {
        return None;
    }
    let (frame, mut rest) = read_u64(rest)?;
    let mut missing = None;
    if flags & 1 != 0 {
        let (first, next) = read_u64(rest)?;
        let (last, next) = read_u64(next)?;
        if first > last || last > frame {
            return None;
        }
        missing = Some((first, last));
        rest = next;
    }
    let mut ignore = Vec::new();
    if flags & 2 != 0 {
        (ignore, rest) = read_report_ids(rest, 10)?;
    }
    let mut recreate = Vec::new();
    if flags & 4 != 0 {
        (recreate, rest) = read_report_ids(rest, 2)?;
    }
    rest.is_empty().then_some(Nak {
        frame,
        missing,
        ignore,
        recreate,
    })
}

fn read_u64(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (value, rest) = bytes.split_first_chunk()?;
    Some((u64::from_le_bytes(*value), rest))
}

fn read_report_ids(raw: &[u8], width: usize) -> Option<(Vec<u16>, &[u8])> {
    let (&count, body) = raw.split_first()?;
    let (items, rest) = body.split_at_checked(usize::from(count) * width)?;
    let ids = items
        .chunks_exact(width)
        .map(|item| u16::from_le_bytes([item[0], item[1]]))
        .collect();
    Some((ids, rest))
}

struct SyncTree {
    schema: &'static Node,
    nodes: [Option<NodeData>; NODE_COUNT],
    health: Health,
    flags: EntityFlags,
    appearance: VehicleAppearance,
    player_sync: PlayerSync,
    train: TrainState,
    extended_ids: bool,
}

#[derive(Clone)]
struct NodeData {
    bits: Vec<u8>,
    len: usize,
}

impl SyncTree {
    fn entity_data(&mut self, net_type: u8) -> EntityData {
        self.update_flags(net_type);
        let vehicle = is_vehicle(net_type);
        if vehicle
            && let Some(decoded) = self.nodes[11]
                .as_ref()
                .and_then(|node| appearance::vehicle(node.reader()))
        {
            self.appearance = decoded;
        }
        if net_type == TRAIN_TYPE
            && let Some(decoded) = self.nodes[24].as_ref().and_then(|node| {
                train_state::decode(node.reader(), codec::id_width(self.extended_ids))
            })
        {
            self.train = decoded;
        }
        let health_index = match net_type {
            vehicle if is_vehicle(vehicle) => Some(14),
            6 => Some(12),
            PLAYER_TYPE => Some(9),
            _ => None,
        };
        let decoded = health_index
            .and_then(|index| self.nodes[index].as_ref())
            .and_then(|node| {
                if vehicle {
                    health::vehicle(
                        node.reader(),
                        self.health,
                        codec::id_width(self.extended_ids),
                    )
                } else {
                    health::ped(
                        node.reader(),
                        self.health,
                        codec::id_width(self.extended_ids),
                    )
                }
            });
        if let Some(value) = decoded {
            self.health = value;
        }
        if net_type == 4
            && let Some(decoded) = self.nodes[25]
                .as_ref()
                .and_then(|node| health::heli(node.reader(), self.health.heli))
        {
            self.health.heli = decoded;
        }
        let (model, population) = self.model_and_population(net_type);
        let (rotation, desired_heading) = match net_type {
            vehicle if is_vehicle(vehicle) => (self.vehicle_rotation().unwrap_or_default(), 0.0),
            6 => self.ped_rotation(16).unwrap_or_default(),
            PLAYER_TYPE => self.ped_rotation(17).unwrap_or_default(),
            _ => Default::default(),
        };
        let (velocity, angular_velocity) = if vehicle {
            let velocity = self.nodes[19]
                .as_ref()
                .and_then(|node| node.reader().velocity(12, 0.0625))
                .unwrap_or_default();
            let angular_velocity = self.nodes[20]
                .as_ref()
                .and_then(|node| {
                    let mut bits = node.reader();
                    if bits.read(1)? != 0 {
                        return Some([0.0; 3]);
                    }
                    bits.velocity(10, 0.03125)
                })
                .unwrap_or_default();
            (velocity, angular_velocity)
        } else {
            ([0.0; 3], [0.0; 3])
        };
        let ped_vehicle = match net_type {
            PLAYER_TYPE => self.ped_vehicle(4),
            6 => self.ped_vehicle(5),
            _ => None,
        };
        let seat = ped_vehicle.and_then(|(vehicle, index)| {
            Some(VehicleSeat {
                vehicle,
                index: index?,
            })
        });
        let exiting_vehicle =
            ped_vehicle.and_then(|(vehicle, index)| index.is_none().then_some(vehicle));
        let position = self.decoded_position(net_type);
        if net_type == PLAYER_TYPE {
            self.player_sync.position = self.coordinates(net_type, 0.0);
            self.player_sync.vehicle = ped_vehicle.map(|(vehicle, _)| vehicle);
            if let Some(camera) = self.nodes[30]
                .as_ref()
                .and_then(|node| player_sync::camera(node.reader()))
            {
                self.player_sync.camera = camera;
            }
            if let Some(state) = self.nodes[7].as_ref().and_then(|node| {
                player_sync::game_state(node.reader(), codec::id_width(self.extended_ids))
            }) {
                self.player_sync.voice = state.voice;
                if let Some(protection) = state.protection {
                    self.player_sync.protection = protection;
                }
                if let Some(modifiers) = state.modifiers {
                    self.player_sync.modifiers = modifiers;
                }
            }
        }
        EntityData {
            coordinates: Coordinates {
                has_position: position.is_some(),
                position: position.unwrap_or_else(|| self.coordinates(net_type, 512.0)),
                seat,
            },
            exiting_vehicle,
            model,
            population,
            velocity,
            angular_velocity,
            rotation,
            desired_heading,
            health: self.health,
            flags: self.flags,
            appearance: self.appearance,
            player_sync: self.player_sync,
            train: (net_type == TRAIN_TYPE).then_some(self.train),
        }
    }

    fn update_flags(&mut self, net_type: u8) {
        let (physical, script, info, vehicle) = match net_type {
            vehicle if is_vehicle(vehicle) => (4, 6, Some(9), Some(5)),
            6 => (4, 7, Some(10), None),
            PLAYER_TYPE => (3, 6, None, None),
            5 | 7 => (4, 6, Some(9), None),
            _ => return,
        };
        let reader = |index: usize| self.nodes[index].as_ref().map(NodeData::reader);
        let attachment_node = match net_type {
            PLAYER_TYPE => 8,
            6 => 11,
            _ => 10,
        };
        let attachment = reader(attachment_node).and_then(|mut bits| {
            let target = if bits.read(1)? != 0 {
                let target = bits.read(codec::id_width(self.extended_ids))? as u16;
                (target != 0).then_some(target)
            } else {
                None
            };
            Some(target)
        });
        if let Some(target) = attachment {
            self.flags.attachment_target = target;
        }
        if let Some(visible) = reader(physical).and_then(|mut bits| bits.read(1)) {
            self.flags.visible = visible != 0;
        }
        if let Some(state) = reader(script).and_then(|mut bits| bits.read(2)) {
            self.flags.uses_collision = state & 2 != 0;
            self.flags.frozen = state & 1 != 0;
        }
        if let Some(info) = info {
            let hash = reader(info).and_then(|mut bits| {
                if bits.read(1)? != 0 {
                    bits.read(32)
                } else {
                    Some(0)
                }
            });
            let previous = self.flags.script_hash.unwrap_or_default();
            self.flags.script_hash = Some(hash.map_or(previous, |value| value as u32));
        }
        if let Some(bits) = vehicle.and_then(reader) {
            vehicle_state::update(bits, &mut self.flags, codec::id_width(self.extended_ids));
        }
        if let Some((game_state, movement)) = match net_type {
            PLAYER_TYPE => Some((4, 10)),
            6 => Some((5, 13)),
            _ => None,
        } {
            let id_width = codec::id_width(self.extended_ids);
            if let Some(state) =
                reader(game_state).and_then(|bits| ped_state::game_state(bits, id_width))
            {
                self.flags.action_mode = state.action_mode;
                self.flags.handcuffed = state.handcuffed;
                self.flags.current_weapon = state.weapon;
                self.flags.flashlight = state.flashlight;
            }
            if let Some([stealth, strafing, ragdoll]) =
                reader(movement).and_then(ped_state::movement)
            {
                self.flags.stealth_movement = stealth;
                self.flags.strafing = strafing;
                self.flags.ragdoll = ragdoll;
            }
        }
        if net_type == 4
            && let Some(controls) =
                reader(26).and_then(|bits| aircraft::helicopter_controls(bits, self.flags.aircraft))
        {
            self.flags.aircraft = controls;
        }
        if net_type == 9 {
            if let Some(gear) = reader(25).and_then(|mut bits| bits.read(3)) {
                self.flags.aircraft.landing_gear = gear as u8;
            }
            if let Some(nozzle) = reader(26).and_then(aircraft::plane_flight_nozzle) {
                self.flags.aircraft.flight_nozzle_position = nozzle;
            }
        }
        if net_type == BOAT_TYPE
            && let Some(condition) = reader(24).and_then(vehicle_state::boat_condition)
        {
            self.flags.boat = condition;
        }
        if vehicle.is_some()
            && let Some(damage) = reader(12).and_then(vehicle_state::damage)
        {
            self.flags.vehicle_damage = damage;
        }
        let ai_node = match net_type {
            6 => Some(14),
            PLAYER_TYPE => Some(11),
            _ => None,
        };
        if let Some(relationship_group) = ai_node.and_then(reader).and_then(|mut bits| {
            let hash = bits.read(32)?;
            bits.skip(32)?;
            Some(hash as i32)
        }) {
            self.flags.ped_relationship_group = relationship_group;
        }
        let task_node = match net_type {
            6 => Some(18),
            PLAYER_TYPE => Some(19),
            _ => None,
        };
        if let Some(task) = task_node.and_then(reader).and_then(ped_tasks::read) {
            self.flags.ped_script_task = task;
        }
        if net_type == 9
            && let Some(lock_on) = reader(25)
                .and_then(|bits| aircraft::plane_lock_on(bits, codec::id_width(self.extended_ids)))
        {
            self.flags.aircraft_lock_on = lock_on;
        }
        if net_type == PLAYER_TYPE
            && let Some(wanted) =
                reader(31).and_then(|bits| player_wanted::read(bits, self.flags.wanted))
        {
            self.flags.wanted = wanted;
        }
        if is_vehicle(net_type)
            && let Some(value) = reader(21).and_then(|mut bits| bits.read_signed(10))
        {
            self.flags.steering_angle = (value as f32 / 511.0) * (180.0 / std::f32::consts::PI);
        }
    }

    fn ped_rotation(&self, index: usize) -> Option<([f32; 3], f32)> {
        let mut reader = self.nodes[index].as_ref()?.reader();
        let degrees = |value: i32| {
            let radians = (value as f32 / 127.0) * std::f32::consts::TAU;
            (f64::from(radians) * 180.0 / f64::from(std::f32::consts::PI)) as f32
        };
        let current = degrees(reader.read_signed(8)?);
        let desired = degrees(reader.read_signed(8)?);
        Some(([0.0, 0.0, current], desired))
    }

    fn vehicle_rotation(&self) -> Option<[f32; 3]> {
        let mut reader = self.nodes[18].as_ref()?.reader();
        let largest = reader.read(2)?;
        const COMPONENT_LIMIT: f32 = 1.0 / f32::from_bits(0x3fb5_04f7);
        let minimum = -COMPONENT_LIMIT;
        let range = -2.0 * minimum;
        let mut quaternion = [0.0; 4];
        let mut remaining = 1.0;
        for (index, component) in quaternion.iter_mut().enumerate() {
            if index != largest {
                *component = reader.read(11)? as f32 * (1.0 / 2047.0) * range + minimum;
                remaining -= *component * *component;
            }
        }
        quaternion[largest] = remaining.sqrt();
        let [x, y, z, w] = quaternion;
        let right = [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ];
        let forward = [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ];
        let up = [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ];
        let yaw = (-forward[0]).atan2(forward[1]);
        let pitch = forward[2].atan2((right[2] * right[2] + up[2] * up[2]).sqrt());
        let (sine, cosine) = yaw.sin_cos();
        let roll = (cosine * up[0] + sine * up[1]).atan2(cosine * right[0] + sine * right[1]);
        Some([pitch, roll, yaw].map(f32::to_degrees))
    }

    fn model_and_population(&self, net_type: u8) -> (u32, u8) {
        let read_node = |index: usize| self.nodes[index].as_ref().map(NodeData::reader);
        match net_type {
            vehicle if is_vehicle(vehicle) => {
                let mut creation = read_node(0);
                let model = creation.as_mut().and_then(|bits| bits.read(32));
                let population = read_node(8)
                    .and_then(|mut bits| {
                        bits.read(35)?;
                        if bits.read(1)? != 0 {
                            bits.read(16)?;
                        }
                        bits.read(4)
                    })
                    .or_else(|| creation.as_mut()?.read(4));
                (
                    model.unwrap_or_default() as u32,
                    population.unwrap_or_default() as u8,
                )
            }
            6 => {
                let mut creation = read_node(0);
                let population = creation.as_mut().and_then(|bits| {
                    bits.read(2)?;
                    bits.read(4)
                });
                let model = creation.as_mut().and_then(|bits| bits.read(32));
                let population = read_node(9)
                    .and_then(|mut bits| bits.read(4))
                    .or(population);
                (
                    model.unwrap_or_default() as u32,
                    population.unwrap_or_default() as u8,
                )
            }
            3 => (
                read_node(0)
                    .and_then(|mut bits| bits.read(32))
                    .unwrap_or_default() as u32,
                0,
            ),
            5 => (
                read_node(0)
                    .and_then(|mut bits| {
                        bits.read(5)?;
                        bits.read(32)
                    })
                    .unwrap_or_default() as u32,
                0,
            ),
            PLAYER_TYPE => (
                read_node(12)
                    .and_then(|mut bits| bits.read(32))
                    .unwrap_or_default() as u32,
                0,
            ),
            _ => (0, 0),
        }
    }

    fn coordinates(&self, net_type: u8, horizontal_origin: f32) -> [f32; 3] {
        let (sector_node, offset_node, player) = match net_type {
            vehicle if is_vehicle(vehicle) => (16, Some(17), false),
            6 => (27, Some(28), false),
            7 => (16, None, false),
            PLAYER_TYPE => (28, Some(29), true),
            _ => return [0.0; 3],
        };
        let mut sector = self.nodes[sector_node].as_ref().map(NodeData::reader);
        let mut offset = offset_node.and_then(|index| self.sector_offset(index, player));
        let mut sector = |width, default| {
            sector
                .as_mut()
                .and_then(|bits| bits.read(width))
                .map_or(default, |value| value as f32)
        };
        let mut offset = |divisor: f32| {
            offset
                .as_mut()
                .and_then(|bits| bits.read(12))
                .map_or(0.0, |value| (value as f32 / 4095.0) * divisor)
        };
        [
            (sector(10, horizontal_origin) - 512.0) * 54.0 + offset(54.0),
            (sector(10, horizontal_origin) - 512.0) * 54.0 + offset(54.0),
            sector(6, 0.0) * 69.0 + offset(69.0) - 1700.0,
        ]
    }

    fn decoded_position(&self, net_type: u8) -> Option<[f32; 3]> {
        if net_type == 3 {
            let (mut raw, [x, y]) = self.door_position_bits()?;
            let z = raw.read(19)? as f32 * (4416.0 / 524287.0) - 1700.0;
            return Some([x, y, z]);
        }
        let (sector_node, offset_node, player) = match net_type {
            5 => (16, 17, false),
            vehicle if is_vehicle(vehicle) => (16, 17, false),
            6 => (27, 28, false),
            7 => return Some(self.coordinates(net_type, 512.0)),
            8 => return self.pickup_placement_position(),
            PLAYER_TYPE => (28, 29, true),
            _ => return None,
        };
        let (mut sector, mut offset) = self.position_bits(sector_node, offset_node, player)?;
        let resolution = if net_type == 5 && offset.read(1)? != 0 {
            20
        } else {
            12
        };
        let [x, y] = Self::sector_xy(&mut sector, &mut offset, resolution)?;
        let delta_z = offset.read(resolution)? as f32 * (69.0 / ((1 << resolution) - 1) as f32);
        let z = sector.read(6)? as f32 * 69.0 + delta_z - 1700.0;
        Some([x, y, z])
    }

    fn position(&self, sector_node: usize, offset_node: usize, player: bool) -> Option<[f32; 2]> {
        let (mut sector, mut offset) = self.position_bits(sector_node, offset_node, player)?;
        Self::sector_xy(&mut sector, &mut offset, 12)
    }

    fn position_bits(
        &self,
        sector_node: usize,
        offset_node: usize,
        player: bool,
    ) -> Option<(Bits<'_>, Bits<'_>)> {
        let sector = self.nodes[sector_node].as_ref()?.reader();
        let offset = self.sector_offset(offset_node, player)?;
        Some((sector, offset))
    }

    fn object_position(&self) -> Option<[f32; 2]> {
        let mut sector = self.nodes[16].as_ref()?.reader();
        let mut offset = self.nodes[17].as_ref()?.reader();
        let resolution = if offset.read(1)? == 0 { 12 } else { 20 };
        Self::sector_xy(&mut sector, &mut offset, resolution)
    }

    fn sector_xy(
        sector: &mut Bits<'_>,
        offset: &mut Bits<'_>,
        resolution: usize,
    ) -> Option<[f32; 2]> {
        let max_offset = ((1 << resolution) - 1) as f32;
        let mut axis = || {
            Some(
                (sector.read(10)? as f32 - 512.0) * 54.0
                    + offset.read(resolution)? as f32 * (54.0 / max_offset),
            )
        };
        Some([axis()?, axis()?])
    }

    fn door_position(&self) -> Option<[f32; 2]> {
        Some(self.door_position_bits()?.1)
    }

    fn door_position_bits(&self) -> Option<(Bits<'_>, [f32; 2])> {
        let mut raw = self.nodes[0].as_ref()?.reader();
        raw.read(32)?;
        let horizontal = Self::absolute_xy(&mut raw)?;
        Some((raw, horizontal))
    }

    fn pickup_placement_position(&self) -> Option<[f32; 3]> {
        let mut raw = self.nodes[0].as_ref()?.reader();
        if raw.read(1)? != 0 {
            return Some([0.0; 3]);
        }
        let [x, y] = Self::absolute_xy(&mut raw)?;
        let z = raw.read(19)? as f32 * (4416.0 / 524287.0) - 1700.0;
        Some([x, y, z])
    }

    fn absolute_xy(raw: &mut Bits<'_>) -> Option<[f32; 2]> {
        let mut axis = || {
            let negative = raw.read(1)? != 0;
            let magnitude = raw.read(18)? as f32 * (27648.0 / 262143.0);
            Some(if negative { -magnitude } else { magnitude })
        };
        Some([axis()?, axis()?])
    }

    fn sector_offset(&self, node: usize, player: bool) -> Option<Bits<'_>> {
        let mut offset = self.nodes[node].as_ref()?.reader();
        if player && offset.read(1)? != 0 {
            offset.read(2)?;
            if offset.read(1)? != 0 {
                offset.read(codec::id_width(self.extended_ids) + 38)?;
            }
        }
        Some(offset)
    }

    fn player_vehicle(&self) -> Option<u16> {
        let (vehicle, seat) = self.ped_vehicle(4)?;
        seat.map(|_| vehicle)
    }

    fn ped_vehicle(&self, node: usize) -> Option<(u16, Option<u8>)> {
        let mut state = self.nodes[node].as_ref()?.reader();
        ped_state::vehicle(&mut state, codec::id_width(self.extended_ids))?
    }

    fn new(schema: &'static Node, payload: &[u8], extended_ids: bool) -> Option<Self> {
        let mut tree = Self {
            extended_ids,
            ..Self::empty(schema)
        };
        tree.apply(CREATE, payload)?;
        tree.nodes[0].as_ref().filter(|data| data.len != 0)?;
        Some(tree)
    }

    fn empty(schema: &'static Node) -> Self {
        Self {
            schema,
            nodes: [const { None }; NODE_COUNT],
            extended_ids: false,
            health: Health::default(),
            flags: EntityFlags::default(),
            appearance: VehicleAppearance::default(),
            player_sync: PlayerSync::default(),
            train: TrainState::default(),
        }
    }

    fn apply(&mut self, mode: u8, payload: &[u8]) -> Option<u32> {
        if payload.is_empty() {
            return Some(0);
        }
        let mut reader = Bits::new(payload);
        let additional = mode == UPDATE && reader.read(1)? != 0;
        let mut next = self.nodes.clone();
        let changed = self.schema.parse(
            &mut reader,
            mode,
            additional,
            codec::id_width(self.extended_ids),
            &mut next,
        )?;
        if next.iter().flatten().map(|node| node.len).sum::<usize>() > MAX_TREE_BITS {
            return None;
        }
        self.nodes = next;
        Some(changed)
    }

    fn encode(&self, mode: u8, first: bool) -> Option<Vec<u8>> {
        self.encode_nodes(mode, first, u32::MAX)
    }

    fn encode_nodes(&self, mode: u8, first: bool, selected: u32) -> Option<Vec<u8>> {
        let mut writer = BitOutput::default();
        if mode == UPDATE {
            writer.write(1, 1);
        }
        let wrote = self
            .schema
            .emit(&mut writer, mode, first, &self.nodes, selected);
        wrote.then_some(writer.bytes)
    }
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

fn entity_schema(entity_type: u8) -> Option<&'static Node> {
    match entity_type {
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
    }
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

impl Node {
    fn parse(
        &self,
        reader: &mut Bits<'_>,
        mode: u8,
        additional: bool,
        node_length_bits: usize,
        nodes: &mut [Option<NodeData>],
    ) -> Option<u32> {
        if self.modes & mode == 0 || (self.additional && !additional) {
            return Some(0);
        }
        if self.gate & mode != 0 && reader.read(1)? == 0 {
            return Some(0);
        }
        let mut changed = 0;
        match self.kind {
            NodeKind::Group(children) => {
                for child in children {
                    changed |= child.parse(reader, mode, additional, node_length_bits, nodes)?;
                }
            }
            NodeKind::Data(index) => {
                changed |= 1 << index;
                let len = reader.read(node_length_bits)?;
                let mut output = BitOutput::default();
                for _ in 0..len {
                    output.write(1, reader.read(1)?);
                }
                nodes[index] = (len != 0).then_some(NodeData {
                    bits: output.bytes,
                    len,
                });
            }
        }
        Some(changed)
    }

    fn emit(
        &self,
        output: &mut BitOutput,
        mode: u8,
        first: bool,
        nodes: &[Option<NodeData>],
        selected: u32,
    ) -> bool {
        if self.modes & mode == 0 || (self.additional && mode == CREATE) {
            return false;
        }
        match self.kind {
            NodeKind::Group(children) => {
                if self.gate & mode != 0 {
                    output.write(1, 1);
                }
                let mut wrote = false;
                for child in children {
                    wrote |= child.emit(output, mode, first, nodes, selected);
                }
                wrote
            }
            NodeKind::Data(index) => {
                let data = nodes[index]
                    .as_ref()
                    .filter(|_| (!first || self.additional) && selected & (1 << index) != 0);
                if self.gate & mode != 0 {
                    output.write(1, usize::from(data.is_some()));
                }
                let Some(data) = data else {
                    return false;
                };
                let mut reader = Bits::new(&data.bits);
                for _ in 0..data.len {
                    output.write(1, reader.read(1).unwrap_or_default());
                }
                true
            }
        }
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    offset: usize,
    len: usize,
}

impl<'a> Bits<'a> {
    fn skip(&mut self, width: usize) -> Option<()> {
        if width > self.remaining() {
            return None;
        }
        self.offset += width;
        Some(())
    }

    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
            len: bytes.len() * 8,
        }
    }

    fn remaining(&self) -> usize {
        self.len - self.offset
    }

    fn read(&mut self, len: usize) -> Option<usize> {
        if self.remaining() < len {
            return None;
        }
        let mut value = 0;
        for _ in 0..len {
            let bit = self.bytes[self.offset / 8] >> (7 - self.offset % 8) & 1;
            value = (value << 1) | usize::from(bit);
            self.offset += 1;
        }
        Some(value)
    }

    fn velocity(&mut self, width: usize, scale: f32) -> Option<[f32; 3]> {
        let mut velocity = [0.0; 3];
        for component in &mut velocity {
            *component = self.read_signed(width)? as f32 * scale;
        }
        Some(velocity)
    }

    fn read_signed(&mut self, width: usize) -> Option<i32> {
        let negative = self.read(1)? != 0;
        let magnitude = self.read(width - 1)? as i32;
        Some(if negative { -magnitude } else { magnitude })
    }
}

impl NodeData {
    fn reader(&self) -> Bits<'_> {
        Bits {
            bytes: &self.bits,
            offset: 0,
            len: self.len,
        }
    }
}

#[derive(Default)]
struct BitOutput {
    bytes: Vec<u8>,
    offset: usize,
}

impl BitOutput {
    fn write(&mut self, len: usize, value: usize) {
        for shift in (0..len).rev() {
            if self.offset.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.offset / 8] |= (((value >> shift) & 1) as u8) << (7 - self.offset % 8);
            self.offset += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use lz4_flex::block::{compress, decompress};

    use super::*;
    use crate::server::{
        WorldEvent,
        onesync::{OneSync, codec::BitReader},
    };

    fn client_create() -> Vec<u8> {
        let mut bits = BitOutput::default();
        bits.write(13, 5);
        bits.write(5, 0b11001);
        bits.write(1, 0);
        bits.write(1, 0);
        for _ in 0..5 {
            bits.write(1, 0);
        }
        bits.write(1, 0);
        bits.write(1, 0);
        bits.write(1, 0);
        bits.write(1, 0);
        bits.write(1, 0);
        bits.bytes
    }

    fn client_update(orientation: usize) -> Vec<u8> {
        let mut bits = BitOutput::default();
        bits.write(1, 1);
        bits.write(1, 0);
        bits.write(1, 1);
        bits.write(1, 1);
        bits.write(13, 5);
        bits.write(5, orientation);
        for _ in 0..6 {
            bits.write(1, 0);
        }
        bits.bytes
    }

    fn create(object_id: u16) -> ClientClone {
        ClientClone::Create {
            object_id,
            uniqifier: 14,
            entity_type: PLAYER_TYPE,
            creation_token: 7,
            payload: client_create(),
        }
    }

    fn frame_records(packet: &[u8]) -> Vec<u8> {
        decompress(&packet[12..], 16_384).unwrap()
    }

    #[test]
    fn player_tree_strips_leaf_lengths_and_keeps_sparse_updates() {
        let mut tree = SyncTree::new(&PLAYER_TREE, &client_create(), false).unwrap();
        let create = tree.encode(CREATE, false).unwrap();
        let mut read_create = BitReader::new(&create);
        assert_eq!(read_create.read(5), Some(0b11001));
        assert!(tree.encode(UPDATE, false).is_none());
        assert!(tree.apply(UPDATE, &client_update(0b10101)).is_some());
        let mut repeated = client_update(0b10101);
        *repeated.last_mut().unwrap() |= 1;
        repeated.push(0x5a);
        assert!(tree.apply(UPDATE, &repeated).is_some());
        assert!(tree.apply(UPDATE, &[0b10110000]).is_none());
        let packet = tree.encode(UPDATE, false).unwrap();
        let mut reader = BitReader::new(&packet);
        assert_eq!(reader.read(1), Some(1));
        assert_eq!(reader.read(20), Some(0b11100000100000000000));
        assert_eq!(reader.read(2), Some(0b11));
        assert_eq!(reader.read(5), Some(0b10101));
        assert!(tree.encode(UPDATE, true).is_none());
    }

    #[test]
    fn only_the_owner_can_create_update_and_remove_a_player() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(10, ClientPacket::Clones(vec![create(24)]), |_| false);
        assert!(sync.entities.is_empty());
        sync.handle(
            10,
            ClientPacket::Clones(vec![create(24), create(25)]),
            |_| true,
        );
        assert_eq!(sync.players[&10].entity_id, Some(24));
        assert!(!sync.entities.contains_key(&25));

        sync.handle(
            20,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 24,
                uniqifier: 14,
                payload: client_update(0b11011),
            }]),
            |_| true,
        );
        assert_eq!(sync.entities[&24].revision, 1);

        sync.handle(
            10,
            ClientPacket::Clones(vec![
                ClientClone::Timestamp(50),
                ClientClone::Frame(1),
                ClientClone::Sync {
                    object_id: 24,
                    uniqifier: 14,
                    payload: client_update(0b11011),
                },
            ]),
            |_| true,
        );
        assert_eq!(sync.entities[&24].revision, 2);
        assert_eq!(sync.entities[&24].timestamp, 50);

        sync.handle(
            10,
            ClientPacket::Clones(vec![
                ClientClone::Timestamp(51),
                ClientClone::Frame(2),
                ClientClone::Sync {
                    object_id: 24,
                    uniqifier: 14,
                    payload: client_update(0b11011),
                },
            ]),
            |_| true,
        );
        assert_eq!(sync.entities[&24].revision, 3);
        assert_eq!(sync.entities[&24].timestamp, 51);

        let waiting = frame_records(&sync.frame(20, 51).unwrap()[0]);
        let mut reader = BitReader::new(&waiting);
        assert_eq!(reader.read(3), Some(5));
        assert_eq!(reader.read(64), Some(51_u64 << 32));
        assert_eq!(reader.read(3), Some(7));
        assert!(sync.players[&20].visible.is_empty());
        sync.handle(20, ClientPacket::Clones(vec![create(25)]), |_| true);

        let other = frame_records(&sync.frame(20, 52).unwrap()[0]);
        let mut reader = BitReader::new(&other);
        assert_eq!(reader.read(3), Some(5));
        assert_eq!(reader.read(64), Some(52_u64 << 32));
        assert_eq!(reader.read(3), Some(1));
        assert_eq!(reader.read(13), Some(24));
        assert_eq!(reader.read(16), Some(10));

        assert!(sync.remove_peer(10).is_empty());
        assert!(!sync.entities.contains_key(&24));
        let remove = frame_records(&sync.frame(20, 53).unwrap()[0]);
        let mut reader = BitReader::new(&remove);
        assert_eq!(reader.read(3), Some(5));
        assert_eq!(reader.read(64), Some(53_u64 << 32));
        assert_eq!(reader.read(3), Some(3));
        assert!(sync.players[&20].pending_removals.contains_key(&(24, 14)));
        sync.handle(
            20,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: 24,
                uniqifier: 14,
            }]),
            |_| false,
        );
        assert!(sync.players[&20].pending_removals.is_empty());
    }

    fn land_entity(object_id: u16, entity_type: u8, mandatory_fields: usize) -> ClientClone {
        let mut input = BitOutput::default();
        for _ in 0..mandatory_fields {
            input.write(13, 5);
            input.write(5, 0b11001);
        }
        input.write(24, 0);
        ClientClone::Create {
            object_id,
            entity_type,
            uniqifier: 14,
            creation_token: 0,
            payload: input.bytes,
        }
    }

    fn automobile(object_id: u16, model: usize, population: usize, token: u32) -> ClientClone {
        let mut creation = BitOutput::default();
        creation.write(13, 36);
        creation.write(32, model);
        creation.write(4, population);
        creation.write(13, 1);
        creation.write(1, 1);
        creation.write(24, 0);
        ClientClone::Create {
            object_id,
            entity_type: 0,
            uniqifier: 14,
            creation_token: token,
            payload: creation.bytes,
        }
    }

    #[test]
    fn migrates_visible_vehicle_and_ped_clones_on_disconnect() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![
                create(24),
                land_entity(25, 0, 2),
                land_entity(26, 6, 1),
            ]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        assert_eq!(sync.players[&10].entity_id, Some(24));
        assert_eq!(sync.entities[&25].entity_type, 0);
        assert_eq!(sync.entities[&26].entity_type, 6);
        sync.frame(20, 42).unwrap();
        for id in [24, 25, 26] {
            assert_eq!(sync.players[&20].visible[&id].create_frame, Some(1));
        }
        assert_eq!(sync.remove_peer(10), [(25, 20), (26, 20)]);
        assert_eq!(
            sync.entities.keys().copied().collect::<Vec<_>>(),
            [25, 26, 27]
        );
        assert_eq!(sync.entities[&25].owner, 20);
        assert_eq!(sync.entities[&26].owner, 20);
        assert_eq!(sync.players[&20].pending_removals.len(), 1);
    }

    #[test]
    fn ranks_at_most_five_relevant_slots_using_the_first_three_dimensional_focus() {
        let mut sync = Replication::default();
        for (id, slot) in [(12, 21), (11, 25), (10, 23), (9, 24), (8, 22), (1, 16)] {
            sync.add_peer_at(id, slot);
        }
        let candidates = || {
            [
                (12, 10.0, 0.0),
                (11, 7.0, 12.0),
                (10, 15.0, 0.0),
                (9, 8.0, 4.0),
                (8, 11.0, 0.0),
                (1, 7.0, 0.0),
            ]
            .into_iter()
            .map(|(id, x, z)| Recipient {
                id,
                bucket: 0,
                focus: Some([x, 0.0, z]),
                camera_position: Some([7.0, 0.0, 0.0]),
                camera_rotation: None,
            })
        };
        assert_eq!(
            sync.closest_candidate(Some([7.0, 0.0, 0.0]), candidates()),
            Some(12)
        );
        assert_eq!(
            sync.closest_candidate(Some([0.0; 3]), candidates()),
            Some(11)
        );
        assert_eq!(sync.closest_candidate(None, candidates()), Some(11));
        assert_eq!(
            sync.closest_candidate(
                Some([7.0, 0.0, 0.0]),
                candidates().filter(|peer| peer.id != 10)
            ),
            Some(1)
        );
    }

    #[test]
    fn ped_control_requires_the_current_owner_and_a_visible_target_in_the_same_bucket() {
        let (mut sync, world) = big_world(3);
        sync.handle(1, ClientPacket::Clones(vec![land_entity(25, 6, 1)]), |_| {
            true
        })
        .unwrap();
        let handle = world.entity_for_object(25).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
        let take = |sync: &mut Replication, sender, target| {
            sync.handle(
                sender,
                ClientPacket::Clones(vec![ClientClone::Takeover {
                    object_id: 25,
                    client_id: target,
                }]),
                |id| id == 25,
            )
            .unwrap()
            .transfers
        };
        assert!(take(&mut sync, 1, 2).is_empty());
        sync.frame(2, 10).unwrap();
        sync.frame(3, 10).unwrap();
        assert!(take(&mut sync, 3, 2).is_empty());
        world.set_player_bucket(2, 8);
        assert!(take(&mut sync, 1, 2).is_empty());
        world.set_player_bucket(2, 0);
        world.set_entity_bucket(handle, 8);
        assert!(take(&mut sync, 1, 2).is_empty());
        world.set_entity_bucket(handle, 0);
        assert_eq!(take(&mut sync, 1, 2), [(25, 2)]);
        assert_eq!(sync.players[&3].visible[&25].sent_frame, 0);
        assert!(take(&mut sync, 1, 3).is_empty());
        assert_eq!(take(&mut sync, 2, 1), [(25, 1)]);
        assert_eq!(world.entity_for_handle(handle).unwrap().owner, 1);
        assert_eq!(
            world.entity_for_handle(handle).unwrap().first_owner,
            Some(1)
        );
    }

    #[test]
    fn bucket_exit_culls_the_owners_copy_and_recreates_it_on_return() {
        for arq in [false, true] {
            let world = ScriptWorld::default();
            let mut sync = Replication::default();
            sync.set_script_world(world.clone());
            sync.update_settings(ReplicationSettings {
                arq,
                ..Default::default()
            });
            sync.add_peer(1);
            sync.handle(
                1,
                ClientPacket::Clones(vec![create(1), land_entity(2, 0, 2)]),
                |_| true,
            );
            for event in world.events() {
                if let crate::server::WorldEvent::Creating(handle) = event {
                    assert!(world.resolve_creation(handle, true));
                }
            }
            let revision = sync.entities[&2].revision;
            let records = |sync: &mut Replication, now| {
                sync.frame(1, now)
                    .unwrap()
                    .iter()
                    .flat_map(|packet| outbound_records(packet))
                    .collect::<Vec<_>>()
            };
            assert_eq!(world.set_player_bucket(1, 9), Some(0));
            assert!(records(&mut sync, 100).contains(&WireRecord::Remove(2, 14)));
            sync.handle(
                1,
                ClientPacket::Clones(vec![
                    vehicle_position_update(Some(513)),
                    ClientClone::Remove {
                        object_id: 2,
                        uniqifier: 14,
                    },
                ]),
                |_| true,
            );
            assert_eq!(sync.entities[&2].revision, revision);
            assert_eq!(world.entity_for_object(2).unwrap().bucket, 0);
            sync.handle(
                1,
                ClientPacket::Acks(vec![Ack::Remove {
                    object_id: 2,
                    uniqifier: 14,
                }]),
                |_| true,
            );
            assert!(records(&mut sync, 200).is_empty());
            assert_eq!(world.set_player_bucket(1, 0), Some(9));
            assert!(records(&mut sync, 300).contains(&WireRecord::Create(2, 14)));
            if arq {
                assert!(records(&mut sync, 360).contains(&WireRecord::Create(2, 14)));
                sync.handle(
                    1,
                    ClientPacket::Acks(vec![Ack::Create {
                        object_id: 2,
                        uniqifier: 14,
                    }]),
                    |_| true,
                );
            }
            sync.handle(
                1,
                ClientPacket::Clones(vec![ClientClone::Remove {
                    object_id: 2,
                    uniqifier: 14,
                }]),
                |_| true,
            );
            assert!(world.entity_for_object(2).is_none());
        }
    }

    #[test]
    fn transfers_only_visible_vehicles_from_their_current_owner() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        for event in world.events() {
            let crate::server::WorldEvent::Creating(handle) = event else {
                panic!("unexpected initial world event");
            };
            assert!(world.resolve_creation(handle, true));
        }
        assert_eq!(world.entity_for_object(25).unwrap().first_owner, Some(10));
        assert!(!sync.can_request_control(20, 10, 25));
        sync.frame(20, 42).unwrap();
        assert!(sync.can_request_control(20, 10, 25));
        assert!(!sync.can_request_control(20, 10, 24));

        assert!(sync.transfer_entity(20, 10, 25).is_empty());
        let transfer = ClientClone::Takeover {
            object_id: 25,
            client_id: 20,
        };
        let batch = sync
            .handle(10, ClientPacket::Clones(vec![transfer]), |_| true)
            .unwrap();
        assert_eq!(batch.transfers, [(25, 20)]);
        assert_eq!(sync.entities[&25].owner, 20);
        let transferred = world.entity_for_object(25).unwrap();
        assert_eq!(transferred.owner, 20);
        assert_eq!(transferred.first_owner, Some(10));
        assert!(sync.entities[&25].awaiting_owner);
        assert!(sync.remove_peer(10).is_empty());
        assert!(sync.entities.contains_key(&25));
        sync.add_peer(10);
        let retained = world.entity_for_handle(transferred.handle).unwrap();
        assert_eq!(retained.owner, 20);
        assert_eq!(retained.first_owner, None);
        let frame = frame_records(&sync.frame(20, 43).unwrap()[0]);
        let mut reader = BitReader::new(&frame);
        assert_eq!(reader.read(3), Some(5));
        reader.read(64).unwrap();
        assert_eq!(reader.read(3), Some(3));
        assert_eq!(reader.read(1), Some(0));
        assert_eq!(reader.read(13), Some(24));
        reader.read(16).unwrap();
        assert_eq!(reader.read(3), Some(2));
        assert_eq!(reader.read(13), Some(25));
        assert_eq!(reader.read(16), Some(20));
    }

    fn linked_train() -> (Replication, ScriptWorld) {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![
                create(24),
                land_entity(25, TRAIN_TYPE, 2),
                land_entity(26, TRAIN_TYPE, 2),
            ]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        for event in world.events() {
            let crate::server::WorldEvent::Creating(handle) = event else {
                panic!("unexpected initial world event");
            };
            assert!(world.resolve_creation(handle, true));
        }
        for (id, train) in [
            (
                25,
                TrainState {
                    engine: 25,
                    backward: 26,
                    is_engine: true,
                    ..TrainState::default()
                },
            ),
            (
                26,
                TrainState {
                    engine: 25,
                    forward: 25,
                    ..TrainState::default()
                },
            ),
        ] {
            world.update_entity(
                id,
                EntityData {
                    train: Some(train),
                    ..EntityData::default()
                },
            );
        }

        (sync, world)
    }

    #[test]
    fn linked_train_transfers_together_on_carriage_takeover_and_disconnect() {
        for disconnect in [true, false] {
            let (mut sync, world) = linked_train();
            sync.frame(20, 42).unwrap();
            let moved = if disconnect {
                sync.remove_peer(10)
            } else {
                sync.handle(
                    10,
                    ClientPacket::Clones(vec![ClientClone::Takeover {
                        object_id: 26,
                        client_id: 20,
                    }]),
                    |id| matches!(id, 25 | 26),
                )
                .unwrap()
                .transfers
            };
            assert_eq!(moved, [(25, 20), (26, 20)]);
            for id in [25, 26] {
                assert_eq!(world.entity_for_object(id).unwrap().owner, 20);
                assert!(sync.players[&20].owned.contains(&id));
            }
        }
    }

    #[test]
    fn linked_train_rejects_partial_visibility_capacity_and_cycles_before_moving_any_car() {
        let (mut sync, world) = linked_train();
        sync.frame(20, 42).unwrap();
        let other = sync.players.get_mut(&20).unwrap();
        let carriage = other.visible.remove(&26).unwrap();
        assert!(sync.transfer_entity(10, 20, 25).is_empty());
        let other = sync.players.get_mut(&20).unwrap();
        other.visible.insert(26, carriage);
        other
            .owned
            .extend(1000..1000 + MAX_OWNED_ENTITIES as u16 - 2);
        assert!(sync.transfer_entity(10, 20, 26).is_empty());
        sync.players
            .get_mut(&20)
            .unwrap()
            .owned
            .retain(|&id| id < 1000);
        world.update_entity(
            26,
            EntityData {
                train: Some(TrainState {
                    engine: 25,
                    forward: 25,
                    backward: 25,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert!(sync.transfer_entity(10, 20, 26).is_empty());
        for id in [25, 26] {
            assert_eq!(world.entity_for_object(id).unwrap().owner, 10);
            assert!(sync.players[&10].owned.contains(&id));
        }
    }

    #[test]
    fn reassigns_linked_train_after_its_owner_leaves_the_bucket() {
        let (mut sync, world) = linked_train();
        assert!(sync.process_world_with_population(100, None).is_empty());
        assert_eq!(world.set_player_bucket(10, 5), Some(0));
        assert!(sync.process_world_with_population(100, None).is_empty());
        sync.frame(20, 42).unwrap();
        assert_eq!(
            sync.process_world_with_population(100, None),
            [(25, 10, 20), (26, 10, 20)]
        );
        for id in [25, 26] {
            assert_eq!(world.entity_for_object(id).unwrap().owner, 20);
            assert!(!sync.players[&10].owned.contains(&id));
            assert!(sync.players[&20].owned.contains(&id));
        }
        assert!(sync.process_world_with_population(100, None).is_empty());
    }

    #[test]
    fn prioritizes_players_and_vehicles_without_starving_population() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        let mut clones = (1..=20).map(|id| land_entity(id, 6, 1)).collect::<Vec<_>>();
        clones.extend([create(50), land_entity(51, 0, 2)]);
        sync.handle(10, ClientPacket::Clones(clones), |_| true);
        sync.handle(20, ClientPacket::Clones(vec![create(52)]), |_| true);
        sync.frame(20, 42).unwrap();
        assert_eq!(sync.players[&20].visible[&50].create_frame, Some(1));
        assert_eq!(sync.players[&20].visible[&51].create_frame, Some(1));
        assert!(!sync.players[&20].visible.contains_key(&20));
        sync.frame(20, 62).unwrap();
        assert_eq!(sync.players[&20].visible[&20].create_frame, Some(2));
    }

    #[test]
    fn preserves_occupied_vehicle_when_its_owner_disconnects() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![
                create(24),
                land_entity(25, 0, 2),
                land_entity(26, 0, 2),
            ]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        let mut state = BitOutput::default();
        state.write(30, 1);
        state.write(13, 25);
        state.write(1, 1);
        state.write(5, 1);
        sync.entities.get_mut(&27).unwrap().tree.nodes[4] = Some(NodeData {
            bits: state.bytes,
            len: state.offset,
        });

        assert_eq!(sync.player_vehicle(20), Some(25));
        set_position(
            &mut sync.entities.get_mut(&27).unwrap().tree,
            28,
            29,
            512,
            true,
        );
        set_position(
            &mut sync.entities.get_mut(&25).unwrap().tree,
            16,
            17,
            520,
            false,
        );
        assert_eq!(sync.player_position(20), Some([0.0, 0.0]));
        assert_eq!(
            sync.population_positions().collect::<Vec<_>>(),
            [(20, 0, [432.0, 0.0])]
        );
        sync.frame(20, 42).unwrap();
        assert_eq!(sync.remove_peer(10), [(25, 20), (26, 20)]);
        assert_eq!(sync.entities[&25].owner, 20);
        assert!(sync.entities[&25].awaiting_owner);
        assert_eq!(sync.entities[&26].owner, 20);
        assert!(!sync.id_is_pending(25));
        assert!(!sync.id_is_pending(26));
    }

    fn set_position(tree: &mut SyncTree, sector: usize, offset: usize, x: usize, player: bool) {
        let mut sector_data = BitOutput::default();
        sector_data.write(10, x);
        sector_data.write(10, 512);
        sector_data.write(6, 25);
        tree.nodes[sector] = Some(NodeData {
            bits: sector_data.bytes,
            len: sector_data.offset,
        });
        let mut offset_data = BitOutput::default();
        offset_data.write(24 + usize::from(player), 0);
        offset_data.write(12, 4095);
        tree.nodes[offset] = Some(NodeData {
            bits: offset_data.bytes,
            len: offset_data.offset,
        });
    }

    fn emit_client_update(
        node: &Node,
        bits: &mut BitOutput,
        nodes: &[Option<NodeData>],
        additional: bool,
    ) {
        if node.modes & UPDATE == 0 || (node.additional && !additional) {
            return;
        }
        match node.kind {
            NodeKind::Group(children) => {
                if node.gate & UPDATE != 0 {
                    bits.write(1, 1);
                }
                for child in children {
                    emit_client_update(child, bits, nodes, additional);
                }
            }
            NodeKind::Data(index) => {
                let data = nodes[index].as_ref();
                if node.gate & UPDATE != 0 {
                    bits.write(1, usize::from(data.is_some()));
                }
                if let Some(data) = data {
                    let mut reader = data.reader();
                    bits.write(13, data.len);
                    for _ in 0..data.len {
                        bits.write(1, reader.read(1).unwrap());
                    }
                }
            }
        }
    }

    #[test]
    fn decodes_entity_model_and_population_from_clone_leaves() {
        let mut tree = SyncTree::empty(&PED_TREE);
        let mut creation = BitOutput::default();
        creation.write(2, 0);
        creation.write(4, 4);
        creation.write(32, 0xfedc_ba98);
        tree.nodes[0] = Some(NodeData {
            bits: creation.bytes,
            len: creation.offset,
        });
        assert_eq!(tree.model_and_population(6), (0xfedc_ba98, 4));
        tree.nodes[9] = Some(NodeData {
            bits: vec![0x70],
            len: 4,
        });
        assert_eq!(tree.model_and_population(6), (0xfedc_ba98, 7));
        assert_eq!(tree.model_and_population(PLAYER_TYPE), (0, 0));
    }

    fn ped_health(maximum: Option<usize>, current: usize, armour: usize) -> NodeData {
        ped_health_with_width(maximum, current, armour, 11, 13)
    }

    fn ped_health_with_width(
        maximum: Option<usize>,
        current: usize,
        armour: usize,
        damage_source: usize,
        width: usize,
    ) -> NodeData {
        let mut bits = BitOutput::default();
        bits.write(1, 0);
        bits.write(1, usize::from(maximum.is_some()));
        if let Some(maximum) = maximum {
            bits.write(14, maximum);
        }
        bits.write(14, current);
        bits.write(2, 0);
        bits.write(1, 0);
        bits.write(width, armour);
        bits.write(1, 1);
        bits.write(1, 0);
        bits.write(1, 1);
        bits.write(width, damage_source);
        bits.write(32, 0xbaad_cafe);
        NodeData {
            bits: bits.bytes,
            len: bits.offset,
        }
    }

    #[test]
    fn extended_ids_preserve_ped_armour_damage_source_and_cause() {
        let mut tree = SyncTree {
            extended_ids: true,
            ..SyncTree::empty(&PED_TREE)
        };
        tree.nodes[12] = Some(ped_health_with_width(Some(200), 100, 8_194, 8_193, 16));
        let health = tree.entity_data(6).health;
        assert_eq!(health.armour, 8_194);
        assert_eq!(health.damage_source, 8_193);
        assert_eq!(health.cause_of_death as u32, 0xbaad_cafe);
    }

    fn vehicle_health() -> NodeData {
        let mut bits = BitOutput::default();
        bits.write(4, 0b0011);
        bits.write(19, 0x40000 | 100);
        bits.write(19, 650);
        bits.write(2, 0);
        bits.write(4, 2);
        bits.write(1, 1);
        bits.write(8, 5);
        bits.write(4, 0b1000);
        bits.write(1, 0);
        bits.write(4, 0b0100);
        bits.write(1, 1);
        bits.write(10, 77);
        bits.write(1, 0);
        bits.write(1, 0);
        bits.write(19, 901);
        bits.write(1, 0);
        bits.write(19, 850);
        bits.write(1, 1);
        bits.write(13, 11);
        bits.write(32, 0xbbaa_ddcc);
        bits.write(4, 0);
        bits.write(4, 6);
        bits.write(1, 0);
        NodeData {
            bits: bits.bytes,
            len: bits.offset,
        }
    }

    #[test]
    fn matches_stock_entity_radius_queries_through_lua() -> anyhow::Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
        };
        use std::fs;

        let directory = tempfile::tempdir()?;
        let root = directory.path().join("resources");
        let probe = root.join("radius_probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            probe.join("probe.lua"),
            include_str!("../../../tests/fixtures/entity-radius-query/probe.lua"),
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources.push("radius_probe".to_owned());
        let state = StartupState::new(&config);
        let world = OneSync::for_test(1).create_script_world();
        let _scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            state.clone(),
            None,
            None,
            Some(world),
        )?;
        let stock = include_str!("../../../tests/fixtures/entity-radius-query/stock.log");
        let expected: Vec<_> = stock
            .lines()
            .take_while(|row| !row.starts_with("RADIUS|deleted|"))
            .collect();
        let startup = StartupState::read(&state).text_convar("entity_radius_rows");
        assert_eq!(startup.lines().collect::<Vec<_>>(), expected);
        Ok(())
    }

    #[test]
    fn ped_vehicle_natives_follow_seat_updates() -> anyhow::Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
        };
        use std::fs;

        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        for (player, clone) in [(20, create(2)), (10, automobile(11, 0x1234, 5, 0))] {
            sync.handle(player, ClientPacket::Clones(vec![clone]), |_| true)
                .unwrap();
            let events = world.events();
            let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
                panic!("expected entity creation");
            };
            assert!(world.resolve_creation(*handle, true));
        }

        let temp = tempfile::tempdir()?;
        let root = temp.path().join("seat_probe");
        fs::create_dir(&root)?;
        fs::write(
            root.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        let ped = world.entity_for_object(2).unwrap().handle;
        let vehicle = world.entity_for_object(11).unwrap().handle;
        let mut config = ServerConfig::default();
        config.server_root = temp.path().to_owned();
        config.start_resources.push("seat_probe".to_owned());

        for (seat, result, occupied) in [(Some(1), -1, "1"), (Some(5), 3, "1"), (None, -3, "false")]
        {
            let mut state = BitOutput::default();
            state.write(29, 0);
            state.write(1, usize::from(seat.is_some()));
            if let Some(seat) = seat {
                state.write(13, 11);
                state.write(1, 1);
                state.write(5, seat);
            }
            let mut tree = SyncTree::empty(&PLAYER_TREE);
            tree.nodes[4] = Some(NodeData {
                bits: state.bytes,
                len: state.offset,
            });
            let mut payload = BitOutput::default();
            payload.write(1, 0);
            emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
            sync.handle(
                20,
                ClientPacket::Clones(vec![ClientClone::Sync {
                    object_id: 2,
                    uniqifier: 14,
                    payload: payload.bytes,
                }]),
                |_| true,
            )
            .unwrap();

            fs::write(
                root.join("probe.lua"),
                format!(
                    r#"
assert(GetSeatPedIsUsing({ped}) == {result})
assert(Citizen.InvokeNative(0x57b78c17, {ped}) == {result})
assert(IsPedInAnyVehicle({ped}) == {occupied})
assert(Citizen.InvokeNative(0x3b0171ee, {ped}) == {occupied})
assert(IsPedInVehicle({ped}, {vehicle}) == {occupied})
assert(Citizen.InvokeNative(0x7da6bc83, {ped}, {vehicle}) == {occupied})
assert(IsPedInVehicle({ped}, 0) == false)
assert(IsPedInVehicle({ped}, 2000000111) == false)
SetConvar("seat_result", "verified")
"#
                ),
            )?;
            let state = StartupState::new(&config);
            let _scripts = ScriptRuntime::start_with_state(
                &ResourceCatalog::discover(temp.path())?,
                &config,
                state.clone(),
                None,
                None,
                Some(world.clone()),
            )?;
            assert_eq!(
                StartupState::read(&state).text_convar("seat_result"),
                "verified"
            );
        }
        Ok(())
    }

    #[test]
    fn exposes_replicated_peds_and_vehicles_through_lua_entity_pools() -> anyhow::Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
        };
        use std::fs;

        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        for (player, clone) in [
            (10, create(9)),
            (20, create(2)),
            (10, automobile(11, 0xfedc_ba98, 5, 0)),
            (20, land_entity(3, 1, 2)),
        ] {
            assert!(
                sync.handle(player, ClientPacket::Clones(vec![clone]), |_| true)
                    .is_some()
            );
            let events = world.events();
            let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
                panic!("expected one creation event");
            };
            assert!(world.resolve_creation(*handle, true));
        }

        let mut vehicle_tree = SyncTree::empty(&AUTOMOBILE_TREE);
        set_position(&mut vehicle_tree, 16, 17, 510, false);
        vehicle_tree.nodes[14] = Some(vehicle_health());
        let mut appearance = BitOutput::default();
        for colour in [17, 18, 19, 20, 21, 22] {
            appearance.write(8, colour);
        }
        appearance.write(1, 1);
        for component in [23, 24, 25] {
            appearance.write(8, component);
        }
        appearance.write(1, 0);
        appearance.write(8, 0);
        appearance.write(1, 1);
        appearance.write(5, 14);
        appearance.write(16, 0);
        appearance.write(1, 1);
        appearance.write(5, 4);
        appearance.write(1, 1);
        appearance.write(5, 5);
        appearance.write(2, 1);
        appearance.write(13, 0);
        appearance.write(1, 1);
        appearance.write(6, 14);
        appearance.write(8, 45);
        appearance.write(4, 6);
        appearance.write(1, 1);
        appearance.write(8, 33);
        appearance.write(2, 0);
        appearance.write(1, 1);
        appearance.write(8, 255);
        appearance.write(1, 0);
        appearance.write(1, 1);
        for character in b"RUST\0PAD" {
            appearance.write(7, usize::from(*character));
        }
        appearance.write(32, 3);
        appearance.write(32, 0xfedc_ba98);
        appearance.write(1, 1);
        appearance.write(1, 1);
        appearance.write(32, 0xffff_1234);
        appearance.write(1, 1);
        for width in [32, 32, 32, 32, 24] {
            appearance.write(width, 0);
        }
        appearance.write(3, 0);
        appearance.write(1, 1);
        for component in [151, 5, 37] {
            appearance.write(8, component);
        }
        appearance.write(5, 0);
        vehicle_tree.nodes[11] = Some(NodeData {
            bits: appearance.bytes,
            len: appearance.offset,
        });
        vehicle_tree.nodes[4] = Some(NodeData {
            bits: vec![0x80],
            len: 5,
        });
        vehicle_tree.nodes[6] = Some(NodeData {
            bits: vec![0x40],
            len: 3,
        });
        let mut game_state = BitOutput::default();
        game_state.write(7, 26);
        game_state.write(5, 0b01001);
        game_state.write(3, 0);
        game_state.write(1, 1);
        game_state.write(1, 1);
        game_state.write(4, 1);
        game_state.write(5, 2);
        game_state.write(14, 0);
        game_state.write(7, 0b010_0001);
        game_state.write(4, 7);
        game_state.write(4, 3);
        game_state.write(8, 0);
        game_state.write(8, 0);
        game_state.write(3, 0);
        game_state.write(2, 0b10);
        game_state.write(22, 0);
        game_state.write(23, 0);
        game_state.write(1, 1);
        game_state.write(8, 0);
        game_state.write(1, 1);
        game_state.write(32, u32::MAX as usize);
        vehicle_tree.nodes[5] = Some(NodeData {
            bits: game_state.bytes,
            len: game_state.offset,
        });
        let mut steering = BitOutput::default();
        steering.write(10, (1 << 9) | 127);
        vehicle_tree.nodes[21] = Some(NodeData {
            bits: steering.bytes,
            len: steering.offset,
        });
        let mut info = BitOutput::default();
        info.write(1, 1);
        info.write(32, rage_hash("entity_pools".bytes()) as usize);
        vehicle_tree.nodes[9] = Some(NodeData {
            bits: info.bytes,
            len: info.offset,
        });
        let mut script_state = BitOutput::default();
        script_state.write(35, 0);
        script_state.write(1, 1);
        script_state.write(16, 0);
        script_state.write(4, 7);
        vehicle_tree.nodes[8] = Some(NodeData {
            bits: script_state.bytes,
            len: script_state.offset,
        });
        let mut orientation = BitOutput::default();
        orientation.write(2, 3);
        for component in [1126, 730, 567] {
            orientation.write(11, component);
        }
        vehicle_tree.nodes[18] = Some(NodeData {
            bits: orientation.bytes,
            len: orientation.offset,
        });
        let mut velocity = BitOutput::default();
        for component in [48, 0x800 | 64, 192] {
            velocity.write(12, component);
        }
        vehicle_tree.nodes[19] = Some(NodeData {
            bits: velocity.bytes,
            len: velocity.offset,
        });
        let mut angular = BitOutput::default();
        angular.write(1, 0);
        for component in [16, 0x200 | 32, 64] {
            angular.write(10, component);
        }
        vehicle_tree.nodes[20] = Some(NodeData {
            bits: angular.bytes,
            len: angular.offset,
        });
        let mut payload = BitOutput::default();
        payload.write(1, 1);
        emit_client_update(vehicle_tree.schema, &mut payload, &vehicle_tree.nodes, true);
        let update = || {
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 11,
                uniqifier: 14,
                payload: payload.bytes.clone(),
            }])
        };
        let vehicle = world.entity_for_object(11).unwrap();
        assert_eq!(vehicle.population, 5);
        let original = world.entity_coordinates(vehicle.handle).unwrap();
        sync.handle(20, update(), |_| true).unwrap();
        assert_eq!(world.entity_coordinates(vehicle.handle), Some(original));
        assert_eq!(
            world.entity_for_handle(vehicle.handle).unwrap().population,
            5
        );
        sync.handle(10, update(), |_| true).unwrap();
        assert_eq!(
            world.entity_coordinates(vehicle.handle),
            Some([-108.0, 0.0, 94.0])
        );

        let mut tree = SyncTree::empty(&PLAYER_TREE);
        set_position(&mut tree, 28, 29, 513, true);
        let mut state = BitOutput::default();
        state.write(29, 0);
        state.write(1, 1);
        state.write(13, 11);
        state.write(1, 1);
        state.write(5, 1);
        tree.nodes[4] = Some(NodeData {
            bits: state.bytes,
            len: state.offset,
        });
        tree.nodes[9] = Some(ped_health(Some(500), 420, 123));
        tree.nodes[12] = Some(NodeData {
            bits: 0x1234_5678_u32.to_be_bytes().to_vec(),
            len: 32,
        });
        tree.nodes[17] = Some(NodeData {
            bits: vec![32, 0x80 | 64],
            len: 16,
        });
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
        sync.handle(
            20,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 2,
                uniqifier: 14,
                payload: payload.bytes,
            }]),
            |_| true,
        )
        .unwrap();
        let rider = world.entity_for_object(2).unwrap();
        assert_eq!(
            world.entity_coordinates(rider.handle),
            Some([-108.0, 0.0, 94.0])
        );
        let mut deceased = SyncTree::empty(&PLAYER_TREE);
        deceased.nodes[9] = Some(ped_health(Some(200), 0, 0));
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        emit_client_update(deceased.schema, &mut payload, &deceased.nodes, false);
        sync.handle(
            10,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 9,
                uniqifier: 14,
                payload: payload.bytes,
            }]),
            |_| true,
        )
        .unwrap();

        let directory = tempfile::tempdir()?;
        let resources = directory.path().join("resources");
        let resource = resources.join("entity_pools");
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            resource.join("probe.lua"),
            include_str!("../../../tests/fixtures/onesync-entity-pools/probe.lua"),
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_owned();
        config.start_resources.push("entity_pools".to_owned());
        let state = StartupState::new(&config);
        let _scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&resources)?,
            &config,
            state.clone(),
            None,
            None,
            Some(world.clone()),
        )?;
        assert_eq!(
            StartupState::read(&state).text_convar("entity_pool_verified"),
            "1"
        );
        tree.nodes[9] = Some(ped_health(None, 400, 100));
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
        sync.handle(
            20,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 2,
                uniqifier: 14,
                payload: payload.bytes,
            }]),
            |_| true,
        )
        .unwrap();
        let health = world.entity_for_handle(rider.handle).unwrap().health;
        assert_eq!(
            (health.current, health.maximum, health.armour),
            (400, 500, 100)
        );
        let mut exit_vehicle = BitOutput::default();
        exit_vehicle.write(30, 0);
        tree.nodes[4] = Some(NodeData {
            bits: exit_vehicle.bytes,
            len: exit_vehicle.offset,
        });
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        emit_client_update(tree.schema, &mut payload, &tree.nodes, false);
        sync.handle(
            20,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 2,
                uniqifier: 14,
                payload: payload.bytes,
            }]),
            |_| true,
        )
        .unwrap();
        let rider = world.entity_for_object(2).unwrap();
        assert_eq!(world.ped_vehicle(rider, false), None);
        assert_eq!(world.ped_vehicle(rider, true), Some(vehicle.handle));
        assert_eq!(world.seat_ped(vehicle, 1, false), None);
        assert_eq!(world.seat_ped(vehicle, 1, true), Some(rider.handle));
        vehicle_tree.nodes[20] = Some(NodeData {
            bits: vec![0x80],
            len: 2,
        });
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        emit_client_update(
            vehicle_tree.schema,
            &mut payload,
            &vehicle_tree.nodes,
            false,
        );
        sync.handle(
            10,
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 11,
                uniqifier: 14,
                payload: payload.bytes,
            }]),
            |_| true,
        )
        .unwrap();
        assert_eq!(
            world
                .entity_for_handle(vehicle.handle)
                .unwrap()
                .angular_velocity,
            [0.0; 3]
        );
        sync.remove_peer(10);
        assert_eq!(world.entity_pool(1).len(), 1);
        assert_eq!(world.entity_pool(2).len(), 1);
        assert_eq!(world.entity_coordinates(vehicle.handle), None);
        assert_eq!(
            world.entity_coordinates(rider.handle),
            Some([54.0, 0.0, 94.0])
        );
        Ok(())
    }

    #[test]
    fn lua_bucket_lockdown_validates_clone_admission_and_preserves_reservations()
    -> anyhow::Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
        };
        use std::fs;

        let directory = tempfile::tempdir()?;
        let resources = directory.path().join("resources");
        let resource = resources.join("bucket_lockdown");
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            resource.join("probe.lua"),
            include_str!("../../../tests/fixtures/onesync-bucket-lockdown/config.lua"),
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_owned();
        config.start_resources.push("bucket_lockdown".to_owned());
        let world = ScriptWorld::default();
        let _scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&resources)?,
            &config,
            StartupState::new(&config),
            None,
            None,
            Some(world.clone()),
        )?;
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        sync.add_peer(30);
        assert_eq!(world.set_player_bucket(10, 5), Some(0));
        assert_eq!(world.set_player_bucket(20, 6), Some(0));
        assert_eq!(world.set_player_bucket(30, 8), Some(0));
        let (token, handle, owner) = world.reserve_vehicle([0.0; 3]).unwrap();
        assert_eq!(owner, 10);
        for (peer, clones) in [
            (
                20,
                vec![
                    create(20),
                    automobile(21, 100, 7, 0),
                    automobile(22, 100, 5, 0),
                    automobile(23, 100, 7, token),
                ],
            ),
            (
                10,
                vec![
                    create(10),
                    automobile(11, 100, 5, 0),
                    automobile(12, 100, 7, token),
                ],
            ),
            (30, vec![create(30), automobile(31, 100, 7, 0)]),
        ] {
            sync.handle(peer, ClientPacket::Clones(clones), |_| true)
                .unwrap();
        }
        assert_eq!(
            sync.entities.keys().copied().collect::<Vec<_>>(),
            [10, 12, 20, 22, 30, 31]
        );
        assert_eq!(world.entity_for_object(12).unwrap().handle, handle);
        assert!(sync.players[&10].pending_removals.contains_key(&(11, 14)));
        assert!(sync.players[&20].pending_removals.contains_key(&(21, 14)));

        world.set_lockdown(5, b"inactive");
        sync.handle(
            10,
            ClientPacket::Clones(vec![automobile(11, 100, 7, 0)]),
            |_| true,
        )
        .unwrap();
        assert!(world.entity_for_object(11).is_none());
        assert!(sync.frame(10, 1).is_some());
        sync.handle(
            10,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: 11,
                uniqifier: 14,
            }]),
            |_| true,
        );
        assert!(!sync.players[&10].pending_removals.contains_key(&(11, 14)));
        sync.handle(
            10,
            ClientPacket::Clones(vec![automobile(11, 100, 7, 0)]),
            |_| true,
        )
        .unwrap();
        assert!(world.entity_for_object(11).is_some());
        Ok(())
    }

    #[test]
    fn global_lockdown_applies_only_without_an_explicit_bucket_mode() {
        use crate::config::StartupState;

        let mut onesync = super::super::OneSync::for_test(4);
        let world = onesync.create_script_world();
        let convar = b"sv_entityLockdown";
        {
            let mut state = StartupState::write(&onesync.state);
            assert_eq!(state.convar(convar), Some(b"inactive".as_slice()));
            assert!(state.set_convar(convar, b"StRiCt").is_some());
            assert!(state.set_convar(convar, b"invalid").is_none());
            assert_eq!(state.convar(convar), Some(b"strict".as_slice()));
        }
        let sync = &mut onesync.replication;
        world.set_lockdown(2, b"inactive");
        world.set_lockdown(3, b"strict");

        for (peer, object, bucket, admitted) in
            [(10, 11, 1, false), (20, 21, 2, true), (30, 31, 3, false)]
        {
            sync.add_peer(peer);
            assert_eq!(world.set_player_bucket(peer, bucket), Some(0));
            sync.handle(
                peer,
                ClientPacket::Clones(vec![create(peer), automobile(object, 100, 7, 0)]),
                |_| true,
            )
            .unwrap();
            assert!(world.entity_for_object(peer).is_some());
            assert_eq!(world.entity_for_object(object).is_some(), admitted);
        }

        assert!(
            StartupState::write(&onesync.state)
                .set_convar(convar, b"OFF")
                .is_some()
        );
        assert_eq!(
            StartupState::read(&onesync.state).convar(convar),
            Some(b"inactive".as_slice())
        );
        for (peer, object, admitted) in [(10, 12, true), (20, 22, true), (30, 32, false)] {
            sync.handle(
                peer,
                ClientPacket::Clones(vec![automobile(object, 100, 7, 0)]),
                |_| true,
            )
            .unwrap();
            assert_eq!(world.entity_for_object(object).is_some(), admitted);
        }
    }

    #[test]
    fn population_toggles_preserve_grid_assignments() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        let mut population = super::super::population::Population::default();

        for (player, object, bucket) in [(10, 1, 0), (20, 2, 7)] {
            sync.add_peer(player);
            world.set_player_bucket(player, bucket);
            sync.handle(player, ClientPacket::Clones(vec![create(object)]), |_| true)
                .unwrap();
            let events = world.events();
            let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
                panic!("missing player creation");
            };
            assert!(world.resolve_creation(*handle, true));
            set_position(
                &mut sync.entities.get_mut(&object).unwrap().tree,
                28,
                29,
                512,
                true,
            );
        }

        assert_eq!(population.update(0, sync.population_positions()).len(), 2);
        assert_eq!(
            population.update(100, sync.population_positions()).len(),
            50
        );
        world.set_population(7, false);
        assert!(
            population
                .update(101, sync.population_positions())
                .is_empty()
        );
        world.set_population(7, true);
        assert!(
            population
                .update(102, sync.population_positions())
                .is_empty()
        );
    }

    #[test]
    fn reads_extended_sync_tree_lengths_and_embedded_object_ids() {
        let mut creation = BitOutput::default();
        creation.write(16, 5);
        creation.write(5, 0b11001);
        creation.write(12, 0);
        let mut tree = SyncTree::new(&PLAYER_TREE, &creation.bytes, true).unwrap();
        set_position(&mut tree, 28, 29, 512, true);

        let mut state = BitOutput::default();
        state.write(30, 1);
        state.write(16, 8193);
        state.write(1, 1);
        state.write(5, 1);
        tree.nodes[4] = Some(NodeData {
            bits: state.bytes,
            len: state.offset,
        });
        assert_eq!(tree.player_vehicle(), Some(8193));

        let mut offset = BitOutput::default();
        offset.write(4, 0b1001);
        offset.write(16, 8194);
        offset.write(38, 0);
        offset.write(12, 4095);
        offset.write(12, 0);
        tree.nodes[29] = Some(NodeData {
            bits: offset.bytes,
            len: offset.offset,
        });
        assert_eq!(tree.position(28, 29, true), Some([54.0, 0.0]));
    }

    #[test]
    fn script_world_filters_clone_scope_and_replays_bag_state_on_bucket_entry() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        for (player, object) in [(10, 1), (20, 2)] {
            sync.handle(player, ClientPacket::Clones(vec![create(object)]), |_| true)
                .unwrap();
            let events = world.events();
            let [crate::server::WorldEvent::Creating(handle)] = events.as_slice() else {
                panic!("missing player creation")
            };
            assert!(world.resolve_creation(*handle, true));
        }

        assert_eq!(world.set_player_bucket(20, 7), Some(0));
        let (token, handle, owner) = world.reserve_vehicle([0.0; 3]).unwrap();
        assert_eq!(owner, 10);
        assert!(
            world
                .add_entity(
                    3,
                    20,
                    0,
                    token,
                    EntityData {
                        coordinates: Coordinates {
                            has_position: false,
                            position: [0.0; 3],
                            seat: None,
                        },
                        exiting_vehicle: None,
                        model: 0,
                        population: 0,
                        velocity: [0.0; 3],
                        angular_velocity: [0.0; 3],
                        rotation: [0.0; 3],
                        desired_heading: 0.0,
                        health: Health::default(),
                        flags: EntityFlags::default(),
                        appearance: VehicleAppearance::default(),
                        player_sync: PlayerSync::default(),
                        train: None,
                    }
                )
                .is_err()
        );
        let mut clone = land_entity(3, 0, 2);
        let ClientClone::Create { creation_token, .. } = &mut clone else {
            unreachable!()
        };
        *creation_token = token;
        sync.handle(10, ClientPacket::Clones(vec![clone]), |_| true)
            .unwrap();
        assert_eq!(world.entity_for_object(3).unwrap().handle, handle);
        assert_eq!(world.entity_for_handle(handle).unwrap().owner, 10);
        assert!(world.resolve_creation(handle, true));
        assert!(world.set_state_bag(b"entity:3", b"key", b"\xa5value", true));
        assert_eq!(
            world
                .entity_from_state_bag_name(b"entity:3")
                .map(|entity| entity.handle),
            Some(handle)
        );

        let mut sent = SentBags::default();
        sync.frame(20, 20).unwrap();
        assert!(!sync.players[&20].visible.contains_key(&3));
        assert!(sync.state_bag_updates(20, &mut sent).is_empty());

        assert_eq!(world.set_player_bucket(20, 0), Some(7));
        sync.frame(20, 25).unwrap();
        assert!(sync.players[&20].visible.contains_key(&3));
        let mut updates = sync.state_bag_updates(20, &mut sent);
        let update = updates.pop().unwrap();
        assert_eq!(update.payload, b"\0\x09entity:3\0\0\x04key\0\xa5value");
        update.mark_sent(&mut sent);
        assert!(sync.state_bag_updates(20, &mut sent).is_empty());

        assert_eq!(world.set_player_bucket(20, 7), Some(0));
        sync.frame(20, 50).unwrap();
        assert!(!sync.players[&20].visible.contains_key(&3));
        assert!(sync.state_bag_updates(20, &mut sent).is_empty());

        assert_eq!(world.set_player_bucket(20, 0), Some(7));
        for frame in 51..=75 {
            sync.frame(20, frame).unwrap();
        }
        assert!(sync.players[&20].visible.contains_key(&3));
        assert_eq!(sync.state_bag_updates(20, &mut sent).len(), 1);

        let (token, rejected, owner) = world.reserve_vehicle([0.0; 3]).unwrap();
        let mut clone = land_entity(4, 0, 2);
        if let ClientClone::Create { creation_token, .. } = &mut clone {
            *creation_token = token;
        }
        sync.handle(owner, ClientPacket::Clones(vec![clone]), |_| true)
            .unwrap();
        assert!(!world.resolve_creation(rejected, false));
        sync.process_world(0);
        sync.frame(owner, 75).unwrap();
        assert!(!sync.entities.contains_key(&4));
        assert!(world.entity_for_handle(rejected).is_none());

        sync.remove_peer(10);
        assert_eq!(world.entity_for_handle(handle).unwrap().owner, 20);
        assert!(world.state_bag_value(b"entity:3", b"key").is_some());
        world.request_entity_deletion(handle);
        sync.process_world(80);
        assert!(world.entity_for_handle(handle).is_none());
        assert!(world.state_bag_value(b"entity:3", b"key").is_none());
        assert!(world.entity_from_state_bag_name(b"entity:3").is_none());
    }

    #[test]
    fn lua_culling_overrides_change_one_sync_clone_scope() -> anyhow::Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
            server::WorldEvent,
        };
        use std::fs;

        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        for event in world.events() {
            if let WorldEvent::Creating(handle) = event {
                assert!(world.resolve_creation(handle, true));
            }
        }
        let vehicle = world.entity_for_object(25).unwrap().handle;
        set_position(
            &mut sync.entities.get_mut(&27).unwrap().tree,
            28,
            29,
            512,
            true,
        );
        set_position(
            &mut sync.entities.get_mut(&25).unwrap().tree,
            16,
            17,
            514,
            false,
        );

        let directory = tempfile::tempdir()?;
        let root = directory.path().join("resources");
        let probe = root.join("culling_probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(
            probe.join("probe.lua"),
            r#"
local entity = NetworkGetEntityFromNetworkId(25)
assert(entity ~= 0)
assert(select('#', SetPlayerCullingRadius('20', 42.0)) == 0)
assert(select('#', SetEntityDistanceCullingRadius(entity, 96.0)) == 0)
assert(Citizen.InvokeNative(0x8a2fbad4, '20', 108.0) == 0x7fedcafe)
assert(select('#', SetPlayerCullingRadius('20', -1.0)) == 0)
assert(Citizen.InvokeNative(0x8a2fbad4, '20', -1.0, Citizen.ResultAsInteger()) == 0x7fedcafe)
assert(Citizen.InvokeNative(0x8a2fbad4, '9999', 90.0) == false)
assert(Citizen.InvokeNative(0xd3a183a3, entity, -120.0) == 0x7fedcafe)
"#,
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources.push("culling_probe".into());
        let _scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            StartupState::new(&config),
            None,
            None,
            Some(world.clone()),
        )?;

        sync.frame(20, 1).unwrap();
        assert!(sync.players[&20].visible.contains_key(&25));
        assert_eq!(
            world.read().culling_radius_squared(20, 25),
            Some(120.0 * 120.0)
        );
        world.set_entity_culling_radius(vehicle, 0.0);
        assert_eq!(
            world.read().culling_radius_squared(20, 25),
            Some(108.0 * 108.0)
        );
        let mut population = Population::default();
        population.update(0, [(20, 0, [0.0; 2])].into_iter());
        population.update(100, [(20, 0, [0.0; 2])].into_iter());
        sync.frame_with_population(20, 2, Some(&population))
            .unwrap();
        assert!(sync.players[&20].visible.contains_key(&25));
        sync.frame(20, 3).unwrap();
        assert!(!sync.players[&20].visible.contains_key(&25));
        assert!(
            sync.players[&20].pending_removals[&(25, 14)]
                .culled_type
                .is_some()
        );
        assert!(sync.players[&20].visible.contains_key(&24));

        world.set_player_culling_radius(20, 0.0);
        assert_eq!(world.read().culling_radius_squared(20, 25), None);
        sync.handle(
            20,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: 25,
                uniqifier: 14,
            }]),
            |_| false,
        );
        assert_eq!(world.set_player_bucket(20, 7), Some(0));
        sync.frame_with_population(20, 4, Some(&population))
            .unwrap();
        assert!(!sync.players[&20].visible.contains_key(&25));
        assert_eq!(world.set_player_bucket(20, 0), Some(7));
        sync.frame(20, 5).unwrap();
        assert!(sync.players[&20].visible.contains_key(&25));
        Ok(())
    }

    fn near_player(sync: &mut Replication, world: &ScriptWorld, player: u16, object: u16) {
        sync.add_peer(player);
        sync.handle(player, ClientPacket::Clones(vec![create(object)]), |_| true)
            .unwrap();
        let entity = world.entity_for_object(object).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
        set_position(
            &mut sync.entities.get_mut(&object).unwrap().tree,
            28,
            29,
            512,
            true,
        );
    }

    fn big_world(count: u16) -> (Replication, ScriptWorld) {
        let world = ScriptWorld::default();
        let mut sync = Replication {
            big: true,
            ..Replication::default()
        };
        sync.set_script_world(world.clone());
        for id in 1..=count {
            sync.names.insert(id, Arc::from(format!("Player {id}")));
            near_player(&mut sync, &world, id, id);
        }
        (sync, world)
    }

    fn slot_changes(sync: &mut Replication, recipient: u16) -> Vec<(u16, u8, bool)> {
        sync.take_slot_events(recipient)
            .into_iter()
            .map(|event| {
                assert_eq!(event.name.as_ref(), format!("Player {}", event.player));
                (event.player, event.slot, event.entered)
            })
            .collect()
    }

    #[test]
    fn fixed_slots_only_receive_initial_player_bag_values_and_live_global_updates() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(1);
        assert!(world.set_state_bag(b"player:1", b"before", &[1], true));
        sync.add_peer(2);
        assert!(world.set_state_bag(b"player:1", b"after", &[2], true));
        assert!(
            sync.state_bag_updates(1, &mut SentBags::default())
                .is_empty()
        );
        let mut sent = SentBags::default();
        let mut initial = sync.state_bag_updates(2, &mut sent);
        assert_eq!(initial.len(), 1);
        assert!(initial[0].payload.ends_with(b"before\0\x01"));
        initial.pop().unwrap().mark_sent(&mut sent);
        assert!(world.set_state_bag(b"player:1", b"before", &[3], true));
        assert!(sync.state_bag_updates(2, &mut sent).is_empty());
        assert!(world.set_state_bag(b"global", b"live", &[4], true));
        assert_eq!(sync.state_bag_updates(2, &mut sent).len(), 1);
    }

    #[test]
    fn big_mode_scopes_slots_per_recipient_and_keeps_them_through_naks() {
        let (mut sync, world) = big_world(3);
        world.set_player_bucket(1, 7);
        sync.frame(2, 20).unwrap();
        assert_eq!(slot_changes(&mut sync, 2), [(3, 127, true)]);
        world.set_player_bucket(1, 0);
        sync.frame(2, 40).unwrap();
        sync.frame(1, 40).unwrap();
        assert_eq!(slot_changes(&mut sync, 2), [(1, 126, true)]);
        assert_eq!(slot_changes(&mut sync, 1), [(2, 127, true), (3, 126, true)]);
        assert!(sync.handle_nak(2, &missing_frames(2, 1, 2)));
        sync.frame(2, 60).unwrap();
        assert!(slot_changes(&mut sync, 2).is_empty());
        world.set_player_bucket(3, 7);
        sync.frame(2, 80).unwrap();
        assert_eq!(slot_changes(&mut sync, 2), [(3, 127, false)]);
        world.set_player_bucket(3, 0);
        sync.frame(2, 100).unwrap();
        assert!(slot_changes(&mut sync, 2).is_empty());
        sync.handle(
            2,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: 3,
                uniqifier: 14,
            }]),
            |_| false,
        );
        sync.frame(2, 120).unwrap();
        assert_eq!(slot_changes(&mut sync, 2), [(3, 127, true)]);
        sync.remove_peer(3);
        assert_eq!(slot_changes(&mut sync, 2), [(3, 127, false)]);
        assert_eq!(slot_changes(&mut sync, 1), [(3, 126, false)]);
        sync.frame(2, 140).unwrap();
        assert!(slot_changes(&mut sync, 2).is_empty());
    }

    #[test]
    fn big_mode_reuses_only_vacant_slots_and_skips_the_reserved_slot() {
        let (mut sync, world) = big_world(130);
        for frame in 1..=9 {
            sync.frame(1, frame * 20).unwrap();
        }
        let changes = slot_changes(&mut sync, 1);
        let slots: Vec<_> = changes.iter().map(|&(_, slot, _)| slot).collect();
        assert_eq!(
            slots,
            (0..128)
                .rev()
                .filter(|&slot| slot != 31)
                .collect::<Vec<_>>()
        );
        assert_eq!(sync.players[&1].visible.len(), 127);
        world.set_player_bucket(2, 4);
        sync.frame(1, 200).unwrap();
        assert_eq!(
            slot_changes(&mut sync, 1),
            [(2, 127, false), (129, 127, true)]
        );
        assert_eq!(sync.players[&1].visible.len(), 127);
        assert!(!sync.players[&1].visible.contains_key(&130));
    }

    #[test]
    fn big_mode_culls_distant_players() {
        let (mut sync, _world) = big_world(2);
        sync.frame(1, 20).unwrap();
        assert_eq!(slot_changes(&mut sync, 1), [(2, 127, true)]);
        set_position(
            &mut sync.entities.get_mut(&2).unwrap().tree,
            28,
            29,
            540,
            true,
        );
        sync.frame(1, 40).unwrap();
        assert_eq!(slot_changes(&mut sync, 1), [(2, 127, false)]);
    }

    #[test]
    #[ignore = "simulates 1000 player clones and builds one frame per observer"]
    fn big_mode_thousand_player_replication() {
        let (mut sync, world) = big_world(1000);
        for id in 1..=1000 {
            world.set_player_bucket(id, i32::from((id - 1) / 10));
        }
        while !world.events().is_empty() {}
        for id in 1..=1000 {
            let frame = sync.frame(id, 20).unwrap();
            let start = (id - 1) / 10 * 10 + 1;
            let expected: Vec<_> = (start..start + 10).filter(|other| *other != id).collect();
            let changes = slot_changes(&mut sync, id);
            assert_eq!(
                changes.iter().map(|change| change.0).collect::<Vec<_>>(),
                expected
            );
            let creates: Vec<_> = frame
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .filter_map(|record| {
                    if let WireRecord::Create(object, _) = record {
                        Some(object)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(creates, expected);
            let scopes = scope_events(&world);
            assert_eq!(
                scopes,
                expected
                    .iter()
                    .map(|&other| (id, other, true))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn server_owned_clone_joins_a_bucket_migrates_and_retires_its_id() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        let pool = world.object_ids();
        pool.lock().unwrap().grant(40, 4, |_| false);
        let handle = world
            .spawn(
                0xeb70965f,
                SpawnKind::Automobile,
                [0.0, -3.25, 30.0, 60.0],
                0x1234,
            )
            .unwrap();
        let created = world.entity_for_handle(handle).unwrap();
        let id = created.object_id;
        assert_eq!(id, 8191);
        assert!(pool.lock().unwrap().owns(SERVER_OBJECT_SLOT, id));
        assert_eq!(created.owner, 0);
        let [crate::server::WorldEvent::ServerCreated(event_handle)] = world.events()[..] else {
            panic!("missing server creation event");
        };
        assert_eq!(event_handle, handle);
        assert_eq!(world.set_entity_bucket(handle, 4), Some(0));
        assert!(world.set_state_bag(b"entity:8191", b"key", b"\x01", true));

        sync.process_world(50);
        assert_eq!(sync.entities[&id].owner, 0);
        near_player(&mut sync, &world, 10, 1);
        near_player(&mut sync, &world, 20, 2);
        world.set_player_bucket(20, 4);
        sync.process_world(60);
        assert_eq!(world.entity_for_handle(handle).unwrap().owner, 20);
        assert!(
            sync.state_bag_updates(20, &mut SentBags::default())
                .is_empty()
        );

        let frame = sync.frame(20, 60).unwrap();
        let bytes = frame_records(&frame[0]);
        let mut bits = BitReader::new(&bytes);
        assert_eq!(bits.read(3), Some(5));
        assert_eq!(bits.read(32), Some(60));
        assert_eq!(bits.read(32), Some(0));
        assert_eq!(bits.read(3), Some(1));
        assert_eq!(bits.read(13), Some(u64::from(id)));
        assert_eq!(bits.read(16), Some(20));
        assert_eq!(bits.read(4), Some(0));
        assert_eq!(bits.read(32), Some(50));
        assert_eq!(bits.read(16), Some(u64::from(sync.entities[&id].uniqifier)));
        assert_eq!(bits.read(32), Some(0));
        assert_eq!(bits.read(32), Some(0));
        assert_eq!(bits.read(32), Some(60));
        assert!(bits.read(12).unwrap() > 0);
        assert_eq!(bits.read(32), Some(0xeb70965f));
        assert_eq!(bits.read(4), Some(7));
        assert_eq!(
            sync.state_bag_updates(20, &mut SentBags::default()).len(),
            1
        );
        sync.frame(10, 60).unwrap();
        assert!(!sync.players[&10].visible.contains_key(&id));
        assert!(
            sync.state_bag_updates(10, &mut SentBags::default())
                .is_empty()
        );

        let uniqifier = sync.entities[&id].uniqifier;
        let update = || ClientClone::Sync {
            object_id: id,
            uniqifier,
            payload: vec![],
        };
        sync.handle(10, ClientPacket::Clones(vec![update()]), |_| false);
        assert!(sync.entities[&id].awaiting_owner);
        sync.handle(20, ClientPacket::Clones(vec![update()]), |_| false);
        assert!(!sync.entities[&id].awaiting_owner);

        sync.remove_peer(20);
        assert_eq!(world.entity_for_handle(handle).unwrap().owner, 0);
        world.set_player_bucket(10, 4);
        sync.process_world(70);
        assert_eq!(world.entity_for_handle(handle).unwrap().owner, 10);
        sync.frame(10, 70).unwrap();
        assert!(sync.players[&10].visible.contains_key(&id));

        sync.settings.protect_server_entities = true;
        sync.handle(
            10,
            ClientPacket::Clones(vec![ClientClone::Remove {
                object_id: id,
                uniqifier,
            }]),
            |_| false,
        );
        assert!(world.entity_for_handle(handle).is_some());
        world.request_entity_deletion(handle);
        sync.process_world(80);
        assert!(world.entity_for_handle(handle).is_none());
        assert!(!sync.entities.contains_key(&id));
        assert!(
            sync.players[&10]
                .pending_removals
                .contains_key(&(id, uniqifier))
        );
        assert!(world.state_bag_value(b"entity:8191", b"key").is_none());
        assert!(pool.lock().unwrap().owns(SERVER_OBJECT_SLOT, id));
        sync.frame(10, 81).unwrap();
        sync.handle(
            10,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: id,
                uniqifier,
            }]),
            |_| false,
        );
        sync.process_world(90);
        assert!(!pool.lock().unwrap().owns(SERVER_OBJECT_SLOT, id));
        let next = world.spawn(1, SpawnKind::Bike, [0.0; 4], 0).unwrap();
        assert_eq!(world.entity_for_handle(next).unwrap().object_id, id);
    }

    #[test]
    fn server_created_ped_uses_ped_clone_nodes_at_both_object_id_widths() {
        let model = 0x7b68_8600;
        let resource = 0x1234_5678;
        let position = [12.5, -14.75, 35.25];
        let heading = -45.0;
        for extended_ids in [false, true] {
            let world = ScriptWorld::default();
            let mut sync = Replication::new(extended_ids);
            sync.set_script_world(world.clone());
            let handle = world
                .spawn(
                    model,
                    SpawnKind::Ped,
                    [position[0], position[1], position[2], heading],
                    resource,
                )
                .unwrap();
            let entity = world.entity_for_handle(handle).unwrap();
            assert_eq!(entity.kind, 1);
            assert_eq!(entity.owner, 0);
            assert_eq!(entity.rotation[2], heading);
            assert_eq!(entity.desired_heading, heading);
            sync.process_world(100);
            let clone = sync.entities.get_mut(&entity.object_id).unwrap();
            assert_eq!(clone.entity_type, 6);
            let payload = clone.tree.encode(CREATE, false).unwrap();
            let mut bits = Bits::new(&payload);
            assert_eq!(bits.read(2), Some(0));
            assert_eq!(bits.read(4), Some(7));
            assert_eq!(bits.read(32), Some(model as usize));
            bits.skip(16).unwrap();
            assert_eq!(bits.read(1), Some(0));
            assert_eq!(bits.read(32), Some(0x87bf_f09a));
            assert_eq!(bits.read(3), Some(0b010));
            assert_eq!(bits.read(if extended_ids { 16 } else { 13 }), Some(200));
            assert_eq!(bits.read(1), Some(0));
            assert_eq!(bits.read(1), Some(1));
            assert!(clone.tree.encode(UPDATE, true).is_some());
            assert!(clone.tree.encode(UPDATE, false).is_some());
            let data = clone.tree.entity_data(6);
            assert_eq!((data.model, data.population), (model, 7));
            assert_eq!(data.flags.script_hash, Some(resource));
            assert!(data.coordinates.has_position);
            for (actual, expected) in data.coordinates.position.into_iter().zip(position) {
                assert!((actual - expected).abs() < 0.02);
            }
            assert!((data.desired_heading - heading).abs() < 3.0);
        }
    }

    #[test]
    fn server_spawn_uses_each_vehicle_tree_initial_layout() {
        let model = 0x7b68_8600;
        for (kind, expected_type, doors) in [
            (SpawnKind::Automobile, 0, true),
            (SpawnKind::Bike, 1, false),
            (SpawnKind::Boat, 2, false),
            (SpawnKind::Helicopter, 4, true),
            (SpawnKind::Plane, 9, false),
            (SpawnKind::Submarine, 10, false),
            (SpawnKind::Trailer, 12, true),
            (SpawnKind::Train, 13, false),
        ] {
            let world = ScriptWorld::default();
            let mut sync = Replication::default();
            sync.set_script_world(world.clone());
            near_player(&mut sync, &world, 10, 1);
            let handle = world
                .spawn(model, kind, [22.25, -33.5, 52.125, 265.0], 1)
                .unwrap();
            let entity = world.entity_for_handle(handle).unwrap();
            assert_eq!(entity.model, model);
            assert_eq!(entity.population, 7);
            assert_eq!(entity.net_type, expected_type);
            assert_eq!(entity.rotation, [0.0, 0.0, 265.0]);
            assert_eq!(entity.flags.script_hash, Some(1));
            assert_eq!(
                world.entity_coordinates(handle),
                Some([22.25, -33.5, 52.125])
            );
            assert!(world.entity_pool(2).contains(&handle));
            let id = entity.object_id;
            sync.process_world(80);
            let clone = &sync.entities[&id];
            assert_eq!(clone.owner, 10);
            assert_eq!(clone.entity_type, expected_type);
            let [x, y] = clone.position().unwrap();
            assert!((x - 22.25).abs() < 0.02);
            assert!((y + 33.5).abs() < 0.02);

            let create = clone.tree.encode(CREATE, false).unwrap();
            let mut bits = Bits::new(&create);
            assert_eq!(bits.read(32), Some(model as usize));
            assert_eq!(bits.read(4), Some(7));
            bits.read(74).unwrap();
            if doors {
                assert_eq!(bits.read(1), Some(1));
            }
            assert!(clone.tree.encode(UPDATE, true).is_some());
            sync.frame(10, 81).unwrap();
            assert!(sync.players[&10].visible.contains_key(&id));
        }
    }

    #[test]
    fn server_objects_and_client_doors_follow_position_and_bucket_scope() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        near_player(&mut sync, &world, 10, 1);
        near_player(&mut sync, &world, 20, 2);

        let model = 0xb7d06f24;
        let object_handle = world
            .spawn(
                model,
                SpawnKind::Object { dynamic: true },
                [22.256, -31.512, 51.123, 0.0],
                1,
            )
            .unwrap();
        let object_id = world.entity_for_handle(object_handle).unwrap().object_id;
        sync.process_world(100);
        let object = &sync.entities[&object_id];
        assert_eq!(object.entity_type, 5);
        let [x, y] = object.position().unwrap();
        assert!((x - 22.256).abs() < 0.0001);
        assert!((y + 31.512).abs() < 0.0001);
        let payload = object.tree.encode(CREATE, false).unwrap();
        let mut bits = Bits::new(&payload);
        assert_eq!(bits.read(5), Some(4));
        assert_eq!(bits.read(32), Some(model as usize));
        assert_eq!(bits.read(1), Some(1));
        assert_eq!(bits.read(6), Some(0));

        let mut door = BitOutput::default();
        door.write(13, 91);
        door.write(32, 0xe9a60bd0);
        door.write(1, 1);
        door.write(18, 200);
        door.write(19, 100);
        door.write(19, 197000);
        door.write(1, 1);
        door.write(1, 0);
        door.write(1, 0);
        sync.handle(
            10,
            ClientPacket::Clones(vec![ClientClone::Create {
                object_id: 3,
                uniqifier: 4,
                entity_type: 3,
                creation_token: 1,
                payload: door.bytes,
            }]),
            |_| true,
        )
        .unwrap();
        let door_entity = world.entity_for_object(3).unwrap();
        assert_eq!(door_entity.kind, 3);
        assert!(world.resolve_creation(door_entity.handle, true));
        assert_eq!(
            sync.entities[&3].position().map(|pos| pos.map(f32::round)),
            Some([-21.0, 11.0])
        );

        world.set_player_bucket(20, 2);
        sync.process_world(101);
        sync.frame(20, 101).unwrap();
        assert!(!sync.players[&20].visible.contains_key(&3));
        assert!(!sync.players[&20].visible.contains_key(&object_id));
        world.set_player_bucket(20, 0);
        sync.process_world(102);
        sync.frame(20, 102).unwrap();
        assert!(sync.players[&20].visible.contains_key(&3));
        assert!(sync.players[&20].visible.contains_key(&object_id));

        world.request_entity_deletion(door_entity.handle);
        world.request_entity_deletion(object_handle);
        sync.process_world(103);
        assert!(!sync.entities.contains_key(&3));
        assert!(!sync.entities.contains_key(&object_id));
    }

    #[test]
    fn client_pickup_enters_the_object_pool_and_is_removed_by_script_deletion() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        near_player(&mut sync, &world, 10, 1);
        near_player(&mut sync, &world, 20, 2);

        let mut pickup = BitOutput::default();
        pickup.write(13, 32);
        pickup.write(32, 0x8f707c18);
        pickup.write(1, 0);
        pickup.write(1, 1);
        pickup.write(1, 1);
        pickup.write(13, 26);
        pickup.write(10, 513);
        pickup.write(10, 511);
        pickup.write(6, 25);
        pickup.write(1, 1);
        pickup.write(13, 36);
        pickup.write(18, 123);
        pickup.write(18, 456);
        pickup.write(3, 0);

        assert!(world.entity_pool(3).is_empty());
        sync.handle(
            10,
            ClientPacket::Clones(vec![ClientClone::Create {
                object_id: 3,
                uniqifier: 4,
                entity_type: 7,
                creation_token: 1,
                payload: pickup.bytes,
            }]),
            |_| true,
        )
        .unwrap();

        let handle = world.entity_for_object(3).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
        assert_eq!(world.entity_pool(3), [handle]);
        assert_eq!(world.entity_coordinates(handle), Some([54.0, -54.0, 25.0]));
        sync.frame(20, 100).unwrap();
        assert!(sync.players[&20].visible.contains_key(&3));

        world.request_entity_deletion(handle);
        sync.process_world(101);
        assert!(world.entity_pool(3).is_empty());
        assert!(world.entity_for_handle(handle).is_none());
        assert!(sync.players[&20].pending_removals.contains_key(&(3, 4)));
    }

    #[test]
    fn client_pickup_placement_can_be_deleted_without_entering_the_pools() -> anyhow::Result<()> {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::ScriptRuntime,
        };
        use std::fs;

        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        near_player(&mut sync, &world, 10, 1);
        near_player(&mut sync, &world, 20, 2);

        let object = world
            .spawn(
                0xb7d06f24,
                SpawnKind::Object { dynamic: true },
                [0.0, 0.0, 25.0, 0.0],
                1,
            )
            .unwrap();
        sync.process_world(100);

        let mut placement = BitOutput::default();
        placement.write(13, 58);
        placement.write(1, 0);
        placement.write(1, 0);
        placement.write(18, 200);
        placement.write(1, 1);
        placement.write(18, 100);
        placement.write(19, 262144);
        placement.write(1, 1);
        placement.write(13, 2);
        placement.write(2, 2);
        placement.write(1, 1);
        placement.write(13, 3);
        placement.write(3, 5);

        sync.handle(
            10,
            ClientPacket::Clones(vec![ClientClone::Create {
                object_id: 3,
                uniqifier: 4,
                entity_type: 8,
                creation_token: 1,
                payload: placement.bytes,
            }]),
            |_| true,
        )
        .unwrap();

        let entity = world.entity_for_object(3).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
        assert_eq!(
            (entity.net_type, entity.kind, entity.first_owner),
            (8, 0, Some(10))
        );
        assert_eq!(
            world
                .entity_coordinates(entity.handle)
                .map(|pos| pos.map(f32::round)),
            Some([21.0, -11.0, 508.0])
        );
        assert_eq!(world.entity_pool(3), [object]);
        assert!(world.entity_pool(2).is_empty());
        sync.frame(20, 101).unwrap();
        assert!(sync.players[&20].visible.contains_key(&3));

        let directory = tempfile::tempdir()?;
        let root = directory.path().join("resources");
        let probe = root.join("placement_probe");
        fs::create_dir_all(&probe)?;
        fs::write(
            probe.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            probe.join("probe.lua"),
            r#"
local placement = NetworkGetEntityFromNetworkId(3)
assert(GetNetTypeFromEntity(placement) == 8)
local function check(handle, expected)
    local result = table.pack(DoesEntityExist(handle))
    assert(result.n == 1 and result[1] == expected)
    assert(math.type(result[1]) == math.type(expected))
    assert(Citizen.InvokeNative(0x3ac90869, handle) == expected)
    assert(Citizen.InvokeNative(0x3ac90869, handle, Citizen.ResultAsInteger()) == (expected or 0))
end
check(0, false)
check(placement, 1)
DeleteEntity(placement)
check(placement, 1)
SetConvar('placement_checked', 'yes')
"#,
        )?;
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_owned();
        config.start_resources.push("placement_probe".to_owned());
        let state = StartupState::new(&config);
        let _scripts = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            state.clone(),
            None,
            None,
            Some(world.clone()),
        )?;
        assert_eq!(
            StartupState::read(&state).text_convar("placement_checked"),
            "yes"
        );
        sync.process_world(102);
        assert!(world.entity_for_handle(entity.handle).is_none());
        assert_eq!(world.entity_pool(3), [object]);
        assert!(sync.players[&10].pending_removals.contains_key(&(3, 4)));
        assert!(sync.players[&20].pending_removals.contains_key(&(3, 4)));
        Ok(())
    }

    #[test]
    fn orphan_policy_tracks_the_first_owner_across_vehicle_transfer() {
        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        near_player(&mut sync, &world, 10, 1);
        near_player(&mut sync, &world, 20, 2);
        sync.handle(
            10,
            ClientPacket::Clones(vec![
                land_entity(25, 0, 2),
                land_entity(26, 0, 2),
                land_entity(27, 0, 2),
            ]),
            |_| true,
        )
        .unwrap();
        for object in [25, 26, 27] {
            let entity = world.entity_for_object(object).unwrap();
            assert!(world.resolve_creation(entity.handle, true));
            set_position(
                &mut sync.entities.get_mut(&object).unwrap().tree,
                16,
                17,
                512,
                false,
            );
        }
        let first = world.entity_for_object(25).unwrap().handle;
        let kept = world.entity_for_object(26).unwrap().handle;
        world.set_entity_orphan_mode(first, crate::server::OrphanMode::DeleteOnFirstOwnerDrop);
        world.set_entity_orphan_mode(kept, crate::server::OrphanMode::Keep);
        sync.frame(20, 25).unwrap();
        assert_eq!(sync.transfer_entity(10, 20, 25), [(25, 20)]);
        assert_eq!(world.entity_for_handle(first).unwrap().owner, 20);
        assert_eq!(sync.remove_peer(10), [(26, 20), (27, 20)]);
        assert!(world.entity_for_handle(first).is_none());
        assert_eq!(world.entity_for_object(27).unwrap().owner, 20);
        assert_eq!(world.entity_for_handle(kept).unwrap().owner, 20);
        sync.process_world(50);
        assert_eq!(world.entity_for_handle(kept).unwrap().owner, 20);
        world.set_entity_orphan_mode(kept, crate::server::OrphanMode::DeleteOnFirstOwnerDrop);
        sync.process_world(60);
        assert!(world.entity_for_handle(kept).is_none());
    }

    #[tokio::test]
    async fn replicated_positions_drive_colshape_lua_events_and_owner_cleanup() -> anyhow::Result<()>
    {
        use crate::{
            config::{ServerConfig, StartupState},
            resources::ResourceCatalog,
            scripting::{CommandRequest, ScriptRuntime},
            server::ServerEvent,
        };
        use std::{fs, time::Duration};
        use tokio::sync::mpsc;

        fn write_update(node: &Node, bits: &mut BitOutput, nodes: &[Option<NodeData>]) {
            if node.modes & UPDATE == 0 || node.additional {
                return;
            }
            match node.kind {
                NodeKind::Group(children) => {
                    if node.gate & UPDATE != 0 {
                        bits.write(1, 1);
                    }
                    for child in children {
                        write_update(child, bits, nodes);
                    }
                }
                NodeKind::Data(index) => {
                    let data = nodes[index].as_ref();
                    if node.gate & UPDATE != 0 {
                        bits.write(1, usize::from(data.is_some()));
                    }
                    if let Some(data) = data {
                        bits.write(13, data.len);
                        let mut reader = data.reader();
                        for _ in 0..data.len {
                            bits.write(1, reader.read(1).unwrap());
                        }
                    }
                }
            }
        }

        fn position_update(z_offset: usize) -> ClientPacket {
            let mut sector = BitOutput::default();
            sector.write(10, 512);
            sector.write(10, 512);
            sector.write(6, 25);
            let mut offset = BitOutput::default();
            offset.write(24, 0);
            offset.write(12, z_offset);
            let mut nodes = [const { None }; NODE_COUNT];
            nodes[16] = Some(NodeData {
                bits: sector.bytes,
                len: sector.offset,
            });
            nodes[17] = Some(NodeData {
                bits: offset.bytes,
                len: offset.offset,
            });
            let mut payload = BitOutput::default();
            payload.write(1, 0);
            write_update(&AUTOMOBILE_TREE, &mut payload, &nodes);
            ClientPacket::Clones(vec![ClientClone::Sync {
                object_id: 25,
                uniqifier: 14,
                payload: payload.bytes,
            }])
        }

        async fn next_report(receiver: &mut mpsc::Receiver<ServerEvent>) -> (Vec<u8>, Vec<u8>) {
            match tokio::time::timeout(Duration::from_secs(2), receiver.recv())
                .await
                .unwrap()
                .unwrap()
            {
                ServerEvent::Resource { name, payload, .. } => (name, payload),
                _ => panic!("unexpected server event"),
            }
        }

        let world = ScriptWorld::default();
        let mut sync = Replication::default();
        sync.set_script_world(world.clone());
        sync.add_peer(10);
        sync.handle(
            10,
            ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
            |_| true,
        );
        let entity = world.entity_for_object(25).unwrap().handle;

        let directory = tempfile::tempdir()?;
        let root = directory.path().join("resources");
        for (resource, script) in [
            (
                "owner",
                r#"
assert(CreateColshapeSphere(0.0, 0.0, 94.0, 10.0) == 0)
local filtered = CreateColshapeCircle(0.0, 0.0, 10.0)
SetColshapeEntityType(filtered, 0, false)
"#,
            ),
            (
                "observer",
                r#"
AddEventHandler('onColshapeEnter', function(entity, shape)
    TriggerClientEvent('shape:enter', -1, entity, shape)
end)
AddEventHandler('onColshapeExit', function(entity, shape)
    TriggerClientEvent('shape:exit', -1, entity, shape)
end)
AddEventHandler('onServerResourceStop', function(resource)
    if resource == 'owner' then
        TriggerClientEvent('shape:released', -1, DoesColshapeExist(0), DoesColshapeExist(1))
    end
end)
"#,
            ),
        ] {
            let path = root.join(resource);
            fs::create_dir_all(&path)?;
            fs::write(
                path.join("fxmanifest.lua"),
                "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
            )?;
            fs::write(path.join("probe.lua"), script)?;
        }
        let mut config = ServerConfig::default();
        config.server_root = directory.path().to_path_buf();
        config.start_resources = vec!["owner".into(), "observer".into()];
        let (transmit, mut reports) = mpsc::channel(16);
        let (command, commands) = mpsc::channel(1);
        let (output, _output) = mpsc::channel(1);
        let (_incoming, mut incoming) = mpsc::channel(1);
        let (_http_request, http_requests) = mpsc::channel(1);
        let mut runtime = ScriptRuntime::start_with_state(
            &ResourceCatalog::discover(&root)?,
            &config,
            StartupState::new(&config),
            None,
            Some(transmit),
            Some(world),
        )?;
        let expected = rmp_serde::to_vec(&(entity, 0))?;
        let exercise = async {
            sync.handle(10, position_update(4095), |_| true);
            assert_eq!(
                next_report(&mut reports).await,
                (b"shape:enter".to_vec(), expected.clone())
            );
            sync.handle(10, position_update(0), |_| true);
            assert_eq!(
                next_report(&mut reports).await,
                (b"shape:exit".to_vec(), expected.clone())
            );
            sync.handle(10, position_update(4095), |_| true);
            assert_eq!(
                next_report(&mut reports).await,
                (b"shape:enter".to_vec(), expected.clone())
            );
            sync.remove_peer(10);
            assert_eq!(
                next_report(&mut reports).await,
                (b"shape:exit".to_vec(), expected)
            );
            command
                .send(CommandRequest::Terminal("stop owner".into()))
                .await
                .unwrap();
            assert_eq!(
                next_report(&mut reports).await,
                (b"shape:released".to_vec(), vec![0x92, 0xc2, 0xc2])
            );
        };
        tokio::select! {
            () = exercise => {}
            _ = runtime.run(&config, commands, output, &mut incoming, http_requests, |_| {}) => unreachable!(),
        }
        Ok(())
    }

    #[test]
    fn distant_vehicle_reenters_scope_after_removal_ack() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        set_position(
            &mut sync.entities.get_mut(&27).unwrap().tree,
            28,
            29,
            512,
            true,
        );
        set_position(
            &mut sync.entities.get_mut(&25).unwrap().tree,
            16,
            17,
            519,
            false,
        );
        sync.frame(20, 40).unwrap();
        assert!(sync.players[&20].visible.contains_key(&25));

        set_position(
            &mut sync.entities.get_mut(&25).unwrap().tree,
            16,
            17,
            520,
            false,
        );
        sync.frame(20, 60).unwrap();
        assert!(sync.players[&20].visible.contains_key(&25));
        set_position(
            &mut sync.entities.get_mut(&25).unwrap().tree,
            16,
            17,
            521,
            false,
        );
        sync.frame(20, 80).unwrap();
        let removal = &sync.players[&20].pending_removals[&(25, 14)];
        assert!(removal.culled_type.is_some());
        assert_eq!(removal.last_sent, Some(3));

        let mut nak = rage_hash(b"gameStateNAck".iter().copied())
            .to_le_bytes()
            .to_vec();
        nak.push(9);
        for frame in [3_u64; 3] {
            nak.extend(frame.to_le_bytes());
        }
        assert!(sync.handle_nak(20, &nak));
        set_position(
            &mut sync.entities.get_mut(&25).unwrap().tree,
            16,
            17,
            519,
            false,
        );
        sync.frame(20, 100).unwrap();
        assert!(!sync.players[&20].visible.contains_key(&25));
        assert_eq!(
            sync.players[&20].pending_removals[&(25, 14)].last_sent,
            Some(4)
        );
        sync.handle(
            20,
            ClientPacket::Acks(vec![Ack::Remove {
                object_id: 25,
                uniqifier: 14,
            }]),
            |_| false,
        );
        sync.frame(20, 120).unwrap();
        assert_eq!(sync.players[&20].visible[&25].create_frame, Some(5));
    }

    #[test]
    fn recreate_nak_only_resets_the_target_recipient_clone() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(10, ClientPacket::Clones(vec![create(24)]), |_| true);
        sync.handle(20, ClientPacket::Clones(vec![create(25)]), |_| true);
        sync.frame(20, 42).unwrap();
        assert_eq!(sync.players[&20].visible[&24].create_frame, Some(1));
        let mut nak = rage_hash(b"gameStateNAck".iter().copied())
            .to_le_bytes()
            .to_vec();
        nak.push(0xc);
        nak.extend(1_u64.to_le_bytes());
        nak.push(1);
        nak.extend(24_u16.to_le_bytes());
        assert!(!sync.handle_nak(10, &nak));
        assert!(sync.handle_nak(20, &nak));
        assert_eq!(sync.players[&20].visible[&24].create_frame, None);
        sync.frame(20, 43).unwrap();
        assert_eq!(sync.players[&20].visible[&24].create_frame, Some(2));
        let mut malformed = nak;
        malformed.push(0);
        assert!(!sync.handle_nak(20, &malformed));
    }

    #[derive(Debug, PartialEq, Eq)]
    enum WireRecord {
        Create(u16, u16),
        Update(u16, u16, u64, Vec<u8>),
        Remove(u16, u16),
    }

    fn outbound_records(packet: &[u8]) -> Vec<WireRecord> {
        let payload = frame_records(packet);
        let mut reader = BitReader::new(&payload);
        let mut records = Vec::new();
        loop {
            match reader.read(3).unwrap() {
                kind @ (1 | 2) => {
                    let object = reader.read(13).unwrap() as u16;
                    reader.read(16).unwrap();
                    if kind == 1 {
                        reader.read(4).unwrap();
                        reader.read(32).unwrap();
                    }
                    let uniqifier = reader.read(16).unwrap() as u16;
                    let dependency = reader.read(64).unwrap();
                    reader.read(32).unwrap();
                    let length = reader.read(12).unwrap();
                    let payload: Vec<_> =
                        (0..length).map(|_| reader.read(8).unwrap() as u8).collect();
                    records.push(if kind == 1 {
                        WireRecord::Create(object, uniqifier)
                    } else {
                        WireRecord::Update(object, uniqifier, dependency, payload)
                    });
                }
                3 => {
                    reader.read(1).unwrap();
                    let object = reader.read(13).unwrap() as u16;
                    let uniqifier = reader.read(16).unwrap() as u16;
                    records.push(WireRecord::Remove(object, uniqifier));
                }
                5 => {
                    reader.read(64).unwrap();
                }
                7 => return records,
                _ => panic!("unexpected clone record"),
            }
        }
    }

    fn clone_wire(records: &[ClientClone]) -> Vec<u8> {
        let mut bits = BitOutput::default();
        for record in records {
            let payload = match record {
                ClientClone::Create {
                    uniqifier,
                    object_id,
                    creation_token,
                    entity_type,
                    payload,
                } => {
                    bits.write(3, 1);
                    bits.write(16, usize::from(*uniqifier));
                    bits.write(13, usize::from(*object_id));
                    bits.write(32, *creation_token as usize);
                    bits.write(4, usize::from(*entity_type));
                    payload
                }
                ClientClone::Sync {
                    uniqifier,
                    object_id,
                    payload,
                } => {
                    bits.write(3, 2);
                    bits.write(16, usize::from(*uniqifier));
                    bits.write(13, usize::from(*object_id));
                    payload
                }
                ClientClone::Remove {
                    object_id,
                    uniqifier,
                } => {
                    bits.write(3, 3);
                    bits.write(13, usize::from(*object_id));
                    bits.write(16, usize::from(*uniqifier));
                    continue;
                }
                _ => panic!("unsupported fixture clone"),
            };
            bits.write(12, payload.len());
            for byte in payload {
                bits.write(8, usize::from(*byte));
            }
        }
        client_wire("netclones", bits)
    }

    fn client_wire(kind: &str, mut bits: BitOutput) -> Vec<u8> {
        bits.write(3, 7);
        let mut packet = rage_hash(kind.bytes()).to_le_bytes().to_vec();
        packet.extend(compress(&bits.bytes));
        packet
    }

    fn missing_frames(frame: u64, first: u64, last: u64) -> Vec<u8> {
        let mut packet = rage_hash(b"gameStateNAck".iter().copied())
            .to_le_bytes()
            .to_vec();
        packet.push(9);
        for value in [frame, first, last] {
            packet.extend(value.to_le_bytes());
        }
        packet
    }

    fn frame_ack(frame: u64, ignored: &[u16], recreate: &[u16]) -> Vec<u8> {
        let mut packet = rage_hash(b"gameStateAck".iter().copied())
            .to_le_bytes()
            .to_vec();
        packet.extend(frame.to_le_bytes());
        packet.push(ignored.len() as u8);
        for id in ignored {
            packet.extend(id.to_le_bytes());
            packet.extend(0_u64.to_le_bytes());
        }
        packet.push(recreate.len() as u8);
        for id in recreate {
            packet.extend(id.to_le_bytes());
        }
        packet
    }

    fn arq_pair() -> OneSync {
        let mut sync = wire_pair(None);
        assert!(!sync.arq());
        StartupState::write(&sync.state).set_convar(b"onesync_automaticResend", b"1");
        assert!(sync.refresh_settings());
        sync.route(
            1,
            &clone_wire(&[
                create(1),
                ClientClone::Sync {
                    object_id: 1,
                    uniqifier: 14,
                    payload: client_update(0b00011),
                },
            ]),
        )
        .unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        sync
    }

    fn received(sync: &mut OneSync, frame: u64) -> Vec<WireRecord> {
        sync.frame(2, frame * 60)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect()
    }

    fn object_ack(sync: &mut OneSync, kind: usize, uniqifier: usize) {
        let mut bits = BitOutput::default();
        bits.write(3, kind);
        bits.write(13, 1);
        bits.write(16, uniqifier);
        sync.route(2, &client_wire("netacks", bits));
    }

    #[test]
    fn arq_retries_depend_on_elapsed_time_instead_of_poll_count() {
        let mut sync = arq_pair();
        let send = |sync: &mut OneSync, now| {
            sync.frame(2, now)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .collect::<Vec<_>>()
        };
        let first = send(&mut sync, 100);
        assert!(first.contains(&WireRecord::Create(1, 14)));
        for now in 101..150 {
            assert!(send(&mut sync, now).is_empty());
        }
        assert_eq!(send(&mut sync, 150), first);
        object_ack(&mut sync, 1, 14);
        let update = send(&mut sync, 151);
        assert!(!update.is_empty());
        assert!(send(&mut sync, 200).is_empty());
        assert_eq!(send(&mut sync, 201), update);
        sync.route(
            1,
            &clone_wire(&[ClientClone::Remove {
                object_id: 1,
                uniqifier: 14,
            }]),
        )
        .unwrap();
        assert_eq!(send(&mut sync, 202), [WireRecord::Remove(1, 14)]);
        assert!(send(&mut sync, 251).is_empty());
        assert_eq!(send(&mut sync, 252), [WireRecord::Remove(1, 14)]);
    }

    #[test]
    fn arq_retries_creates_updates_and_removals_until_the_matching_ack() {
        let mut sync = arq_pair();
        let initial = received(&mut sync, 1);
        assert!(initial.contains(&WireRecord::Create(1, 14)));
        sync.ack(2, &frame_ack(1, &[], &[]));
        object_ack(&mut sync, 1, 15);
        sync.nack(2, &missing_frames(1, 1, 1));
        for n in 2..11 {
            assert_eq!(received(&mut sync, n), initial);
        }
        assert_eq!(received(&mut sync, 11), initial);
        object_ack(&mut sync, 1, 14);
        let update = received(&mut sync, 12);
        assert!(matches!(
            update.as_slice(),
            [WireRecord::Update(1, 14, 0, _)]
        ));
        sync.ack(1, &frame_ack(12, &[], &[]));
        for n in 13..22 {
            assert_eq!(received(&mut sync, n), update);
        }
        assert_eq!(received(&mut sync, 22), update);
        sync.ack(2, &frame_ack(12, &[], &[]));
        for n in 23..35 {
            assert!(received(&mut sync, n).is_empty());
        }
        sync.route(
            1,
            &clone_wire(&[ClientClone::Remove {
                object_id: 1,
                uniqifier: 14,
            }]),
        )
        .unwrap();
        for n in 35..=53 {
            let records = received(&mut sync, n);
            assert_eq!(records, [WireRecord::Remove(1, 14)]);
            sync.ack(2, &frame_ack(n, &[], &[]));
            object_ack(&mut sync, 3, 15);
        }
        object_ack(&mut sync, 3, 14);
        for n in 54..65 {
            assert!(received(&mut sync, n).is_empty());
        }
    }

    #[test]
    fn arq_rejects_malformed_and_stale_reports_and_recovers_full_state() {
        let mut sync = arq_pair();
        let initial = received(&mut sync, 1);
        object_ack(&mut sync, 1, 14);
        let update = received(&mut sync, 2);
        let report = frame_ack(2, &[1], &[]);
        for end in 0..report.len() {
            assert!(!sync.replication.handle_ack(2, &report[..end]));
        }
        let mut trailing = report.clone();
        trailing.push(0);
        assert!(!sync.replication.handle_ack(2, &trailing));
        assert!(!sync.replication.handle_ack(2, &frame_ack(3, &[], &[1])));
        assert!(sync.replication.handle_ack(2, &report));
        assert!(!sync.replication.handle_ack(2, &report));
        assert_eq!(received(&mut sync, 3), update);
        sync.ack(2, &frame_ack(1, &[], &[1]));
        sync.route(
            1,
            &clone_wire(&[ClientClone::Sync {
                object_id: 1,
                uniqifier: 14,
                payload: client_update(0b10101),
            }]),
        )
        .unwrap();
        let changed = received(&mut sync, 4);
        assert!(matches!(
            changed.as_slice(),
            [WireRecord::Update(1, 14, 0, _)]
        ));
        assert_ne!(changed, update);
        sync.ack(2, &frame_ack(3, &[], &[]));
        for n in 5..14 {
            assert!(matches!(
                received(&mut sync, n).as_slice(),
                [WireRecord::Update(1, 14, 3, _)]
            ));
        }
        assert!(matches!(
            received(&mut sync, 14).as_slice(),
            [WireRecord::Update(1, 14, 3, _)]
        ));
        sync.ack(2, &frame_ack(14, &[], &[1]));
        assert!(received(&mut sync, 15).contains(&initial[0]));
        StartupState::write(&sync.state).set_convar(b"onesync_automaticResend", b"false");
        assert!(sync.refresh_settings());
        assert!(!sync.replication.handle_ack(2, &frame_ack(15, &[], &[])));
        assert!(received(&mut sync, 16).contains(&WireRecord::Create(1, 14)));
        sync.nack(2, &missing_frames(16, 16, 16));
        assert!(received(&mut sync, 17).contains(&WireRecord::Create(1, 14)));
    }

    #[test]
    fn arq_uses_the_acknowledged_revision_even_when_updates_arrive_out_of_order() {
        let mut sync = arq_pair();
        let change = |sync: &mut OneSync, value| {
            sync.route(
                1,
                &clone_wire(&[ClientClone::Sync {
                    object_id: 1,
                    uniqifier: 14,
                    payload: client_update(value),
                }]),
            )
            .unwrap();
        };
        received(&mut sync, 1);
        object_ack(&mut sync, 1, 14);
        assert!(matches!(
            received(&mut sync, 2).as_slice(),
            [WireRecord::Update(1, 14, 0, _)]
        ));
        change(&mut sync, 2);
        assert!(matches!(
            received(&mut sync, 3).as_slice(),
            [WireRecord::Update(1, 14, 0, _)]
        ));
        sync.ack(2, &frame_ack(2, &[], &[]));
        change(&mut sync, 3);
        assert!(matches!(
            received(&mut sync, 4).as_slice(),
            [WireRecord::Update(1, 14, 2, _)]
        ));
        sync.ack(2, &frame_ack(4, &[], &[]));
        sync.ack(2, &frame_ack(3, &[], &[1]));
        change(&mut sync, 4);
        assert!(matches!(
            received(&mut sync, 5).as_slice(),
            [WireRecord::Update(1, 14, 4, _)]
        ));
        sync.ack(2, &frame_ack(5, &[1], &[]));
        assert!(matches!(
            received(&mut sync, 6).as_slice(),
            [WireRecord::Update(1, 14, 0, _)]
        ));
    }

    #[test]
    fn arq_old_generation_and_pre_migration_reports_do_not_confirm_a_new_baseline() {
        let mut sync = arq_pair();
        received(&mut sync, 1);
        object_ack(&mut sync, 1, 14);
        received(&mut sync, 2);
        let player = sync.replication.players.get_mut(&2).unwrap();
        player.visible.get_mut(&1).unwrap().uniqifier = 15;
        sync.ack(2, &frame_ack(2, &[], &[1]));
        let known = &sync.replication.players[&2].visible[&1];
        assert_eq!(known.create_frame, Some(1));
        assert_eq!(known.acknowledged_revision, None);

        let mut car = parked_vehicle();
        car.replication.update_settings(ReplicationSettings {
            arq: true,
            ..Default::default()
        });
        received(&mut car, 2);
        assert_eq!(car.replication.transfer_entity(1, 2, 2), [(2, 2)]);
        assert!(
            matches!(received(&mut car, 3).iter().find(|row| matches!(row, WireRecord::Update(2, ..))),
            Some(WireRecord::Update(2, 14, 0, data)) if data.is_empty())
        );
        assert!(car.replication.handle_ack(2, &frame_ack(2, &[], &[2])));
        let known = &car.replication.players[&2].visible[&2];
        assert_eq!(known.create_frame, Some(1));
        assert_eq!(known.acknowledged_revision, None);
    }

    #[test]
    fn arq_expires_old_frames_and_keeps_scope_stable_on_retries() {
        let (mut sync, world) = big_world(2);
        sync.update_settings(ReplicationSettings {
            arq: true,
            ..Default::default()
        });
        for frame in 1..=ARQ_HISTORY_FRAMES + 1 {
            sync.frame(1, frame * 60).unwrap();
        }
        assert_eq!(slot_changes(&mut sync, 1), [(2, 127, true)]);
        assert_eq!(scope_events(&world), [(1, 2, true)]);
        assert!(!sync.handle_ack(1, &frame_ack(1, &[], &[])));
        assert!(sync.handle_ack(1, &frame_ack(11, &[], &[])));
    }

    fn wire_pair(world: Option<&ScriptWorld>) -> OneSync {
        let mut onesync = OneSync::for_test(2);
        if let Some(world) = world {
            onesync.set_script_world(world.clone());
        }
        for player in [1, 2] {
            onesync.add_peer(player);
            onesync.grant(player, 64);
        }
        onesync
    }

    #[test]
    fn distance_culling_settings_control_distant_occupied_vehicle_visibility() {
        for (culling, vehicles, visible) in [
            (None, None, true),
            (Some(b"true".as_slice()), Some(b"true".as_slice()), false),
            (Some(b"false"), Some(b"true"), true),
        ] {
            let mut sync = wire_pair(None);
            let mut state = StartupState::write(&sync.state);
            if let Some(value) = culling {
                state.set_convar(b"onesync_distanceCulling", value);
            }
            if let Some(value) = vehicles {
                state.set_convar(b"onesync_distanceCullVehicles", value);
            }
            drop(state);
            sync.route(1, &clone_wire(&[create(1), land_entity(2, 0, 2)]))
                .unwrap();
            sync.route(2, &clone_wire(&[create(65)])).unwrap();
            for (id, sector_node, offset_node, sector, player) in [
                (1, 28, 29, 522, true),
                (2, 16, 17, 522, false),
                (65, 28, 29, 512, true),
            ] {
                set_position(
                    &mut sync.replication.entities.get_mut(&id).unwrap().tree,
                    sector_node,
                    offset_node,
                    sector,
                    player,
                );
            }
            let mut seat = BitOutput::default();
            seat.write(30, 1);
            seat.write(13, 2);
            seat.write(1, 1);
            seat.write(5, 1);
            sync.replication.entities.get_mut(&1).unwrap().tree.nodes[4] = Some(NodeData {
                bits: seat.bytes,
                len: seat.offset,
            });

            sync.refresh_settings();
            sync.process_world(100);
            let records: Vec<_> = sync
                .frame(2, 100)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .collect();
            assert!(records.contains(&WireRecord::Create(1, 14)));
            assert_eq!(records.contains(&WireRecord::Create(2, 14)), visible);
        }
    }

    #[test]
    fn radius_frequency_changes_moving_object_update_intervals_by_distance() {
        for (enabled, distance, interval) in [
            (b"true".as_slice(), 108.0, 150),
            (b"true", 324.0, 250),
            (b"false", 108.0, 50),
            (b"false", 324.0, 50),
        ] {
            let world = ScriptWorld::default();
            let mut sync = wire_pair(Some(&world));
            StartupState::write(&sync.state).set_convar(b"onesync_radiusFrequency", enabled);
            near_player(&mut sync.replication, &world, 1, 1);
            near_player(&mut sync.replication, &world, 2, 65);
            let handle = world
                .spawn(
                    0xb7d06f24,
                    SpawnKind::Object { dynamic: true },
                    [distance, 0.0, 94.0, 0.0],
                    1,
                )
                .unwrap();
            let object_id = world.entity_for_handle(handle).unwrap().object_id;
            sync.refresh_settings();
            sync.process_world(100);
            let records = |sync: &mut OneSync, time| {
                sync.frame(2, time)
                    .unwrap()
                    .iter()
                    .flat_map(|packet| outbound_records(packet))
                    .collect::<Vec<_>>()
            };
            assert!(
                records(&mut sync, 100).iter().any(|record| {
                    matches!(record, WireRecord::Create(id, _) if *id == object_id)
                })
            );
            let move_object = |sync: &mut OneSync, offset| {
                let object = sync.replication.entities.get_mut(&object_id).unwrap();
                let mut position = BitOutput::default();
                position.write(1, 0);
                position.write(12, offset);
                position.write(12, 0);
                position.write(12, 4095);
                object.tree.nodes[17] = Some(NodeData {
                    bits: position.bytes,
                    len: position.offset,
                });
                object.revision += 1;
            };
            move_object(&mut sync, 50);
            assert!(records(&mut sync, 120).iter().any(|record| {
                matches!(record, WireRecord::Update(id, ..) if *id == object_id)
            }));
            move_object(&mut sync, 100);
            for (now, expect_update) in [(120 + interval - 1, false), (120 + interval, true)] {
                let update = sync.frame(2, now).unwrap().iter().any(|packet| {
                    outbound_records(packet).iter().any(
                        |record| matches!(record, WireRecord::Update(id, ..) if *id == object_id),
                    )
                });
                assert_eq!(update, expect_update, "at {distance} units and {now} ms");
            }
        }
    }

    fn vehicle_position_update(sector: Option<usize>) -> ClientClone {
        let mut tree = SyncTree::empty(&AUTOMOBILE_TREE);
        set_position(&mut tree, 16, 17, sector.unwrap_or(512), false);
        if sector.is_none() {
            tree.nodes[16] = None;
        }
        let mut bits = BitOutput::default();
        bits.write(1, 1);
        emit_client_update(tree.schema, &mut bits, &tree.nodes, true);
        ClientClone::Sync {
            object_id: 2,
            uniqifier: 14,
            payload: bits.bytes,
        }
    }

    fn parked_vehicle() -> OneSync {
        let mut sync = wire_pair(None);
        sync.route(
            1,
            &clone_wire(&[
                create(1),
                land_entity(2, 0, 2),
                vehicle_position_update(Some(512)),
            ]),
        )
        .unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        for id in [1, 65] {
            set_position(
                &mut sync.replication.entities.get_mut(&id).unwrap().tree,
                28,
                29,
                512,
                true,
            );
        }
        assert!(received(&mut sync, 1).contains(&WireRecord::Create(2, 14)));
        sync
    }

    #[test]
    fn early_owner_sync_does_not_consume_the_handoff_or_its_retry() {
        for arq in [false, true] {
            let mut sync = parked_vehicle();
            sync.replication.update_settings(ReplicationSettings {
                arq,
                ..Default::default()
            });
            received(&mut sync, 2);
            assert_eq!(sync.replication.transfer_entity(1, 2, 2), [(2, 2)]);
            sync.replication.handle(
                2,
                ClientPacket::Clones(vec![vehicle_position_update(Some(513))]),
                |_| true,
            );
            assert!(!sync.replication.entities[&2].awaiting_owner);
            let notice = WireRecord::Update(2, 14, 0, Vec::new());
            assert!(received(&mut sync, 3).contains(&notice));
            if arq {
                sync.ack(2, &frame_ack(2, &[], &[]));
                assert!(sync.replication.players[&2].visible[&2].owner_notice);
                sync.ack(2, &frame_ack(3, &[2], &[]));
            } else {
                sync.nack(2, &missing_frames(3, 3, 3));
            }
            assert!(received(&mut sync, 4).contains(&notice));
            if arq {
                sync.ack(2, &frame_ack(4, &[], &[]));
            }
            for n in 5..20 {
                assert!(!received(&mut sync, n).contains(&notice));
            }
        }
    }

    #[test]
    fn previous_owner_may_finish_an_update_for_one_second_but_cannot_reclaim_or_remove() {
        let mut sync = parked_vehicle();
        let replication = &mut sync.replication;
        assert_eq!(replication.transfer_entity(1, 2, 2), [(2, 2)]);
        let entity = &replication.entities[&2];
        let first = entity.position_3d().unwrap();
        let revision = entity.revision;
        let limit = entity.previous_owner.as_ref().unwrap().migrated_at + PREVIOUS_OWNER_MILLIS;
        replication
            .handle_clones(
                1,
                vec![
                    ClientClone::Frame(12),
                    ClientClone::Timestamp(50),
                    vehicle_position_update(Some(513)),
                    ClientClone::Remove {
                        object_id: 2,
                        uniqifier: 14,
                    },
                    ClientClone::Takeover {
                        object_id: 2,
                        client_id: 1,
                    },
                ],
                |_| false,
                limit,
            )
            .unwrap();
        let entity = &replication.entities[&2];
        assert_eq!(entity.owner, 2);
        assert!(entity.awaiting_owner);
        assert_eq!(entity.revision, revision + 1);
        assert_ne!(entity.position_3d().unwrap(), first);
        assert_eq!(entity.last_received, limit);
        replication
            .handle_clones(
                1,
                vec![vehicle_position_update(Some(512))],
                |_| false,
                limit + 1,
            )
            .unwrap();
        assert_eq!(replication.entities[&2].revision, revision + 1);
        assert!(received(&mut sync, 2).contains(&WireRecord::Update(2, 14, 0, Vec::new())));
        sync.replication
            .handle_clones(
                2,
                vec![
                    ClientClone::Timestamp(51),
                    vehicle_position_update(Some(512)),
                ],
                |_| true,
                limit + 2,
            )
            .unwrap();
        let entity = &sync.replication.entities[&2];
        assert!(!entity.needs_owner_update());
        assert_eq!(entity.position_3d().unwrap(), first);
        assert!(
            !received(&mut sync, 3)
                .iter()
                .any(|r| matches!(r, WireRecord::Update(2, ..)))
        );
    }

    #[test]
    fn previous_owner_reports_require_live_visibility_generation_and_unchanged_session() {
        let mut sync = parked_vehicle();
        let replication = &mut sync.replication;
        assert_eq!(replication.transfer_entity(1, 2, 2), [(2, 2)]);
        let entity = &replication.entities[&2];
        let now = entity.previous_owner.as_ref().unwrap().migrated_at;
        let revision = entity.revision;
        let mut wrong = vehicle_position_update(Some(513));
        if let ClientClone::Sync { uniqifier, .. } = &mut wrong {
            *uniqifier += 1;
        }
        let invalid = ClientClone::Sync {
            object_id: 2,
            uniqifier: 14,
            payload: vec![0xff],
        };
        replication
            .handle_clones(
                1,
                vec![ClientClone::Frame(15), wrong, invalid],
                |_| false,
                now,
            )
            .unwrap();
        replication
            .handle_clones(
                1,
                vec![ClientClone::Frame(14), vehicle_position_update(Some(513))],
                |_| false,
                now,
            )
            .unwrap();
        assert_eq!(replication.entities[&2].revision, revision);
        assert!(
            replication.entities[&2]
                .previous_owner
                .as_ref()
                .unwrap()
                .last_update
                .is_none()
        );
        replication
            .players
            .get_mut(&1)
            .unwrap()
            .queue_removal(2, 14, Some(0));
        replication
            .handle_clones(1, vec![vehicle_position_update(Some(513))], |_| false, now)
            .unwrap();
        assert_eq!(replication.entities[&2].revision, revision);
        replication.remove_peer(1);
        replication.add_peer(1);
        assert!(replication.entities[&2].previous_owner.is_none());
        replication
            .handle_clones(1, vec![vehicle_position_update(Some(513))], |_| false, now)
            .unwrap();
        assert_eq!(replication.entities[&2].revision, revision);
    }

    #[test]
    fn vehicle_updates_depend_on_the_last_sent_frame_and_recover_missing_nodes() {
        let mut sync = parked_vehicle();
        let tree = &sync.replication.entities[&2].tree;
        let full = tree.encode(UPDATE, false).unwrap();
        let sparse = tree.encode_nodes(UPDATE, false, 1 << 17).unwrap();
        assert_ne!(sparse, full);
        assert!(received(&mut sync, 2).contains(&WireRecord::Update(2, 14, 0, full.clone())));
        for n in 3..=14 {
            assert!(
                !received(&mut sync, n)
                    .iter()
                    .any(|r| matches!(r, WireRecord::Update(2, ..)))
            );
        }
        for (frame, dependency) in [(15, 2), (16, 15)] {
            sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
                .unwrap();
            assert!(received(&mut sync, frame).contains(&WireRecord::Update(
                2,
                14,
                dependency,
                sparse.clone()
            )));
        }
        sync.nack(2, &missing_frames(16, 15, 15));
        assert!(received(&mut sync, 17).contains(&WireRecord::Update(2, 14, 0, full)));
        sync.nack(2, &missing_frames(17, 1, 1));
        assert!(received(&mut sync, 18).contains(&WireRecord::Create(2, 14)));
    }

    #[test]
    fn arq_vehicle_deltas_include_all_nodes_since_the_last_confirmed_frame() {
        let mut sync = parked_vehicle();
        sync.replication.update_settings(ReplicationSettings {
            arq: true,
            ..Default::default()
        });
        let tree = &sync.replication.entities[&2].tree;
        let full = tree.encode(UPDATE, false).unwrap();
        let sparse = tree.encode_nodes(UPDATE, false, 1 << 17).unwrap();
        assert_ne!(sparse, full);
        assert!(received(&mut sync, 2).contains(&WireRecord::Update(2, 14, 0, full.clone())));
        sync.replication.handle_ack(2, &frame_ack(2, &[], &[]));
        sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
            .unwrap();
        assert!(received(&mut sync, 3).contains(&WireRecord::Update(2, 14, 2, sparse.clone())));
        sync.route(1, &clone_wire(&[vehicle_position_update(Some(512))]))
            .unwrap();
        assert!(received(&mut sync, 4).contains(&WireRecord::Update(2, 14, 2, full.clone())));
        sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
            .unwrap();
        assert!(received(&mut sync, 5).contains(&WireRecord::Update(2, 14, 2, full)));
        assert!(sync.replication.handle_ack(2, &frame_ack(4, &[], &[])));
        sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
            .unwrap();
        assert!(received(&mut sync, 6).contains(&WireRecord::Update(2, 14, 4, sparse)));
    }

    #[test]
    fn driver_and_vehicle_keep_independent_update_dependencies() {
        let mut sync = parked_vehicle();
        received(&mut sync, 2);
        let turn = ClientClone::Sync {
            object_id: 1,
            uniqifier: 14,
            payload: client_update(0b10101),
        };
        sync.route(1, &clone_wire(&[turn])).unwrap();
        let driver = received(&mut sync, 3);
        assert!(matches!(
            driver.as_slice(),
            [WireRecord::Update(1, 14, 2, _)]
        ));
        sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
            .unwrap();
        let car = received(&mut sync, 4);
        assert!(matches!(car.as_slice(), [WireRecord::Update(2, 14, 2, _)]));
        sync.nack(2, &missing_frames(4, 4, 4));
        let repair = received(&mut sync, 5);
        assert!(matches!(
            repair.as_slice(),
            [WireRecord::Update(2, 14, 0, _)]
        ));
    }

    #[test]
    fn idle_vehicle_observes_sync_delay_without_advancing_the_dependency() {
        let mut sync = parked_vehicle();
        received(&mut sync, 2);
        received(&mut sync, 3);
        sync.route(1, &clone_wire(&[vehicle_position_update(None)]))
            .unwrap();
        let updates = |sync: &mut OneSync, time| {
            sync.frame(2, time)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .filter_map(|record| match record {
                    WireRecord::Update(2, _, dependency, _) => Some(dependency),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(updates(&mut sync, 181).is_empty());
        assert_eq!(updates(&mut sync, 240), [2]);
    }

    #[test]
    fn parked_vehicle_follows_the_new_owners_first_transform_after_scope_exit() {
        for (sector, expected) in [(512, 2), (522, 1)] {
            let mut sync = parked_vehicle();
            received(&mut sync, 2);
            set_position(
                &mut sync.replication.entities.get_mut(&1).unwrap().tree,
                28,
                29,
                522,
                true,
            );
            let now = sync.replication.entities[&2].last_received + 1;
            sync.process_world(now);
            assert_eq!(sync.replication.entities[&2].owner, 2);
            let removal = sync.frame(1, 180).unwrap();
            assert!(
                removal
                    .iter()
                    .flat_map(|packet| outbound_records(packet))
                    .any(|record| record == WireRecord::Remove(2, 14))
            );
            let handoff = WireRecord::Update(2, 14, 0, Vec::new());
            assert!(received(&mut sync, 3).contains(&handoff));
            sync.nack(2, &missing_frames(3, 3, 3));
            assert!(received(&mut sync, 4).contains(&handoff));
            sync.route(2, &clone_wire(&[vehicle_position_update(Some(sector))]))
                .unwrap();
            sync.process_world(now + 1);
            assert_eq!(sync.replication.entities[&2].owner, expected);
            assert!(sync.objects.lock().unwrap().owns(expected, 2));
            let next = sync.frame(1, 240).unwrap();
            assert_eq!(
                next.iter()
                    .flat_map(|packet| outbound_records(packet))
                    .any(|record| record == WireRecord::Create(2, 14)),
                expected == 1
            );
        }
    }

    #[test]
    fn force_migration_reassigns_stale_clones_before_owner_leaves_scope() {
        for (big, enabled) in [
            (false, b"true".as_slice()),
            (false, b"false"),
            (true, b"false"),
        ] {
            let mut sync = wire_pair(None);
            sync.replication.big = big;
            sync.set_player_name(1, "Player 1");
            sync.set_player_name(2, "Player 2");
            StartupState::write(&sync.state).set_convar(b"onesync_forceMigration", enabled);
            sync.route(1, &clone_wire(&[create(1), land_entity(2, 0, 2)]))
                .unwrap();
            sync.route(2, &clone_wire(&[create(65)])).unwrap();
            for (id, sector_node, offset_node, sector, player) in [
                (1, 28, 29, 515, true),
                (2, 16, 17, 513, false),
                (65, 28, 29, 513, true),
            ] {
                set_position(
                    &mut sync.replication.entities.get_mut(&id).unwrap().tree,
                    sector_node,
                    offset_node,
                    sector,
                    player,
                );
            }
            let stale = sync.replication.entities[&2].last_received + STALE_OWNER_MILLIS;
            sync.frame(2, stale - 20).unwrap();
            sync.refresh_settings();
            sync.process_world(stale);
            assert_eq!(sync.replication.entities[&2].owner, 1);
            sync.process_world(stale + 1);
            assert_eq!(
                sync.replication.entities[&2].owner,
                if big || enabled == b"true" { 2 } else { 1 }
            );

            set_position(
                &mut sync.replication.entities.get_mut(&1).unwrap().tree,
                28,
                29,
                522,
                true,
            );
            sync.process_world(stale + 2);
            assert_eq!(sync.replication.entities[&2].owner, 2);
            assert!(sync.objects.lock().unwrap().owns(2, 2));
        }
    }

    fn wide_vehicle(object_id: u16) -> ClientClone {
        let mut bits = BitOutput::default();
        bits.write(13, 7_200);
        for byte in (0..900).map(|index| (index + usize::from(object_id)) & 255) {
            bits.write(8, byte);
        }
        bits.write(13, 5);
        bits.write(5, 0b11001);
        bits.write(24, 0);
        ClientClone::Create {
            object_id,
            uniqifier: 14,
            creation_token: 7,
            entity_type: 0,
            payload: bits.bytes,
        }
    }

    fn scope_events(world: &ScriptWorld) -> Vec<(u16, u16, bool)> {
        world
            .events()
            .iter()
            .filter_map(|event| match *event {
                WorldEvent::Scope {
                    observer,
                    player,
                    entered,
                } => Some((observer, player, entered)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn recovers_lost_multipart_creates_and_updates_from_wire_reports() {
        let world = ScriptWorld::default();
        let mut sync = wire_pair(Some(&world));
        let mut owner_clones = vec![create(1)];
        owner_clones.extend((2..=5).map(wide_vehicle));
        sync.route(1, &clone_wire(&owner_clones)).unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        for event in world.events() {
            if let WorldEvent::Creating(handle) = event {
                assert!(world.resolve_creation(handle, true));
            }
        }

        let fragments = sync.frame(2, 20).unwrap();
        assert!(fragments.len() >= 3);
        let packet_header = |packet: &[u8]| u64::from_le_bytes(packet[4..12].try_into().unwrap());
        assert_eq!(packet_header(&fragments[0]), 0x102);
        assert_eq!(packet_header(&fragments[2]), 0x106);
        let delivered: Vec<_> = fragments
            .iter()
            .enumerate()
            .filter(|&(index, _)| index != 1)
            .flat_map(|(_, fragment)| outbound_records(fragment))
            .collect();
        let missed = outbound_records(&fragments[1]);
        assert!(
            missed
                .iter()
                .any(|record| matches!(record, WireRecord::Create(..)))
        );
        assert!(missed.iter().all(|record| !delivered.contains(record)));
        assert!(scope_events(&world).is_empty());
        sync.nack(2, &missing_frames(1, 1, 1));

        let mut old_ack = BitOutput::default();
        old_ack.write(3, 1);
        old_ack.write(13, 1);
        old_ack.write(16, 14);
        sync.route(2, &client_wire("netacks", old_ack));
        let retried: Vec<_> = sync
            .frame(2, 40)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert!(missed.iter().all(|record| retried.contains(record)));
        assert!(retried.contains(&WireRecord::Create(1, 14)));
        assert!(scope_events(&world).is_empty());

        sync.route(
            1,
            &clone_wire(&[ClientClone::Sync {
                object_id: 1,
                uniqifier: 14,
                payload: client_update(0b10101),
            }]),
        )
        .unwrap();
        let missed_frame: Vec<_> = sync
            .frame(2, 60)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert!(
            matches!(missed_frame.as_slice(), [WireRecord::Update(1, 14, 0, bytes)] if !bytes.is_empty())
        );
        assert!(
            sync.frame(2, 80)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .next()
                .is_none()
        );
        sync.nack(2, &missing_frames(4, 3, 3));
        let repaired: Vec<_> = sync
            .frame(2, 100)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert_eq!(repaired, missed_frame);
        assert!(scope_events(&world).is_empty());
    }

    #[test]
    fn recovers_a_lost_removal_before_reusing_the_network_id() {
        let mut sync = wire_pair(None);
        sync.route(1, &clone_wire(&[create(1), land_entity(2, 0, 2)]))
            .unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        assert!(
            sync.frame(2, 20)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .any(|record| record == WireRecord::Create(2, 14))
        );
        let mut replacement = land_entity(2, 0, 2);
        let ClientClone::Create { uniqifier, .. } = &mut replacement else {
            unreachable!()
        };
        *uniqifier = 99;
        sync.route(
            1,
            &clone_wire(&[
                ClientClone::Remove {
                    object_id: 2,
                    uniqifier: 14,
                },
                replacement,
            ]),
        )
        .unwrap();

        let missed_frame: Vec<_> = sync
            .frame(2, 40)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert_eq!(missed_frame, [WireRecord::Remove(2, 14)]);
        assert!(
            sync.frame(2, 60)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .next()
                .is_none()
        );
        sync.nack(2, &missing_frames(3, 2, 2));
        let retry: Vec<_> = sync
            .frame(2, 80)
            .unwrap()
            .iter()
            .flat_map(|packet| outbound_records(packet))
            .collect();
        assert_eq!(retry, missed_frame);

        let mut received = Vec::new();
        for tick in 5..=18 {
            received.extend(
                sync.frame(2, tick * 20)
                    .unwrap()
                    .iter()
                    .flat_map(|packet| outbound_records(packet)),
            );
        }
        assert_eq!(
            received,
            [WireRecord::Remove(2, 14), WireRecord::Create(2, 99)]
        );
        sync.nack(2, &missing_frames(18, 2, 2));
        assert!(
            sync.frame(2, 380)
                .unwrap()
                .iter()
                .flat_map(|packet| outbound_records(packet))
                .next()
                .is_none()
        );
    }

    #[test]
    fn disconnect_releases_the_slot_without_a_scope_event_during_recovery() {
        let world = ScriptWorld::default();
        let mut sync = wire_pair(Some(&world));
        sync.replication.big = true;
        sync.set_player_name(1, "Player 1");
        sync.set_player_name(2, "Player 2");
        sync.route(1, &clone_wire(&[create(1)])).unwrap();
        sync.route(2, &clone_wire(&[create(65)])).unwrap();
        for event in world.events() {
            if let WorldEvent::Creating(handle) = event {
                assert!(world.resolve_creation(handle, true));
            }
        }
        sync.frame(2, 20).unwrap();
        assert_eq!(scope_events(&world), [(2, 1, true)]);
        sync.nack(2, &missing_frames(1, 1, 1));
        sync.remove_peer(1);
        assert!(scope_events(&world).is_empty());
        assert_eq!(
            slot_changes(&mut sync.replication, 2),
            [(1, 127, true), (1, 127, false)]
        );
    }
}
