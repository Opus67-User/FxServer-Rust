use super::{
    BOAT_TYPE, Bits, Coordinates, EntityData, EntityOrigin, NodeData, OBJECT_TYPE, PLAYER_TYPE,
    PlayerCamera, SyncTree, TRAIN_TYPE, VehicleSeat, aircraft, appearance, codec, health,
    is_vehicle, ped_state, ped_tasks, player_sync, player_wanted, train_state, vehicle_state,
};

const OWNED_BY_MAP: usize = 0;
const OWNED_BY_FRAGMENT: usize = 2;
const PICKUP_TYPE: u8 = 7;
const PARACHUTE_ATTACHMENT: usize = 0b1000_0010;

const POSITION_BITS: usize = 3 * 12;
const STANDING_BITS: usize = 38;
const WIDE_STANDING_BITS: usize = 44;

struct SectorPosition {
    sector: [Option<f32>; 3],
    offset: [Option<f32>; 3],
}

impl SectorPosition {
    fn coordinates(&self, horizontal_origin: f32) -> [f32; 3] {
        let offset = |index: usize, scale| self.offset[index].unwrap_or_default() / 4095.0 * scale;
        let horizontal = |index: usize| {
            (self.sector[index].unwrap_or(horizontal_origin) - 512.0) * 54.0 + offset(index, 54.0)
        };
        [
            horizontal(0),
            horizontal(1),
            self.sector[2].unwrap_or_default() * 69.0 + offset(2, 69.0) - 1700.0,
        ]
    }

    fn decoded_position(&self) -> Option<[f32; 3]> {
        let horizontal = |index: usize| {
            Some((self.sector[index]? - 512.0) * 54.0 + self.offset[index]? * (54.0 / 4095.0))
        };
        Some([
            horizontal(0)?,
            horizontal(1)?,
            self.sector[2]? * 69.0 + self.offset[2]? * (69.0 / 4095.0) - 1700.0,
        ])
    }
}

