use super::{
    Ack, ClientClone, ClientPacket, CloneAckBatch, Entity, EntityAdmissionError, EntityData,
    MAX_OWNED_ENTITIES, MAX_PENDING_REMOVALS, Motion, OwnerFrame, PLAYER_TYPE,
    PREVIOUS_OWNER_MILLIS, Replication, SyncTree, UPDATE, control, entity_schema, is_newer,
    is_vehicle,
};

use crate::server::onesync::event_log::event_log;

impl Replication {
    pub(in crate::server::onesync) fn handle(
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

    pub(super) fn handle_clones(
        &mut self,
        net_id: u16,
        records: Vec<ClientClone>,
        owns_id: impl Fn(u16) -> bool,
        now: u64,
    ) -> Option<CloneAckBatch> {
        let player = self.players.get(&net_id)?;
        let previous = player.client_frame;
        let frame = records.iter().find_map(|record| match record {
            ClientClone::Frame(value) => Some(*value),
            _ => None,
        });
        let mut acks = Vec::new();
        let mut transfers = Vec::new();
        let is_stale = frame
            .zip(previous)
            .is_some_and(|(next, previous)| next != previous && !is_newer(next, previous));
        let mut packet_timestamp = (!is_stale).then_some(player.timestamp);
        if let Some(frame) = frame.filter(|_| !is_stale) {
            self.players.get_mut(&net_id)?.client_frame = Some(frame);
        }

        let can_create = !records
            .iter()
            .any(|record| matches!(record, ClientClone::Create { .. }))
            || self
                .players
                .values()
                .all(|player| player.pending_removals.len() < MAX_PENDING_REMOVALS);
        for record in records {
            let mut displaced = None;
            match record {
                ClientClone::Timestamp(value) => {
                    let timestamp = &mut self.players.get_mut(&net_id)?.timestamp;
                    if !is_stale && (*timestamp == 0 || is_newer(value, *timestamp)) {
                        *timestamp = value;
                    }
                    packet_timestamp = Some(if is_stale { value } else { *timestamp });
                    acks.push(Ack::Timestamp(value));
                }
                ClientClone::Create {
                    object_id,
                    uniqifier,
                    entity_type,
                    creation_token,
                    payload,
                } => {
                    event_log!("ProcessCloneCreate: cl {net_id}, id {object_id}");
                    let player = self.players.get_mut(&net_id)?;
                    let result = if !((1..=control::max_object_id(self.extended_ids))
                        .contains(&object_id)
                        && owns_id(object_id))
                    {
                        Err("ungranted ID")
                    } else if player.already_removed(object_id, uniqifier, frame) {
                        Err("removed clone")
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
                    } else if let Some(schema) = entity_schema(entity_type, self.redm) {
                        SyncTree::new(schema, &payload, self.extended_ids).ok_or("invalid tree")
                    } else {
                        Err("unsupported type")
                    };
                    let result = result.and_then(|mut tree| {
                        if let Some(world) = &self.script_world {
                            let data = EntityData {
                                origin: tree.origin(entity_type),
                                ..tree.entity_data(entity_type)
                            };
                            displaced = world
                                .add_entity(object_id, net_id, entity_type, creation_token, data)
                                .map_err(|error| match error {
                                    EntityAdmissionError::Lockdown => {
                                        player.queue_removal(object_id, uniqifier, None);
                                        "bucket lockdown"
                                    }
                                    EntityAdmissionError::BlockedModel => {
                                        player.queue_removal(object_id, uniqifier, None);
                                        "blocked model"
                                    }
                                    EntityAdmissionError::Unavailable => {
                                        "script entity unavailable"
                                    }
                                })?;
                        }
                        Ok(tree)
                    });
                    let status = match result {
                        Ok(tree) => {
                            let entity = Entity {
                                owner: net_id,
                                owner_frame: frame.map(OwnerFrame::Received),
                                entity_type,
                                uniqifier,
                                token: creation_token,
                                previous_owner: None,
                                timestamp: packet_timestamp.unwrap_or_default(),
                                revision: 1,
                                node_revisions: (is_vehicle(entity_type)
                                    || entity_type == PLAYER_TYPE)
                                    .then(|| vec![1; tree.nodes.len()].into()),
                                awaiting_owner: false,
                                last_received: now,
                                server_slot: false,
                                motion: None,
                                tree,
                            };
                            if let Some(map) = &mut self.collision
                                && let Some(position) = entity.map_prop_position()
                            {
                                map.displace_prop(object_id, position);
                            }
                            self.entities.insert(object_id, entity);
                            player.removed_clones.remove(&object_id);
                            player.owned.insert(object_id);
                            if entity_type == PLAYER_TYPE {
                                player.entity_id = Some(object_id);
                                player.fog_camera = None;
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
                    event_log!(
                        "process sync packet for entity {object_id} of length {}",
                        payload.len()
                    );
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
                    let (status, revision) = if !player.culled_owned.contains(&object_id)
                        && let Some(entity) = self.entities.get_mut(&object_id)
                        && entity.uniqifier == uniqifier
                        && (late
                            || (entity.owner == net_id
                                && entity.accepts_owner_frame(frame, is_stale)
                                && (entity.server_slot || owns_id(object_id))))
                    {
                        let status = if payload.is_empty() {
                            "empty sync"
                        } else if let Some(mut changed) = entity.tree.apply(UPDATE, &payload) {
                            if !late && changed != 0 && is_vehicle(entity.entity_type) {
                                entity.previous_owner = None;
                            }
                            entity.timestamp = packet_timestamp.unwrap_or(entity.timestamp);
                            entity.revision += 1;
                            if self.settings.fog_of_war
                                && (entity.entity_type == PLAYER_TYPE
                                    || is_vehicle(entity.entity_type))
                                && let Some(position) = entity.position_3d()
                            {
                                let driving = entity.entity_type != PLAYER_TYPE;
                                entity
                                    .motion
                                    .get_or_insert_with(|| Motion::new(position, now, driving))
                                    .track(position, now, player.latency);
                            }
                            if let Some(nodes) = &mut entity.node_revisions {
                                while changed != 0 {
                                    nodes[changed.trailing_zeros() as usize] = entity.revision;
                                    changed &= changed - 1;
                                }
                            }
                            if let Some(world) = &self.script_world {
                                displaced = world.update_entity(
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
                                entity.owner_frame = frame.map(OwnerFrame::Received);
                                entity.awaiting_owner = false;
                            }
                        }
                        (status, entity.revision)
                    } else if is_stale {
                        ("stale sync", 0)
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
                    if !self.players.get(&net_id)?.culled_owned.contains(&object_id)
                        && self.entities.get(&object_id).is_some_and(|entity| {
                            entity.accepts_owner_frame(frame, is_stale)
                                && (entity.server_slot || owns_id(object_id))
                                && !(entity.server_slot && self.settings.protect_server_entities)
                                && entity.owner == net_id
                                && entity.uniqifier == uniqifier
                        })
                    {
                        self.remove_entity(object_id, frame);
                    } else if let Some(frame) = frame
                        && !self.entities.contains_key(&object_id)
                        && owns_id(object_id)
                    {
                        let removed = &mut self.players.get_mut(&net_id)?.removed_clones;
                        if removed
                            .get(&object_id)
                            .is_none_or(|&(previous, _)| is_newer(frame, previous))
                        {
                            removed.insert(object_id, (frame, uniqifier));
                        }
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
                        && let Some(entity) = self.entities.get(&object_id)
                        && entity.owner == net_id
                        && entity.accepts_owner_frame(frame, is_stale)
                        && (entity.server_slot || owns_id(object_id))
                    {
                        transfers.extend(self.transfer_entity(net_id, client_id, object_id));
                    }
                }
                ClientClone::Frame(value) => self.players.get_mut(&net_id)?.ack_frame = Some(value),
            }
            if let Some(displaced) = displaced
                && let Some(ped) = self.entities.get_mut(&displaced.object_id)
            {
                ped.detach_vehicle(displaced.vehicle);
            }
        }
        Some(CloneAckBatch {
            frame: self.players.get(&net_id)?.ack_frame,
            acks,
            transfers,
        })
    }
}

#[cfg(test)]
#[path = "mixed_frames.rs"]
mod mixed_frames;
