use std::{collections::HashSet, sync::LazyLock};

use super::{BitReader, Scalar};
use crate::hash::rage_hash;
use serde::Serialize;

static BULLET_WEAPONS: LazyLock<HashSet<u32>> = LazyLock::new(|| {
    include_str!("bullet_weapons.txt")
        .lines()
        .map(|name| rage_hash(name.bytes()))
        .collect()
});

struct Payload<'a> {
    bits: BitReader<'a>,
    width: usize,
    build: u16,
}

impl Payload<'_> {
    fn read(&mut self, width: usize) -> Option<u32> {
        Some(self.bits.read(width)? as u32)
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.read(1)? != 0)
    }

    fn id(&mut self) -> Option<u16> {
        Some(self.read(self.width)? as u16)
    }

    fn word(&mut self) -> Option<u16> {
        Some(self.read(16)? as u16)
    }

    fn signed(&mut self, width: usize) -> Option<i32> {
        let negative = self.flag()?;
        let magnitude = self.read(width - 1)? as i32;
        Some(if negative { -magnitude } else { magnitude })
    }

    fn axis(&mut self, width: usize, range: f32) -> Option<Scalar> {
        Some(Scalar(
            self.signed(width)? as f32 * (range / ((1u32 << (width - 1)) - 1) as f32),
        ))
    }

    fn vector(&mut self, width: usize, range: f32) -> Option<[Scalar; 3]> {
        Some([
            self.axis(width, range)?,
            self.axis(width, range)?,
            self.axis(width, range)?,
        ])
    }

    fn position(&mut self, width: usize) -> Option<[Scalar; 3]> {
        Some([
            self.axis(width, 27648.)?,
            self.axis(width, 27648.)?,
            Scalar(self.read(width)? as f32 * (4416. / ((1u32 << width) - 1) as f32) - 1700.),
        ])
    }
}

