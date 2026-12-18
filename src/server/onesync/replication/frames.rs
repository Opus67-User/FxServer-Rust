use super::{
    ARQ_HISTORY_FRAMES, ARQ_RETRY_MILLIS, CREATE, Entry, MAX_FRAME_PAYLOAD, MAX_PENDING_REMOVALS,
    MAX_REMOVALS_PER_FRAME, NEAR_DISTANCE, PLAYER_TYPE, Population, REMOVAL_RETRY_FRAMES,
    RETRY_FRAMES, Replication, Reverse, ScriptWorld, SentEntity, ServerClone, SlotEvent,
    StreamScope, UPDATE, Visibility, codec, control, is_vehicle,
};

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

    pub(in crate::server::onesync) fn frame_for_tick(
        &mut self,
        net_id: u16,
        now_millis: u64,
        population: Option<&Population>,
        occupied: &super::BTreeSet<u16>,
        index: Option<&super::SpatialIndex>,
    ) -> Option<Vec<Vec<u8>>> {
        let world = self.script_world.as_ref().map(ScriptWorld::read);
        #[cfg(test)]
        let lock_start = std::time::Instant::now();
        let bucket = world
            .as_ref()
            .and_then(|world| world.player_bucket(net_id))
            .unwrap_or_default();
        let recipient = self.recipient(net_id, bucket);
        let scope = StreamScope {
            entities: &self.entities,
            big: self.big,
            settings: self.settings,
            collision: self.collision.as_ref(),
            world: world.as_deref(),
            population,
            occupied,
        };
        let player = self.players.get_mut(&net_id)?;
        let frame = player.server_frame + 1;
        let mut records = vec![ServerClone::Timestamp(now_millis)];
        player
            .pending_removals
            .retain(|_, pending| pending.expires >= frame);
        let mut candidates = Vec::new();
        let mut slot_distances = Vec::new();
        let mut scope_events = Vec::new();
        let selected = index.and_then(|index| index.select(&scope, recipient, player));
        let mut all = self.entities.iter();
        let mut subset = selected
            .as_ref()
            .map(|ids| ids.iter().filter_map(|id| self.entities.get_key_value(id)));
        let entities: &mut dyn Iterator<Item = _> = match &mut subset {
            Some(iter) => iter,
            None => &mut all,
        };
        for (&object_id, entity) in entities {
            if player.entity_id.is_none() {
                break;
            }
            if player.has_pending_removal(object_id) {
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
            let in_bucket = scope.bucket_allows(recipient, object_id);
            if !in_bucket && known.is_none() {
                continue;
            }
            let position = if in_bucket {
                index.map_or_else(
                    || entity.stream_position(&self.entities, self.settings.fog_of_war),
                    |index| index.position(object_id),
                )
            } else {
                None
            };
            let relevant = if in_bucket {
                scope.relevant_in_bucket(recipient, object_id, entity, position, known.is_some())
            } else {
                None
            };
            let player_or_vehicle = match relevant {
                Some(player_or_vehicle) if entity.owner != 0 => player_or_vehicle,
                _ if (owner_notice || entity.needs_owner_update())
                    && entity.owner == net_id
                    && in_bucket =>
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
            let distance_squared =
                position.and_then(|position| recipient.distance_squared(position, 2));
            if self.big
                && self.names.len() > 128
                && entity.entity_type == PLAYER_TYPE
                && entity.owner != net_id
                && self.names.contains_key(&entity.owner)
            {
                let distance = distance_squared.unwrap_or(f32::INFINITY);
                let rank = if known.is_some() {
                    distance * 0.5
                } else {
                    distance
                };
                slot_distances.push((rank.to_bits(), known.is_none(), object_id));
            }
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
        #[cfg(test)]
        WORLD_HOLD_NS.fetch_add(
            lock_start.elapsed().as_nanos() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        drop(world);
        const REMOTE_SLOTS: usize = u128::BITS as usize - 1;
        if slot_distances.len() > REMOTE_SLOTS {
            slot_distances.select_nth_unstable(REMOTE_SLOTS);
            let (near, far) = slot_distances.split_at_mut(REMOTE_SLOTS);
            near.sort_unstable_by_key(|&(_, _, id)| id);
            for &(_, _, id) in far.iter().filter(|(_, unknown, _)| !unknown).take(8) {
                if player.pending_removals.len() >= MAX_PENDING_REMOVALS {
                    break;
                }
                let entity = &self.entities[&id];
                if player.leave_scope(id, entity.owner, &self.names) {
                    player.queue_removal(id, entity.uniqifier, Some(PLAYER_TYPE));
                    scope_events.push((entity.owner, false));
                }
            }
            candidates.retain(|&(_, _, id, entity, _)| {
                entity.entity_type != PLAYER_TYPE
                    || entity.owner == net_id
                    || near
                        .binary_search_by_key(&id, |&(_, _, object)| object)
                        .is_ok()
            });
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
        if removals.len() > MAX_REMOVALS_PER_FRAME {
            removals.select_nth_unstable(MAX_REMOVALS_PER_FRAME);
            removals.truncate(MAX_REMOVALS_PER_FRAME);
        }
        removals.sort_unstable();
        for &(_, (object_id, uniqifier), still_alive) in &removals {
            records.push(ServerClone::Remove {
                object_id,
                uniqifier,
                still_alive,
            });
        }
        let mut free_slots = !player.assigned_slots & !(1_u128 << control::RESERVED_SLOT);
        if self.big && free_slots == 0 {
            candidates.retain(|&(_, _, id, entity, _)| {
                entity.entity_type != PLAYER_TYPE || player.visible.contains_key(&id)
            });
        }
        candidates.sort_unstable_by_key(|&(last_frame, priority, id, _, creating)| {
            (last_frame, priority, !creating, id)
        });
        let mut written = Vec::new();
        let mut payload_size = 0;
        for (_, _, object_id, entity, creating) in candidates {
            let needs_slot = self.big
                && entity.entity_type == PLAYER_TYPE
                && !player.visible.contains_key(&object_id);
            if needs_slot && (free_slots == 0 || !self.names.contains_key(&entity.owner)) {
                continue;
            }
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
                match index {
                    Some(index) => index.delta(object_id, entity, selected),
                    None => entity.tree.encode_nodes(UPDATE, false, selected),
                }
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
        if let Some(world) = &self.script_world {
            for (player, entered) in scope_events {
                world.notify_scope(net_id, player, entered);
            }
        }
        Some(fragments)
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
            codec::encode_clones(frame as u64, &records, false).unwrap()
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
