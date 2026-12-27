use super::{
    super::{
        rdr3::{HERD_TYPE, LOCAL_SLOT, ORIGIN, PROP_SET_TYPE, WORLD_PROJECTILE_TYPE, is_animal},
        world::{BoatCondition, Coordinates, EntityData, Mount, VehicleSeat, is_vehicle},
    },
    BOAT_TYPE, BOTH, BitOutput, Bits, CREATE, Node, NodeData, OBJECT_TYPE, PLAYER_TYPE, SyncTree,
    UPDATE,
    codec::WireFormat,
    field, group, player_sync, script_group,
};

pub(super) const NODE_COUNT: usize = 64;
pub(super) const PLAYER_SLOTS: u128 = 0x7fff_ffff & !(1 << LOCAL_SLOT);

const ID_WIDTH: usize = 13;

pub(super) const CREATION: usize = 0;
pub(super) const SECTOR: usize = 1;
pub(super) const OFFSET: usize = 2;
pub(super) const ORIENTATION: usize = 3;
const VELOCITY: usize = 4;
const ANGULAR_VELOCITY: usize = 5;
const SCRIPT_INFO: usize = 6;
const PHYSICAL_STATE: usize = 7;
const STEERING: usize = 8;
pub(super) const PED_VEHICLE: usize = 9;
pub(super) const PLAYER_APPEARANCE: usize = 10;
pub(super) const CAMERA: usize = 11;
const VEHICLE_SUBTYPE_STATE: usize = 12;

const fn any(index: usize) -> Node {
    field(BOTH, BOTH, false, index)
}

const fn scripted(index: usize) -> Node {
    field(BOTH, BOTH, true, index)
}

const fn live(index: usize) -> Node {
    field(UPDATE, UPDATE, false, index)
}

const fn created(index: usize) -> Node {
    field(CREATE, 0, false, index)
}

const fn branch(children: &'static [Node]) -> Node {
    group(BOTH, BOTH, children)
}

const fn root(children: &'static [Node]) -> Node {
    group(BOTH, 0, children)
}

const fn updated(children: &'static [Node]) -> Node {
    group(BOTH, UPDATE, children)
}

const PED_STATE: Node = branch(&[
    any(12),
    any(13),
    any(PHYSICAL_STATE),
    any(14),
    any(15),
    any(16),
    any(17),
    any(18),
    any(19),
    any(20),
    any(21),
]);

const PED_ACTIONS: Node = branch(&[any(29), any(30), any(31)]);
const PED_REACTIONS: Node = branch(&[any(32), any(33)]);
const PED_MOTION: Node = branch(&[any(58), any(59), any(60), any(61), any(62), any(63)]);

const PED_MOVEMENT: Node = branch(&[
    any(56),
    any(ORIENTATION),
    any(VELOCITY),
    any(57),
    PED_MOTION,
    any(SECTOR),
    any(OFFSET),
    any(54),
    any(55),
]);

const PED_TREE: Node = root(&[
    created(CREATION),
    updated(&[
        branch(&[
            PED_STATE,
            script_group(
                BOTH,
                BOTH,
                &[
                    scripted(22),
                    scripted(23),
                    scripted(24),
                    scripted(25),
                    scripted(SCRIPT_INFO),
                ],
            ),
        ]),
        scripted(28),
        PED_ACTIONS,
        PED_REACTIONS,
        any(34),
        any(35),
        live(36),
        any(37),
        any(38),
        any(39),
        any(40),
        any(41),
        any(PED_VEHICLE),
        any(42),
        any(43),
        scripted(44),
    ]),
    PED_MOVEMENT,
    created(45),
]);

const ANIMAL_TREE: Node = root(&[
    created(CREATION),
    updated(&[
        branch(&[
            PED_STATE,
            branch(&[
                scripted(22),
                scripted(23),
                scripted(24),
                scripted(25),
                scripted(SCRIPT_INFO),
                any(26),
                scripted(27),
            ]),
        ]),
        scripted(28),
        PED_ACTIONS,
        PED_REACTIONS,
        any(34),
        any(35),
        live(36),
        any(37),
        any(38),
        any(39),
        any(40),
    ]),
    PED_MOVEMENT,
]);

