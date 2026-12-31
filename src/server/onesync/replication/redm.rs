use std::sync::LazyLock;

use super::{
    super::world::{BoatCondition, REDM_TYPES, redm_type},
    BOTH, Bits, CREATE, Coordinates, EntityData, Node, NodeData, NodeKind, OBJECT_TYPE,
    PLAYER_TYPE, PlayerCamera, SyncTree, UPDATE, VehicleSeat, is_ped, is_vehicle, player_sync,
};

const ID_BITS: usize = 13;
const RADIANS: f32 = 180.0 / std::f32::consts::PI;
const WORLD_CENTER: usize = 512;
pub(super) const NO_POSITION: [f32; 3] = [0.0, 0.0, -1700.0];
const PLACED_OBJECTS: u32 = 409_602 | 1 << 3;

pub(super) struct Tree {
    root: &'static Node,
    names: Vec<&'static str>,
}

static TREES: LazyLock<Vec<Option<Tree>>> = LazyLock::new(|| {
    let mut lines = include_str!("redm_trees.txt").lines().peekable();
    let mut trees: Vec<_> = (0..=REDM_TYPES).map(|_| None).collect();
    while let Some(title) = lines.next() {
        let (number, _) = title.split_once(' ').expect("numbered RedM tree");
        let mut names = Vec::new();
        let root = &*Box::leak(Box::new(read_node(&mut lines, 1, &mut names)));
        let number: u8 = number.parse().expect("RedM type number");
        let index = usize::from(redm_type(number).expect("known RedM type"));
        trees[index] = Some(Tree { root, names });
    }
    trees
});

fn read_node(
    lines: &mut std::iter::Peekable<std::str::Lines<'static>>,
    depth: usize,
    names: &mut Vec<&'static str>,
) -> Node {
    let mode = |word| match word {
        "both" => BOTH,
        "create" => CREATE,
        "update" => UPDATE,
        _ => 0,
    };
    let mut words = lines.next().expect("RedM tree node").split_whitespace();
    let modes = mode(words.next().expect("RedM node modes"));
    let gate = mode(words.next().expect("RedM node gate"));
    let word = words.next().expect("RedM node name");
    let additional = word == "script";
    let name = if additional {
        words.next().expect("RedM node name")
    } else {
        word
    };
    let kind = if name == "group" {
        let mut children = Vec::new();
        while lines
            .peek()
            .is_some_and(|line| line.len() - line.trim_start().len() > depth)
        {
            children.push(read_node(lines, depth + 1, names));
        }
        NodeKind::Group(Vec::leak(children))
    } else {
        names.push(name);
        NodeKind::Data(names.len() - 1)
    };
    Node {
        modes,
        gate,
        additional,
        kind,
    }
}

pub(super) fn tree(entity_type: u8) -> Option<&'static Tree> {
    TREES.get(usize::from(entity_type))?.as_ref()
}

pub(super) enum Place {
    Known([f32; 3]),
    Attached(u16, [f32; 3]),
    Missing,
}

impl Tree {
    pub(super) fn root(&self) -> &'static Node {
        self.root
    }

    pub(super) fn node_count(&self) -> usize {
        self.names.len()
    }

    pub(super) fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|&known| known == name)
    }
}

fn unsigned(bits: &mut Bits<'_>, width: usize, range: f32) -> Option<f32> {
    Some(bits.read(width)? as f32 * (range / ((1_u64 << width) - 1) as f32))
}

fn signed(bits: &mut Bits<'_>, width: usize, range: f32) -> Option<f32> {
    let maximum = ((1_u64 << (width - 1)) - 1) as f32;
    Some(bits.read_signed(width)? as f32 * (range / maximum))
}

fn map_position(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    Some([
        signed(bits, 31, 27_648.0)?,
        signed(bits, 31, 27_648.0)?,
        unsigned(bits, 31, 4416.0)? - 1700.0,
    ])
}

