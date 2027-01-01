mod gameplay;
mod particles;
mod redm;
mod scene;

use serde::{Serialize, Serializer};

use crate::{config::StartupState, hash::rage_hash};

use super::codec::BitReader;
pub(in crate::server) use gameplay::Hit;
use scene::SceneEvent;

pub(in crate::server) const MESSAGE: &str = "msgNetGameEventV2";

const VEHICLE_COMPONENT_CONTROL: &str = "VEHICLE_COMPONENT_CONTROL_EVENT";
const PED_TASK: &str = "GIVE_PED_SCRIPTED_TASK_EVENT";
const EXPLOSION: &str = "EXPLOSION_EVENT";
const PROJECTILE: &str = "START_PROJECTILE_EVENT";
const PARTICLES: &str = "NETWORK_PTFX_EVENT";
const RESPAWN: &str = "RESPAWN_PLAYER_PED_EVENT";
const CLEAR_PED_TASKS: &str = "NETWORK_CLEAR_PED_TASKS_EVENT";

pub(in crate::server) struct GameEvent<'a> {
    targets: &'a [[u8; 2]],
    event: &'a [u8],
    pub(in crate::server) name: &'static str,
    pub(super) vehicle: Option<u16>,
    vehicle_control: Option<VehicleControl>,
    clear_ped_tasks: Option<ClearPedTasks>,
    extra: Option<ExtraEvent>,
    scene: Option<SceneEvent>,
}

struct Packet<'a> {
    targets: &'a [[u8; 2]],
    event: &'a [u8],
    hash: u32,
    is_reply: u8,
    data: &'a [u8],
}

impl<'a> Packet<'a> {
    fn read(body: &'a [u8]) -> Option<Self> {
        let (&count, body) = body.split_first()?;
        let (targets, event) = body.split_at_checked(usize::from(count) * 2)?;
        let (header, data) = event.split_first_chunk::<7>()?;
        let is_reply = header[6];
        if is_reply > 1 || data.len() > 1025 {
            return None;
        }
        Some(Self {
            targets: targets.as_chunks::<2>().0,
            event,
            hash: u32::from_le_bytes(header[..4].try_into().ok()?),
            is_reply,
            data,
        })
    }
}