const PLAYER_HIT: u32 = 3;
const PED_HIT: u32 = 2;
const VEHICLE_HIT: u32 = 1;
const HEAD: u32 = 20;
const CLIENT_POSITION_SCALE: f32 = 90. / 55.;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(in crate::server) struct Hit {
    pub(in crate::server) damage: u32,
    pub(in crate::server) kills: bool,
    pub(in crate::server) entity: Option<EntityHit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(in crate::server) struct EntityHit {
    pub(in crate::server) id: u16,
    pub(in crate::server) tyre: u32,
    pub(in crate::server) offset: [f32; 3],
}

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub(super) enum Gameplay {
    Give {
        ped_id: u16,
        weapon_type: i32,
        unk1: bool,
        ammo: i32,
        given_as_pickup: bool,
    },
    Remove {
        ped_id: u16,
        weapon_type: i32,
    },
    Clear {
        ped_id: u16,
    },
    Reply {
        health: u16,
        time: u32,
        f131: bool,
    },
    Damage(Damage),
    Fires([Vec<Fire>; 1]),
    Blast(Blast),
    Projectile(Projectile),
}

impl Gameplay {
    pub(super) fn read(
        name: &str,
        reply: bool,
        data: &[u8],
        width: usize,
        build: u16,
    ) -> Option<Self> {
        let mut p = Payload {
            bits: BitReader::zero_filled(data),
            width,
            build,
        };
        Some(match name {
            "GIVE_WEAPON_EVENT" => {
                let ped_id = p.id()?;
                let weapon_type = p.read(32)? as i32;
                let ammo = p.signed(16)?;
                Self::Give {
                    ped_id,
                    weapon_type,
                    unk1: ammo < 0,
                    ammo,
                    given_as_pickup: p.flag()?,
                }
            }
            "REMOVE_WEAPON_EVENT" => Self::Remove {
                ped_id: p.id()?,
                weapon_type: p.read(32)? as i32,
            },
            "REMOVE_ALL_WEAPONS_EVENT" => Self::Clear { ped_id: p.id()? },
            "WEAPON_DAMAGE_EVENT" if reply => Self::Reply {
                health: p.read(14)? as u16,
                time: p.read(32)?,
                f131: p.flag()?,
            },
            "WEAPON_DAMAGE_EVENT" => Self::Damage(p.damage()?),
            "FIRE_EVENT" => Self::Fires([(0..p.read(3)?.min(5))
                .map(|_| p.fire())
                .collect::<Option<_>>()?]),
            "EXPLOSION_EVENT" => Self::Blast(p.blast()?),
            "START_PROJECTILE_EVENT" => Self::Projectile(p.projectile()?),
            _ => return None,
        })
    }

    pub(super) fn callback(&self) -> &'static [u8] {
        match self {
            Self::Give { .. } => b"giveWeaponEvent",
            Self::Remove { .. } => b"removeWeaponEvent",
            Self::Clear { .. } => b"removeAllWeaponsEvent",
            Self::Reply { .. } => b"weaponDamageReply",
            Self::Damage(_) => b"weaponDamageEvent",
            Self::Fires(_) => b"fireEvent",
            Self::Blast(_) => b"explosionEvent",
            Self::Projectile(_) => b"startProjectileEvent",
        }
    }

    pub(super) fn hit(&self, ped: u16, owned: impl Fn(u16) -> bool) -> Option<Hit> {
        let Self::Damage(hit) = self else {
            return None;
        };
        let entity = match hit.damage_type {
            PLAYER_HIT if hit.hit_global_ids.contains(&ped) => None,
            PED_HIT | VEHICLE_HIT if owned(hit.hit_global_id) => Some(EntityHit {
                id: hit.hit_global_id,
                tyre: hit.tyre_index,
                offset: [hit.local_pos_x, hit.local_pos_y, hit.local_pos_z]
                    .map(|axis| axis.0 * CLIENT_POSITION_SCALE),
            }),
            _ => return None,
        };
        let kills = hit.will_kill || (hit.damage_type == PED_HIT && hit.hit_component == HEAD);
        (kills || hit.weapon_damage != 0).then_some(Hit {
            damage: hit.weapon_damage,
            kills,
            entity,
        })
    }

    pub(super) fn weapons(&self) -> Vec<u32> {
        match self {
            Self::Give { weapon_type, .. } => vec![*weapon_type as u32],
            Self::Damage(hit) => vec![hit.weapon_type],
            Self::Fires([fires]) => fires.iter().map(|fire| fire.weapon_hash as u32).collect(),
            Self::Blast(blast) => vec![blast.f164],
            Self::Projectile(projectile) => vec![projectile.weapon_hash as u32],
            Self::Remove { .. } | Self::Clear { .. } | Self::Reply { .. } => Vec::new(),
        }
    }

    pub(super) fn bullet_hit(&self, ped: u16) -> Option<u32> {
        let Self::Damage(hit) = self else {
            return None;
        };
        (matches!(hit.damage_type, PLAYER_HIT | PED_HIT)
            && !hit.has_action_result
            && hit.hit_global_ids.contains(&ped)
            && BULLET_WEAPONS.contains(&hit.weapon_type))
        .then_some(hit.weapon_type)
    }

    pub(super) fn resolve(&mut self, ids: impl Iterator<Item = u16>) {
        if let Self::Damage(d) = self
            && d.hit_global_id == 0
        {
            for id in ids {
                if !d.hit_global_ids.contains(&id) {
                    d.hit_global_ids.push(id);
                }
            }
            d.hit_global_id = d.hit_global_ids.first().copied().unwrap_or_default();
        }
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Damage {
    damage_type: u32,
    weapon_type: u32,
    override_default_damage: bool,
    hit_entity_weapon: bool,
    hit_weapon_ammo_attachment: bool,
    silenced: bool,
    damage_flags: u32,
    has_action_result: bool,
    action_result_name: u32,
    action_result_id: u16,
    f104: u32,
    weapon_damage: u32,
    is_net_target_pos: bool,
    local_pos_x: Scalar,
    local_pos_y: Scalar,
    local_pos_z: Scalar,
    f112: bool,
    damage_time: u32,
    will_kill: bool,
    f120: u32,
    has_vehicle_data: bool,
    #[serde(rename = "f112_1")]
    f112_1: u16,
    parent_global_id: u16,
    hit_global_id: u16,
    hit_global_ids: Vec<u16>,
    tyre_index: u32,
    suspension_index: u32,
    hit_component: u32,
    f133: bool,
    has_impact_dir: bool,
    impact_dir_x: Scalar,
    impact_dir_y: Scalar,
    impact_dir_z: Scalar,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Fire {
    v1: u32,
    is_entity: bool,
    v2: bool,
    entity_global_id: u16,
    v3: u16,
    v4: bool,
    v5_x: Scalar,
    v5_y: Scalar,
    v5_z: Scalar,
    pos_x: Scalar,
    pos_y: Scalar,
    pos_z: Scalar,
    v7: u16,
    v8: bool,
    max_children: u32,
    v10: Scalar,
    v11: Scalar,
    v12: bool,
    weapon_hash: i32,
    v13: i32,
    fire_id: u16,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Blast {
    f186: u16,
    f208: u16,
    owner_net_id: u16,
    f214: u16,
    explosion_type: i32,
    damage_scale: Scalar,
    pos_x: Scalar,
    pos_y: Scalar,
    pos_z: Scalar,
    f242: bool,
    f104: u16,
    camera_shake: Scalar,
    is_audible: bool,
    f189: bool,
    is_invisible: bool,
    f126: bool,
    f241: bool,
    f243: bool,
    f210: u16,
    unk_x: Scalar,
    unk_y: Scalar,
    unk_z: Scalar,
    f190: bool,
    f191: bool,
    f164: u32,
    pos_x224: Scalar,
    pos_y224: Scalar,
    pos_z224: Scalar,
    f240: bool,
    f218: u16,
    f216: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Projectile {
    owner_id: u16,
    projectile_hash: i32,
    weapon_hash: i32,
    initial_position_x: Scalar,
    initial_position_y: Scalar,
    initial_position_z: Scalar,
    target_entity: u16,
    fire_position_x: Scalar,
    fire_position_y: Scalar,
    fire_position_z: Scalar,
    effect_group: u32,
    unk3: u32,
    command_fire_single_bullet: bool,
    unk4: bool,
    unk5: bool,
    unk6: bool,
    unk7: u32,
    unk_x8: Scalar,
    unk_y8: Scalar,
    unk_z8: Scalar,
    unk9: bool,
    unk10: bool,
    unk11: i32,
    throw_task_sequence: i32,
    unk12: bool,
    unk13: u16,
    unk14: u16,
    unk15: bool,
    unk16: u8,
}

impl Payload<'_> {
    fn damage(&mut self) -> Option<Damage> {
        if (2060..2372).contains(&self.build) {
            self.word()?;
        }
        let mut d = Damage {
            damage_type: self.read(2)?,
            weapon_type: self.read(32)?,
            override_default_damage: self.flag()?,
            hit_entity_weapon: self.flag()?,
            hit_weapon_ammo_attachment: self.flag()?,
            silenced: self.flag()?,
            damage_flags: self.read(match self.build {
                3258.. => 25,
                2060.. => 24,
                _ => 21,
            })?,
            has_action_result: self.flag()?,
            ..Default::default()
        };
        if d.has_action_result {
            d.action_result_name = self.read(32)?;
            d.action_result_id = self.word()?;
            d.f104 = self.read(32)?;
        }
        if d.override_default_damage {
            d.weapon_damage = self.read(if self.build >= 2699 { 17 } else { 14 })?;
        }
        if self.build >= 2060 && self.flag()? {
            self.read(if self.build >= 2802 { 5 } else { 4 })?;
        }
        d.is_net_target_pos = self.flag()?;
        if d.is_net_target_pos {
            [d.local_pos_x, d.local_pos_y, d.local_pos_z] = self.vector(16, 55.)?;
        }
        if d.damage_type == 3 {
            d.damage_time = self.read(32)?;
            d.will_kill = self.flag()?;
            if d.has_action_result {
                d.hit_global_id = self.id()?;
            }
            d.f112 = self.flag()?;
            d.f112_1 = self.read(if d.f112 { 16 } else { 11 })? as u16;
        } else {
            d.parent_global_id = self.id()?;
            d.hit_global_id = self.id()?;
        }
        if d.hit_global_id != 0 {
            d.hit_global_ids.push(d.hit_global_id);
        }
        if d.damage_type < 2 {
            [d.local_pos_x, d.local_pos_y, d.local_pos_z] = self.vector(16, 55.)?;
            d.has_vehicle_data = d.damage_type == 1 && self.flag()?;
            if d.has_vehicle_data {
                d.tyre_index = self.read(4)?;
                d.suspension_index = self.read(4)?;
            }
        } else {
            d.hit_component = self.read(5)?;
        }
        d.f133 = self.flag()?;
        d.has_impact_dir = self.flag()?;
        if d.has_impact_dir {
            [d.impact_dir_x, d.impact_dir_y, d.impact_dir_z] =
                self.vector(16, std::f32::consts::TAU)?;
        }
        Some(d)
    }

    fn fire(&mut self) -> Option<Fire> {
        let v1 = self.read(4)?;
        let is_entity = self.flag()?;
        let entity_global_id = if is_entity { self.id()? } else { 0 };
        let v4 = self.flag()?;
        let [v5_x, v5_y, v5_z] = if v4 {
            self.position(19)?
        } else {
            Default::default()
        };
        let [pos_x, pos_y, pos_z] = self.position(19)?;
        let v7 = self.id()?;
        let v8 = self.flag()?;
        let max_children = self.read(5)?;
        let v10 = Scalar(self.word()? as f32 / 65535. * 90.);
        let v11 = Scalar(self.word()? as f32 / 65535. * 25.);
        let weapon_hash = if self.flag()? {
            self.read(32)? as i32
        } else {
            0
        };
        Some(Fire {
            v1,
            is_entity,
            v2: is_entity,
            entity_global_id,
            v3: entity_global_id,
            v4,
            v5_x,
            v5_y,
            v5_z,
            pos_x,
            pos_y,
            pos_z,
            v7,
            v8,
            max_children,
            v10,
            v11,
            v12: false,
            weapon_hash,
            v13: weapon_hash,
            fire_id: self.word()?,
        })
    }

    fn blast(&mut self) -> Option<Blast> {
        let mut b = Blast {
            f186: self.word()?,
            f208: self.id()?,
            owner_net_id: self.id()?,
            f214: self.id()?,
            explosion_type: self.signed(8)?,
            damage_scale: Scalar(self.read(8)? as f32 / 255.),
            ..Default::default()
        };
        [b.pos_x, b.pos_y, b.pos_z] = self.position(22)?;
        b.f242 = self.flag()?;
        b.f104 = self.word()?;
        b.camera_shake = Scalar(self.read(8)? as f32 / 127.);
        b.is_audible = self.flag()?;
        b.f189 = self.flag()?;
        b.is_invisible = self.flag()?;
        b.f126 = self.flag()?;
        if self.build >= 2944 {
            self.flag()?;
        }
        b.f241 = self.flag()?;
        b.f243 = self.flag()?;
        b.f210 = self.id()?;
        [b.unk_x, b.unk_y, b.unk_z] = self.vector(16, 1.1)?;
        b.f190 = self.flag()?;
        b.f191 = self.flag()?;
        b.f164 = self.read(32)?;
        if b.f242 {
            [b.pos_x224, b.pos_y224, b.pos_z224] = self.position(31)?;
        }
        if self.build >= 2060 {
            self.read(32)?;
        }
        b.f240 = self.flag()?;
        if b.f240 {
            b.f218 = self.word()?;
            b.f216 = b.f191 && self.read(8)? != 0;
        }
        Some(b)
    }

    fn projectile(&mut self) -> Option<Projectile> {
        let mut p = Projectile {
            owner_id: self.id()?,
            projectile_hash: self.read(32)? as i32,
            weapon_hash: self.read(32)? as i32,
            ..Default::default()
        };
        [
            p.initial_position_x,
            p.initial_position_y,
            p.initial_position_z,
        ] = self.vector(32, 16000.)?;
        p.target_entity = self.id()?;
        [p.fire_position_x, p.fire_position_y, p.fire_position_z] = self.vector(16, 1.1)?;
        p.effect_group = self.read(5)?;
        p.unk3 = self.read(8)?;
        p.command_fire_single_bullet = self.flag()?;
        p.unk4 = self.flag()?;
        p.unk5 = self.flag()?;
        p.unk6 = self.flag()?;
        if p.unk6 {
            p.unk7 = self.read(7)?;
        }
        if p.unk4 {
            [p.unk_x8, p.unk_y8, p.unk_z8] = self.vector(16, 400.)?;
        }
        p.unk9 = self.flag()?;
        p.unk10 = self.flag()?;
        p.unk11 = if p.unk10 {
            (self.axis(18, 8000.)?.0 * 0.000003814712) as i32
        } else {
            -1
        };
        if p.unk9 {
            p.throw_task_sequence = self.read(32)? as i32;
        }
        p.unk12 = self.flag()?;
        p.unk13 = self.id()?;
        p.unk14 = self.id()?;
        p.unk15 = self.flag()?;
        if p.unk15 {
            self.read(27)?;
        }
        p.unk16 = self.word()? as u8;
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_name_the_entity_only_when_the_target_owns_it() {
        let hit = |damage_type, hit_component, weapon_damage| {
            Gameplay::Damage(Damage {
                damage_type,
                hit_component,
                weapon_damage,
                hit_global_id: 70,
                hit_global_ids: vec![70],
                tyre_index: 3,
                local_pos_y: Scalar(0.55),
                ..Default::default()
            })
        };
        let owned = |id| id == 70;
        let vehicle = hit(VEHICLE_HIT, 0, 26).hit(65, owned).unwrap();
        assert_eq!((vehicle.damage, vehicle.kills), (26, false));
        let entity = vehicle.entity.unwrap();
        assert_eq!((entity.id, entity.tyre), (70, 3));
        assert!((entity.offset[1] - 0.9).abs() < 0.001);
        assert!(hit(PED_HIT, HEAD, 26).hit(65, owned).unwrap().kills);
        assert!(!hit(PED_HIT, 9, 26).hit(65, owned).unwrap().kills);
        assert_eq!(hit(PLAYER_HIT, 0, 26).hit(70, owned).unwrap().entity, None);
        assert_eq!(hit(PLAYER_HIT, 0, 26).hit(65, owned), None);
        assert_eq!(hit(VEHICLE_HIT, 0, 26).hit(65, |_| false), None);
        assert_eq!(hit(VEHICLE_HIT, 0, 0).hit(65, owned), None);
        assert_eq!(hit(0, 0, 26).hit(65, owned), None);
    }
}
