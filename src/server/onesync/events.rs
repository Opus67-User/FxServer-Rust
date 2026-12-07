use serde::Serialize;

use crate::{config::StartupState, hash::rage_hash};

use super::codec::BitReader;

pub(in crate::server) const MESSAGE: &str = "msgNetGameEventV2";

const VEHICLE_COMPONENT_CONTROL: &str = "VEHICLE_COMPONENT_CONTROL_EVENT";

pub(in crate::server) struct GameEvent<'a> {
    targets: &'a [[u8; 2]],
    event: &'a [u8],
    pub(in crate::server) name: &'static str,
    pub(super) vehicle: Option<u16>,
    vehicle_control: Option<VehicleControl>,
}

impl<'a> GameEvent<'a> {
    pub(in crate::server) fn read(body: &'a [u8]) -> Option<Self> {
        let (&count, body) = body.split_first()?;
        let (targets, event) = body.split_at_checked(usize::from(count) * 2)?;
        let (header, data) = event.split_first_chunk::<7>()?;
        let hash = u32::from_le_bytes(header[..4].try_into().ok()?);
        let is_reply = header[6];
        if is_reply > 1 || data.len() > 1025 {
            return None;
        }
        let name = [
            "REQUEST_CONTROL_EVENT",
            "WEAPON_DAMAGE_EVENT",
            "START_PROJECTILE_EVENT",
            "UPDATE_PROJECTILE_TARGET_EVENT",
            "REMOVE_PROJECTILE_ENTITY_EVENT",
            "BREAK_PROJECTILE_TARGET_LOCK_EVENT",
            "EXPLOSION_EVENT",
            "FIRE_EVENT",
            VEHICLE_COMPONENT_CONTROL,
            "NETWORK_PLAY_SOUND_EVENT",
            "REQUEST_PHONE_EXPLOSION_EVENT",
            "SCRIPT_ENTITY_STATE_CHANGE_EVENT",
        ]
        .into_iter()
        .find(|name| rage_hash(name.bytes()) == hash)?;
        let vehicle = if name == "REQUEST_CONTROL_EVENT" {
            if is_reply != 0 {
                return None;
            }
            Some(BitReader::new(data).read(13)? as u16)
        } else {
            None
        };
        let vehicle_control = if name == VEHICLE_COMPONENT_CONTROL {
            Some(VehicleControl::read(is_reply != 0, data)?)
        } else {
            None
        };
        Some(Self {
            targets: targets.as_chunks::<2>().0,
            event,
            name,
            vehicle,
            vehicle_control,
        })
    }

    pub(super) fn targets(&self, player: u16) -> bool {
        self.targets.contains(&player.to_le_bytes())
    }

    pub(in crate::server) fn event(&self) -> &'a [u8] {
        self.event
    }

    pub(in crate::server) fn enabled(&self, state: Option<&StartupState>) -> bool {
        let (convar, default) = match self.name {
            "NETWORK_PLAY_SOUND_EVENT" => (b"sv_enablenetworkedsounds".as_slice(), true),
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
    fn read(reply: bool, data: &[u8]) -> Option<Self> {
        let mut bits = BitReader::new(data);
        if reply {
            let is_granted = !data.is_empty() && bits.read(1)? != 0;
            let component_is_seat = is_granted && bits.read(1)? != 0;
            let ped_global_id = if component_is_seat {
                bits.read(13)? as u16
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
                    bits.read(13)? as u16,
                    bits.read(13)? as u16,
                    bits.read(5)? as u8,
                    bits.read(1)? != 0,
                    bits.read(1)? != 0,
                )
            };
        let ped_in_seat = if request && component_is_seat {
            bits.read(13)? as u16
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
    fn keeps_v2_event_header_and_payload_and_checks_the_control_target() {
        let mut bytes = vec![2, 20, 0, 20, 0];
        bytes.extend(rage_hash("REQUEST_CONTROL_EVENT".bytes()).to_le_bytes());
        bytes.extend([31, 0, 0, 0, 25 << 3]);
        let request = GameEvent::read(&bytes).unwrap();
        assert_eq!(request.vehicle, Some(25));
        assert!(request.targets(20));
        assert!(!request.targets(19));
        assert_eq!(request.event(), &bytes[5..]);

        assert!(GameEvent::read(&bytes[..bytes.len() - 1]).is_none());
        bytes[11] = 2;
        assert!(GameEvent::read(&bytes).is_none());
    }

    #[test]
    fn applies_the_configured_defaults_to_the_known_policy_events() {
        use crate::config::ServerConfig;

        let config = StartupState::new(&ServerConfig::default());
        for (name, convar, default) in [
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
            let event = GameEvent::read(&wire).unwrap();
            assert_eq!(event.enabled(None), default);
            assert_eq!(event.enabled(Some(&StartupState::read(&config))), default);

            StartupState::write(&config).set_convar(convar, if default { b"0" } else { b"1" });
            assert_eq!(event.enabled(Some(&StartupState::read(&config))), !default);
        }
    }
}
