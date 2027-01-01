use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use super::{
    ARQ_HISTORY_FRAMES, ARQ_RETRY_MILLIS, CREATE_REPEAT_FRAMES, CREATE_REPEATS, Entity,
    MAX_FRAME_PAYLOAD, MAX_PENDING_REMOVALS, MAX_REMOVALS_PER_FRAME, NEAR_DISTANCE, PLAYER_TYPE,
    Player, Population, RECENT_LOSS_FRAMES, REMOVAL_RETRY_FRAMES, RETRY_FRAMES, Recipient,
    Replication, ReplicationSettings, ScriptWorld, SentEntity, ServerClone, Sighting, SlotEvent,
    StreamScope, UPDATE, Visibility, World, codec,
    collision::{CollisionMap, MapView, WorkerMap},
    control,
    decoy::Decoy,
    is_vehicle,
};

use crate::server::onesync::event_log::{self, event_log};

#[cfg(test)]
pub(super) static WORLD_HOLD_NS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

impl Replication {
    #[cfg(test)]
    pub(super) fn frame(&mut self, net_id: u16, now_millis: u64) -> Option<Vec<Vec<u8>>> {
        self.frame_with_population(net_id, now_millis, None)
    }

    #[cfg(test)]
    pub(in crate::server::onesync) fn frame_with_population(
        &mut self,
        net_id: u16,
        now_millis: u64,
        population: Option<&Population>,
    ) -> Option<Vec<Vec<u8>>> {
        self.frame_for_tick(
            net_id,
            now_millis,
            population,
            &self.occupied_vehicles(),
            None,
        )
    }

