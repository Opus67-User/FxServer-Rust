use super::{
    BOAT_TYPE, BTreeSet, CameraFocus, Entity, Ordering, PLAYER_TYPE, Recipient, Replication,
    STREAM_IN_DISTANCE, STREAM_OUT_DISTANCE, StreamScope, player_sync,
};

impl Recipient {
    pub(super) fn distance_squared(self, position: [f32; 3], dimensions: usize) -> Option<f32> {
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

impl StreamScope<'_> {
    pub(super) fn bucket_allows(&self, recipient: Recipient, object: u16) -> bool {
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

    pub(super) fn relevant(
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
        self.relevant_in_bucket(recipient, object, entity, position, known)
    }

    pub(super) fn relevant_in_bucket(
        &self,
        recipient: Recipient,
        object: u16,
        entity: &Entity,
        position: Option<[f32; 3]>,
        known: bool,
    ) -> Option<bool> {
        let player = entity.entity_type == PLAYER_TYPE;
        let distant = if !self.settings.distance_culling
            || self.position_allows(recipient, object, position, known)
            || recipient.id == entity.owner && player
        {
            false
        } else {
            let occupied = self.occupied.contains(&object);
            (!self.big && (player || occupied && !self.settings.vehicle_culling)).then_some(true)?
        };
        if self.settings.fog_of_war
            && player
            && recipient.id != entity.owner
            && !self.collision?.visible(recipient.focus?, position?)
        {
            return None;
        }
        Some(distant)
    }

    pub(super) fn sync_delay(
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

impl Replication {
    pub(super) fn recipient(&self, id: u16, bucket: i32) -> Recipient {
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

    pub(super) fn occupied_vehicles(&self) -> BTreeSet<u16> {
        self.players
            .keys()
            .filter_map(|&id| self.player_vehicle(id))
            .collect()
    }
}
