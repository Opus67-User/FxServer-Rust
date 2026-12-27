use super::{
    BTreeMap, BTreeSet, Entity, MAX_OWNED_ENTITIES, OwnerFrame, PLAYER_TYPE, Population,
    PreviousOwner, Recipient, Replication, SERVER_OBJECT_SLOT, STALE_OWNER_MILLIS, ScriptWorld,
    StreamScope, SyncTree, TRAIN_TYPE, Visibility, codec, control, is_vehicle, ped_state, rdr3,
};

#[cfg(test)]
mod tests;

impl Entity {
    pub(super) fn detach_vehicle(&mut self, vehicle: u16) {
        let rdr3 = self.tree.format == codec::WireFormat::Rdr3;
        let index = match self.entity_type {
            PLAYER_TYPE | 6 if rdr3 => rdr3::PED_VEHICLE,
            PLAYER_TYPE => 4,
            6 => 5,
            _ => return,
        };
        let node = &mut self.tree.nodes[index];
        let width = self.tree.format.id_width();
        let detached = node.as_ref().and_then(|state| {
            if rdr3 {
                rdr3::detach_vehicle(state, vehicle)
            } else {
                ped_state::detach_vehicle(state, width, vehicle)
            }
        });
        if let Some(detached) = detached {
            *node = Some(detached);
            self.tree.player_sync.vehicle = None;
            self.revision += 1;
            if let Some(nodes) = &mut self.node_revisions {
                nodes[index] = self.revision;
            }
        }
    }
}