    #[cfg(test)]
    pub(in crate::server::onesync) fn frame_for_tick(
        &mut self,
        net_id: u16,
        now_millis: u64,
        population: Option<&Population>,
        occupied: &super::BTreeSet<u16>,
        index: Option<&super::SpatialIndex>,
    ) -> Option<Vec<Vec<u8>>> {
        self.frames_for_tick(&[net_id], now_millis, population, occupied, index, 1, None)
            .pop()?
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::server::onesync) fn frames_for_tick(
        &mut self,
        order: &[u16],
        now_millis: u64,
        population: Option<&Population>,
        occupied: &super::BTreeSet<u16>,
        index: Option<&super::SpatialIndex>,
        workers: usize,
        deadline: Option<Instant>,
    ) -> Vec<Option<Vec<Vec<u8>>>> {
        let (mut recipients, table): (Vec<_>, Vec<_>) = {
            let world = self.script_world.as_ref().map(ScriptWorld::shared);
            let recipients = order
                .iter()
                .map(|id| {
                    self.players
                        .contains_key(id)
                        .then(|| self.recipient(*id, world.as_deref(), now_millis))
                })
                .collect();
            let mut states = world.as_deref().map(World::entities_in_order);
            let table = self
                .entities
                .iter()
                .map(|(&id, entity)| {
                    let state = states.as_mut().and_then(|states| states(id));
                    let (bucket, radius) = state.map_or((None, None), super::ScriptEntity::scope);
                    Tracked {
                        id,
                        owner: entity.owner,
                        kind: entity.entity_type,
                        named: self.names.contains_key(&entity.owner),
                        owner_update: entity.needs_owner_update(),
                        revision: entity.revision,
                        tracks_nodes: entity.node_revisions.is_some(),
                        entity,
                        home: state.map(|state| state.bucket),
                        bucket,
                        radius,
                        position: index.map_or_else(
                            || entity.stream_position(&self.entities, self.settings.fog_of_war),
                            |index| index.position(id),
                        ),
                        occupied: occupied.contains(&id),
                    }
                })
                .collect();
            (recipients, table)
        };
        let builder = FrameBuilder {
            entities: &self.entities,
            decoys: &self.decoys,
            table,
            names: &self.names,
            big: self.big,
            settings: self.settings,
            extended_ids: self.extended_ids,
            redm: self.redm,
            script_world: self.script_world.as_ref(),
            population,
            occupied,
            index,
            now_millis,
        };
        let expired = |position: usize| {
            position > 0
                && position.is_multiple_of(8)
                && deadline.is_some_and(|deadline| Instant::now() >= deadline)
        };
        let needed = self.frame_work.div_duration_f32(WORK_PER_THREAD).ceil() as usize;
        let workers = workers.min(needed);
        let started = Instant::now();
        let mut frames = Vec::with_capacity(order.len());
        let mut scope_events = Vec::new();
        if workers < 2 {
            let collision = self.collision.as_ref().map(CollisionMap::view);
            let mut candidates = Vec::new();
            for (position, (&id, recipient)) in order.iter().zip(&mut recipients).enumerate() {
                if expired(position) {
                    break;
                }
                let frame = recipient.take().and_then(|recipient| {
                    let player = self.players.get_mut(&id)?;
                    builder.build(id, player, &recipient, collision, &mut candidates)
                });
                frames.push(frame.map(|(fragments, events)| {
                    scope_events.push((id, events));
                    fragments
                }));
            }
        } else {
            let mut players: BTreeMap<_, _> = self.players.iter_mut().collect();
            let jobs: Vec<_> = order
                .iter()
                .zip(recipients)
                .map(|(id, recipient)| Mutex::new((players.remove(id), recipient, None)))
                .collect();
            let next = AtomicUsize::new(0);
            let stopped = AtomicBool::new(false);
            let mut maps: Vec<_> = match &mut self.collision {
                Some(map) => map.workers(workers).map(Some).collect(),
                None => std::iter::repeat_with(|| None).take(workers).collect(),
            };
            let work = |map: Option<WorkerMap>| {
                let collision = map.as_ref().map(WorkerMap::view);
                let mut candidates = Vec::new();
                while !stopped.load(Ordering::Relaxed) {
                    let position = next.fetch_add(1, Ordering::Relaxed);
                    let (Some(&id), Some(job)) = (order.get(position), jobs.get(position)) else {
                        return;
                    };
                    let mut job = job.lock().expect("replica job");
                    let (player, recipient, frame) = &mut *job;
                    *frame = Some(player.as_deref_mut().zip(recipient.as_ref()).and_then(
                        |(player, recipient)| {
                            builder.build(id, player, recipient, collision, &mut candidates)
                        },
                    ));
                    if expired(position + 1) {
                        stopped.store(true, Ordering::Relaxed);
                    }
                }
            };
            std::thread::scope(|scope| {
                let work = &work;
                let own = maps.pop().flatten();
                for map in maps {
                    if std::thread::Builder::new()
                        .name("replicas".into())
                        .spawn_scoped(scope, move || work(map))
                        .is_err()
                    {
                        break;
                    }
                }
                work(own);
            });
            for (&id, job) in order.iter().zip(jobs) {
                let Some(frame) = job.into_inner().expect("replica job").2 else {
                    break;
                };
                frames.push(frame.map(|(fragments, events)| {
                    scope_events.push((id, events));
                    fragments
                }));
            }
        }
        let work = started.elapsed() * workers.max(1) as u32;
        self.frame_work = (self.frame_work * 7 + work) / 8;
        if let Some(world) = &self.script_world {
            for (observer, events) in scope_events {
                for (player, entered) in events {
                    world.notify_scope(observer, player, entered);
                }
            }
        }
        event_log::flush();
        frames
    }
}

const WORK_PER_THREAD: Duration = Duration::from_millis(2);

type Frame = (Vec<Vec<u8>>, Vec<(u16, bool)>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate(u64);

impl Candidate {
    const OTHER_PLAYER: u64 = 1;
    const UNKNOWN: u64 = 2;
    const MAX_PRIORITY: u8 = 31;

    fn new(last_frame: u32, priority: u8, creating: bool, id: u16, marks: u64) -> Self {
        Self(
            u64::from(last_frame.saturating_sub(priority.into())) << 32
                | u64::from(Self::MAX_PRIORITY - priority) << 24
                | u64::from(!creating) << 23
                | u64::from(id) << 2
                | marks,
        )
    }

    fn id(self) -> u16 {
        (self.0 >> 2) as u16
    }

    fn creating(self) -> bool {
        self.0 & 1 << 23 == 0
    }

    fn is_other_player(self) -> bool {
        self.0 & Self::OTHER_PLAYER != 0
    }

    fn is_unknown(self) -> bool {
        self.0 & Self::UNKNOWN != 0
    }
}

const REDM_RESERVED_SLOT: u8 = 16;

pub(super) fn usable_slots(redm: bool) -> u128 {
    if redm {
        0x7fff_ffff & !(1 << REDM_RESERVED_SLOT)
    } else {
        !(1 << control::RESERVED_SLOT)
    }
}

struct Tracked<'a> {
    id: u16,
    owner: u16,
    kind: u8,
    named: bool,
    owner_update: bool,
    revision: u64,
    tracks_nodes: bool,
    entity: &'a Entity,
    home: Option<i32>,
    bucket: Option<i32>,
    radius: Option<f32>,
    position: Option<[f32; 3]>,
    occupied: bool,
}