impl SyncTree {
    pub(super) fn entity_data(&mut self, net_type: u8) -> EntityData {
        if let Some(tree) = self.redm {
            return self.redm_data(tree, net_type);
        }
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
            OBJECT_TYPE => (self.object_rotation().unwrap_or_default(), 0.0),
            kind if is_vehicle(kind) || kind == PICKUP_TYPE => {
                (self.entity_rotation().unwrap_or_default(), 0.0)
            }
            6 => self.ped_rotation(16).unwrap_or_default(),
            PLAYER_TYPE => self.ped_rotation(17).unwrap_or_default(),
            _ => Default::default(),
        };
        let moves = vehicle || matches!(net_type, OBJECT_TYPE | PICKUP_TYPE);
        let (velocity, angular_velocity) = if moves {
            let velocity = self.nodes[19]
                .as_ref()
                .and_then(|node| node.reader().velocity(12, 0.0625))
                .unwrap_or_default();
            let angular_velocity = self.nodes[20]
                .as_ref()
                .and_then(|node| {
                    let mut bits = node.reader();
                    if vehicle && bits.read(1)? != 0 {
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
        let (position, has_position) = if net_type == PLAYER_TYPE {
            let fields = self.player_position();
            self.player_sync.position = fields.coordinates(0.0);
            match fields.decoded_position() {
                Some(position) => (position, true),
                None => (fields.coordinates(512.0), false),
            }
        } else {
            let position = self.decoded_position(net_type);
            (
                position.unwrap_or_else(|| self.coordinates(net_type, 512.0)),
                position.is_some(),
            )
        };
        if net_type == PLAYER_TYPE {
            self.player_sync.vehicle = ped_vehicle.map(|(vehicle, _)| vehicle);
            if let Some(camera) = self.camera() {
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
                has_position,
                position,
                seat,
            },
            exiting_vehicle,
            mount: None,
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
            origin: EntityOrigin::default(),
        }
    }

    pub(super) fn origin(&self, net_type: u8) -> EntityOrigin {
        if net_type != OBJECT_TYPE || self.redm.is_some() {
            return EntityOrigin::default();
        }
        EntityOrigin {
            map_object_destroyed: self.map_object_destroyed(),
            parachute_owner: self.parachute_owner(),
        }
    }

    fn map_object_destroyed(&self) -> Option<bool> {
        let mut creation = self.nodes[0].as_ref()?.reader();
        if !matches!(creation.read(5)?, OWNED_BY_MAP | OWNED_BY_FRAGMENT) {
            return None;
        }
        let mut destroyed = || {
            creation.skip(3 * 31 + 1)?;
            let fragments = creation.read(1)? != 0;
            creation.skip(2)?;
            let exploded = creation.read(1)? != 0;
            let exploding = creation.read(1)? != 0;
            creation.skip(if fragments { 1 + 5 } else { 1 })?;
            let known_to_map = creation.read(1)? != 0;
            Some(known_to_map && (exploding || fragments && exploded))
        };
        Some(destroyed().unwrap_or_default())
    }

    fn parachute_owner(&self) -> Option<u16> {
        let has_task = self.nodes[5].as_ref()?.reader().read(1)? != 0;
        let mut attachment = self.nodes[10].as_ref()?.reader();
        if !has_task || attachment.read(1)? == 0 {
            return None;
        }
        let owner = attachment.read(codec::id_width(self.extended_ids))? as u16;
        for width in [3 * 15, 4 * 16, 3 * 15, 2 * 8] {
            if attachment.read(1)? != 0 {
                attachment.skip(width)?;
            }
        }
        (attachment.read(19)? & PARACHUTE_ATTACHMENT == PARACHUTE_ATTACHMENT).then_some(owner)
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
            PICKUP_TYPE => 15,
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

    pub(super) fn entity_rotation(&self) -> Option<[f32; 3]> {
        decode_rotation(self.nodes[18].as_ref()?.reader())
    }

    fn object_rotation(&self) -> Option<[f32; 3]> {
        let mut reader = self.nodes[18].as_ref()?.reader();
        if reader.read(1)? == 0 {
            return decode_rotation(reader);
        }
        let mut axis = || {
            let ratio = reader.read_signed(20)? as f32 / ((1 << 19) - 1) as f32;
            let radians = ratio * (std::f32::consts::PI * 4.0);
            Some((f64::from(radians) * 180.0 / f64::from(std::f32::consts::PI)) as f32)
        };
        Some([axis()?, axis()?, axis()?])
    }

    pub(super) fn model_and_population(&self, net_type: u8) -> (u32, u8) {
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
                    .and_then(|mut bits| match bits.read(5)? {
                        OWNED_BY_MAP | OWNED_BY_FRAGMENT => Some(0),
                        _ => bits.read(32),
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

    pub(super) fn coordinates(&self, net_type: u8, horizontal_origin: f32) -> [f32; 3] {
        let fields = match net_type {
            vehicle if is_vehicle(vehicle) => {
                self.sector_position(16, self.sector_offset(17, false))
            }
            6 => self.sector_position(27, self.sector_offset(28, false)),
            7 => self.sector_position(16, None),
            PLAYER_TYPE => self.player_position(),
            _ => return [0.0; 3],
        };
        fields.coordinates(horizontal_origin)
    }

    fn player_position(&self) -> SectorPosition {
        self.sector_position(28, self.sector_offset(29, true))
    }

    fn sector_position(&self, index: usize, mut offset: Option<Bits<'_>>) -> SectorPosition {
        let mut sector = self.nodes[index].as_ref().map(NodeData::reader);
        SectorPosition {
            sector: [10, 10, 6].map(|width| Some(sector.as_mut()?.read(width)? as f32)),
            offset: std::array::from_fn(|_| Some(offset.as_mut()?.read(12)? as f32)),
        }
    }

    pub(super) fn decoded_position(&self, net_type: u8) -> Option<[f32; 3]> {
        if let Some(tree) = self.redm {
            return self.redm_position(tree);
        }
        if net_type == 3 {
            let (mut raw, [x, y]) = self.door_position_bits()?;
            let z = raw.read(19)? as f32 * (4416.0 / 524287.0) - 1700.0;
            return Some([x, y, z]);
        }
        let (sector_node, offset_node) = match net_type {
            5 => (16, 17),
            vehicle if is_vehicle(vehicle) => (16, 17),
            6 => (27, 28),
            7 => return Some(self.coordinates(net_type, 512.0)),
            8 => return self.pickup_placement_position(),
            PLAYER_TYPE => return self.player_position().decoded_position(),
            _ => return None,
        };
        let (mut sector, mut offset) = self.position_bits(sector_node, offset_node, false)?;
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

    pub(super) fn position(
        &self,
        sector_node: usize,
        offset_node: usize,
        player: bool,
    ) -> Option<[f32; 2]> {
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

    pub(super) fn map_prop_position(&self) -> Option<[f32; 3]> {
        let mut creation = self.nodes[0].as_ref()?.reader();
        if !matches!(creation.read(5)?, OWNED_BY_MAP | OWNED_BY_FRAGMENT) {
            return None;
        }
        let scale = |range: f32, bits: u32| range / ((1_u32 << bits) - 1) as f32;
        let mut horizontal = || Some(creation.read_signed(31)? as f32 * scale(27648.0, 30));
        let [x, y] = [horizontal()?, horizontal()?];
        let z = creation.read(31)? as f32 * scale(4416.0, 31) - 1700.0;
        Some([x, y, z])
    }

    pub(super) fn object_position(&self) -> Option<[f32; 2]> {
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

    pub(super) fn door_position(&self) -> Option<[f32; 2]> {
        Some(self.door_position_bits()?.1)
    }

    fn door_position_bits(&self) -> Option<(Bits<'_>, [f32; 2])> {
        let mut raw = self.nodes[0].as_ref()?.reader();
        raw.read(32)?;
        let horizontal = Self::absolute_xy(&mut raw)?;
        Some((raw, horizontal))
    }

    pub(super) fn pickup_placement_position(&self) -> Option<[f32; 3]> {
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

    pub(super) fn sector_offset(&self, node: usize, player: bool) -> Option<Bits<'_>> {
        let mut offset = self.nodes[node].as_ref()?.reader();
        if player && offset.read(1)? != 0 {
            offset.read(2)?;
            if offset.read(1)? != 0 {
                offset.skip(codec::id_width(self.extended_ids))?;
                let wide = offset.remaining() >= WIDE_STANDING_BITS + POSITION_BITS;
                offset.skip(if wide {
                    WIDE_STANDING_BITS
                } else {
                    STANDING_BITS
                })?;
            }
        }
        Some(offset)
    }

    pub(super) fn player_vehicle(&self) -> Option<u16> {
        if let Some(tree) = self.redm {
            return self.redm_vehicle(tree);
        }
        let (vehicle, seat) = self.ped_vehicle(4)?;
        seat.map(|_| vehicle)
    }

    pub(super) fn camera(&self) -> Option<PlayerCamera> {
        match self.redm {
            Some(tree) => self.redm_camera(tree),
            None => player_sync::camera(self.nodes[30].as_ref()?.reader()),
        }
    }

    fn ped_vehicle(&self, node: usize) -> Option<(u16, Option<u8>)> {
        let mut state = self.nodes[node].as_ref()?.reader();
        ped_state::vehicle(&mut state, codec::id_width(self.extended_ids))?
    }
}

pub(super) fn decode_rotation(mut reader: Bits<'_>) -> Option<[f32; 3]> {
    let largest = reader.read(2)?;
    const COMPONENT_LIMIT: f32 = 1.0 / f32::from_bits(0x3fb5_04f7);
    let minimum = -COMPONENT_LIMIT;
    let range = -2.0 * minimum;
    let mut quaternion = [0.0; 4];
    let mut remaining = 1.0;
    for (index, component) in quaternion.iter_mut().enumerate() {
        if index != largest {
            *component = reader.read(11)? as f32 * (range / 2047.0) + minimum;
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

#[cfg(test)]
mod player_position_tests {
    use super::super::{BitOutput, PLAYER_TREE};
    use super::*;

    fn node(fields: &[(usize, usize)]) -> NodeData {
        let mut bits = BitOutput::default();
        for &(width, value) in fields {
            bits.write(width, value);
        }
        NodeData {
            bits: bits.bytes,
            len: bits.offset,
        }
    }

    fn player() -> SyncTree {
        let mut tree = SyncTree::empty(&PLAYER_TREE);
        tree.nodes[28] = Some(node(&[(10, 512), (10, 513), (6, 25)]));
        tree.nodes[29] = Some(node(&[(1, 0), (12, 1), (12, 4095), (12, 0)]));
        tree
    }

    #[test]
    fn player_position_rounding_and_partial_defaults() {
        let mut tree = player();
        let data = tree.entity_data(PLAYER_TYPE);
        assert!(data.coordinates.has_position);
        assert_eq!(data.coordinates.position, [0.013186813, 108.0, 25.0]);
        assert_eq!(data.player_sync.position, [0.013186814, 108.0, 25.0]);
        tree.nodes[29].as_mut().unwrap().len = 25;
        let data = tree.entity_data(PLAYER_TYPE);
        assert!(!data.coordinates.has_position);
        assert_eq!(data.coordinates.position, [0.013186814, 108.0, 25.0]);
        assert_eq!(data.player_sync.position, data.coordinates.position);
        tree.nodes[28] = None;
        let data = tree.entity_data(PLAYER_TYPE);
        assert!(!data.coordinates.has_position);
        assert_eq!(data.coordinates.position, [0.013186814, 54.0, -1700.0]);
        assert_eq!(data.player_sync.position, [-27647.986, -27594.0, -1700.0]);
    }
}
