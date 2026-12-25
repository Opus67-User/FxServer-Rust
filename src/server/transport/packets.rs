use rusty_enet::Packet;

use crate::hash::rage_hash;

pub(super) const GAME_CHANNEL: u8 = 0;
pub(super) const DATA_CHANNEL: u8 = 1;
pub(super) const HANDSHAKE: u32 = 1;
pub(super) const SERVER_EVENT: &str = "msgServerEvent";

pub(super) fn read_message(packet: &[u8]) -> Option<(u32, &[u8])> {
    let (kind, body) = packet.split_at_checked(4)?;
    Some((u32::from_le_bytes(kind.try_into().ok()?), body))
}

pub(super) fn read_command(body: &[u8]) -> Option<&str> {
    let length = usize::from(u16::from_le_bytes(*body.first_chunk::<2>()?));
    if !(1..=4096).contains(&length) || body.len() != length + 6 {
        return None;
    }
    let command = std::str::from_utf8(body.get(2..2 + length)?).ok()?;
    (!command.contains('\0')).then_some(command)
}

pub(super) fn read_route(body: &[u8]) -> Option<(u16, &[u8])> {
    let (header, payload) = body.split_at_checked(4)?;
    if payload.is_empty() || payload.len() > usize::from(u16::MAX) {
        return None;
    }
    let destination = u16::from_le_bytes(*header.first_chunk::<2>()?);
    Some((destination, payload))
}

pub(super) fn connect_fields(body: &[u8]) -> Option<(String, String)> {
    if body.len() > 1024 {
        return None;
    }
    let mut guid = None;
    let mut token = None;
    for (field, value) in form_urlencoded::parse(body) {
        match field.as_ref() {
            "guid" if guid.is_none() => guid = Some(value.into_owned()),
            "token" if token.is_none() => token = Some(value.into_owned()),
            "guid" | "token" => return None,
            _ => {}
        }
    }
    Some((guid?, token?))
}

pub(super) fn token_hash(token: &str) -> u32 {
    rage_hash(token.bytes().map(|byte| byte.to_ascii_lowercase()))
}

pub(super) fn packet_type(name: &str) -> u32 {
    rage_hash(name.bytes())
}

pub(super) fn message(name: &str, body: &[&[u8]]) -> Packet {
    let mut data = packet_type(name).to_le_bytes().to_vec();
    for field in body {
        data.extend_from_slice(field);
    }
    Packet::reliable(data)
}

pub(super) fn convar_packet<V: serde::Serialize>(values: &V) -> Packet {
    let payload = rmp_serde::to_vec(values).expect("console variables serialize to MessagePack");
    message("msgConVars", &[&payload])
}

pub(super) fn host_change(id: u16, base: u32) -> Packet {
    message("msgIHost", &[&id.to_le_bytes(), &base.to_le_bytes()])
}

pub(super) fn slot_event(entered: bool, id: u16, name: &str, slot: u32) -> Packet {
    let event: &[u8] = if entered {
        b"onPlayerJoining\0"
    } else {
        b"onPlayerDropped\0"
    };
    player_slot_event(event, id, name, slot)
}

pub(super) fn player_slot_event(event: &[u8], id: u16, name: &str, slot: u32) -> Packet {
    let args =
        rmp_serde::to_vec(&(id, name, slot)).expect("player fields serialize to MessagePack");
    client_event(event, &args)
}

pub(super) fn client_event(event: &[u8], args: &[u8]) -> Packet {
    message(
        "msgNetEvent",
        &[
            &u16::MAX.to_le_bytes(),
            &(event.len() as u16).to_le_bytes(),
            event,
            args,
        ],
    )
}