fn offset(bits: &mut Bits<'_>, width: usize) -> Option<[f32; 3]> {
    Some([
        unsigned(bits, width, 54.0)?,
        unsigned(bits, width, 54.0)?,
        unsigned(bits, width, 69.0)?,
    ])
}

fn in_sector([x, y, z]: [usize; 3], [dx, dy, dz]: [f32; 3]) -> [f32; 3] {
    [
        (x as f32 - 512.0) * 54.0 + dx,
        (y as f32 - 512.0) * 54.0 + dy,
        z as f32 * 69.0 + dz - 1700.0,
    ]
}

fn sector(bits: &mut Bits<'_>) -> Option<[usize; 3]> {
    Some([bits.read(10)?, bits.read(10)?, bits.read(6)?])
}

fn projectile_position(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    if bits.read(1)? == 0 {
        let sector = sector(bits)?;
        return Some(in_sector(sector, offset(bits, 20)?));
    }
    bits.skip(1)?;
    let offset = [
        unsigned(bits, 16, 17.0)?,
        unsigned(bits, 16, 17.0)?,
        unsigned(bits, 10, 8.0)?,
    ];
    Some(in_sector([WORLD_CENTER, WORLD_CENTER, 0], offset))
}

fn herd_position(bits: &mut Bits<'_>) -> Option<[f32; 3]> {
    bits.skip(19)?;
    if bits.read(1)? == 0 {
        return Some(NO_POSITION);
    }
    bits.skip(3)?;
    let offset = [
        unsigned(bits, 6, 5.0)?,
        unsigned(bits, 10, 300.0)?,
        unsigned(bits, 6, 20.0)?,
    ];
    Some(in_sector([WORLD_CENTER, WORLD_CENTER, 0], offset))
}

fn prop_set_place(bits: &mut Bits<'_>) -> Option<Place> {
    bits.skip(32)?;
    if bits.read(1)? != 0 {
        bits.skip(16)?;
    }
    let position = if bits.read(1)? == 0 {
        map_position(bits)?
    } else {
        [0.0; 3]
    };
    bits.skip(4 + 31 + 31 + 3 + 1)?;
    Some(if bits.read(1)? != 0 {
        Place::Attached(bits.read(ID_BITS)? as u16, position)
    } else {
        Place::Known(position)
    })
}

fn object_model(bits: &mut Bits<'_>) -> Option<u32> {
    if bits.read(1)? != 0 {
        bits.skip(32)?;
    }
    let created_by = bits.read(5)? as u32;
    if bits.read(1)? != 0 {
        bits.skip(32)?;
    }
    bits.skip(2)?;
    if created_by <= 18 && PLACED_OBJECTS & 1 << created_by != 0 {
        return Some(0);
    }
    Some(bits.read(32)? as u32)
}

#[derive(Default)]
struct Riding {
    vehicle: Option<u16>,
    in_vehicle: bool,
    horse: Option<u16>,
    on_horse: bool,
    seat: u8,
}

fn riding(bits: &mut Bits<'_>) -> Option<Riding> {
    let mut place = || {
        if bits.read(1)? == 0 {
            return Some((None, false));
        }
        let inside = bits.read(1)? != 0;
        let id = bits.read(ID_BITS)? as u16;
        Some(((id != 0).then_some(id), inside))
    };
    let (vehicle, in_vehicle) = place()?;
    let (horse, on_horse) = place()?;
    let seat = if in_vehicle || on_horse {
        bits.read(5)? as u8
    } else {
        0
    };
    Some(Riding {
        vehicle,
        in_vehicle,
        horse,
        on_horse,
        seat,
    })
}

