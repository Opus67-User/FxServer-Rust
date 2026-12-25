mod admission;
mod aircraft_controls;
mod aircraft_lock_on;
mod array_comparison;
mod blips;
mod boat_comparison;
mod control_override;
mod entity_attachment;
mod entity_creation;
mod entity_physics;
mod entity_release;
mod event_limits;
mod game_events;
mod heli_health;
mod lua_rpc;
mod ped_animation;
mod ped_combat;
mod ped_equipment;
mod ped_movement;
mod ped_probe;
mod ped_relationship;
mod ped_script_task;
mod ped_state;
mod player_sync;
mod player_wanted;
mod remote_scene;
mod replication;
mod resource_events;
mod rpc_comparison;
mod rpc_inventory;
mod rpc_peer;
mod state_bags;
mod train_comparison;
mod vehicle_access;
mod vehicle_damage;
mod vehicle_lights;

use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket as StdUdpSocket},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use rusty_enet::{EventNoRef, Host, HostSettings, Packet, PeerID};
use tokio::{net::UdpSocket, sync::mpsc};

use crate::{
    config::StartupState,
    hash::rage_hash,
    scripting::CommandRequest,
    server::{
        discovery::Discovery,
        latent_events::{Version as LatentVersion, outgoing_payload},
        onesync::{
            ARRAY_UPDATE_MESSAGE, GAME_EVENT_MESSAGE, OneSync,
            state_bags::ingress as state_bag_ingress,
        },
        script_events::{GameEvents, split_client_event},
        sessions::Sessions,
    },
};

use super::{
    Transport,
    packets::{
        DATA_CHANNEL, GAME_CHANNEL, HANDSHAKE, SERVER_EVENT, host_change, message, packet_type,
        read_message, token_hash,
    },
};
use rpc_peer::{
    RpcComparisonPeer, connect_rpc_comparison_peer, expect_no_observer_rpc, expect_rpc,
};

async fn next_packet(client: &mut Host<StdUdpSocket>) -> (u8, Packet) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(EventNoRef::Receive {
                channel_id, packet, ..
            }) = client.service().unwrap().map(rusty_enet::Event::no_ref)
            {
                return (channel_id, packet);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}

pub(super) async fn connect_client(
    server_address: SocketAddr,
    token: &str,
    guid: u64,
) -> (Host<StdUdpSocket>, PeerID) {
    let socket = StdUdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = Host::new(
        socket,
        HostSettings {
            channel_limit: 2,
            peer_limit: 1,
            ..HostSettings::default()
        },
    )
    .unwrap();
    let peer = client
        .connect(server_address, 2, token_hash(token))
        .unwrap()
        .id();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if matches!(
                client.service().unwrap().map(rusty_enet::Event::no_ref),
                Some(EventNoRef::Connect { .. })
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();

    let mut data = HANDSHAKE.to_le_bytes().to_vec();
    data.extend_from_slice(format!("token={token}&guid={guid}").as_bytes());
    client
        .peer_mut(peer)
        .send(GAME_CHANNEL, &Packet::reliable(data))
        .unwrap();
    (client, peer)
}

async fn next_kind(client: &mut Host<StdUdpSocket>, kind: u32) -> (u8, Packet) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (channel, packet) = next_packet(client).await;
            if read_message(packet.data()).is_some_and(|(received, _)| received == kind) {
                break (channel, packet);
            }
        }
    })
    .await
    .unwrap()
}

fn assert_slot_event(packet: &Packet, event: &[u8], id: u16, name: &str, slot: u32) {
    let (kind, body) = read_message(packet.data()).unwrap();
    assert_eq!(kind, packet_type("msgNetEvent"));
    assert_eq!(&body[..2], &u16::MAX.to_le_bytes());
    assert_eq!(&body[2..4], &(event.len() as u16).to_le_bytes());
    assert_eq!(&body[4..4 + event.len()], event);
    assert_eq!(
        rmp_serde::from_slice::<(u16, String, u32)>(&body[4 + event.len()..]).unwrap(),
        (id, name.into(), slot)
    );
}

fn send_transform_test_clones(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    fields: &[(usize, u64)],
) {
    let wire = crate::server::onesync::encode_test_clone_bits(fields);
    let length = u16::try_from(wire.len()).unwrap().to_le_bytes();
    let packet = message("msgRoute", &[&u16::MAX.to_le_bytes(), &length, &wire]);
    client.peer_mut(peer).send(DATA_CHANNEL, &packet).unwrap();
    client.flush();
}

fn read_bits(bytes: &[u8], offset: usize, width: usize) -> u64 {
    (offset..offset + width).fold(0, |value, index| {
        (value << 1) | u64::from((bytes[index / 8] >> (7 - index % 8)) & 1)
    })
}

fn latent_datagram(id: u64, index: u16, count: u16, data: &[u8]) -> Packet {
    message(
        LatentVersion::V2.message(),
        &[
            &id.to_le_bytes(),
            &index.to_le_bytes(),
            &count.to_le_bytes(),
            data,
        ],
    )
}

async fn next_probe_event(client: &mut Host<StdUdpSocket>) -> (Vec<u8>, Vec<u8>) {
    loop {
        let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
        let (_, message) = read_message(packet.data()).unwrap();
        let (event, payload) = split_client_event(&message[2..]).unwrap();
        if event.starts_with(b"probe:") || event == b"__cfx_internal:serverPrint" {
            assert_eq!(&message[..2], &u16::MAX.to_le_bytes());
            return (event.to_vec(), payload.to_vec());
        }
    }
}

fn game_datagram(targets: &[u8], name: &str, id: u16, reply: bool, data: &[u8]) -> Packet {
    message(
        GAME_EVENT_MESSAGE,
        &[
            targets,
            &packet_type(name).to_le_bytes(),
            &id.to_le_bytes(),
            &[u8::from(reply)],
            data,
        ],
    )
}