impl<'a> GameEvent<'a> {
    pub(in crate::server) const RELAY_ONLY: &'static [&'static str] = &[
        "OBJECT_ID_FREED_EVENT",
        "OBJECT_ID_REQUEST_EVENT",
        "ARRAY_DATA_VERIFY_EVENT",
        "SCRIPT_ARRAY_DATA_VERIFY_EVENT",
        "GIVE_CONTROL_EVENT",
        "REQUEST_PICKUP_EVENT",
        "REQUEST_MAP_PICKUP_EVENT",
        "GAME_CLOCK_EVENT",
        "GAME_WEATHER_EVENT",
        "ALTER_WANTED_LEVEL_EVENT",
        "CHANGE_RADIO_STATION_EVENT",
        "RAGDOLL_REQUEST_EVENT",
        "PLAYER_TAUNT_EVENT",
        "PLAYER_CARD_STAT_EVENT",
        "DOOR_BREAK_EVENT",
        "SCRIPTED_GAME_EVENT",
        "REMOTE_SCRIPT_INFO_EVENT",
        "REMOTE_SCRIPT_LEAVE_EVENT",
        "MARK_AS_NO_LONGER_NEEDED_EVENT",
        "CONVERT_TO_SCRIPT_ENTITY_EVENT",
        "SCRIPT_WORLD_STATE_EVENT",
        "CLEAR_AREA_EVENT",
        "CLEAR_RECTANGLE_AREA_EVENT",
        "INCIDENT_ENTITY_EVENT",
        "GIVE_PED_SEQUENCE_TASK_EVENT",
        "NETWORK_START_PED_ARREST_EVENT",
        "NETWORK_START_PED_UNCUFF_EVENT",
        "NETWORK_SOUND_CAR_HORN_EVENT",
        "NETWORK_ENTITY_AREA_STATUS_EVENT",
        "NETWORK_GARAGE_OCCUPIED_STATUS_EVENT",
        "PED_CONVERSATION_LINE_EVENT",
        "NETWORK_STOP_SOUND_EVENT",
        "NETWORK_PLAY_AIRDEFENSE_FIRE_EVENT",
        "NETWORK_AUDIO_BARK_EVENT",
        "NETWORK_BANK_REQUEST_EVENT",
        "REQUEST_DOOR_EVENT",
        "NETWORK_TRAIN_REPORT_EVENT",
        "NETWORK_TRAIN_REQUEST_EVENT",
        "NETWORK_INCREMENT_STAT_EVENT",
        "MODIFY_VEHICLE_LOCK_WORD_STATE_DATA",
        "MODIFY_PTFX_WORD_STATE_DATA_SCRIPTED_EVOLVE_EVENT",
        "REQUEST_DETACHMENT_EVENT",
        "KICK_VOTES_EVENT",
        "GIVE_PICKUP_REWARDS_EVENT",
        "NETWORK_CRC_HASH_CHECK_EVENT",
        "NETWORK_SPECIAL_FIRE_EQUIPPED_WEAPON",
        "NETWORK_RESPONDED_TO_THREAT_EVENT",
        "NETWORK_SHOUT_TARGET_POSITION",
        "VOICE_DRIVEN_MOUTH_MOVEMENT_FINISHED_EVENT",
        "PICKUP_DESTROYED_EVENT",
        "UPDATE_PLAYER_SCARS_EVENT",
        "NETWORK_CHECK_EXE_SIZE_EVENT",
        "NETWORK_PED_SEEN_DEAD_PED_EVENT",
        "REMOVE_STICKY_BOMB_EVENT",
        "NETWORK_CHECK_CODE_CRCS_EVENT",
        "INFORM_SILENCED_GUNSHOT_EVENT",
        "PED_PLAY_PAIN_EVENT",
        "CACHE_PLAYER_HEAD_BLEND_DATA_EVENT",
        "REMOVE_PED_FROM_PEDGROUP_EVENT",
        "REPORT_MYSELF_EVENT",
        "REPORT_CASH_SPAWN_EVENT",
        "ACTIVATE_VEHICLE_SPECIAL_ABILITY_EVENT",
        "BLOCK_WEAPON_SELECTION",
        "NETWORK_CHECK_CATALOG_CRC",
        "UPDATE_PROJECTILE_TARGET_EVENT",
        "REMOVE_PROJECTILE_ENTITY_EVENT",
        "BREAK_PROJECTILE_TARGET_LOCK_EVENT",
    ];

    pub(super) fn read(body: &'a [u8], object_id_bits: usize, game_build: u16) -> Option<Self> {
        let Packet {
            targets,
            event,
            hash,
            is_reply,
            data,
        } = Packet::read(body)?;
        static NAMES: std::sync::LazyLock<std::collections::HashMap<u32, &'static str>> =
            std::sync::LazyLock::new(|| {
                [
                    "REQUEST_CONTROL_EVENT",
                    "GIVE_WEAPON_EVENT",
                    "REMOVE_WEAPON_EVENT",
                    "REMOVE_ALL_WEAPONS_EVENT",
                    "WEAPON_DAMAGE_EVENT",
                    "START_PROJECTILE_EVENT",
                    "EXPLOSION_EVENT",
                    "FIRE_EVENT",
                    VEHICLE_COMPONENT_CONTROL,
                    CLEAR_PED_TASKS,
                    RESPAWN,
                    PED_TASK,
                    PARTICLES,
                    "NETWORK_PLAY_SOUND_EVENT",
                    "REQUEST_PHONE_EXPLOSION_EVENT",
                    "SCRIPT_ENTITY_STATE_CHANGE_EVENT",
                    scene::REQUEST,
                    scene::START,
                    scene::UPDATE,
                    scene::STOP,
                ]
                .into_iter()
                .chain(GameEvent::RELAY_ONLY.iter().copied())
                .map(|name| (rage_hash(name.bytes()), name))
                .collect()
            });
        let name = *NAMES.get(&hash)?;
        let vehicle = if name == "REQUEST_CONTROL_EVENT" {
            if is_reply != 0 {
                return None;
            }
            Some(BitReader::new(data).read(object_id_bits)? as u16)
        } else {
            None
        };
        let vehicle_control = if name == VEHICLE_COMPONENT_CONTROL {
            Some(VehicleControl::read(is_reply != 0, data, object_id_bits)?)
        } else {
            None
        };
        let clear_ped_tasks = if name == CLEAR_PED_TASKS && is_reply == 0 {
            let mut bits = BitReader::zero_filled(data);
            Some(ClearPedTasks {
                ped_id: bits.read(object_id_bits)? as u16,
                immediately: bits.read(1)? != 0,
            })
        } else {
            None
        };
        let scene = if matches!(
            name,
            scene::REQUEST | scene::START | scene::UPDATE | scene::STOP
        ) {
            if is_reply != 0 {
                return None;
            }
            Some(SceneEvent::read(name, data, object_id_bits, game_build)?)
        } else {
            None
        };
        Some(Self {
            targets,
            event,
            name,
            vehicle,
            vehicle_control,
            clear_ped_tasks,
            extra: match (name, is_reply) {
                ("WEAPON_DAMAGE_EVENT", _)
                | (
                    "GIVE_WEAPON_EVENT"
                    | "REMOVE_WEAPON_EVENT"
                    | "REMOVE_ALL_WEAPONS_EVENT"
                    | "FIRE_EVENT"
                    | "EXPLOSION_EVENT"
                    | "START_PROJECTILE_EVENT",
                    0,
                ) => Some(ExtraEvent::Gameplay(gameplay::Gameplay::read(
                    name,
                    is_reply != 0,
                    data,
                    object_id_bits,
                    game_build,
                )?)),
                (RESPAWN, _) => Some(ExtraEvent::Respawn(Respawn::read(
                    is_reply != 0,
                    data,
                    object_id_bits,
                )?)),
                (PED_TASK, 0) => {
                    let mut bits = BitReader::zero_filled(data);
                    Some(ExtraEvent::PedTask {
                        entity_net_id: bits.read(16)? as u16,
                        task_id: bits.read(10)? as u16,
                    })
                }
                (PARTICLES, 0) => Some(ExtraEvent::Particles(particles::Effect::read(
                    data,
                    object_id_bits,
                )?)),
                _ => None,
            },
            scene,
        })
    }

    pub(super) fn read_redm(body: &'a [u8]) -> Option<Self> {
        let packet = Packet::read(body)?;
        let name = redm::event_name(packet.hash)?;
        Some(Self {
            targets: packet.targets,
            event: packet.event,
            name,
            vehicle: None,
            vehicle_control: None,
            clear_ped_tasks: None,
            extra: redm::Event::read(name, packet.is_reply != 0, packet.data)?
                .map(ExtraEvent::Redm),
            scene: None,
        })
    }

    pub(super) fn resolve_targets(&mut self, ped: impl Fn(u16) -> Option<u16>) {
        let peds = self
            .targets
            .iter()
            .filter_map(|id| ped(u16::from_le_bytes(*id)));
        match &mut self.extra {
            Some(ExtraEvent::Gameplay(event)) => event.resolve(peds),
            Some(ExtraEvent::Redm(event)) => event.resolve(peds),
            _ => {}
        }
    }

    pub(in crate::server) fn target_ids(&self) -> Vec<u16> {
        let mut ids: Vec<_> = self
            .targets
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub(super) fn reaches_unseen(&self) -> bool {
        matches!(
            self.name,
            "WEAPON_DAMAGE_EVENT"
                | "EXPLOSION_EVENT"
                | "FIRE_EVENT"
                | "REQUEST_CONTROL_EVENT"
                | "GIVE_CONTROL_EVENT"
                | VEHICLE_COMPONENT_CONTROL
        )
    }

    pub(super) fn wanted_vehicle(&self) -> Option<u16> {
        self.vehicle.or(match &self.vehicle_control {
            Some(VehicleControl::Request(wanted)) if wanted.request => {
                Some(wanted.vehicle_global_id)
            }
            _ => None,
        })
    }

    pub(super) fn hit(&self, ped: u16, owned: impl Fn(u16) -> bool) -> Option<Hit> {
        match &self.extra {
            Some(ExtraEvent::Gameplay(event)) => event.hit(ped, owned),
            _ => None,
        }
    }

    pub(super) fn bullet_hit(&self, ped: u16) -> Option<u32> {
        match &self.extra {
            Some(ExtraEvent::Gameplay(event)) => event.bullet_hit(ped),
            _ => None,
        }
    }

    pub(super) fn weapons(&self) -> Vec<u32> {
        match &self.extra {
            Some(ExtraEvent::Gameplay(event)) => event.weapons(),
            _ => Vec::new(),
        }
    }

    pub(super) fn is_explosion(&self) -> bool {
        self.name == EXPLOSION
    }

    pub(super) fn is_projectile(&self) -> bool {
        self.name == PROJECTILE
    }

    pub(super) fn targets(&self, player: u16) -> bool {
        self.targets.contains(&player.to_le_bytes())
    }

    pub(in crate::server) fn event(&self) -> &'a [u8] {
        self.event
    }

    pub(in crate::server) fn enabled(&self, state: Option<&StartupState>) -> bool {
        if state.is_some_and(|state| state.game_event_blocked(self.name)) {
            return false;
        }
        let (convar, default) = match self.name {
            EXPLOSION => (b"sv_allowexplosions".as_slice(), true),
            PARTICLES | "MODIFY_PTFX_WORD_STATE_DATA_SCRIPTED_EVOLVE_EVENT" => {
                (b"sv_allowparticles".as_slice(), true)
            }
            "NETWORK_PLAY_SOUND_EVENT" | "NETWORK_PLAY_SCRIPT_SOUND_EVENT" => {
                (b"sv_enablenetworkedsounds".as_slice(), true)
            }
            "REQUEST_PHONE_EXPLOSION_EVENT" => {
                (b"sv_enablenetworkedphoneexplosions".as_slice(), false)
            }
            "SCRIPT_ENTITY_STATE_CHANGE_EVENT" => {
                (b"sv_enablenetworkedscriptentitystates".as_slice(), true)
            }
            _ => return true,
        };
        state
            .and_then(|state| state.convar(convar))
            .map_or(default, |value| value == b"true")
    }

    pub(in crate::server) fn lua_callback(&self, sender: u16) -> Option<(&'static [u8], Vec<u8>)> {
        if let Some(scene) = &self.scene {
            return Some(scene.lua_callback(&sender.to_string()));
        }
        if let Some(event) = &self.extra {
            let name: &[u8] = match event {
                ExtraEvent::Respawn(Respawn::Request(_)) => b"respawnPlayerPedEvent",
                ExtraEvent::Respawn(Respawn::Reply { .. }) => b"respawnPlayerPedReply",
                ExtraEvent::PedTask { .. } => b"givePedScriptedTaskEvent",
                ExtraEvent::Gameplay(event) => event.callback(),
                ExtraEvent::Particles(_) => b"ptFxEvent",
                ExtraEvent::Redm(event) => event.callback(),
            };
            return Some((
                name,
                rmp_serde::to_vec_named(&(sender.to_string(), event))
                    .expect("serializable game event"),
            ));
        }
        if let Some(clear) = &self.clear_ped_tasks {
            return Some((
                b"clearPedTasksEvent",
                rmp_serde::to_vec_named(&(sender.to_string(), clear))
                    .expect("serializable clear-ped-tasks event"),
            ));
        }
        let vehicle = self.vehicle_control.as_ref()?;
        let sender = sender.to_string();
        match vehicle {
            VehicleControl::Request(request) => Some((
                b"vehicleComponentControlEvent",
                rmp_serde::to_vec_named(&(sender, request))
                    .expect("serializable vehicle component request"),
            )),
            VehicleControl::Reply(reply) => Some((
                b"vehicleComponentControlReply",
                rmp_serde::to_vec_named(&(sender, reply))
                    .expect("serializable vehicle component reply"),
            )),
        }
    }

    pub(super) fn scene_participants(&self) -> Option<impl Iterator<Item = u16> + '_> {
        self.scene.as_ref()?.participants()
    }
}

