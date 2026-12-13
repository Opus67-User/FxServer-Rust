use super::{
    entity_release::{spawn_group_player, vehicle_record},
    heli_health::connect_build_comparison_peer,
    *,
};
use anyhow::{Context, ensure};
use std::collections::BTreeMap;

fn normalize(
    name: &str,
    data: &mut [u8],
    player: u16,
    blips: &mut Vec<u32>,
    tokens: &mut Vec<u32>,
) -> Result<()> {
    if name.starts_with("SetPlayer") || name == "ClearPlayerWantedLevel" {
        ensure!(data[..2] == 1_u16.to_le_bytes());
        return Ok(());
    }
    let ctx = u32::from_le_bytes(data[..4].try_into()?);
    if name.starts_with("AddBlip") || matches!(name, "RemoveBlip" | "SetBlipSprite") {
        if name.starts_with("AddBlip") {
            ensure!(!blips.contains(&ctx));
            blips.push(ctx);
        }
        let index = match blips.iter().position(|v| *v == ctx) {
            Some(index) => index,
            None if name == "RemoveBlip" => usize::MAX,
            _ => anyhow::bail!("unknown blip"),
        };
        data[..4].copy_from_slice(&(index as u32).to_le_bytes());
    } else if name.starts_with("Create") {
        ensure!(!tokens.contains(&ctx));
        tokens.push(ctx);
        data[..4].fill(0);
    }
    let mut entity = |offset: usize| -> Result<()> {
        let bytes = &mut data[offset..offset + 4];
        let id = u32::from_le_bytes(bytes[..].try_into()?);
        ensure!(
            id == u32::from(player) || id == u32::from(player) + 1,
            "{name}: {id}, player {player}"
        );
        bytes.copy_from_slice(&(id - u32::from(player) + 1).to_le_bytes());
        Ok(())
    };
    if !name.starts_with("Create") && !name.contains("Blip") {
        entity(0)?;
    }
    match name {
        "TaskDriveBy" => {
            entity(4)?;
            entity(8)?;
        }
        "TaskHandsUp" => entity(8)?,
        "TaskGoToCoordAnyMeans" => entity(20)?,
        "CreatePedInsideVehicle"
        | "AddBlipForEntity"
        | "TaskCombatPed"
        | "TaskEnterVehicle"
        | "TaskLeaveVehicle"
        | "TaskGoToEntity"
        | "TaskReactAndFleePed"
        | "TaskShootAtEntity"
        | "TaskWarpPedIntoVehicle"
        | "SetPedIntoVehicle" => entity(4)?,
        _ => {}
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires an isolated loopback OneSync rpc_inventory resource"]
async fn drives_rpc_inventory_comparison() -> Result<()> {
    let address: SocketAddr = std::env::var("FX_RPC_INVENTORY_ADDRESS")?.parse()?;
    ensure!(address.ip().is_loopback());
    let mut natives = BTreeMap::new();
    for row in include_str!("../../../../docs/server-native-inventory.csv")
        .lines()
        .skip(1)
    {
        let Some((_, hash)) = row.rsplit_once(",0x") else {
            continue;
        };
        if hash.len() == 16 {
            natives.insert(
                u64::from_str_radix(hash, 16)?,
                row.split(',').next().unwrap(),
            );
        }
    }
    ensure!(natives.len() == 78);
    let build = std::env::var("FX_RPC_INVENTORY_BUILD")
        .ok()
        .map(|value| value.parse::<u16>())
        .transpose()?
        .unwrap_or(3889);
    let (mut client, peer, extended) =
        connect_build_comparison_peer(address, u64::from(getrandom::u32()?), build).await?;
    let width = if extended { 16 } else { 13 };
    let player = spawn_group_player(&mut client, peer, width).await?;
    let vehicle = player + 1;
    send_transform_test_clones(&mut client, peer, &vehicle_record(vehicle, width, 7, 1));
    next_kind(&mut client, packet_type("msgPackedAcks")).await;
    for raw in [false, true] {
        let event = b"rpc_inventory:run\0";
        let args = rmp_serde::to_vec(&(vehicle, raw))?;
        client.peer_mut(peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(event.len() as u16).to_le_bytes(), event, &args],
            ),
        )?;
        client.flush();
        let mut packets = BTreeMap::new();
        let mut results = BTreeMap::<String, String>::new();
        let mut blips = Vec::new();
        let mut tokens = Vec::new();
        let until = tokio::time::Instant::now() + Duration::from_secs(12);
        let mut complete = None;
        while tokio::time::Instant::now() < until {
            if results.len() == natives.len()
                && packets.len() == natives.len() - 2
                && complete
                    .get_or_insert_with(tokio::time::Instant::now)
                    .elapsed()
                    >= Duration::from_millis(300)
            {
                break;
            }
            if let Some(EventNoRef::Receive {
                channel_id, packet, ..
            }) = client.service()?.map(|e| e.no_ref())
                && let Some((kind, body)) = read_message(packet.data())
            {
                if kind == packet_type("msgRpcNative") {
                    ensure!(channel_id == GAME_CHANNEL);
                    let hash = u64::from_le_bytes(body[..8].try_into()?);
                    let name = *natives
                        .get(&hash)
                        .with_context(|| format!("unexpected RPC {hash:x}"))?;
                    ensure!(
                        body[8..12] == rage_hash("rpc_inventory".bytes()).to_le_bytes(),
                        "{name} resource"
                    );
                    let mut data = body[12..].to_vec();
                    normalize(name, &mut data, player, &mut blips, &mut tokens)?;
                    ensure!(
                        packets
                            .insert(
                                name,
                                data.iter().map(|b| format!("{b:02x}")).collect::<String>()
                            )
                            .is_none(),
                        "{name} duplicated"
                    );
                } else if kind == packet_type("msgNetEvent")
                    && let Some((b"rpc_inventory:results", args)) = split_client_event(&body[2..])
                {
                    (results,) = rmp_serde::from_slice(args)?;
                }
            } else {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }
        ensure!(results.len() == natives.len(), "{} results", results.len());
        ensure!(
            packets.len() == natives.len() - 2,
            "expected 76 RPCs, received {}",
            packets.len()
        );
        for (name, result) in results {
            let wire = packets.remove(name.as_str()).unwrap_or_default();
            println!("RPC-INVENTORY|{raw}|{name}|{result}|{wire}");
        }
        ensure!(packets.is_empty());
    }
    Ok(())
}
