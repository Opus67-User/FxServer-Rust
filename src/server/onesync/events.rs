use crate::hash::rage_hash;

use super::codec::BitReader;

pub(in crate::server) const MESSAGE: &str = "msgNetGameEventV2";

pub(super) struct GameEvent<'a> {
    targets: &'a [[u8; 2]],
    event: &'a [u8],
    pub(super) name: &'static str,
    pub(super) vehicle: Option<u16>,
}

impl<'a> GameEvent<'a> {
    pub(super) fn read(body: &'a [u8], object_id_bits: usize) -> Option<Self> {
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
            "VEHICLE_COMPONENT_CONTROL_EVENT",
        ]
        .into_iter()
        .find(|name| rage_hash(name.bytes()) == hash)?;
        let vehicle = if name == "REQUEST_CONTROL_EVENT" {
            if is_reply != 0 {
                return None;
            }
            Some(BitReader::new(data).read(object_id_bits)? as u16)
        } else {
            None
        };
        Some(Self {
            targets: targets.as_chunks::<2>().0,
            event,
            name,
            vehicle,
        })
    }

    pub(super) fn targets(&self, player: u16) -> bool {
        self.targets.contains(&player.to_le_bytes())
    }

    pub(super) fn event(&self) -> &'a [u8] {
        self.event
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
        let request = GameEvent::read(&bytes, 13).unwrap();
        assert_eq!(request.vehicle, Some(25));
        assert!(request.targets(20));
        assert!(!request.targets(19));
        assert_eq!(request.event(), &bytes[5..]);

        assert!(GameEvent::read(&bytes[..bytes.len() - 1], 13).is_none());
        bytes[11] = 2;
        assert!(GameEvent::read(&bytes, 13).is_none());
    }
}