#[derive(Clone, Copy, Default)]
struct Scalar(f32);

impl Serialize for Scalar {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.fract() == 0.0 {
            serializer.serialize_i64(self.0 as i64)
        } else {
            serializer.serialize_f32(self.0)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClearPedTasks {
    ped_id: u16,
    immediately: bool,
}

fn unsigned_float(bits: &mut BitReader<'_>, width: usize, scale: f32) -> Option<f32> {
    let value = bits.read(width)? as f32;
    Some((value / ((1_u32 << width) - 1) as f32) * scale)
}

fn signed_float(bits: &mut BitReader<'_>, width: usize, scale: f32) -> Option<f32> {
    let negative = bits.read(1)? != 0;
    let value = unsigned_float(bits, width - 1, scale)?;
    Some(if negative && value != 0.0 {
        -value
    } else {
        value
    })
}

#[derive(Serialize)]
#[serde(untagged)]
enum ExtraEvent {
    Gameplay(gameplay::Gameplay),
    Respawn(Respawn),
    PedTask {
        #[serde(rename = "entityNetId")]
        entity_net_id: u16,
        #[serde(rename = "taskId")]
        task_id: u16,
    },
    Particles(particles::Effect),
    Redm(redm::Event),
}

#[derive(Serialize)]
#[serde(untagged)]
enum Respawn {
    Request(RespawnRequest),
    Reply {
        #[serde(rename = "respawnFailedResult")]
        failed: bool,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RespawnRequest {
    pos_x: i32,
    pos_y: i32,
    pos_z: i32,
    f64: i32,
    f70: u16,
    f72: i32,
    f92: i32,
    f96: bool,
    f97: bool,
    f99: bool,
    f100: bool,
    f80: i32,
    f84: i32,
    f88: i32,
}

impl Respawn {
    fn read(reply: bool, data: &[u8], object_id_bits: usize) -> Option<Self> {
        let mut bits = BitReader::zero_filled(data);
        if reply {
            return Some(Self::Reply {
                failed: bits.read(1)? != 0,
            });
        }
        let mut event = RespawnRequest {
            pos_x: signed_float(&mut bits, 19, 27648.0)? as i32,
            pos_y: signed_float(&mut bits, 19, 27648.0)? as i32,
            pos_z: (unsigned_float(&mut bits, 19, 4416.0)? - 1700.0) as i32,
            f64: bits.read(32)? as i32,
            f70: bits.read(object_id_bits)? as u16,
            f72: bits.read(32)? as i32,
            f92: bits.read(32)? as i32,
            f96: bits.read(1)? != 0,
            f97: bits.read(1)? != 0,
            f99: bits.read(1)? != 0,
            f100: bits.read(1)? != 0,
            f80: 0,
            f84: 0,
            f88: 0,
        };
        if event.f100 {
            event.f80 = bits.read(32)? as i32;
            event.f84 = bits.read(32)? as i32;
            event.f88 = bits.read(32)? as i32;
        }
        Some(Self::Request(event))
    }
}

enum VehicleControl {
    Request(VehicleRequest),
    Reply(VehicleReply),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VehicleRequest {
    vehicle_global_id: u16,
    ped_global_id: u16,
    component_index: u8,
    request: bool,
    component_is_seat: bool,
    ped_in_seat: u16,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VehicleReply {
    is_granted: bool,
    component_is_seat: bool,
    ped_global_id: u16,
}

impl VehicleControl {
    fn read(reply: bool, data: &[u8], object_id_bits: usize) -> Option<Self> {
        let mut bits = BitReader::zero_filled(data);
        if reply {
            let is_granted = !data.is_empty() && bits.read(1)? != 0;
            let component_is_seat = is_granted && bits.read(1)? != 0;
            let ped_global_id = if component_is_seat {
                bits.read(object_id_bits)? as u16
            } else {
                0
            };
            return Some(Self::Reply(VehicleReply {
                is_granted,
                component_is_seat,
                ped_global_id,
            }));
        }
        let (vehicle_global_id, ped_global_id, component_index, request, component_is_seat) =
            if data.is_empty() {
                (0, 0, 0, false, false)
            } else {
                (
                    bits.read(object_id_bits)? as u16,
                    bits.read(object_id_bits)? as u16,
                    bits.read(5)? as u8,
                    bits.read(1)? != 0,
                    bits.read(1)? != 0,
                )
            };
        let ped_in_seat = if request && component_is_seat {
            bits.read(object_id_bits)? as u16
        } else {
            0
        };
        Some(Self::Request(VehicleRequest {
            vehicle_global_id,
            ped_global_id,
            component_index,
            request,
            component_is_seat,
            ped_in_seat,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_callback_preserves_integral_lua_values() {
        for width in [13, 16] {
            for (byte, scale, opacity) in [(0, 0, -1), (255, 10, 1)] {
                let mut wire = vec![1, 7, 0];
                wire.extend(rage_hash(PARTICLES.bytes()).to_le_bytes());
                wire.extend([1, 0, 0]);
                wire.extend([byte; 48]);
                let event = GameEvent::read(&wire, width, 3889).unwrap();
                let (name, data) = event.lua_callback(42).unwrap();
                assert_eq!(name, b"ptFxEvent");
                let (_, values): (String, serde_json::Value) =
                    rmp_serde::from_slice(&data).unwrap();
                assert_eq!(values["scale"].as_i64(), Some(scale));
                assert_eq!(values["f100"].as_i64(), Some(opacity));
                if byte == 0 {
                    assert_eq!(values["rotX"].as_i64(), Some(0));
                }
            }
        }
    }

    #[test]
    fn short_gameplay_payloads_still_reach_lua_and_the_relay() {
        for (name, reply) in [
            ("WEAPON_DAMAGE_EVENT", 0),
            ("WEAPON_DAMAGE_EVENT", 1),
            ("GIVE_WEAPON_EVENT", 0),
            ("REMOVE_WEAPON_EVENT", 0),
            ("REMOVE_ALL_WEAPONS_EVENT", 0),
            ("FIRE_EVENT", 0),
            ("EXPLOSION_EVENT", 0),
            ("START_PROJECTILE_EVENT", 0),
        ] {
            for width in [13, 16] {
                let mut wire = vec![1, 7, 0];
                wire.extend(rage_hash(name.bytes()).to_le_bytes());
                wire.extend([1, 0, reply]);
                for payload in [vec![], vec![255], vec![255; 257]] {
                    let mut wire = wire.clone();
                    wire.extend(payload);
                    let event = GameEvent::read(&wire, width, 3889).expect(name);
                    assert_eq!(event.event(), &wire[3..], "{name}");
                    assert!(event.lua_callback(42).is_some(), "{name}");
                }
            }
        }
    }

    #[test]
    fn damage_falls_back_to_addressed_player_entities_in_wire_order() {
        let mut wire = vec![4, 4, 0, 7, 0, 6, 0, 4, 0];
        wire.extend(rage_hash("WEAPON_DAMAGE_EVENT".bytes()).to_le_bytes());
        wire.extend([1, 0, 0, 0b11000000]);
        wire.extend([0; 16]);
        let mut event = GameEvent::read(&wire, 16, 3889).unwrap();
        assert_eq!(event.target_ids(), [4, 6, 7]);
        event.resolve_targets(|id| match id {
            4 => Some(60000),
            6 => Some(9000),
            _ => None,
        });
        let (name, args) = event.lua_callback(7).unwrap();
        assert_eq!(name, b"weaponDamageEvent");
        let (_, values): (String, serde_json::Value) = rmp_serde::from_slice(&args).unwrap();
        assert_eq!(values["hitGlobalId"], 60000);
        assert_eq!(values["hitGlobalIds"], serde_json::json!([60000, 9000]));
    }

    #[test]
    fn enforced_older_builds_keep_the_mandated_default_damage_layout() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        StartupState::write(&state).set_convar(b"sv_enforceGameBuild", b"3095");
        let onesync = super::super::OneSync::for_test_with_state(2, false, state);
        for (payload, weapon, damage) in [
            (super::super::HEADSHOT, 0xbfe2_56d4_u32, 457),
            (
                [
                    0xc6, 0xc1, 0xb5, 0x5c, 0x60, 0x00, 0x04, 0x02, 0x00, 0xb3, 0x20, 0x04, 0x40,
                    0x01, 0x80, 0x19, 0x45, 0x2b, 0xd1, 0x75, 0x70, 0x07, 0xa0,
                ],
                0x1b06_d571,
                358,
            ),
        ] {
            let mut wire = vec![1, 2, 0];
            wire.extend(rage_hash("WEAPON_DAMAGE_EVENT".bytes()).to_le_bytes());
            wire.extend([1, 0, 0]);
            wire.extend(payload);
            let event = onesync.read_game_event(1, &wire).unwrap();
            let (_, args) = event.lua_callback(1).unwrap();
            let (_, values): (String, serde_json::Value) = rmp_serde::from_slice(&args).unwrap();
            assert_eq!(values["damageType"], 3);
            assert_eq!(values["weaponType"], weapon);
            assert_eq!(values["damageFlags"], 513);
            assert_eq!(values["weaponDamage"], damage);
            assert_eq!(values["hitComponent"], 20);
        }
    }

    #[test]
    fn respawn_callbacks_preserve_reply_flags_and_accept_short_payloads() {
        let mut bytes = vec![1, 7, 0];
        bytes.extend(rage_hash(RESPAWN.bytes()).to_le_bytes());
        bytes.extend([1, 0, 1]);
        let reply = GameEvent::read(&bytes, 13, 3889).unwrap();
        assert_eq!(reply.lua_callback(42).unwrap().0, b"respawnPlayerPedReply");
        bytes.push(128);
        let reply = GameEvent::read(&bytes, 13, 3889).unwrap();
        let (name, data) = reply.lua_callback(42).unwrap();
        assert_eq!(name, b"respawnPlayerPedReply");
        let (source, values): (String, std::collections::BTreeMap<String, bool>) =
            rmp_serde::from_slice(&data).unwrap();
        assert_eq!(source, "42");
        assert!(values["respawnFailedResult"]);
        bytes[9] = 0;
        bytes.resize(10 + 22, 255);
        let event = GameEvent::read(&bytes, 16, 3889).unwrap();
        assert_eq!(event.lua_callback(42).unwrap().0, b"respawnPlayerPedEvent");
        bytes.resize(10 + 34, 255);
        let event = GameEvent::read(&bytes, 16, 3889).unwrap();
        assert_eq!(event.lua_callback(42).unwrap().0, b"respawnPlayerPedEvent");
    }

    #[test]
    fn keeps_v2_event_header_and_payload_and_checks_the_control_target() {
        let mut bytes = vec![2, 20, 0, 20, 0];
        bytes.extend(rage_hash("REQUEST_CONTROL_EVENT".bytes()).to_le_bytes());
        bytes.extend([31, 0, 0, 0, 25 << 3]);
        let request = GameEvent::read(&bytes, 13, 3889).unwrap();
        assert_eq!(request.vehicle, Some(25));
        assert!(request.targets(20));
        assert!(!request.targets(19));
        assert_eq!(request.event(), &bytes[5..]);

        assert!(GameEvent::read(&bytes[..bytes.len() - 1], 13, 3889).is_none());
        bytes[11] = 2;
        assert!(GameEvent::read(&bytes, 13, 3889).is_none());
    }

    #[test]
    fn gives_lua_the_extended_vehicle_component_reference_values() {
        let onesync = super::super::OneSync::for_test_with_id_width(2, true);
        let mut wire = vec![1, 2, 0];
        wire.extend(rage_hash(VEHICLE_COMPONENT_CONTROL.bytes()).to_le_bytes());
        wire.extend([31, 0, 0]);
        wire.extend([0x20, 0x01, 0x80, 0x02, 0x3f, 0xff, 0xfc]);
        let request = onesync.read_game_event(1, &wire).unwrap();
        let (callback, args) = request.lua_callback(1).unwrap();
        assert_eq!(callback, b"vehicleComponentControlEvent");
        assert_eq!(
            rmp_serde::from_slice::<(String, serde_json::Value)>(&args).unwrap(),
            (
                "1".into(),
                serde_json::json!({
                    "vehicleGlobalId": 8193,
                    "pedGlobalId": 32770,
                    "componentIndex": 7,
                    "request": true,
                    "componentIsSeat": true,
                    "pedInSeat": 65534,
                })
            ),
        );

        wire.truncate(10);
        wire[9] = 1;
        wire.extend([0xe0, 0x00, 0x80]);
        let reply = onesync.read_game_event(1, &wire).unwrap();
        let (callback, args) = reply.lua_callback(1).unwrap();
        assert_eq!(callback, b"vehicleComponentControlReply");
        assert_eq!(
            rmp_serde::from_slice::<(String, serde_json::Value)>(&args).unwrap(),
            (
                "1".into(),
                serde_json::json!({
                    "isGranted": true,
                    "componentIsSeat": true,
                    "pedGlobalId": 32770,
                })
            ),
        );
    }

    #[test]
    fn applies_the_configured_defaults_to_the_known_policy_events() {
        use crate::config::ServerConfig;

        let config = StartupState::new(&ServerConfig::default());
        for (name, convar, default) in [
            ("EXPLOSION_EVENT", b"sv_allowExplosions".as_slice(), true),
            ("NETWORK_PTFX_EVENT", b"sv_allowParticles".as_slice(), true),
            (
                "NETWORK_PLAY_SOUND_EVENT",
                b"sv_enableNetworkedSounds".as_slice(),
                true,
            ),
            (
                "REQUEST_PHONE_EXPLOSION_EVENT",
                b"sv_enableNetworkedPhoneExplosions".as_slice(),
                false,
            ),
            (
                "SCRIPT_ENTITY_STATE_CHANGE_EVENT",
                b"sv_enableNetworkedScriptEntityStates".as_slice(),
                true,
            ),
        ] {
            let mut wire = vec![0];
            wire.extend(rage_hash(name.bytes()).to_le_bytes());
            wire.extend([0, 0, 0]);
            let event = GameEvent::read(&wire, 13, 3889).unwrap();
            assert_eq!(event.enabled(None), default);
            assert_eq!(event.enabled(Some(&StartupState::read(&config))), default);

            StartupState::write(&config).set_convar(convar, if default { b"0" } else { b"1" });
            assert_eq!(event.enabled(Some(&StartupState::read(&config))), !default);
        }
    }
}
