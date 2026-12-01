use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use crate::hash::rage_hash;

use super::codec::{self, Ack, ClientClone, ClientPacket, ServerClone};

mod schemas;
use schemas::{AUTOMOBILE_TREE, BIKE_TREE, PED_TREE};

const PLAYER_TYPE: u8 = 11;
const MAX_OBJECT_ID: u16 = 8191;
const CREATE: u8 = 1;
const UPDATE: u8 = 2;
const NODE_COUNT: usize = 32;
const MAX_TREE_BITS: usize = 4000 * 8;
const RETRY_FRAMES: u64 = 10;
const MAX_PLAYERS: usize = 2;
const REMOVAL_RETRY_FRAMES: u64 = 20;
const MAX_OWNED_ENTITIES: usize = 256;
const MAX_PENDING_REMOVALS: usize = MAX_OWNED_ENTITIES * MAX_PLAYERS;
const MAX_FRAME_PAYLOAD: usize = 12_000;

#[derive(Default)]
pub(super) struct Replication {
    players: BTreeMap<u16, Player>,
    entities: BTreeMap<u16, Entity>,
    trace_enabled: bool,
}

#[derive(Default)]
struct Player {
    timestamp: u32,
    client_frame: Option<u32>,
    server_frame: u64,
    entity_id: Option<u16>,
    owned: BTreeSet<u16>,
    visible: BTreeMap<u16, Visibility>,
    pending_removals: BTreeMap<(u16, u16), u64>,
    traced: BTreeSet<(u8, &'static str)>,
}

struct Entity {
    owner: u16,
    entity_type: u8,
    uniqifier: u16,
    token: u32,
    timestamp: u32,
    revision: u64,
    awaiting_owner: bool,
    tree: SyncTree,
}

#[derive(Default)]
struct Visibility {
    uniqifier: u16,
    sent_frame: u64,
    sent_revision: u64,
    create_frame: Option<u64>,
}

pub(super) struct CloneAckBatch {
    pub(super) frame: Option<u32>,
    pub(super) acks: Vec<Ack>,
    pub(super) transfers: Vec<(u16, u16)>,
}

impl Replication {
    pub(super) fn can_request_control(&self, sender: u16, owner: u16, id: u16) -> bool {
        self.entities.get(&id).is_some_and(|entity| {
            entity.owner == owner
                && matches!(entity.entity_type, 0 | 1)
                && self.players.get(&sender).is_some_and(|player| {
                    player
                        .visible
                        .get(&id)
                        .is_some_and(|visibility| visibility.create_frame.is_some())
                })
        })
    }

    pub(super) fn player_positions(&self) -> impl Iterator<Item = (u16, [f32; 2])> + '_ {
        self.players.iter().filter_map(|(&id, player)| {
            let entity = self.entities.get(&player.entity_id?)?;
            Some((id, entity.tree.player_position()?))
        })
    }

    pub(super) fn set_trace(&mut self, enabled: bool) {
        self.trace_enabled = enabled;
    }
    pub(super) fn add_peer(&mut self, net_id: u16) {
        if self.players.len() < MAX_PLAYERS {
            self.players.entry(net_id).or_default();
        }
    }

    pub(super) fn remove_peer(&mut self, net_id: u16) {
        if let Some(player) = self.players.remove(&net_id) {
            for object_id in player.owned {
                self.remove_entity(object_id);
            }
        }
    }

