use std::{collections::HashMap, sync::LazyLock};

use serde::{Serialize, Serializer, ser::SerializeMap};

use crate::hash::rage_hash;

use super::{BitReader, CLEAR_PED_TASKS, RESPAWN, Scalar, signed_float, unsigned_float};

const ID_BITS: usize = 13;
const PLAYER_HIT: u64 = 3;
const PED_HIT: u64 = 2;
const VEHICLE_HIT: u64 = 1;

static NAMES: LazyLock<HashMap<u32, &'static str>> = LazyLock::new(|| {
    include_str!("redm_events.txt")
        .lines()
        .map(|name| (rage_hash(name.bytes()), name))
        .collect()
});

pub(super) fn event_name(hash: u32) -> Option<&'static str> {
    NAMES.get(&hash).copied()
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum Value {
    Flag(bool),
    Number(i64),
    Float(Scalar),
    Ids(Vec<u16>),
}

pub(super) struct Event {
    name: &'static [u8],
    fields: Vec<(&'static str, Value)>,
}

impl Serialize for Event {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.fields.len()))?;
        for (name, value) in &self.fields {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

struct Reader<'a> {
    bits: BitReader<'a>,
    fields: Vec<(&'static str, Value)>,
}

impl Reader<'_> {
    fn number(&mut self, name: &'static str, width: usize) -> Option<u64> {
        let value = self.bits.read(width)?;
        self.fields.push((name, Value::Number(value as i64)));
        Some(value)
    }

    fn id(&mut self, name: &'static str) -> Option<()> {
        self.number(name, ID_BITS).map(|_| ())
    }

    fn flag(&mut self, name: &'static str) -> Option<bool> {
        let value = self.bits.read(1)? != 0;
        self.fields.push((name, Value::Flag(value)));
        Some(value)
    }

    fn flags<const N: usize>(&mut self, names: [&'static str; N]) -> Option<()> {
        for name in names {
            self.flag(name)?;
        }
        Some(())
    }

    fn optional(&mut self, name: &'static str, width: usize) -> Option<()> {
        let value = if self.bits.read(1)? != 0 {
            self.bits.read(width)?
        } else {
            0
        };
        self.fields.push((name, Value::Number(value as i64)));
        Some(())
    }

    fn zero(&mut self, names: &[&'static str]) {
        let zeros = names.iter().map(|&name| (name, Value::Number(0)));
        self.fields.extend(zeros);
    }

    fn float(&mut self, name: &'static str, value: f32) {
        self.fields.push((name, Value::Float(Scalar(value))));
    }

    fn signed(&mut self, names: [&'static str; 3], width: usize, range: f32) -> Option<()> {
        for name in names {
            let value = signed_float(&mut self.bits, width, range)?;
            self.float(name, value);
        }
        Some(())
    }

    fn position(&mut self, [x, y, z]: [&'static str; 3], width: usize) -> Option<()> {
        for name in [x, y] {
            let value = signed_float(&mut self.bits, width, 27_648.0)?;
            self.float(name, value);
        }
        let height = unsigned_float(&mut self.bits, width, 4416.0)? - 1700.0;
        self.float(z, height);
        Some(())
    }

    fn weapon_damage(&mut self) -> Option<()> {
        let kind = self.number("damageType", 2)?;
        self.optional("weaponType", 32)?;
        self.optional("f92", 32)?;
        let overridden = self.flag("overrideDefaultDamage")?;
        self.flags(["hitEntityWeapon", "hitWeaponAmmoAttachment", "silenced"])?;
        self.number("f201", 1)?;
        self.number("damageFlags", 46)?;
        let action = self.flag("hasActionResult")?;
        if action {
            self.number("actionResultName", 32)?;
            self.number("actionResultId", 16)?;
            self.number("f124", 32)?;
            self.number("f120", 32)?;
            self.flag("f136")?;
            self.optional("f132", 32)?;
        } else {
            self.zero(&["actionResultName", "actionResultId", "f124", "f120", "f132"]);
            self.fields.push(("f136", Value::Flag(false)));
        }
        let (damage, scale) = if overridden {
            (
                self.bits.read(18)? as f32 / 10.0,
                unsigned_float(&mut self.bits, 20, 350.0)?,
            )
        } else {
            (0.0, 0.0)
        };
        self.float("weaponDamage", damage);
        self.float("f100", scale);
        let local = ["localPosX", "localPosY", "localPosZ"];
        let targeted = self.flag("isNetTargetPos")?;
        if targeted {
            let start = self.fields.len();
            self.signed(local, 13, 20.0)?;
            if kind < PED_HIT {
                self.fields.truncate(start);
            }
        } else if kind >= PED_HIT {
            self.zero(&local);
        }
        if kind == PLAYER_HIT {
            self.number("damageTime", 32)?;
            self.number("f184", 2)?;
            if action {
                self.id("hitGlobalId")?;
            } else {
                self.zero(&["hitGlobalId"]);
            }
            self.number("f156", 11)?;
            self.zero(&["parentGlobalId"]);
        } else {
            self.zero(&["damageTime", "f184", "f156"]);
            self.id("parentGlobalId")?;
            self.id("hitGlobalId")?;
        }
        if kind >= PED_HIT {
            self.optional("f140", 32)?;
            self.optional("f144", 32)?;
            self.number("f148", 6)?;
        } else {
            self.zero(&["f140", "f144", "f148"]);
            self.signed(local, 13, 20.0)?;
        }
        let vehicle = kind == VEHICLE_HIT && self.bits.read(1)? != 0;
        self.fields.push(("hasVehicleData", Value::Flag(vehicle)));
        if vehicle {
            self.number("tyreIndex", 4)?;
            self.number("suspensionIndex", 4)?;
        } else {
            self.zero(&["tyreIndex", "suspensionIndex"]);
        }
        self.number("f152", 32)?;
        self.flags(["f202", "f203", "f204", "f197", "f205", "f206"])?;
        let has_162 = self.bits.read(1)? != 0;
        if self.bits.read(1)? != 0 {
            self.number("f176", 8)?;
            self.number("f177", 3)?;
            self.number("f170", 32)?;
        } else {
            self.fields.push(("f176", Value::Number(255)));
            self.zero(&["f177", "f170"]);
        }
        if has_162 {
            self.number("f162", 16)?;
        } else {
            self.zero(&["f162"]);
        }
        Some(())
    }

    fn explosion(&mut self) -> Option<()> {
        self.number("f218", 16)?;
        self.id("f240")?;
        self.id("ownerNetId")?;
        self.id("f246")?;
        let negative = self.bits.read(1)? != 0;
        let kind = self.bits.read(6)? as i64;
        let kind = if negative { -kind } else { kind };
        self.fields.push(("explosionType", Value::Number(kind)));
        let scale = self.bits.read(8)? as f32 / 255.0;
        self.float("damageScale", scale);
        self.position(["posX", "posY", "posZ"], 22)?;
        let second = self.flag("f274")?;
        self.number("f120", 16)?;
        let shake = self.bits.read(8)? as f32 / 127.0;
        self.float("cameraShake", shake);
        self.flags(["isAudible", "f221", "isInvisible", "f142", "f273"])?;
        self.number("unkHash1436", 32)?;
        self.id("attachEntityId")?;
        self.number("f244", 5)?;
        self.signed(["unkX", "unkY", "unkZ"], 16, 1.1)?;
        self.bits.read(1)?;
        self.flags(["f223", "f225", "f226", "f276"])?;
        self.optional("f180", 32)?;
        self.optional("f184", 32)?;
        let place = ["posX256", "posY256", "posZ256"];
        if second {
            self.position(place, 31)?;
        } else {
            self.zero(&place);
        }
        let network_id = if self.flag("f272")? {
            self.number("f250", 16)?
        } else {
            self.zero(&["f250"]);
            0
        };
        if network_id != 0 {
            self.number("f248", 8)?;
        } else {
            self.zero(&["f248"]);
        }
        Some(())
    }

    fn projectile(&mut self) -> Option<()> {
        self.id("ownerId")?;
        self.hash("projectileHash")?;
        self.hash("weaponHash")?;
        let start = ["initialPositionX", "initialPositionY", "initialPositionZ"];
        self.signed(start, 32, 16_000.0)?;
        self.id("targetEntity")?;
        let fire = ["firePositionX", "firePositionY", "firePositionZ"];
        self.signed(fire, 16, 1.1)?;
        self.number("effectGroup", 5)?;
        self.flags(["f148", "f150"])?;
        let moving = ["unkX80", "unkY80", "unkZ80"];
        if self.flag("f149")? {
            self.signed(moving, 16, 400.0)?;
        } else {
            self.zero(&moving);
        }
        let thrown = self.flag("f136")?;
        let range = if self.bits.read(1)? != 0 {
            signed_float(&mut self.bits, 18, 8000.0)?
        } else {
            -1.0
        };
        self.float("f152", range);
        if thrown {
            self.hash("throwTaskSequence")?;
            self.flag("f151")?;
        } else {
            self.zero(&["throwTaskSequence"]);
            self.fields.push(("f151", Value::Flag(false)));
        }
        self.number("f146", 16).map(|_| ())
    }

    fn hash(&mut self, name: &'static str) -> Option<()> {
        let value = self.bits.read(32)? as u32 as i32;
        self.fields.push((name, Value::Number(value.into())));
        Some(())
    }

    fn respawn(&mut self) -> Option<()> {
        self.position(["posX", "posY", "posZ"], 19)?;
        self.hash("f80")?;
        self.id("f88")?;
        self.hash("f92")?;
        self.flags(["f96", "f97", "f99", "f100", "f101"])
    }

    fn stowed(&mut self) -> Option<()> {
        self.id("carrierId")?;
        self.id("vehicleId")?;
        self.id("carriableId")?;
        self.flag("f70")?;
        self.optional("f72", 32)?;
        self.number("f76", 32)?;
        self.signed(["posX", "posY", "posZ"], 32, 16_000.0)?;
        let heading = signed_float(&mut self.bits, 16, 200.0)?;
        self.float("f96", heading);
        self.flag("f100").map(|_| ())
    }
}

impl Event {
    pub(super) fn read(name: &str, reply: bool, data: &[u8]) -> Option<Option<Self>> {
        let mut reader = Reader {
            bits: BitReader::zero_filled(data),
            fields: Vec::new(),
        };
        let r = &mut reader;
        let callback: &'static [u8] = match (name, reply) {
            ("WEAPON_DAMAGE_EVENT", true) => {
                r.number("health", 14)?;
                r.number("time", 32)?;
                let extra = r.flag("f185")?;
                r.flag("f203")?;
                if extra {
                    r.number("f188", 5)?;
                } else {
                    r.zero(&["f188"]);
                }
                b"weaponDamageReply"
            }
            (RESPAWN, true) => {
                r.flag("respawnFailedResult")?;
                b"respawnPlayerPedReply"
            }
            (_, true) => return Some(None),
            ("WEAPON_DAMAGE_EVENT", _) => {
                r.weapon_damage()?;
                b"weaponDamageEvent"
            }
            (RESPAWN, _) => {
                r.respawn()?;
                b"respawnPlayerPedEvent"
            }
            ("EXPLOSION_EVENT", _) => {
                r.explosion()?;
                b"explosionEvent"
            }
            ("LIGHTNING_EVENT", _) => {
                r.number("f84", 3)?;
                let strength = unsigned_float(&mut r.bits, 10, 1.0)?;
                r.float("f88", strength);
                b"lightningEvent"
            }
            ("START_PROJECTILE_EVENT", _) => {
                r.projectile()?;
                b"startProjectileEvent"
            }
            (CLEAR_PED_TASKS, _) => {
                r.id("pedId")?;
                r.flag("immediately")?;
                b"clearPedTasksEvent"
            }
            ("NETWORK_END_LOOT_EVENT", _) => {
                r.id("targetId")?;
                r.flags(["f58", "f59"])?;
                r.number("f60", 3)?;
                b"endLootEvent"
            }
            ("NETWORK_SEND_CARRIABLE_UPDATE_CARRY_STATE_EVENT", _) => {
                r.id("carriableId")?;
                r.id("parentId")?;
                r.id("carrierId")?;
                b"sendCarriableUpdateCarryStateEvent"
            }
            ("NETWORK_CARRIABLE_VEHICLE_STOW_START_EVENT", _) => {
                r.id("carrierId")?;
                r.id("carriableId")?;
                r.id("vehicleId")?;
                b"carriableVehicleStowStartEvent"
            }
            ("NETWORK_CARRIABLE_VEHICLE_STOW_COMPLETE_EVENT", _) => {
                r.stowed()?;
                b"carriableVehicleStowCompleteEvent"
            }
            ("NETWORK_PICKUP_CARRIABLE_EVENT", _) => {
                r.id("carrierId")?;
                r.id("carriableId")?;
                r.flag("f60")?;
                r.id("parentId")?;
                b"pickupCarriableEvent"
            }
            ("NETWORK_PLACE_CARRIABLE_ONTO_PARENT_EVENT", _) => {
                r.id("carrierId")?;
                r.id("carriableId")?;
                r.id("parentId")?;
                r.number("f62", 4)?;
                r.flag("f63")?;
                r.optional("f64", 32)?;
                b"placeCarriableOntoParentEvent"
            }
            _ => return Some(None),
        };
        Some(Some(Self {
            name: callback,
            fields: reader.fields,
        }))
    }

    pub(super) fn callback(&self) -> &'static [u8] {
        self.name
    }

    pub(super) fn resolve(&mut self, targets: impl Iterator<Item = u16>) {
        if self.name != b"weaponDamageEvent" {
            return;
        }
        let Some((_, Value::Number(hit))) = self
            .fields
            .iter_mut()
            .find(|(name, _)| *name == "hitGlobalId")
        else {
            return;
        };
        let ids: Vec<u16> = if *hit == 0 {
            targets.collect()
        } else {
            vec![*hit as u16]
        };
        *hit = ids.first().copied().unwrap_or_default().into();
        self.fields.push(("hitGlobalIds", Value::Ids(ids)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::GameEvent;
    use super::*;

    fn packet(name: &str, reply: bool, fields: &[(usize, u64)]) -> Vec<u8> {
        let bits: Vec<bool> = fields
            .iter()
            .flat_map(|&(width, value)| (0..width).rev().map(move |bit| value >> bit & 1 != 0))
            .collect();
        let mut body = vec![1, 2, 0];
        body.extend(rage_hash(name.bytes()).to_le_bytes());
        body.extend([0, 0, u8::from(reply)]);
        body.extend(bits.chunks(8).map(|byte| {
            byte.iter().enumerate().fold(0, |value, (index, &bit)| {
                value | u8::from(bit) << (7 - index)
            })
        }));
        body
    }

    fn callback(body: &[u8]) -> (String, serde_json::Value) {
        let mut event = GameEvent::read_redm(body).unwrap();
        event.resolve_targets(|player| Some(player + 100));
        let (name, payload) = event.lua_callback(7).unwrap();
        let (sender, fields): (String, serde_json::Value) =
            rmp_serde::from_slice(&payload).unwrap();
        assert_eq!(sender, "7");
        (String::from_utf8(name.to_vec()).unwrap(), fields)
    }

    #[test]
    fn a_hit_names_the_player_it_was_sent_to() {
        let body = packet(
            "WEAPON_DAMAGE_EVENT",
            false,
            &[(2, 3), (1, 1), (32, 0xdead_beef), (1, 0), (1, 1), (4, 0)],
        );
        let (name, fields) = callback(&body);
        assert_eq!(name, "weaponDamageEvent");
        assert_eq!(fields["weaponType"], 0xdead_beef_u32);
        assert_eq!(fields["overrideDefaultDamage"], true);
        assert_eq!(fields["hitGlobalId"], 102);
        assert_eq!(fields["hitGlobalIds"], serde_json::json!([102]));
        assert_eq!(fields.as_object().unwrap().len(), 45);
    }

    #[test]
    fn carried_things_and_unknown_events() {
        let body = packet(
            "NETWORK_PICKUP_CARRIABLE_EVENT",
            false,
            &[(13, 5), (13, 6), (1, 1), (13, 7)],
        );
        let (name, fields) = callback(&body);
        assert_eq!(name, "pickupCarriableEvent");
        assert_eq!(
            fields,
            serde_json::json!({"carrierId": 5, "carriableId": 6, "f60": true, "parentId": 7})
        );
        let relayed = packet("NETWORK_PLAYER_WHISTLE_EVENT", false, &[]);
        assert!(
            GameEvent::read_redm(&relayed)
                .unwrap()
                .lua_callback(7)
                .is_none()
        );
        for refused in ["BLOW_UP_VEHICLE_EVENT", "VEHICLE_COMPONENT_CONTROL_EVENT"] {
            assert!(GameEvent::read_redm(&packet(refused, false, &[])).is_none());
        }
    }
}