impl Replication {
    pub(in crate::server::onesync) fn remove_peer(&mut self, net_id: u16) -> Vec<(u16, u16)> {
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
            if self.players.len() < 2
                && let Some(map) = self.collision.as_mut()
            {
                map.clear_cache();
            }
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
                    entity.owner_frame = None;
                    entity.previous_owner = None;
                    entity.awaiting_owner = false;
                    if let Some(world) = &self.script_world {
                        world.transfer_entity(object_id, 0);
                    }
                } else if let Some(target) = self.returning_owner(object_id) {
                    self.transfer_visible_entity(net_id, target, object_id);
                    transferred.push((object_id, target));
                } else {
                    self.remove_entity(object_id, None);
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

    fn returning_owner(&self, object: u16) -> Option<u16> {
        let target = self.script_world.as_ref()?.returning_owner(object)?;
        self.players
            .get(&target)?
            .can_receive_entities(1)
            .then_some(target)
    }

    pub(super) fn closest_candidate(
        &self,
        position: Option<[f32; 3]>,
        candidates: impl Iterator<Item = (u16, Option<[f32; 3]>)>,
    ) -> Option<u16> {
        let mut highest = [None; 5];
        for peer in candidates {
            let slot = self.players[&peer.0].slot;
            if let Some(index) = highest
                .iter()
                .position(|entry| entry.is_none_or(|(current, _)| current < slot))
            {
                highest[index..].rotate_right(1);
                highest[index] = Some((slot, peer));
            }
        }
        let distance = |&(_, focus): &(u16, Option<[f32; 3]>)| {
            position.filter(|point| point[0] != 0.0).zip(focus).map_or(
                f32::INFINITY,
                |(position, focus)| {
                    position
                        .into_iter()
                        .zip(focus)
                        .map(|(a, b)| (a - b).powi(2))
                        .sum()
                },
            )
        };
        highest
            .into_iter()
            .flatten()
            .map(|(_, peer)| peer)
            .min_by(|left, right| distance(left).total_cmp(&distance(right)))
            .map(|(id, _)| id)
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
            .map(|id| (id, self.recipient(id, None).focus));
        self.closest_candidate(position, candidates)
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
                player.can_receive_entities(group.len())
                    && group
                        .iter()
                        .all(|&id| self.can_request_control(target, owner, id))
            })
    }

    pub(super) fn transfer_entity(&mut self, owner: u16, target: u16, id: u16) -> Vec<(u16, u16)> {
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
        entity.owner_frame = self.players.get_mut(&target).and_then(|next| {
            next.owned.insert(id);
            next.client_frame.map(OwnerFrame::AtTransfer)
        });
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

    pub(super) fn remove_entity(&mut self, object_id: u16, removal_frame: Option<u32>) {
        let Some(entity) = self.entities.remove(&object_id) else {
            return;
        };
        if let Some(map) = &mut self.collision {
            map.restore_prop(object_id);
        }
        if entity.server_slot {
            self.retired_server_ids.insert(object_id);
        }
        if is_vehicle(entity.entity_type) {
            for ped in self.entities.values_mut() {
                ped.detach_vehicle(object_id);
            }
        }
        if let Some(owner) = self.players.get_mut(&entity.owner) {
            if !entity.server_slot
                && let Some(frame) = removal_frame.or(owner.client_frame)
            {
                owner
                    .removed_clones
                    .insert(object_id, (frame, entity.uniqifier));
            }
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
            let visible = player.leave_scope(object_id, entity.owner, &self.names);
            let pending_cull = player
                .pending_removals
                .get(&(object_id, entity.uniqifier))
                .is_some_and(|pending| pending.culled_type.is_some());
            if visible || pending_cull {
                player.queue_removal(object_id, entity.uniqifier, None);
            }
            if visible
                && notify_exit
                && let Some(world) = &self.script_world
            {
                world.notify_scope(observer, entity.owner, false);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn process_world(&mut self, now: u64) {
        self.process_world_with_population(now, None);
    }

    #[cfg(test)]
    pub(super) fn process_world_with_population(
        &mut self,
        now: u64,
        population: Option<&Population>,
    ) -> Vec<(u16, u16, u16)> {
        self.process_tick(now, population, &mut BTreeSet::new())
    }

    pub(in crate::server::onesync) fn process_tick(
        &mut self,
        now: u64,
        population: Option<&Population>,
        occupied: &mut BTreeSet<u16>,
    ) -> Vec<(u16, u16, u16)> {
        let Some(world) = self.script_world.clone() else {
            return self.update_ownership(now, population, occupied);
        };
        for spawn in world.take_server_spawns() {
            let id = spawn.object_id;
            self.entities.insert(
                id,
                Entity {
                    owner: 0,
                    owner_frame: None,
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
                    tree: SyncTree::server_spawn(&spawn, now as u32, self.format),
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
        transfers.extend(self.update_ownership(now, population, occupied));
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
                    && player.can_receive_entities(chain.len())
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
                self.remove_entity(id, None);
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
        occupied: &mut BTreeSet<u16>,
    ) -> Vec<(u16, u16, u16)> {
        *occupied = self.occupied_vehicles();
        let world = self.script_world.as_ref().map(ScriptWorld::read);
        let scope = StreamScope {
            entities: &self.entities,
            big: self.big,
            settings: self.settings,
            collision: self.collision.as_ref(),
            world: world.as_deref(),
            population,
            occupied,
            index: None,
        };
        let mut peers: BTreeMap<_, _> = self
            .players
            .iter()
            .filter(|(_, player)| player.entity_id.is_some())
            .map(|(&id, player)| {
                let recipient = self.recipient(id, world.as_deref());
                (id, (recipient, player.owned.len()))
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
            let relevant = |peer: &Recipient, known: bool| {
                scope.relevant(peer, id, entity, position, known).is_some()
            };
            let owner_relevant = peers
                .get(&entity.owner)
                .is_some_and(|(recipient, _)| relevant(recipient, true));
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
            let culled_position = position.filter(|_| {
                self.settings.distance_culling
                    && !scope.occupied.contains(&id)
                    && !world
                        .as_ref()
                        .is_some_and(|world| world.custom_entity_radius(id))
            });
            let mut candidates = peers
                .values()
                .filter_map(|&(ref recipient, planned_count)| {
                    if culled_position
                        .is_some_and(|position| scope.beyond_streaming(recipient, position))
                    {
                        return None;
                    }
                    let peer = recipient.id;
                    let player = &self.players[&peer];
                    ((peer == entity.owner || planned_count < MAX_OWNED_ENTITIES)
                        && !player.has_pending_removal(id)
                        && relevant(
                            recipient,
                            peer == entity.owner || player.visible.contains_key(&id),
                        ))
                    .then_some((peer, recipient.focus))
                });
            let target = if stale {
                self.closest_candidate(position, candidates)
            } else {
                candidates.next().map(|(id, _)| id)
            };
            if let Some(target) = target {
                if target != entity.owner {
                    let (_, planned_count) = peers.get_mut(&target).expect("selected peer");
                    *planned_count += 1;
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
}