    pub(super) fn handle(
        &mut self,
        net_id: u16,
        packet: ClientPacket,
        owns_id: impl Fn(u16) -> bool,
    ) -> Option<CloneAckBatch> {
        match packet {
            ClientPacket::Clones(records) => self.handle_clones(net_id, records, owns_id),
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
                            {
                                known.create_frame.get_or_insert(known.sent_frame);
                            }
                        }
                        Ack::Remove {
                            object_id,
                            uniqifier,
                        } => {
                            player.pending_removals.remove(&(object_id, uniqifier));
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
                    let result =
                        if !((1..=MAX_OBJECT_ID).contains(&object_id) && owns_id(object_id)) {
                            Err("ungranted ID")
                        } else if !can_create {
                            Err("pending removals full")
                        } else if (entity_type == PLAYER_TYPE && player.entity_id.is_some())
                            || self.entities.contains_key(&object_id)
                        {
                            Err("duplicate")
                        } else if player.owned.len() == MAX_OWNED_ENTITIES {
                            Err("entity limit")
                        } else if let Some(schema) = entity_schema(entity_type) {
                            SyncTree::new(schema, &payload).ok_or("invalid tree")
                        } else {
                            Err("unsupported type")
                        };
                    let status = match result {
                        Ok(tree) => {
                            self.entities.insert(
                                object_id,
                                Entity {
                                    owner: net_id,
                                    entity_type,
                                    uniqifier,
                                    token: creation_token,
                                    timestamp: player.timestamp,
                                    revision: 1,
                                    awaiting_owner: false,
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
                    let player = self.players.get_mut(&net_id)?;
                    let (status, revision) = if is_stale {
                        ("stale sync", 0)
                    } else if let Some(entity) = self.entities.get_mut(&object_id)
                        && owns_id(object_id)
                        && entity.owner == net_id
                        && entity.uniqifier == uniqifier
                    {
                        entity.awaiting_owner = false;
                        let status = if payload.is_empty() {
                            "empty sync"
                        } else if entity.tree.apply(UPDATE, &payload).is_some() {
                            entity.timestamp = player.timestamp;
                            entity.revision += 1;
                            "accepted sync"
                        } else {
                            "invalid sync tree"
                        };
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
                        && owns_id(object_id)
                        && self.entities.get(&object_id).is_some_and(|entity| {
                            entity.owner == net_id && entity.uniqifier == uniqifier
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
                        && owns_id(object_id)
                        && self.transfer_vehicle(net_id, client_id, object_id)
                    {
                        transfers.push((object_id, client_id));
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

    fn transfer_vehicle(&mut self, owner: u16, target: u16, id: u16) -> bool {
        if target == owner || !self.can_request_control(target, owner, id) {
            return false;
        }
        let Some(next) = self.players.get_mut(&target) else {
            return false;
        };
        if next.owned.len() >= MAX_OWNED_ENTITIES {
            return false;
        }
        let entity = self.entities.get_mut(&id).unwrap();
        let known = next.visible.get_mut(&id).unwrap();
        known.sent_frame = 0;
        next.owned.insert(id);
        let previous = self.players.get_mut(&owner).unwrap();
        previous.owned.remove(&id);
        previous.visible.insert(
            id,
            Visibility {
                uniqifier: entity.uniqifier,
                create_frame: Some(previous.server_frame),
                ..Visibility::default()
            },
        );
        entity.owner = target;
        entity.awaiting_owner = true;
        entity.revision += 1;
        if self.trace_enabled {
            eprintln!("OneSync vehicle transferred: object={id} previous={owner} owner={target}");
        }
        true
    }

    fn remove_entity(&mut self, object_id: u16) {
        let Some(entity) = self.entities.remove(&object_id) else {
            return;
        };
        if let Some(owner) = self.players.get_mut(&entity.owner) {
            owner.owned.remove(&object_id);
            if owner.entity_id == Some(object_id) {
                owner.entity_id = None;
            }
        }
        for player in self.players.values_mut() {
            if player.visible.remove(&object_id).is_some() {
                player.pending_removals.insert(
                    (object_id, entity.uniqifier),
                    player.server_frame + REMOVAL_RETRY_FRAMES,
                );
            }
        }
    }

    pub(super) fn frame(&mut self, net_id: u16, now_millis: u64) -> Option<Vec<u8>> {
        let player = self.players.get_mut(&net_id)?;
        let frame = player.server_frame + 1;
        let mut records = vec![ServerClone::Timestamp(now_millis)];
        player
            .pending_removals
            .retain(|_, expires| *expires >= frame);
        for &(object_id, uniqifier) in player.pending_removals.keys() {
            records.push(ServerClone::Remove {
                object_id,
                uniqifier,
                still_alive: false,
            });
        }
        let mut candidates = Vec::new();
        for (&object_id, entity) in &self.entities {
            if player.entity_id.is_none()
                || (entity.owner == net_id && !entity.awaiting_owner)
                || player
                    .pending_removals
                    .keys()
                    .any(|&(id, _)| id == object_id)
            {
                continue;
            }
            let (last_frame, creating) = if let Some(known) = player.visible.get(&object_id) {
                let creating = known.create_frame.is_none();
                if known.sent_frame != 0
                    && frame - known.sent_frame < RETRY_FRAMES
                    && (creating || known.sent_revision == entity.revision)
                {
                    continue;
                }
                (known.sent_frame, creating)
            } else {
                (0, true)
            };
            let priority = match entity.entity_type {
                PLAYER_TYPE => 8,
                0 | 1 => 4,
                _ => 0,
            };
            candidates.push((
                last_frame.saturating_sub(priority),
                Reverse(priority),
                object_id,
                entity,
                creating,
            ));
        }
        candidates
            .sort_unstable_by_key(|&(last_frame, priority, id, _, _)| (last_frame, priority, id));
        let mut written = Vec::new();
        let mut payload_size = 0;
        for (_, _, object_id, entity, creating) in candidates.into_iter().take(16) {
            let create = creating
                .then(|| entity.tree.encode(CREATE, false))
                .flatten();
            let update = if entity.owner == net_id {
                Some(Vec::new())
            } else {
                entity
                    .tree
                    .encode(UPDATE, creating)
                    .or_else(|| (!creating && entity.awaiting_owner).then(Vec::new))
            };
            let size = create.as_ref().map_or(0, Vec::len) + update.as_ref().map_or(0, Vec::len);
            if payload_size + size > MAX_FRAME_PAYLOAD {
                break;
            }
            payload_size += size;
            written.push((object_id, entity, create, update));
        }
        for (object_id, entity, create, update) in &written {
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
                    dependent_frame: 0,
                    timestamp,
                    payload,
                });
            }
        }

        let bytes = codec::encode_clones(frame, &records, false)?;
        player.server_frame = frame;
        for (object_id, entity, create, _) in written {
            let known = player
                .visible
                .entry(object_id)
                .or_insert_with(|| Visibility {
                    uniqifier: entity.uniqifier,
                    ..Visibility::default()
                });
            if create.is_some() {
                known.create_frame = Some(frame);
            }
            known.sent_frame = frame;
            known.sent_revision = entity.revision;
        }
        Some(bytes)
    }

    pub(super) fn handle_nak(&mut self, net_id: u16, raw: &[u8]) -> bool {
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
            if lost_create {
                known.create_frame = None;
                known.sent_frame = 0;
            } else if nak.ignore.contains(&object_id)
                || nak
                    .missing
                    .is_some_and(|(first, last)| (first..=last).contains(&known.sent_frame))
            {
                known.sent_frame = 0;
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
        (ignore, rest) = read_nak_ids(rest, 10)?;
    }
    let mut recreate = Vec::new();
    if flags & 4 != 0 {
        (recreate, rest) = read_nak_ids(rest, 2)?;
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

fn read_nak_ids(raw: &[u8], width: usize) -> Option<(Vec<u16>, &[u8])> {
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
}

#[derive(Clone)]
struct NodeData {
    bits: Vec<u8>,
    len: usize,
}

impl SyncTree {
    fn player_position(&self) -> Option<[f32; 2]> {
        let mut sector = Bits::new(&self.nodes[28].as_ref()?.bits);
        let mut offset = Bits::new(&self.nodes[29].as_ref()?.bits);
        if offset.read(1)? != 0 {
            offset.read(2)?;
            if offset.read(1)? != 0 {
                offset.read(51)?;
            }
        }
        let axis = |sector: usize, offset: usize| {
            (sector as f32 - 512.0) * 54.0 + offset as f32 * (54.0 / 4095.0)
        };
        Some([
            axis(sector.read(10)?, offset.read(12)?),
            axis(sector.read(10)?, offset.read(12)?),
        ])
    }

    fn new(schema: &'static Node, payload: &[u8]) -> Option<Self> {
        let mut tree = Self {
            schema,
            nodes: [const { None }; NODE_COUNT],
        };
        tree.apply(CREATE, payload)?;
        tree.nodes[0].as_ref().filter(|data| data.len != 0)?;
        Some(tree)
    }

    fn apply(&mut self, mode: u8, payload: &[u8]) -> Option<()> {
        if payload.is_empty() {
            return Some(());
        }
        let mut reader = Bits::new(payload);
        let additional = mode == UPDATE && reader.read(1)? != 0;
        let mut next = self.nodes.clone();
        self.schema
            .parse(&mut reader, mode, additional, &mut next)?;
        if next.iter().flatten().map(|node| node.len).sum::<usize>() > MAX_TREE_BITS {
            return None;
        }
        self.nodes = next;
        Some(())
    }

    fn encode(&self, mode: u8, first: bool) -> Option<Vec<u8>> {
        let mut writer = BitOutput::default();
        if mode == UPDATE {
            writer.write(1, 1);
        }
        let wrote = self.schema.emit(&mut writer, mode, first, &self.nodes);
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
        0 => Some(&AUTOMOBILE_TREE),
        1 => Some(&BIKE_TREE),
        6 => Some(&PED_TREE),
        PLAYER_TYPE => Some(&PLAYER_TREE),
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
        nodes: &mut [Option<NodeData>],
    ) -> Option<()> {
        if self.modes & mode == 0 || (self.additional && !additional) {
            return Some(());
        }
        if self.gate & mode != 0 && reader.read(1)? == 0 {
            return Some(());
        }
        match self.kind {
            NodeKind::Group(children) => {
                for child in children {
                    child.parse(reader, mode, additional, nodes)?;
                }
            }
            NodeKind::Data(index) => {
                let len = reader.read(13)?;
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
        Some(())
    }

    fn emit(
        &self,
        output: &mut BitOutput,
        mode: u8,
        first: bool,
        nodes: &[Option<NodeData>],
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
                    wrote |= child.emit(output, mode, first, nodes);
                }
                wrote
            }
            NodeKind::Data(index) => {
                let data = nodes[index].as_ref().filter(|_| !first || self.additional);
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
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() * 8 - self.offset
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
    use lz4_flex::block::decompress;

    use super::*;
    use crate::server::onesync::codec::BitReader;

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
        let mut tree = SyncTree::new(&PLAYER_TREE, &client_create()).unwrap();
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

        let waiting = frame_records(&sync.frame(20, 51).unwrap());
        let mut reader = BitReader::new(&waiting);
        assert_eq!(reader.read(3), Some(5));
        assert_eq!(reader.read(64), Some(51_u64 << 32));
        assert_eq!(reader.read(3), Some(7));
        assert!(sync.players[&20].visible.is_empty());
        sync.handle(20, ClientPacket::Clones(vec![create(25)]), |_| true);

        let other = frame_records(&sync.frame(20, 52).unwrap());
        let mut reader = BitReader::new(&other);
        assert_eq!(reader.read(3), Some(5));
        assert_eq!(reader.read(64), Some(52_u64 << 32));
        assert_eq!(reader.read(3), Some(1));
        assert_eq!(reader.read(13), Some(24));
        assert_eq!(reader.read(16), Some(10));

        sync.remove_peer(10);
        assert!(!sync.entities.contains_key(&24));
        let remove = frame_records(&sync.frame(20, 53).unwrap());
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

    #[test]
    fn batches_vehicle_and_ped_clones_and_removes_them_with_the_owner() {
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
        sync.remove_peer(10);
        assert_eq!(sync.entities.keys().copied().collect::<Vec<_>>(), [27]);
        assert_eq!(sync.players[&20].pending_removals.len(), 3);
    }

    #[test]
    fn transfers_only_visible_vehicles_from_their_current_owner() {
        let mut sync = Replication::default();
        sync.add_peer(10);
        sync.add_peer(20);
        sync.handle(
            10,
            ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
            |_| true,
        );
        sync.handle(20, ClientPacket::Clones(vec![create(27)]), |_| true);
        assert!(!sync.can_request_control(20, 10, 25));
        sync.frame(20, 42).unwrap();
        assert!(sync.can_request_control(20, 10, 25));
        assert!(!sync.can_request_control(20, 10, 24));

        assert!(!sync.transfer_vehicle(20, 10, 25));
        let transfer = ClientClone::Takeover {
            object_id: 25,
            client_id: 20,
        };
        let batch = sync
            .handle(10, ClientPacket::Clones(vec![transfer]), |_| true)
            .unwrap();
        assert_eq!(batch.transfers, [(25, 20)]);
        assert_eq!(sync.entities[&25].owner, 20);
        assert!(sync.entities[&25].awaiting_owner);
        sync.remove_peer(10);
        assert!(sync.entities.contains_key(&25));
        let frame = frame_records(&sync.frame(20, 43).unwrap());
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
}