fn boat_condition(bits: &mut Bits<'_>) -> Option<BoatCondition> {
    let anchored = bits.read(1)? != 0;
    if anchored {
        bits.skip(6 * 19)?;
    }
    bits.skip(2 + 7)?;
    if bits.read(1)? != 0 && bits.read(1)? == 0 {
        bits.skip(16)?;
    }
    if bits.read(1)? != 0 {
        bits.skip(8)?;
    }
    let sinking = bits.read(1)? != 0;
    let wrecked = if sinking {
        bits.skip(8)?;
        bits.read(1)? != 0
    } else {
        false
    };
    Some(BoatCondition {
        anchored,
        wrecked_action: 0,
        sink_timer_or_resistance_active: !wrecked,
    })
}

impl SyncTree {
    fn redm_node(&self, tree: &Tree, name: &str) -> Option<Bits<'_>> {
        self.nodes[tree.index(name)?].as_ref().map(NodeData::reader)
    }

    pub(super) fn redm_place(&self, tree: &Tree) -> Place {
        let known = |position: Option<[f32; 3]>| position.map_or(Place::Missing, Place::Known);
        for name in [
            "DoorCreation",
            "PropSetCreation",
            "WorldProjectile",
            "HerdPosition",
        ] {
            if tree.index(name).is_none() {
                continue;
            }
            let Some(mut bits) = self.redm_node(tree, name) else {
                return Place::Missing;
            };
            return match name {
                "DoorCreation" => known(map_position(&mut bits)),
                "PropSetCreation" => prop_set_place(&mut bits).unwrap_or(Place::Missing),
                "WorldProjectile" => known(projectile_position(&mut bits)),
                _ => known(herd_position(&mut bits)),
            };
        }
        let Some(name) = ["Sector", "ObjectSector"]
            .into_iter()
            .find(|name| tree.index(name).is_some())
        else {
            return Place::Known(NO_POSITION);
        };
        let position = || {
            let sector = sector(&mut self.redm_node(tree, name)?)?;
            let node = [
                "SectorPosition",
                "ObjectSectorPos",
                "PedSectorPosMap",
                "PlayerSectorPos",
            ]
            .into_iter()
            .find(|name| tree.index(name).is_some());
            let Some(node) = node else {
                return Some(in_sector(sector, [0.0; 3]));
            };
            let mut bits = self.redm_node(tree, node)?;
            let width = if node == "ObjectSectorPos" && bits.read(1)? != 0 {
                20
            } else {
                12
            };
            Some(in_sector(sector, offset(&mut bits, width)?))
        };
        known(position())
    }

    pub(super) fn redm_position(&self, tree: &Tree) -> Option<[f32; 3]> {
        match self.redm_place(tree) {
            Place::Known(position) => Some(position),
            Place::Attached(..) | Place::Missing => None,
        }
    }

    pub(super) fn redm_camera(&self, tree: &Tree) -> Option<PlayerCamera> {
        player_sync::camera(self.redm_node(tree, "PlayerCamera")?)
    }

    pub(super) fn redm_vehicle(&self, tree: &Tree) -> Option<u16> {
        let riding = riding(&mut self.redm_node(tree, "PedVehicle")?)?;
        riding.vehicle.filter(|_| riding.in_vehicle)
    }

    fn redm_model(&self, tree: &Tree, entity_type: u8) -> Option<(u32, u8)> {
        let mut creation = self.nodes[0].as_ref()?.reader();
        let bits = &mut creation;
        Some(match entity_type {
            PLAYER_TYPE => (
                self.redm_node(tree, "PlayerAppearance")?.read(32)? as u32,
                0,
            ),
            OBJECT_TYPE => (object_model(bits)?, 0),
            vehicle if is_vehicle(vehicle) => (bits.read(32)? as u32, bits.read(4)? as u8),
            ped if is_ped(ped) => {
                let population = bits.read(4)? as u8;
                (bits.read(32)? as u32, population)
            }
            _ => return None,
        })
    }

    fn redm_flags(&mut self, tree: &Tree) {
        let mut flags = self.flags;
        if let Some(visible) = self
            .redm_node(tree, "PhysicalGameState")
            .and_then(|mut bits| {
                bits.skip(3)?;
                bits.read(1)
            })
        {
            flags.visible = visible != 0;
        }
        if tree.index("EntityScriptInfo").is_some() {
            let hash = self
                .redm_node(tree, "EntityScriptInfo")
                .and_then(|mut bits| match bits.read(1)? {
                    0 => Some(0),
                    _ => bits.read(32),
                });
            let previous = flags.script_hash.unwrap_or_default();
            flags.script_hash = Some(hash.map_or(previous, |hash| hash as u32));
        }
        if let Some(angle) = self
            .redm_node(tree, "VehicleSteering")
            .and_then(|mut bits| signed(&mut bits, 10, 1.0))
        {
            flags.steering_angle = angle * RADIANS;
        }
        if tree.index("BoatGameState").is_some() {
            flags.boat = self
                .redm_node(tree, "BoatGameState")
                .and_then(|mut bits| boat_condition(&mut bits))
                .unwrap_or(BoatCondition {
                    sink_timer_or_resistance_active: true,
                    ..flags.boat
                });
        }
        self.flags = flags;
    }

    fn redm_rotation(&self, tree: &Tree, entity_type: u8) -> Option<([f32; 3], f32)> {
        if is_ped(entity_type) {
            let mut bits = self.redm_node(tree, "PedOrientation")?;
            let current = signed(&mut bits, 8, std::f32::consts::TAU)? * RADIANS;
            let desired = signed(&mut bits, 8, std::f32::consts::TAU)? * RADIANS;
            return Some(([0.0, 0.0, current], desired));
        }
        let mut bits = self.redm_node(tree, "EntityOrientation")?;
        let rotation = bits.velocity(9, 1.0 / 64.0)?;
        Some((rotation.map(|angle| angle * RADIANS), 0.0))
    }

    pub(super) fn redm_data(&mut self, tree: &Tree, entity_type: u8) -> EntityData {
        self.redm_flags(tree);
        let (model, population) = self.redm_model(tree, entity_type).unwrap_or_default();
        let (rotation, desired_heading) = self.redm_rotation(tree, entity_type).unwrap_or_default();
        let velocity = self
            .redm_node(tree, "PhysicalVelocity")
            .and_then(|mut bits| bits.velocity(12, 0.0625))
            .unwrap_or_default();
        let angular_velocity = ["VehicleAngVelocity", "PhysicalAngVelocity"]
            .into_iter()
            .find_map(|name| {
                let mut bits = self.redm_node(tree, name)?;
                if name == "VehicleAngVelocity" && bits.read(1)? != 0 {
                    return Some([0.0; 3]);
                }
                bits.velocity(10, 0.03125)
            })
            .unwrap_or_default();
        let riding = self
            .redm_node(tree, "PedVehicle")
            .and_then(|mut bits| riding(&mut bits))
            .unwrap_or_default();
        let seated = riding.vehicle.filter(|_| riding.in_vehicle);
        let position = self.redm_position(tree);
        if entity_type == PLAYER_TYPE {
            self.player_sync.position = position.unwrap_or(NO_POSITION);
            self.player_sync.vehicle = riding.vehicle;
            if let Some(camera) = self.redm_camera(tree) {
                self.player_sync.camera = camera;
            }
        }
        EntityData {
            coordinates: Coordinates {
                has_position: position.is_some(),
                position: position.unwrap_or(NO_POSITION),
                seat: seated.map(|vehicle| VehicleSeat {
                    vehicle,
                    index: riding.seat,
                }),
            },
            exiting_vehicle: riding.vehicle.filter(|_| !riding.in_vehicle),
            mount: riding
                .horse
                .filter(|_| riding.on_horse)
                .map(|vehicle| VehicleSeat {
                    vehicle,
                    index: riding.seat,
                }),
            model,
            population,
            velocity,
            angular_velocity,
            rotation,
            desired_heading,
            health: self.health,
            flags: self.flags,
            appearance: self.appearance,
            train: None,
            player_sync: self.player_sync,
            origin: Default::default(),
        }
    }
}