const PLAYER_TREE: Node = root(&[
    created(CREATION),
    updated(&[
        branch(&[
            PED_STATE,
            branch(&[scripted(22), any(23), any(24), any(25)]),
        ]),
        scripted(28),
        PED_ACTIONS,
        PED_REACTIONS,
        any(34),
        any(35),
        live(36),
        any(37),
        any(PLAYER_APPEARANCE),
        any(38),
        live(39),
        any(40),
        any(41),
        any(42),
        any(43),
        any(44),
        any(PED_VEHICLE),
        any(45),
        any(46),
        any(47),
        any(48),
        any(49),
        any(50),
        any(51),
        any(52),
        any(53),
        scripted(54),
        any(55),
    ]),
    updated(&[
        any(56),
        any(ORIENTATION),
        any(VELOCITY),
        any(57),
        PED_MOTION,
        any(SECTOR),
        any(OFFSET),
        live(CAMERA),
        live(26),
        live(27),
    ]),
]);

macro_rules! vehicle_tree {
    (creation: [$($creation:expr),*], state: [$($state:expr),*],
        health: $health_group:ident [$($health:expr),*],
        controls: [$($controls:expr),*], movement: [$($movement:expr),*]) => {
        root(&[
            group(CREATE, 0, &[created(CREATION), $($creation),*]),
            $health_group(&[
                branch(&[
                    branch(&[any(15), any(16), any(PHYSICAL_STATE), any(17), $($state),*]),
                    script_group(
                        BOTH,
                        BOTH,
                        &[scripted(18), scripted(19), scripted(20), scripted(SCRIPT_INFO)],
                    ),
                ]),
                any(21),
                any(22),
                any(23),
                any(24),
                any(25),
                any(26),
                any(27),
                any(28),
                $($health),*
            ]),
            updated(&[
                any(SECTOR),
                any(OFFSET),
                any(ORIENTATION),
                any(VELOCITY),
                any(ANGULAR_VELOCITY),
                updated(&[live(STEERING), any(29), any(30), $($controls),*]),
                $($movement),*
            ]),
        ])
    };
}

const AUTOMOBILE_TREE: Node = vehicle_tree!(
    creation: [created(31)], state: [], health: branch [], controls: [], movement: []
);
const SUBTYPE_TREE: Node = vehicle_tree!(
    creation: [], state: [any(VEHICLE_SUBTYPE_STATE)], health: branch [], controls: [],
    movement: []
);
const HELICOPTER_TREE: Node = vehicle_tree!(
    creation: [created(31)], state: [], health: updated [live(32)], controls: [live(33)],
    movement: []
);
const PLANE_TREE: Node = vehicle_tree!(
    creation: [], state: [], health: branch [any(32)], controls: [live(33)], movement: []
);
const SUBMARINE_TREE: Node = vehicle_tree!(
    creation: [], state: [any(VEHICLE_SUBTYPE_STATE)], health: branch [], controls: [live(33)],
    movement: []
);
const TRAIN_TREE: Node = vehicle_tree!(
    creation: [], state: [any(VEHICLE_SUBTYPE_STATE), any(13), any(14)], health: branch [],
    controls: [], movement: []
);
const DRAFT_VEHICLE_TREE: Node = vehicle_tree!(
    creation: [created(31), created(34)], state: [],
    health: updated [any(32), any(35), live(36)], controls: [], movement: [any(33)]
);

const ENTITY_MOVEMENT: Node = branch(&[
    any(SECTOR),
    any(OFFSET),
    any(ORIENTATION),
    any(VELOCITY),
    any(ANGULAR_VELOCITY),
]);

const DOOR_TREE: Node = root(&[
    created(CREATION),
    branch(&[any(12), any(13)]),
    branch(&[any(14)]),
]);

const OBJECT_TREE: Node = root(&[
    created(CREATION),
    branch(&[
        any(12),
        branch(&[
            branch(&[
                any(13),
                any(14),
                any(PHYSICAL_STATE),
                any(15),
                any(16),
                any(17),
                any(18),
            ]),
            script_group(
                BOTH,
                BOTH,
                &[
                    scripted(19),
                    scripted(20),
                    scripted(SCRIPT_INFO),
                    scripted(21),
                ],
            ),
        ]),
        any(22),
    ]),
    ENTITY_MOVEMENT,
]);

