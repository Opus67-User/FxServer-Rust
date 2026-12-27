use serde::{Serialize, Serializer};

use super::{BitReader, CLEAR_PED_TASKS, RESPAWN, Scalar, signed_float, unsigned_float};

pub(super) const NAMES: &[&str] = &[
    "OBJECT_ID_FREED_EVENT",
    "OBJECT_ID_REQUEST_EVENT",
    "ARRAY_DATA_VERIFY_EVENT",
    "SCRIPT_ARRAY_DATA_VERIFY_EVENT",
    "REQUEST_CONTROL_EVENT",
    "GIVE_CONTROL_EVENT",
    "WEAPON_DAMAGE_EVENT",
    "REQUEST_PICKUP_EVENT",
    "REQUEST_MAP_PICKUP_EVENT",
    "GAME_CLOCK_EVENT",
    "GAME_WEATHER_EVENT",
    "RESPAWN_PLAYER_PED_EVENT",
    "GENERIC_COMPONENT_CONTROL_EVENT",
    "FIRE_EVENT",
    "FIRE_TRAIL_UPDATE_EVENT",
    "EXPLOSION_EVENT",
    "START_PROJECTILE_EVENT",
    "ALTER_WANTED_LEVEL_EVENT",
    "NETWORK_WANTED_EVENT",
    "CHANGE_RADIO_STATION_EVENT",
    "RAGDOLL_REQUEST_EVENT",
    "PLAYER_CARD_STAT_EVENT",
    "DOOR_BREAK_EVENT",
    "SCRIPTED_GAME_EVENT",
    "REMOTE_SCRIPT_INFO_EVENT",
    "REMOTE_SCRIPT_LEAVE_EVENT",
    "MARK_AS_NO_LONGER_NEEDED_EVENT",
    "CONVERT_TO_SCRIPT_ENTITY_EVENT",
    "CLEAR_AREA_EVENT",
    "CLEAR_VOLUME_EVENT",
    "INCIDENT_EVENT",
    "INCIDENT_ENTITY_EVENT",
    "GIVE_PED_SCRIPTED_TASK_EVENT",
    "GIVE_PED_SEQUENCE_TASK_EVENT",
    "NETWORK_CLEAR_PED_TASKS_EVENT",
    "NETWORK_IGNITE_BOMB_EVENT",
    "NETWORK_SOUND_CAR_HORN_EVENT",
    "NETWORK_ENTITY_AREA_STATUS_EVENT",
    "NETWORK_GARAGE_OCCUPIED_STATUS_EVENT",
    "PED_SPEECH_CREATE_EVENT",
    "PED_SPEECH_PLAY_EVENT",
    "PED_SPEECH_STOP_EVENT",
    "PED_SPEECH_ASSIGN_VOICE_EVENT",
    "SCRIPT_ENTITY_STATE_CHANGE_EVENT",
    "NETWORK_PLAY_SCRIPT_SOUND_EVENT",
    "NETWORK_PLAY_AUDIO_ENTITY_SOUND_EVENT",
    "NETWORK_STOP_SCRIPT_SOUND_EVENT",
    "NETWORK_STOP_AUDIO_ENTITY_SOUND_EVENT",
    "NETWORK_TRAIN_REQUEST_EVENT",
    "NETWORK_INCREMENT_STAT_EVENT",
    "MODIFY_VEHICLE_LOCK_WORD_STATE_DATA",
    "INCAPACITATED_REVIVE_EVENT",
    "INCAPACITATED_EXECUTE_EVENT",
    "REQUEST_PHONE_EXPLOSION_EVENT",
    "REQUEST_DETACHMENT_EVENT",
    "KICK_VOTES_EVENT",
    "GIVE_PICKUP_REWARDS_EVENT",
    "NETWORK_SPECIAL_FIRE_EQUIPPED_WEAPON",
    "NETWORK_RESPONDED_TO_THREAT_EVENT",
    "NETWORK_SHOUT_TARGET_POSITION_EVENT",
    "PICKUP_DESTROYED_EVENT",
    "NETWORK_CHECK_EXE_SIZE_EVENT",
    "NETWORK_PTFX_EVENT",
    "NETWORK_PED_SEEN_DEAD_PED_EVENT",
    "NETWORK_CHECK_CODE_CRCS_EVENT",
    "PED_PLAY_PAIN_EVENT",
    "ADD_OR_REMOVE_PED_FROM_PEDGROUP_EVENT",
    "NETWORK_START_PED_HOGTIE_EVENT",
    "NETWORK_SEND_PED_LASSO_ATTACH_EVENT",
    "NETWORK_SEND_PED_LASSO_DETTACH_EVENT",
    "NETWORK_BOLAS_HIT_EVENT",
    "NETWORK_SEND_CARRIABLE_UPDATE_CARRY_STATE_EVENT",
    "REQUEST_CONTROL_REQUESTER_EVENT",
    "NETWORK_VOLUME_LOCK_REQUEST_EVENT",
    "NETWORK_VOLUME_LOCK_REQUEST_FAILURE_EVENT",
    "NETWORK_VOLUME_LOCK_KEEP_ALIVE_EVENT",
    "NETWORK_VOLUME_LOCK_MOVE_EVENT",
    "NETWORK_VOLUME_LOCK_ATTACH_EVENT",
    "NETWORK_VOLUME_LOCK_DETACH_EVENT",
    "NETWORK_VOLUME_LOCK_RESIZE_EVENT",
    "NETWORK_VOLUME_LOCK_RELEASE_EVENT",
    "NETWORK_VOLUME_LOCK_DATA_EVENT",
    "NETWORK_MAKE_WITNESS_EVENT",
    "NETWORK_REMOVE_WITNESS_EVENT",
    "NETWORK_GANG_INVITE_PLAYER_EVENT",
    "NETWORK_GANG_INVITE_RESPONSE_EVENT",
    "NETWORK_GANG_INVITE_CANCEL_EVENT",
    "NETWORK_GANG_JOIN_REQUEST_EVENT",
    "NETWORK_REQUEST_CONVERT_TO_SCRIPT_ENTITY_EVENT",
    "NETWORK_REGISTER_CRIME_EVENT",
    "NETWORK_CRIME_REPORT_EVENT",
    "NETWORK_START_LOOT_EVENT",
    "NETWORK_NEW_BUG_EVENT",
    "REPORT_MYSELF_EVENT",
    "REPORT_CASH_SPAWN_EVENT",
    "NETWORK_CHEST_REQUEST_EVENT",
    "NETWORK_CHEST_DATA_CHANGE_EVENT",
    "NETWORK_CHEST_RELEASE_EVENT",
    "NETWORK_CLEAR_GANG_BOUNTY_EVENT",
    "NETWORK_PLAYER_REQUEST_CONTENTION_EVENT",
    "NETWORK_START_FALLBACK_CARRY_ACTION_EVENT",
    "NETWORK_GIVE_ENERGY_EVENT",
    "REQUEST_IS_VOLUME_EMPTY",
    "NETWORK_DOOR_STATE_CHANGE",
    "NETWORK_STAMINA_COST_EVENT",
    "NETWORK_REMOVE_DOOR",
    "SCRIPT_COMMAND_EVENT",
    "NETWORK_KNOCK_PED_OFF_VEHICLE_EVENT",
    "NETWORK_SPAWN_SEARCH_EVENT",
    "NETWORK_ROPE_WORLD_STATE_DATA_BREAK_EVENT",
    "NETWORK_PLAYER_HAT_EVENT",
    "NETWORK_CRIME_SCENE_EVENT",
    "NETWORK_POINT_OF_INTEREST_EVENT",
    "NETWORK_DESTROY_VEHICLE_LOCK_EVENT",
    "NETWORK_APPLY_REACTION_EVENT",
    "NETWORK_START_LOOT_ALIVE_EVENT",
    "NETWORK_SET_ENTITY_GHOST_WITH_PLAYER_EVENT",
    "NETWORK_COMBAT_DIRECTOR_EVENT",
    "NETWORK_MELEE_ARBITRATION_FAIL_EVENT",
    "NETWORK_PED_WHISTLE_EVENT",
    "NETWORK_PED_MOTIVATION_CHANGE_EVENT",
    "NETWORK_PED_SHARED_TARGETING_EVENT",
    "NETWORK_REQUEST_COMBAT_GESTURE",
    "LIGHTNING_EVENT",
    "PED_TRIGGER_BULLET_FLINCH_EVENT",
    "PED_TRIGGER_EXPLOSION_FLINCH_EVENT",
    "NETWORK_PLAYER_WHISTLE_EVENT",
    "NETWORK_PLAYER_SPURRING_EVENT",
    "NETWORK_PLAYER_HORSE_TAMING_CALLOUT_EVENT",
    "CONVERSATION_EVENT",
    "NETWORK_END_LOOT_EVENT",
    "NETWORK_PICKUP_CARRIABLE_EVENT",
    "NETWORK_PLACE_CARRIABLE_ONTO_PARENT_EVENT",
    "PLAY_DEAD_EVENT",
    "NETWORK_PLAYER_HORSE_SHOT_EVENT",
    "ANIM_SCENE_ABORT_ENTITY_EVENT",
    "NETWORK_REQUEST_ASSET_DETACHMENT",
    "NETWORK_CARRIABLE_VEHICLE_STOW_START_EVENT",
    "NETWORK_CARRIABLE_VEHICLE_STOW_COMPLETE_EVENT",
    "NETWORK_UPDATE_ANIMATED_VEHICLE_PROP_EVENT",
    "NETWORK_SET_CARRYING_FLAG_FOR_ENTITY",
    "NETWORK_BOUNTY_HUNT_EVENT",
    "NETWORK_DEBUG_REQUEST_ENTITY_POSITION",
    "NETWORK_REMOVE_PROP_OWNERSHIP",
    "NETWORK_DUMP_CARRIABLE_OFF_MOUNT_EVENT",
    "NETWORK_FORCE_IN_SCOPE_FOR_DUPLICATE_OBJECT_OWNER",
];

