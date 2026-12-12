use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const START: &str = "NETWORK_START_SYNCED_SCENE_EVENT";
const STOCK_CAPTURE: &str =
    include_str!("../../../../tests/fixtures/entity-remote-scenes/stock.log");

pub(super) struct ScenePeer {
    pub(super) host: Host<StdUdpSocket>,
    pub(super) peer: PeerID,
    pub(super) player: u16,
    pub(super) object: u16,
    pub(super) width: usize,
}

impl ScenePeer {
    pub(super) async fn connect(address: SocketAddr, guid: u64) -> Result<Self> {
        let form = format!(
            "method=initConnect&name=Remote+Scene+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
        );
        let mut http = tokio::net::TcpStream::connect(address).await?;
        http.write_all(
            format!(
                "POST /client HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
                form.len()
            )
            .as_bytes(),
        )
        .await?;
        let mut response = Vec::new();
        tokio::time::timeout(Duration::from_secs(8), http.read_to_end(&mut response)).await??;
        let body = response
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .context("initConnect body")?
            + 4;
        let info: serde_json::Value = serde_json::from_slice(&response[body..])?;
        let token = info["token"]
            .as_str()
            .with_context(|| format!("local session admission rejected: {}", info["error"]))?;
        let width = if info["onesync_lh"].as_bool().unwrap_or_default() {
            16
        } else {
            13
        };
        let (mut host, peer) = connect_client(address, token, guid).await;
        let (_, accepted) = next_kind(&mut host, HANDSHAKE).await;
        let player = std::str::from_utf8(&accepted.data()[4..])?
            .split_ascii_whitespace()
            .next()
            .context("net ID")?
            .parse()?;
        host.peer_mut(peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        host.flush();
        let (_, grant) = next_kind(&mut host, packet_type("msgObjectIds")).await;
        let (_, range) = read_message(grant.data()).context("object ID grant")?;
        let object = u16::from_le_bytes(range[2..4].try_into()?) + 1;
        Ok(Self {
            host,
            peer,
            player,
            object,
            width,
        })
    }

    pub(super) async fn add_clone(&mut self, object: u16, kind: u8, tree: &[(usize, u64)]) {
        let len = tree.iter().map(|(width, _)| width).sum::<usize>();
        let bytes = len.div_ceil(8);
        let mut fields = vec![
            (3, 1),
            (16, 14),
            (self.width, object.into()),
            (32, 0),
            (4, kind.into()),
            (12, bytes as u64),
        ];
        fields.extend_from_slice(tree);
        fields.push((bytes * 8 - len, 0));
        send_transform_test_clones(&mut self.host, self.peer, &fields);
        next_kind(&mut self.host, packet_type("msgPackedAcks")).await;
    }

    async fn configure(&mut self, stage: &str, ped: u16, car: u16) -> Result<String> {
        let name = b"remote_scene:config\0";
        let args = rmp_serde::to_vec(&(stage, ped, car))?;
        self.host.peer_mut(self.peer).send(
            GAME_CHANNEL,
            &message(
                pistol::SERVER_EVENT,
                &[&(name.len() as u16).to_le_bytes(), name, &args],
            ),
        )?;
        self.host.flush();
        let (reported, row): (String, String) =
            rmp_serde::from_slice(&scene_notice(&mut self.host, b"remote_scene:receipt").await)?;
        assert_eq!(reported, stage);
        Ok(row)
    }
}

pub(super) async fn scene_notice(host: &mut Host<StdUdpSocket>, event: &[u8]) -> Vec<u8> {
    loop {
        let (_, packet) = next_kind(host, packet_type("msgNetEvent")).await;
        let (_, body) = read_message(packet.data()).unwrap();
        if body.get(4..4 + event.len()) == Some(event) {
            return body[5 + event.len()..].to_vec();
        }
    }
}

pub(super) fn packed_bits(fields: &[(usize, u64)]) -> Vec<u8> {
    let bits = fields.iter().flat_map(|&(width, value)| {
        (0..width)
            .rev()
            .map(move |shift| (value >> shift) as u8 & 1)
    });
    let mut bytes = vec![
        0;
        fields
            .iter()
            .map(|(width, _)| width)
            .sum::<usize>()
            .div_ceil(8)
    ];
    for (position, bit) in bits.enumerate() {
        bytes[position / 8] |= bit << (7 - position % 8);
    }
    bytes
}

fn start_fields(width: usize, scene: u16, ped: u16, car: u16) -> Vec<u8> {
    packed_bits(&[
        (32, scene.into()),
        (32, 1234),
        (1, 1),
        (26, 0),
        (26, 0),
        (26, 0),
        (30, 0),
        (30, 0),
        (30, 0),
        (30, 0),
        (1, 1),
        (width, ped.into()),
        (8, 3),
        (1, 1),
        (1, 1),
        (1, 0),
        (1, 0),
        (9, 0),
        (1, 0),
        (32, 987654),
        (1, 1),
        (width, ped.into()),
        (32, 123),
        (30, 0),
        (30, 0),
        (30, 0),
        (32, 0),
        (32, 0),
        (15, 0),
        (9, 0),
        (1, 1),
        (width, car.into()),
        (32, 456),
        (30, 0),
        (30, 0),
        (32, 0),
        (4, 0),
        (1, 0),
    ])
}

async fn game(
    sender: &mut ScenePeer,
    recipient: &mut ScenePeer,
    name: &str,
    scene: u16,
    data: &[u8],
    callback: bool,
    forwarded: bool,
) -> Result<Vec<String>> {
    let target = recipient.player.to_le_bytes();
    let packet = game_datagram(&[1, target[0], target[1]], name, scene, false, data);
    sender
        .host
        .peer_mut(sender.peer)
        .send(DATA_CHANNEL, &packet)?;
    sender.host.flush();
    let (observed, relay) = tokio::join!(
        tokio::time::timeout(
            Duration::from_millis(if callback { 2500 } else { 250 }),
            scene_notice(&mut sender.host, b"remote_scene:callback"),
        ),
        tokio::time::timeout(
            Duration::from_millis(if forwarded { 2500 } else { 250 }),
            next_kind(&mut recipient.host, packet_type(GAME_EVENT_MESSAGE)),
        ),
    );
    assert_eq!(observed.is_ok(), callback, "scene {scene} callback");
    assert_eq!(relay.is_ok(), forwarded, "scene {scene} forwarding");
    let mut rows = vec![format!("REMOTE-SCENE|wire-{scene}|{callback}|{forwarded}")];
    if let Ok(receipt) = observed {
        let (id, row): (u16, String) = rmp_serde::from_slice(&receipt)?;
        assert_eq!(id, scene);
        rows.insert(0, row);
    }
    if let Ok((_, relay)) = relay {
        assert_eq!(&relay.data()[4..6], &sender.player.to_le_bytes());
        assert_eq!(&relay.data()[6..], &packet.data()[7..]);
    }
    Ok(rows)
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust scene fixture"]
async fn drives_remote_scene_comparison() -> Result<()> {
    let address: SocketAddr = std::env::var("FX_REMOTE_SCENE_ADDRESS")?.parse()?;
    ensure!(address.ip().is_loopback(), "fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let mut requester = ScenePeer::connect(address, guid).await?;
    let mut owner = ScenePeer::connect(address, guid + 1).await?;
    let width = requester.width;
    assert_eq!(width, owner.width);
    let ped = owner.object;
    let car = ped + 1;
    let mut rows = vec![requester.configure("zero", 0, 0).await?];
    for peer in [&mut requester, &mut owner] {
        peer.add_clone(peer.object, 11, &[(width, 5), (5, 0b11001), (14, 0)])
            .await;
    }
    owner
        .add_clone(
            car,
            0,
            &[
                (width, 110),
                (32, rage_hash("adder".bytes()).into()),
                (4, 7),
                (16, 0),
                (1, 0),
                (19, 1000),
                (3, 0),
                (32, 0),
                (3, 0),
                (width, 1),
                (1, 1),
                (8, 0),
            ],
        )
        .await;
    for peer in [&mut requester, &mut owner] {
        next_kind(&mut peer.host, packet_type("msgPackedClones")).await;
    }
    rows.push(requester.configure("default", ped, car).await?);
    rows.extend(
        game(
            &mut owner,
            &mut requester,
            START,
            40,
            &start_fields(width, 40, ped, car),
            true,
            true,
        )
        .await?,
    );
    for (scene, stage, allow, forward) in [
        (41, "default", false, false),
        (42, "allow-ped", false, false),
        (43, "allow-car", true, true),
        (45, "allow-car", true, false),
        (46, "deny-ped", false, false),
        (47, "deny-car", false, false),
    ] {
        rows.push(requester.configure(stage, ped, car).await?);
        rows.extend(
            game(
                &mut requester,
                &mut owner,
                START,
                scene,
                &start_fields(width, scene, ped, car),
                allow,
                forward,
            )
            .await?,
        );
    }
    for (scene, name) in [
        (50_u16, "NETWORK_REQUEST_SYNCED_SCENE_EVENT"),
        (51, "NETWORK_UPDATE_SYNCED_SCENE_EVENT"),
        (52, "NETWORK_STOP_SYNCED_SCENE_EVENT"),
    ] {
        let mut data = u32::from(scene).to_be_bytes().to_vec();
        if scene == 51 {
            data.push(102);
        }
        rows.extend(game(&mut requester, &mut owner, name, scene, &data, true, true).await?);
    }
    println!("REMOTE-SCENE|width|{width}");
    for row in &rows {
        println!("{row}");
    }
    assert_eq!(rows, STOCK_CAPTURE.lines().collect::<Vec<_>>());
    Ok(())
}