const PICKUP_TREE: Node = root(&[
    created(CREATION),
    branch(&[
        branch(&[any(12), any(13)]),
        script_group(
            BOTH,
            BOTH,
            &[
                scripted(SCRIPT_INFO),
                scripted(14),
                scripted(PHYSICAL_STATE),
                scripted(15),
                scripted(16),
                scripted(17),
            ],
        ),
        any(18),
    ]),
    branch(&[
        any(SECTOR),
        any(19),
        any(ORIENTATION),
        any(VELOCITY),
        any(ANGULAR_VELOCITY),
    ]),
]);

const PICKUP_PLACEMENT_TREE: Node = root(&[created(CREATION), any(12), any(13)]);
const STATS_TRACKER_TREE: Node = branch(&[any(12)]);
const PROP_SET_TREE: Node = root(&[
    created(CREATION),
    any(SCRIPT_INFO),
    any(12),
    any(13),
    any(14),
]);
const SCENE_TREE: Node = root(&[
    created(CREATION),
    any(SCRIPT_INFO),
    branch(&[any(12), any(13)]),
    group(UPDATE, UPDATE, &[live(14)]),
]);
const HERD_TREE: Node = root(&[any(SCRIPT_INFO), any(12), any(13), any(14), any(OFFSET)]);
const WORLD_STATE_TREE: Node = branch(&[any(12), any(13)]);
const WORLD_PROJECTILE_TREE: Node = root(&[
    created(CREATION),
    branch(&[any(12), any(13)]),
    branch(&[any(SECTOR)]),
]);
const INCIDENT_TREE: Node = root(&[
    created(CREATION),
    any(12),
    any(13),
    any(14),
    any(15),
    any(16),
    any(17),
    any(18),
    any(19),
    any(20),
    any(21),
    any(22),
    any(23),
    any(24),
    any(25),
    any(26),
    any(27),
    any(28),
    any(29),
    any(30),
    any(SCRIPT_INFO),
    any(31),
]);
const GUARD_ZONE_TREE: Node = root(&[
    created(CREATION),
    any(12),
    any(13),
    any(14),
    any(15),
    any(16),
    any(17),
    any(18),
    any(19),
    any(20),
    any(21),
    any(SCRIPT_INFO),
    any(22),
]);
const PED_GROUP_TREE: Node = root(&[
    created(CREATION),
    any(12),
    any(13),
    any(14),
    any(15),
    any(16),
    any(SCRIPT_INFO),
]);
const COMBAT_DIRECTOR_TREE: Node = root(&[
    any(12),
    any(13),
    any(14),
    any(15),
    any(16),
    any(SECTOR),
    any(OFFSET),
    any(17),
]);
const SHARED_TARGETING_TREE: Node = root(&[
    any(12),
    any(13),
    any(14),
    any(15),
    any(SECTOR),
    any(OFFSET),
    any(16),
]);
const PERSISTENT_TREE: Node = root(&[created(CREATION), any(12), any(13)]);

pub(super) fn schema(entity_type: u8) -> Option<&'static Node> {
    Some(match entity_type {
        0 | 12 => &AUTOMOBILE_TREE,
        1 | BOAT_TYPE => &SUBTYPE_TREE,
        3 => &DOOR_TREE,
        4 => &HELICOPTER_TREE,
        OBJECT_TYPE => &OBJECT_TREE,
        6 => &PED_TREE,
        7 => &PICKUP_TREE,
        8 => &PICKUP_PLACEMENT_TREE,
        9 => &PLANE_TREE,
        10 => &SUBMARINE_TREE,
        PLAYER_TYPE => &PLAYER_TREE,
        13 => &TRAIN_TREE,
        animal if is_animal(animal) => &ANIMAL_TREE,
        15 => &DRAFT_VEHICLE_TREE,
        16 => &STATS_TRACKER_TREE,
        PROP_SET_TYPE => &PROP_SET_TREE,
        18 | 19 => &SCENE_TREE,
        HERD_TYPE => &HERD_TREE,
        22 => &WORLD_STATE_TREE,
        WORLD_PROJECTILE_TYPE => &WORLD_PROJECTILE_TREE,
        24 => &INCIDENT_TREE,
        25 => &GUARD_ZONE_TREE,
        26 => &PED_GROUP_TREE,
        27 => &COMBAT_DIRECTOR_TREE,
        28 => &SHARED_TARGETING_TREE,
        29 => &PERSISTENT_TREE,
        _ => return None,
    })
}