const OBJECT_ID: usize = 13;
const DAMAGE: &str = "WEAPON_DAMAGE_EVENT";

#[derive(Serialize)]
#[serde(untagged)]
enum Value {
    Flag(bool),
    Number(u64),
    Signed(i32),
    Real(Scalar),
    Ids(Vec<u16>),
}

pub(super) struct Callback {
    pub(super) name: &'static [u8],
    fields: Vec<(&'static str, Value)>,
}

impl Serialize for Callback {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.fields.iter().map(|(name, value)| (name, value)))
    }
}

impl Callback {
    pub(super) fn read(event: &str, reply: bool, data: &[u8]) -> Option<Self> {
        let mut payload = Payload {
            bits: BitReader::zero_filled(data),
            fields: Vec::new(),
        };
        let name: &[u8] = match (event, reply) {
            (DAMAGE, true) => {
                payload.damage_reply()?;
                b"weaponDamageReply"
            }
            (RESPAWN, true) => {
                payload.flag("respawnFailedResult")?;
                b"respawnPlayerPedReply"
            }
            (_, true) => return None,
            (DAMAGE, _) => {
                payload.damage()?;
                b"weaponDamageEvent"
            }
            (RESPAWN, _) => {
                payload.respawn()?;
                b"respawnPlayerPedEvent"
            }
            ("EXPLOSION_EVENT", _) => {
                payload.explosion()?;
                b"explosionEvent"
            }
            ("LIGHTNING_EVENT", _) => {
                payload.number("f84", 3)?;
                payload.unsigned("f88", 10, 1.0)?;
                b"lightningEvent"
            }
            ("START_PROJECTILE_EVENT", _) => {
                payload.projectile()?;
                b"startProjectileEvent"
            }
            (CLEAR_PED_TASKS, _) => {
                payload.id("pedId")?;
                payload.flag("immediately")?;
                b"clearPedTasksEvent"
            }
            ("NETWORK_END_LOOT_EVENT", _) => {
                payload.id("targetId")?;
                payload.flags(["f58", "f59"])?;
                payload.number("f60", 3)?;
                b"endLootEvent"
            }
            ("NETWORK_SEND_CARRIABLE_UPDATE_CARRY_STATE_EVENT", _) => {
                payload.ids(["carriableId", "parentId", "carrierId"])?;
                b"sendCarriableUpdateCarryStateEvent"
            }
            ("NETWORK_CARRIABLE_VEHICLE_STOW_START_EVENT", _) => {
                payload.ids(["carrierId", "carriableId", "vehicleId"])?;
                b"carriableVehicleStowStartEvent"
            }
            ("NETWORK_CARRIABLE_VEHICLE_STOW_COMPLETE_EVENT", _) => {
                payload.stow_complete()?;
                b"carriableVehicleStowCompleteEvent"
            }
            ("NETWORK_PICKUP_CARRIABLE_EVENT", _) => {
                payload.ids(["carrierId", "carriableId"])?;
                payload.flag("f60")?;
                payload.id("parentId")?;
                b"pickupCarriableEvent"
            }
            ("NETWORK_PLACE_CARRIABLE_ONTO_PARENT_EVENT", _) => {
                payload.ids(["carrierId", "carriableId", "parentId"])?;
                payload.number("f62", 4)?;
                payload.flag("f63")?;
                payload.optional("f64")?;
                b"placeCarriableOntoParentEvent"
            }
            _ => return None,
        };
        let mut fields = payload.fields;
        if data.is_empty() {
            for (_, value) in &mut fields {
                match value {
                    Value::Flag(flag) => *flag = false,
                    Value::Ids(ids) => ids.clear(),
                    _ => *value = Value::Number(0),
                }
            }
        }
        Some(Self { name, fields })
    }