struct FrameBuilder<'a> {
    entities: &'a BTreeMap<u16, Entity>,
    decoys: &'a BTreeMap<u16, Decoy>,
    table: Vec<Tracked<'a>>,
    names: &'a BTreeMap<u16, Arc<str>>,
    big: bool,
    settings: ReplicationSettings,
    extended_ids: bool,
    redm: bool,
    script_world: Option<&'a ScriptWorld>,
    population: Option<&'a Population>,
    occupied: &'a super::BTreeSet<u16>,
    index: Option<&'a super::SpatialIndex>,
    now_millis: u64,
}

impl FrameBuilder<'_> {
    fn build(
        &self,
        net_id: u16,
        player: &mut Player,
        recipient: &Recipient,
        collision: Option<MapView>,
        spare: &mut Vec<Reverse<Candidate>>,
    ) -> Option<Frame> {
        let now_millis = self.now_millis;
        let world = self.script_world.map(ScriptWorld::shared);
        #[cfg(test)]
        let lock_start = std::time::Instant::now();
        let scope = StreamScope {
            entities: self.entities,
            big: self.big,
            settings: self.settings,
            collision,
            world: world.as_deref(),
            population: self.population,
            occupied: self.occupied,
            index: self.index,
            now_millis,
        };
        let frame = player.server_frame + 1;
        let mut records = vec![ServerClone::Timestamp(now_millis)];
        player
            .pending_removals
            .retain(|_, pending| pending.expires >= frame);
        let loses_packets = !self.settings.arq
            && player
                .last_loss
                .is_some_and(|loss| frame - loss < RECENT_LOSS_FRAMES);
        let slots = usable_slots(self.redm);
        let mut candidates = std::mem::take(spare);
        candidates.clear();
        let mut slot_distances = Vec::new();
        let mut scope_events = Vec::new();
        let selected = scope
            .index
            .and_then(|index| index.select(&scope, recipient, player));
        let count = match &selected {
            _ if player.entity_id.is_none() => 0,
            Some(slots) => slots.len(),
            None => self.table.len(),
        };
        let pending = player.pending_removals.len();
        let blocked = player.blocked_objects();
        let mut left = Vec::new();
        let mut visible = player.visible.cursor();
        for position in 0..count {
            let slot = selected
                .as_ref()
                .map_or(position, |slots| usize::from(slots[position]));
            let &Tracked {
                id: object_id,
                owner,
                kind,
                named,
                owner_update,
                revision,
                tracks_nodes,
                entity,
                home,
                bucket,
                radius,
                position,
                occupied,
            } = &self.table[slot];
            if blocked.binary_search(&object_id).is_ok() {
                continue;
            }
            if owner == net_id
                && kind != PLAYER_TYPE
                && home.is_some_and(|home| home != recipient.bucket)
            {
                if pending + left.len() < MAX_PENDING_REMOVALS
                    && player.culled_owned.insert(object_id)
                {
                    let known = visible.seek(object_id);
                    left.push((object_id, entity, known.and_then(|known| known.slot)));
                }
                continue;
            }
            let mut known = visible.seek(object_id);
            let owner_notice = owner == net_id
                && (player.culled_owned.contains(&object_id)
                    || known.as_ref().is_some_and(|entry| entry.owner_notice));
            if owner == net_id && !owner_notice && !owner_update {
                continue;
            }
            let in_bucket = scope.world.is_none() || bucket == Some(recipient.bucket);
            if !in_bucket && known.is_none() {
                continue;
            }
            let position = position.filter(|_| in_bucket);
            let spot = recipient.spot(position);
            let relevant = if in_bucket && owner != 0 {
                scope
                    .in_range(
                        recipient,
                        object_id,
                        (owner, kind),
                        &spot,
                        radius.or(recipient.radius),
                        known.is_some(),
                    )
                    .filter(|_| {
                        let in_sight =
                            |known| scope.in_sight(recipient, object_id, entity, position, known);
                        match &mut known {
                            Some(known) => {
                                known.stays_in_sight(position, now_millis, || in_sight(true))
                            }
                            None => in_sight(false),
                        }
                    })
            } else {
                None
            };
            let player_or_vehicle = match relevant {
                Some(player_or_vehicle) => player_or_vehicle,
                None if (owner_notice || owner_update) && owner == net_id && in_bucket => false,
                None => {
                    if let Some(known) = known
                        && pending + left.len() < MAX_PENDING_REMOVALS
                    {
                        event_log!(
                            "destroying entity {object_id}:{} for client {net_id} due to scope exit",
                            entity.uniqifier
                        );
                        left.push((object_id, entity, known.slot));
                        if self.big && entity.entity_type == PLAYER_TYPE {
                            scope_events.push((entity.owner, false));
                        }
                    }
                    continue;
                }
            };
            let distance_squared = spot.flat_distance;
            if self.big
                && self.names.len() > slots.count_ones() as usize + 1
                && kind == PLAYER_TYPE
                && owner != net_id
                && named
            {
                let distance = distance_squared.unwrap_or(f32::INFINITY);
                let rank = if known.is_some() {
                    distance * 0.5
                } else {
                    distance
                };
                slot_distances.push((rank.to_bits(), known.is_none(), object_id));
            }
            let other_player = kind == PLAYER_TYPE && owner != net_id;
            let marks = (u64::from(other_player) * Candidate::OTHER_PLAYER)
                | (u64::from(known.is_none()) * Candidate::UNKNOWN);
            let (last_frame, creating) = if let Some(known) = known {
                if loses_packets
                    && owner != net_id
                    && known.create_repeats < CREATE_REPEATS
                    && known
                        .create_frame
                        .is_some_and(|created| frame - u64::from(created) >= CREATE_REPEAT_FRAMES)
                {
                    known.create_repeats += 1;
                    known.create_frame = None;
                    known.sent_frame = 0;
                }
                let creating = known.create_frame.is_none();
                if known.sent_frame != 0 {
                    let delay = scope.sync_delay(recipient, kind, &spot, player_or_vehicle);
                    let unchanged = known.sent_revision == revision as u32;
                    if !creating && known.synced_within(delay, now_millis) {
                        continue;
                    }
                    if !self.settings.arq && tracks_nodes {
                        if unchanged && known.create_frame != Some(known.sent_frame) {
                            known.last_sync_millis = Some(now_millis as u32);
                            continue;
                        }
                    } else if self.settings.arq {
                        if known.acknowledged_revision == Some(revision as u32)
                            || ((creating || unchanged)
                                && known.synced_within(ARQ_RETRY_MILLIS, now_millis))
                        {
                            continue;
                        }
                    } else if frame - u64::from(known.sent_frame) < RETRY_FRAMES
                        && (creating || unchanged)
                    {
                        continue;
                    }
                }
                (known.sent_frame, creating)
            } else {
                (0, true)
            };
            let priority = match kind {
                _ if owner_notice || owner_update => 20,
                PLAYER_TYPE => 12,
                vehicle if is_vehicle(vehicle) => {
                    if occupied {
                        10
                    } else {
                        4
                    }
                }
                _ => 0,
            } + u8::from(
                distance_squared.is_some_and(|distance| distance <= NEAR_DISTANCE.powi(2)),
            ) * 3;
            candidates.push(Reverse(Candidate::new(
                last_frame, priority, creating, object_id, marks,
            )));
        }
        let gone: Vec<_> = left.iter().map(|&(object_id, ..)| object_id).collect();
        player.visible.remove_sorted(&gone);
        for (object_id, entity, slot) in left {
            player.release_slot(slot, entity.owner, self.names);
            player.queue_removal(object_id, entity.uniqifier, Some(entity.entity_type));
        }
        #[cfg(test)]
        WORLD_HOLD_NS.fetch_add(
            lock_start.elapsed().as_nanos() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        drop(world);
        let remote = slots.count_ones() as usize;
        if slot_distances.len() > remote {
            slot_distances.select_nth_unstable(remote);
            let (near, far) = slot_distances.split_at_mut(remote);
            near.sort_unstable_by_key(|&(_, _, id)| id);
            for &(_, _, id) in far.iter().filter(|(_, unknown, _)| !unknown).take(8) {
                if player.pending_removals.len() >= MAX_PENDING_REMOVALS {
                    break;
                }
                let entity = &self.entities[&id];
                if player.leave_scope(id, entity.owner, self.names) {
                    player.queue_removal(id, entity.uniqifier, Some(PLAYER_TYPE));
                    scope_events.push((entity.owner, false));
                }
            }
            candidates.retain(|&Reverse(candidate)| {
                !candidate.is_other_player()
                    || near
                        .binary_search_by_key(&candidate.id(), |&(_, _, object)| object)
                        .is_ok()
            });
        }
        let decoy = self
            .decoys
            .get(&net_id)
            .and_then(|test| Some((test.object, test.entity.as_ref()?)))
            .filter(|&(id, _)| player.entity_id.is_some() && !player.has_pending_removal(id));
        if let Some((id, entity)) = decoy {
            let known = player.visible.get(&id);
            if known.is_none_or(|known| {
                known.sent_frame == 0 || known.sent_revision != entity.revision as u32
            }) {
                candidates.push(Reverse(Candidate::new(
                    known.map_or(0, |known| known.sent_frame),
                    0,
                    known.is_none_or(|known| known.create_frame.is_none()),
                    id,
                    0,
                )));
            }
        }
        let is_decoy = |id: u16| decoy.is_some_and(|(object, _)| object == id);
        let entity_of = |id: u16| match decoy {
            Some((object, entity)) if object == id => entity,
            _ => &self.entities[&id],
        };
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
                        })
                        && !candidates
                            .iter()
                            .any(|&Reverse(candidate)| candidate.id() == key.0)))
                .then_some((pending.last_sent, key, pending.culled_type.is_some()))
            })
            .collect();
        if removals.len() > MAX_REMOVALS_PER_FRAME {
            removals.select_nth_unstable(MAX_REMOVALS_PER_FRAME);
            removals.truncate(MAX_REMOVALS_PER_FRAME);
        }
        removals.sort_unstable();
        for &(_, (object_id, uniqifier), still_alive) in &removals {
            event_log!("Tick: deleting object {object_id}@{uniqifier} for {net_id}");
            records.push(ServerClone::Remove {
                object_id,
                uniqifier,
                still_alive,
            });
        }
        let mut free_slots = !player.assigned_slots & slots;
        if self.big && free_slots == 0 {
            candidates.retain(|&Reverse(candidate)| {
                !(candidate.is_other_player() && candidate.is_unknown())
            });
        }
        let mut queue = BinaryHeap::from(candidates);
        let mut written = Vec::new();
        let mut payload_size = 0;
        while let Some(Reverse(candidate)) = queue.pop() {
            let object_id = candidate.id();
            let entity = entity_of(object_id);
            let creating = candidate.creating();
            let needs_slot = self.big
                && entity.entity_type == PLAYER_TYPE
                && !player.visible.contains_key(&object_id);
            if needs_slot && (free_slots == 0 || !self.names.contains_key(&entity.owner)) {
                continue;
            }
            let [create, creation_update] = match self.index.filter(|_| !is_decoy(object_id)) {
                _ if !creating => [None, None],
                Some(index) => index.creation(object_id, entity),
                None => entity
                    .tree
                    .encode_creation()
                    .map(|payload| payload.map(Cow::Owned)),
            };
            let baseline = player
                .visible
                .get(&object_id)
                .filter(|_| entity.node_revisions.is_some() && !entity.awaiting_owner)
                .and_then(|known| known.baseline(self.settings.arq));
            let update = if creating {
                creation_update
            } else if entity.owner == net_id {
                Some(Cow::default())
            } else if let (Some((_, acknowledged)), Some(nodes)) =
                (baseline, &entity.node_revisions)
            {
                let mut selected = 0;
                for (index, &revision) in nodes.iter().enumerate() {
                    if revision > acknowledged {
                        selected |= 1_u64 << index;
                    }
                }
                match self.index.filter(|_| !is_decoy(object_id)) {
                    Some(index) => index.delta(object_id, entity, selected),
                    None => entity
                        .tree
                        .encode_nodes(UPDATE, false, selected)
                        .map(Cow::Owned),
                }
            } else if let (None, false, Some(index)) =
                (&entity.node_revisions, is_decoy(object_id), self.index)
            {
                index
                    .delta(object_id, entity, u64::MAX)
                    .or_else(|| entity.awaiting_owner.then(Cow::default))
            } else {
                entity
                    .tree
                    .encode(UPDATE, false)
                    .or_else(|| entity.awaiting_owner.then(Vec::new))
                    .map(Cow::Owned)
            };
            let size = create.as_ref().map_or(0, |payload| payload.len())
                + update.as_ref().map_or(0, |payload| payload.len());
            if payload_size + size > MAX_FRAME_PAYLOAD {
                continue;
            }
            if create.is_none() && update.is_none() {
                continue;
            }
            let slot = if needs_slot {
                if create.is_none() {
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
        *spare = queue.into_vec();
        for (object_id, entity, create, update, _, dependent_frame) in &written {
            if let Some(payload) = create {
                event_log!("creating entity {object_id} for client {net_id}");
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

        let fragments = codec::encode_clones(frame, &records, self.extended_ids, self.redm)?;
        if event_log::enabled() {
            let size = fragments.iter().map(Vec::len).sum::<usize>();
            event_log!("flushBuffer: sending {size} bytes to {net_id}");
            event_log!("Tick completed for cl {net_id}.");
        }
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
            let (known, entered_scope) =
                player.visible.get_or_insert_with(object_id, || Visibility {
                    slot,
                    uniqifier: entity.uniqifier,
                    sighting: entity
                        .stream_position(self.entities, self.settings.fog_of_war)
                        .map(|position| Sighting::new(position, now_millis)),
                    ..Visibility::default()
                });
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
                if self.big
                    && entity.entity_type == PLAYER_TYPE
                    && entered_scope
                    && !is_decoy(object_id)
                {
                    scope_events.push((entity.owner, true));
                }
                if !self.settings.arq {
                    known.create_frame = Some(frame as u32);
                }
            }
            if dependency == 0 {
                known.base_frame = frame as u32;
            }
            if !self.settings.arq {
                known.owner_notice = false;
            }
            known.sent_frame = frame as u32;
            known.sent_revision = entity.revision as u32;
            known.last_sync_millis =
                (self.settings.arq || create.is_none()).then_some(now_millis as u32);
        }
        Some((fragments, scope_events))
    }
}

#[cfg(test)]
#[test]
fn removal_backlog_retries_in_full_sort_order_until_acknowledged() {
    use super::{Ack, ClientPacket};
    use std::time::{Duration, Instant};

    let mut sync = Replication::new(false);
    sync.settings.arq = true;
    sync.add_peer(1);
    let mut elapsed = Duration::ZERO;
    let mut queued = 0;
    let mut acknowledged = 0;
    let backlog: usize = 4097;
    let rounds = backlog.div_ceil(MAX_REMOVALS_PER_FRAME);
    for frame in 1..=3 * rounds {
        let now = frame as u64 * ARQ_RETRY_MILLIS;
        let player = sync.players.get_mut(&1).unwrap();
        for _ in 0..MAX_REMOVALS_PER_FRAME.min(backlog - queued) {
            let id = (queued * 997 % backlog + 1) as u16;
            player.queue_removal(id, id + 1, id.is_multiple_of(2).then_some(0));
            queued += 1;
        }
        let mut due: Vec<_> = player
            .pending_removals
            .iter()
            .map(|(&key, pending)| (pending.last_sent, key, pending.culled_type.is_some()))
            .collect();
        due.sort_unstable();
        due.truncate(MAX_REMOVALS_PER_FRAME);
        let mut records = vec![ServerClone::Timestamp(now)];
        let mut acks = Vec::new();
        for (sent, (object_id, uniqifier), still_alive) in due {
            records.push(ServerClone::Remove {
                object_id,
                uniqifier,
                still_alive,
            });
            if frame > 2 * rounds {
                assert!(sent.is_some());
                acks.push(Ack::Remove {
                    object_id,
                    uniqifier,
                });
            }
        }
        let start = Instant::now();
        let packets = sync.frame(1, now).unwrap();
        elapsed += start.elapsed();
        assert_eq!(
            packets,
            codec::encode_clones(frame as u64, &records, false, false).unwrap()
        );
        if !acks.is_empty() {
            acknowledged += acks.len();
            sync.handle(1, ClientPacket::Acks(acks), |_| false);
        }
    }
    assert_eq!(acknowledged, backlog);
    assert!(sync.players[&1].pending_removals.is_empty());
    eprintln!("removal backlog frame time {elapsed:?}");
}