fn is_ped(entity_type: u8) -> bool {
    matches!(entity_type, 6 | PLAYER_TYPE) || is_animal(entity_type)
}

fn scaled(bits: &mut Bits<'_>, width: usize, range: f32) -> Option<f32> {
    Some(bits.read(width)? as f32 * (range / ((1_u64 << width) - 1) as f32))
}

fn signed(bits: &mut Bits<'_>, width: usize, range: f32) -> Option<f32> {
    Some(bits.read_signed(width)? as f32 * (range / ((1_u64 << (width - 1)) - 1) as f32))
}

fn offset(bits: &mut Bits<'_>, width: usize) -> Option<[f32; 3]> {
    Some([
        scaled(bits, width, 54.0)?,
        scaled(bits, width, 54.0)?,
        scaled(bits, width, 69.0)?,
    ])
}

fn world_position(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    Some([
        signed(bits, 31, 27_648.0)?,
        signed(bits, 31, 27_648.0)?,
        scaled(bits, 31, 4416.0)? - 1700.0,
    ])
}

fn sector_origin(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    Some([
        (bits.read(10)? as f32 - 512.0) * 54.0,
        (bits.read(10)? as f32 - 512.0) * 54.0,
        bits.read(6)? as f32 * 69.0 - 1700.0,
    ])
}

fn add(left: [f32; 3], right: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|axis| left[axis] + right[axis])
}

fn object_model(mut bits: Bits<'_>) -> Option<u32> {
    if bits.read(1)? != 0 {
        bits.read(32)?;
    }
    let creator = bits.read(5)?;
    if bits.read(1)? != 0 {
        bits.read(32)?;
    }
    bits.read(2)?;
    if matches!(creator, 1 | 3 | 14 | 17 | 18) {
        return None;
    }
    Some(bits.read(32)? as u32)
}

fn boat_condition(mut bits: Bits<'_>) -> Option<BoatCondition> {
    let anchored = bits.read(1)? != 0;
    if anchored {
        bits.skip(6 * 19)?;
    }
    let wrecked_action = bits.read(2)? as u8;
    bits.read(7)?;
    if bits.read(1)? != 0 && bits.read(1)? == 0 {
        bits.read(16)?;
    }
    if bits.read(1)? != 0 {
        bits.read(8)?;
    }
    let wrecked = bits.read(1)? != 0 && {
        bits.read(8)?;
        bits.read(1)? != 0
    };
    Some(BoatCondition {
        anchored,
        wrecked_action,
        sink_timer_or_resistance_active: !wrecked,
    })
}

#[derive(Clone, Copy)]
struct Riding {
    vehicle: Option<(u16, bool)>,
    horse: Option<(u16, bool)>,
    seat: u8,
}

impl Riding {
    fn read(bits: &mut Bits<'_>) -> Option<Self> {
        let mut carrier = || {
            if bits.read(1)? == 0 {
                return Some(None);
            }
            let active = bits.read(1)? != 0;
            let id = bits.read(ID_WIDTH)? as u16;
            Some((id != 0).then_some((id, active)))
        };
        let vehicle = carrier()?;
        let horse = carrier()?;
        let mut riding = Self {
            vehicle,
            horse,
            seat: 0,
        };
        if riding.active() {
            riding.seat = bits.read(5)? as u8;
        }
        Some(riding)
    }

    fn active(self) -> bool {
        [self.vehicle, self.horse]
            .into_iter()
            .flatten()
            .any(|(_, active)| active)
    }

    fn write(self, output: &mut BitOutput) {
        for carrier in [self.vehicle, self.horse] {
            output.write(1, usize::from(carrier.is_some()));
            if let Some((id, active)) = carrier {
                output.write(1, usize::from(active));
                output.write(ID_WIDTH, id.into());
            }
        }
        if self.active() {
            output.write(5, self.seat.into());
        }
    }
}