    pub(super) fn resolve(&mut self, targets: impl Iterator<Item = u16>) {
        let mut hit = None;
        let mut hits = None;
        for (name, value) in &mut self.fields {
            match (*name, value) {
                ("hitGlobalId", Value::Number(id)) => hit = Some(id),
                ("hitGlobalIds", Value::Ids(ids)) => hits = Some(ids),
                _ => {}
            }
        }
        let (Some(hit), Some(hits)) = (hit, hits) else {
            return;
        };
        if *hit != 0 {
            return;
        }
        for id in targets {
            if !hits.contains(&id) {
                hits.push(id);
            }
        }
        *hit = hits.first().copied().unwrap_or_default().into();
    }
}

struct Payload<'a> {
    bits: BitReader<'a>,
    fields: Vec<(&'static str, Value)>,
}

impl Payload<'_> {
    fn bit(&mut self) -> Option<bool> {
        Some(self.bits.read(1)? != 0)
    }

    fn flag(&mut self, name: &'static str) -> Option<bool> {
        let value = self.bit()?;
        self.fields.push((name, Value::Flag(value)));
        Some(value)
    }

    fn flags<const N: usize>(&mut self, names: [&'static str; N]) -> Option<()> {
        for name in names {
            self.flag(name)?;
        }
        Some(())
    }

    fn number(&mut self, name: &'static str, width: usize) -> Option<u64> {
        let value = self.bits.read(width)?;
        self.fields.push((name, Value::Number(value)));
        Some(value)
    }

    fn signed_word(&mut self, name: &'static str) -> Option<()> {
        let value = self.bits.read(32)? as i32;
        self.fields.push((name, Value::Signed(value)));
        Some(())
    }

    fn optional(&mut self, name: &'static str) -> Option<()> {
        let width = if self.bit()? { 32 } else { 0 };
        self.number(name, width)?;
        Some(())
    }

    fn id(&mut self, name: &'static str) -> Option<u64> {
        self.number(name, OBJECT_ID)
    }

    fn ids<const N: usize>(&mut self, names: [&'static str; N]) -> Option<()> {
        for name in names {
            self.id(name)?;
        }
        Some(())
    }

    fn real(&mut self, name: &'static str, value: f32) {
        self.fields.push((name, Value::Real(Scalar(value))));
    }

    fn unsigned(&mut self, name: &'static str, width: usize, range: f32) -> Option<()> {
        let value = unsigned_float(&mut self.bits, width, range)?;
        self.real(name, value);
        Some(())
    }

    fn signed(&mut self, name: &'static str, width: usize, range: f32) -> Option<()> {
        let value = signed_float(&mut self.bits, width, range)?;
        self.real(name, value);
        Some(())
    }

    fn vector(&mut self, names: [&'static str; 3], width: usize, range: f32) -> Option<()> {
        for name in names {
            self.signed(name, width, range)?;
        }
        Some(())
    }

    fn position(&mut self, [x, y, z]: [&'static str; 3], width: usize) -> Option<()> {
        self.signed(x, width, 27648.0)?;
        self.signed(y, width, 27648.0)?;
        let height = unsigned_float(&mut self.bits, width, 4416.0)? - 1700.0;
        self.real(z, height);
        Some(())
    }

    fn zeros<const N: usize>(&mut self, names: [&'static str; N]) {
        self.fields
            .extend(names.map(|name| (name, Value::Number(0))));
    }

    fn cleared<const N: usize>(&mut self, names: [&'static str; N]) {
        self.fields
            .extend(names.map(|name| (name, Value::Flag(false))));
    }

    fn damage_reply(&mut self) -> Option<()> {
        self.number("health", 14)?;
        self.number("time", 32)?;
        let detailed = self.flag("f185")?;
        self.flag("f203")?;
        self.number("f188", if detailed { 5 } else { 0 })?;
        Some(())
    }

    fn respawn(&mut self) -> Option<()> {
        self.position(["posX", "posY", "posZ"], 19)?;
        self.signed_word("f80")?;
        self.id("f88")?;
        self.signed_word("f92")?;
        self.flags(["f96", "f97", "f99", "f100", "f101"])
    }

    fn stow_complete(&mut self) -> Option<()> {
        self.ids(["carrierId", "vehicleId", "carriableId"])?;
        self.flag("f70")?;
        self.optional("f72")?;
        self.number("f76", 32)?;
        self.vector(["posX", "posY", "posZ"], 32, 16000.0)?;
        self.signed("f96", 16, 200.0)?;
        self.flag("f100")?;
        Some(())
    }

    fn explosion(&mut self) -> Option<()> {
        self.number("f218", 16)?;
        self.ids(["f240", "ownerNetId", "f246"])?;
        let negative = self.bit()?;
        let kind = self.bits.read(6)? as i32;
        self.fields.push((
            "explosionType",
            Value::Signed(if negative { -kind } else { kind }),
        ));
        self.unsigned("damageScale", 8, 1.0)?;
        self.position(["posX", "posY", "posZ"], 22)?;
        let precise = self.flag("f274")?;
        self.number("f120", 16)?;
        let shake = self.bits.read(8)? as f32 / 127.0;
        self.real("cameraShake", shake);
        self.flags(["isAudible", "f221", "isInvisible", "f142", "f273"])?;
        self.number("unkHash1436", 32)?;
        self.id("attachEntityId")?;
        self.number("f244", 5)?;
        self.vector(["unkX", "unkY", "unkZ"], 16, 1.1)?;
        self.bit()?;
        self.flags(["f223", "f225", "f226", "f276"])?;
        self.optional("f180")?;
        self.optional("f184")?;
        let position = ["posX256", "posY256", "posZ256"];
        if precise {
            self.position(position, 31)?;
        } else {
            self.zeros(position);
        }
        let networked = self.flag("f272")?;
        let network_id = self.number("f250", if networked { 16 } else { 0 })?;
        self.number("f248", if network_id != 0 { 8 } else { 0 })?;
        Some(())
    }

    fn projectile(&mut self) -> Option<()> {
        self.id("ownerId")?;
        self.signed_word("projectileHash")?;
        self.signed_word("weaponHash")?;
        self.vector(
            ["initialPositionX", "initialPositionY", "initialPositionZ"],
            32,
            16000.0,
        )?;
        self.id("targetEntity")?;
        self.vector(["firePositionX", "firePositionY", "firePositionZ"], 16, 1.1)?;
        self.number("effectGroup", 5)?;
        self.flags(["f148", "f150"])?;
        let velocity = ["unkX80", "unkY80", "unkZ80"];
        if self.flag("f149")? {
            self.vector(velocity, 16, 400.0)?;
        } else {
            self.zeros(velocity);
        }
        let thrown = self.flag("f136")?;
        if self.bit()? {
            self.signed("f152", 18, 8000.0)?;
        } else {
            self.real("f152", -1.0);
        }
        if thrown {
            self.signed_word("throwTaskSequence")?;
            self.flag("f151")?;
        } else {
            self.zeros(["throwTaskSequence"]);
            self.cleared(["f151"]);
        }
        self.number("f146", 16)?;
        Some(())
    }

    fn damage(&mut self) -> Option<()> {
        let kind = self.number("damageType", 2)?;
        self.optional("weaponType")?;
        self.optional("f92")?;
        let overridden = self.flag("overrideDefaultDamage")?;
        self.flags(["hitEntityWeapon", "hitWeaponAmmoAttachment", "silenced"])?;
        self.number("f201", 1)?;
        let flags = self.bits.read(32)? | self.bits.read(14)? << 32;
        self.fields.push(("damageFlags", Value::Number(flags)));
        let action = self.flag("hasActionResult")?;
        if action {
            self.number("actionResultName", 32)?;
            self.number("actionResultId", 16)?;
            self.number("f124", 32)?;
            self.number("f120", 32)?;
            self.flag("f136")?;
            self.optional("f132")?;
        } else {
            self.zeros(["actionResultName", "actionResultId", "f124", "f120", "f132"]);
            self.cleared(["f136"]);
        }
        if overridden {
            let damage = self.bits.read(18)? as f32 / 10.0;
            self.real("weaponDamage", damage);
            self.unsigned("f100", 20, 350.0)?;
        } else {
            self.zeros(["weaponDamage", "f100"]);
        }
        let mut local = [0.0; 3];
        if self.flag("isNetTargetPos")? {
            local = self.local_position()?;
        }
        let hit = if kind == 3 {
            self.number("damageTime", 32)?;
            self.number("f184", 2)?;
            self.zeros(["parentGlobalId"]);
            let hit = self.number("hitGlobalId", if action { OBJECT_ID } else { 0 })?;
            self.number("f156", 11)?;
            hit
        } else {
            self.zeros(["damageTime", "f184", "f156"]);
            self.id("parentGlobalId")?;
            self.id("hitGlobalId")?
        };
        let hits = if hit == 0 { vec![] } else { vec![hit as u16] };
        self.fields.push(("hitGlobalIds", Value::Ids(hits)));
        if kind >= 2 {
            self.optional("f140")?;
            self.optional("f144")?;
            self.number("f148", 6)?;
        } else {
            self.zeros(["f140", "f144", "f148"]);
            local = self.local_position()?;
        }
        for (name, value) in ["localPosX", "localPosY", "localPosZ"]
            .into_iter()
            .zip(local)
        {
            self.real(name, value);
        }
        let vehicle = kind == 1 && self.bit()?;
        self.fields.push(("hasVehicleData", Value::Flag(vehicle)));
        let width = if vehicle { 4 } else { 0 };
        self.number("tyreIndex", width)?;
        self.number("suspensionIndex", width)?;
        self.number("f152", 32)?;
        self.flags(["f202", "f203", "f204", "f197", "f205", "f206"])?;
        let has_162 = self.bit()?;
        if self.bit()? {
            self.number("f176", 8)?;
            self.number("f177", 3)?;
            self.number("f170", 32)?;
        } else {
            self.fields.push(("f176", Value::Number(255)));
            self.zeros(["f177", "f170"]);
        }
        self.number("f162", if has_162 { 16 } else { 0 })?;
        Some(())
    }

    fn local_position(&mut self) -> Option<[f32; 3]> {
        Some([
            signed_float(&mut self.bits, 13, 20.0)?,
            signed_float(&mut self.bits, 13, 20.0)?,
            signed_float(&mut self.bits, 13, 20.0)?,
        ])
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value};

    use super::*;

    #[test]
    fn redm_events_match_values_from_the_public_cfx_parser() {
        let cases = include_str!("../../../../tests/fixtures/redm-events.tsv");
        for case in cases.lines() {
            let [event, reply, data, expected] =
                <[&str; 4]>::try_from(case.split('\t').collect::<Vec<_>>()).unwrap();
            let data: Vec<u8> = (0..data.len())
                .step_by(2)
                .map(|start| u8::from_str_radix(&data[start..start + 2], 16).unwrap())
                .collect();
            let callback = Callback::read(event, reply == "1", &data).unwrap();
            let bytes = rmp_serde::to_vec_named(&callback).unwrap();
            let actual: Map<String, Value> = rmp_serde::from_slice(&bytes).unwrap();
            let expected: Map<String, Value> = serde_json::from_str(expected).unwrap();
            assert_eq!(actual.len(), expected.len(), "{event}");
            for (name, expected) in expected {
                let actual = &actual[&name];
                let same = match (actual.as_f64(), expected.as_f64()) {
                    (Some(actual), Some(expected)) => actual as f32 == expected as f32,
                    _ => *actual == expected,
                };
                assert!(same, "{event} {name}: {actual} instead of {expected}");
            }
        }
    }
}