pub(super) fn detach_vehicle(node: &NodeData, removed: u16) -> Option<NodeData> {
    let mut bits = node.reader();
    let mut riding = Riding::read(&mut bits)?;
    riding.vehicle.take_if(|(id, _)| *id == removed)?;
    let mut output = BitOutput::default();
    riding.write(&mut output);
    let remaining = bits.remaining();
    output.copy_from(&mut bits, remaining)?;
    Some(NodeData {
        bits: output.bytes,
        len: output.offset,
    })
}

impl SyncTree {
    fn rdr3_node(&self, index: usize) -> Option<Bits<'_>> {
        self.nodes[index].as_ref().map(NodeData::reader)
    }

    pub(super) fn rdr3_vehicle(&self) -> Option<u16> {
        let riding = Riding::read(&mut self.rdr3_node(PED_VEHICLE)?)?;
        riding
            .vehicle
            .filter(|(_, active)| *active)
            .map(|(id, _)| id)
    }

    pub(super) fn parent_offset(&self) -> Option<(u16, [f32; 3])> {
        if self.format != WireFormat::Rdr3 {
            return None;
        }
        let mut bits = self.rdr3_node(CREATION)?;
        let position = prop_set_position(&mut bits)?;
        bits.skip(4 + 31 + 31 + 3 + 1)?;
        if bits.read(1)? == 0 {
            return None;
        }
        Some((bits.read(ID_WIDTH)? as u16, position))
    }

    pub(super) fn rdr3_position(&self, entity_type: u8) -> Option<[f32; 3]> {
        match entity_type {
            3 => return world_position(&mut self.rdr3_node(CREATION)?),
            PROP_SET_TYPE => return prop_set_position(&mut self.rdr3_node(CREATION)?),
            WORLD_PROJECTILE_TYPE => return projectile_position(self.rdr3_node(SECTOR)?),
            HERD_TYPE => {
                return Some(add(ORIGIN, herd_offset(self.rdr3_node(OFFSET)?)?));
            }
            8 | 16 | 18 | 19 | 22 | 24..=26 | 29 => return Some(ORIGIN),
            _ => {}
        }
        let sector = self
            .rdr3_node(SECTOR)
            .and_then(|mut bits| sector_origin(&mut bits));
        let offset = self.rdr3_node(OFFSET).and_then(|mut bits| {
            let precise = entity_type == OBJECT_TYPE && bits.read(1)? != 0;
            offset(&mut bits, if precise { 20 } else { 12 })
        });
        if sector.is_none() && offset.is_none() {
            return None;
        }
        Some(add(sector.unwrap_or(ORIGIN), offset.unwrap_or_default()))
    }

    fn rdr3_model(&self, entity_type: u8) -> Option<(u32, u8)> {
        if entity_type == PLAYER_TYPE {
            return Some((self.rdr3_node(PLAYER_APPEARANCE)?.read(32)? as u32, 0));
        }
        let mut creation = self.rdr3_node(CREATION)?;
        if is_vehicle(entity_type) {
            let model = creation.read(32)? as u32;
            Some((model, creation.read(4)? as u8))
        } else if is_ped(entity_type) {
            let population = creation.read(4)? as u8;
            Some((creation.read(32)? as u32, population))
        } else if entity_type == OBJECT_TYPE {
            Some((object_model(creation)?, 0))
        } else {
            None
        }
    }

    fn update_rdr3_state(&mut self, entity_type: u8) {
        self.flags.uses_collision = true;
        if let Some(visible) = self.rdr3_node(PHYSICAL_STATE).and_then(|mut bits| {
            bits.read(3)?;
            bits.read(1)
        }) {
            self.flags.visible = visible != 0;
        }
        if let Some(hash) = self.rdr3_node(SCRIPT_INFO).and_then(|mut bits| {
            if bits.read(1)? == 0 {
                return Some(0);
            }
            bits.read(32)
        }) {
            self.flags.script_hash = Some(hash as u32);
        }
        if let Some(steering) = self
            .rdr3_node(STEERING)
            .and_then(|mut bits| signed(&mut bits, 10, 1.0))
        {
            self.flags.steering_angle = steering.to_degrees();
        }
        if entity_type == BOAT_TYPE
            && let Some(condition) = self
                .rdr3_node(VEHICLE_SUBTYPE_STATE)
                .and_then(boat_condition)
        {
            self.flags.boat = condition;
        }
        if entity_type == PLAYER_TYPE
            && let Some(camera) = self.rdr3_node(CAMERA).and_then(player_sync::camera)
        {
            self.player_sync.camera = camera;
        }
    }

    pub(super) fn rdr3_entity_data(&mut self, entity_type: u8) -> EntityData {
        self.update_rdr3_state(entity_type);
        let (model, population) = self.rdr3_model(entity_type).unwrap_or_default();
        let position = self.rdr3_position(entity_type);
        let (rotation, desired_heading) = if is_ped(entity_type) {
            self.ped_rotation(ORIENTATION).unwrap_or_default()
        } else {
            let rotation = self
                .rdr3_node(ORIENTATION)
                .and_then(|mut bits| bits.velocity(9, 1.0 / 64.0))
                .unwrap_or_default();
            (rotation.map(f32::to_degrees), 0.0)
        };
        let velocity = self
            .rdr3_node(VELOCITY)
            .and_then(|mut bits| bits.velocity(12, 0.0625))
            .unwrap_or_default();
        let angular_velocity = self
            .rdr3_node(ANGULAR_VELOCITY)
            .and_then(|mut bits| {
                if is_vehicle(entity_type) && bits.read(1)? != 0 {
                    return Some([0.0; 3]);
                }
                bits.velocity(10, 0.03125)
            })
            .unwrap_or_default();
        let riding = matches!(entity_type, 6 | PLAYER_TYPE)
            .then(|| Riding::read(&mut self.rdr3_node(PED_VEHICLE)?))
            .flatten();
        let seat = riding.and_then(|riding| {
            let (vehicle, active) = riding.vehicle?;
            active.then_some(VehicleSeat {
                vehicle,
                index: riding.seat,
            })
        });
        let mount = riding.and_then(|riding| {
            let (horse, active) = riding.horse?;
            active.then_some(Mount {
                horse,
                seat: riding.seat,
            })
        });
        if entity_type == PLAYER_TYPE {
            self.player_sync.position = position.unwrap_or(ORIGIN);
            self.player_sync.vehicle = seat.map(|seat| seat.vehicle);
        }
        EntityData {
            coordinates: Coordinates {
                has_position: position.is_some(),
                position: position.unwrap_or(ORIGIN),
                parent: (entity_type == PROP_SET_TYPE)
                    .then(|| self.parent_offset())
                    .flatten()
                    .map(|(parent, _)| parent),
                seat,
            },
            exiting_vehicle: riding
                .and_then(|riding| riding.vehicle)
                .and_then(|(vehicle, active)| (!active).then_some(vehicle)),
            mount,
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
            ..EntityData::default()
        }
    }
}

fn prop_set_position(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    bits.read(32)?;
    if bits.read(1)? != 0 {
        bits.read(16)?;
    }
    if bits.read(1)? != 0 {
        return Some([0.0; 3]);
    }
    world_position(bits)
}

fn projectile_position(mut bits: Bits<'_>) -> Option<[f32; 3]> {
    if bits.read(1)? == 0 {
        let origin = sector_origin(&mut bits)?;
        return Some(add(origin, offset(&mut bits, 20)?));
    }
    bits.read(1)?;
    let offset = [
        scaled(&mut bits, 16, 17.0)?,
        scaled(&mut bits, 16, 17.0)?,
        scaled(&mut bits, 10, 8.0)?,
    ];
    Some(add(ORIGIN, offset))
}

fn herd_offset(mut bits: Bits<'_>) -> Option<[f32; 3]> {
    bits.read(19)?;
    if bits.read(1)? == 0 {
        return Some([0.0; 3]);
    }
    bits.read(3)?;
    Some([
        scaled(&mut bits, 6, 5.0)?,
        scaled(&mut bits, 10, 300.0)?,
        scaled(&mut bits, 6, 20.0)?,
    ])
}
