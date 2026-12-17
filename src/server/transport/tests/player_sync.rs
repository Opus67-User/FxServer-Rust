use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Fields = Vec<(usize, u64)>;

const EXPECTED: &str =
    include_str!("../../../../tests/fixtures/player-sync-positions/expected.log");

#[derive(Default)]
struct PlayerNodes {
    game_state: Option<Fields>,
    sector: Option<Fields>,
    camera: Option<Fields>,
}

impl PlayerNodes {
    fn encode(self, width: usize) -> Fields {
        let mut fields = vec![(1, 0), (1, u64::from(self.game_state.is_some()))];
        if let Some(game_state) = self.game_state {
            fields.extend([(1, 1), (1, 0), (1, 1)]);
            put_node(&mut fields, Some(game_state), width);
            fields.extend([(1, 0); 7]);
        }
        let has_position = self.sector.is_some();
        let has_camera = self.camera.is_some();
        fields.push((1, u64::from(has_position || has_camera)));
        if has_position || has_camera {
            fields.extend([(1, 0); 3]);
            put_node(&mut fields, self.sector, width);
            put_node(
                &mut fields,
                has_position.then_some(vec![(1, 0), (12, 0), (12, 0), (12, 0)]),
                width,
            );
            put_node(&mut fields, self.camera, width);
            fields.push((1, 0));
        }
        fields
    }
}

fn put_node(fields: &mut Fields, node: Option<Fields>, width: usize) {
    fields.push((1, u64::from(node.is_some())));
    if let Some(node) = node {
        fields.push((width, node.iter().map(|(bits, _)| *bits as u64).sum()));
        fields.extend(node);
    }
}

fn pad_tree(tree: &mut Fields) -> u64 {
    let len = tree.iter().map(|(bits, _)| *bits).sum::<usize>();
    let bytes = len.div_ceil(8);
    if bytes * 8 != len {
        tree.push((bytes * 8 - len, 0));
    }
    bytes as u64
}

fn send_clones(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    fields: &[(usize, u64)],
) -> Result<()> {
    let clones = crate::server::onesync::encode_test_clone_bits(fields);
    let length = u16::try_from(clones.len())?.to_le_bytes();
    let route = message("msgRoute", &[&u16::MAX.to_le_bytes(), &length, &clones]);
    client.peer_mut(peer).send(DATA_CHANNEL, &route)?;
    client.flush();
    Ok(())
}

async fn sync_player(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    object: u64,
    width: usize,
    nodes: PlayerNodes,
) -> Result<()> {
    let mut tree = nodes.encode(width);
    let bytes = pad_tree(&mut tree);
    let mut fields = vec![(3, 2), (16, 14), (width, object), (12, bytes)];
    fields.extend(tree);
    send_clones(client, peer, &fields)?;
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(())
}

fn player_game_state(custom: bool, width: usize) -> Fields {
    let team = if custom { 37 } else { 63 };
    let mut fields = vec![(4, 0), (6, team), (1, 0), (1, u64::from(!custom))];
    if custom {
        fields.push((7, 31));
    }
    fields.push((1, u64::from(custom)));
    if custom {
        fields.extend([(16, 43_210), (12, 1_614)]);
    }
    fields.extend([(4, 0), (1, 0), (10, 0), (2, 0)]);
    fields.extend([(1, 0), (1, 0), (2, 0), (1, 0), (1, 0), (1, 0), (2, 0)]);
    fields.extend([(34, 0), (3, 0), (1, u64::from(custom))]);
    if custom {
        fields.extend([(19, 0x7fff), (19, 0x42aaa), (19, 0x346ab)]);
    }
    fields.extend([
        (19, 0),
        (1, u64::from(custom)),
        (15, 0),
        (8, if custom { 127 } else { 128 }),
        (8, if custom { 63 } else { 128 }),
        (1, 0),
        (width, 0),
        (16, 0),
        (5, 0),
        (8, 0),
        (1, u64::from(custom)),
    ]);
    if custom {
        fields.push((10, 300));
    }
    fields.push((1, u64::from(custom)));
    if custom {
        fields.push((10, 777));
    }
    fields.extend([(1, 0), (1, u64::from(custom)), (32, 0)]);
    fields
}

async fn query(client: &mut Host<StdUdpSocket>, peer: PeerID, stage: &str) -> Result<Vec<String>> {
    let event = b"sync_pos:query\0";
    let args = rmp_serde::to_vec(&(stage,))?;
    let request = message(
        pistol::SERVER_EVENT,
        &[&(event.len() as u16).to_le_bytes(), event, &args],
    );
    client.peer_mut(peer).send(GAME_CHANNEL, &request)?;
    client.flush();
    let event = b"sync_pos:receipt\0";
    let rows = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let (_, packet) = next_kind(client, packet_type("msgNetEvent")).await;
            let (_, body) = read_message(packet.data()).context("missing client event")?;
            if body.get(4..4 + event.len()) == Some(event) {
                let (result_stage, rows): (String, Vec<String>) =
                    rmp_serde::from_slice(&body[4 + event.len()..])?;
                ensure!(result_stage == stage, "unexpected stage {result_stage:?}");
                return Ok(rows);
            }
        }
    })
    .await??;
    Ok(rows)
}

async fn drive_positions(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    remove_before_drop: bool,
) -> Result<Vec<String>> {
    next_kind(client, HANDSHAKE).await;
    let (_, ids) = next_kind(client, packet_type("msgObjectIds")).await;
    let (_, grant) = read_message(ids.data()).context("missing ID grant")?;
    let start = grant.get(2..4).context("missing granted object range")?;
    let object = u64::from(u16::from_le_bytes(start.try_into()?)) + 1;

    let mut rows = query(client, peer, "missing").await?;
    rows.extend(query(client, peer, "preclone").await?);
    let mut tree = vec![(width, 5), (5, 0b11001), (14, 0)];
    let bytes = pad_tree(&mut tree);
    let mut create = vec![
        (3, 1),
        (16, 14),
        (width, object),
        (32, 0),
        (4, 11),
        (12, bytes),
    ];
    create.extend(tree);
    send_clones(client, peer, &create)?;
    next_kind(client, packet_type("msgPackedAcks")).await;
    rows.extend(query(client, peer, "created").await?);

    for (stage, nodes) in [
        (
            "position",
            PlayerNodes {
                sector: Some(vec![(10, 514), (10, 509), (6, 25)]),
                ..PlayerNodes::default()
            },
        ),
        (
            "free",
            PlayerNodes {
                camera: Some(vec![
                    (2, 2),
                    (19, 4100),
                    (19, 0x42000),
                    (19, 0x31000),
                    (10, 0x2a0),
                    (10, 200),
                ]),
                game_state: Some(player_game_state(true, width)),
                ..PlayerNodes::default()
            },
        ),
        (
            "offset",
            PlayerNodes {
                camera: Some(vec![
                    (3, 2),
                    (19, 301),
                    (19, 0x40300),
                    (19, 923),
                    (10, 150),
                    (10, 0x300),
                ]),
                ..PlayerNodes::default()
            },
        ),
        (
            "moved",
            PlayerNodes {
                sector: Some(vec![(10, 510), (10, 515), (6, 27)]),
                ..PlayerNodes::default()
            },
        ),
        (
            "reset",
            PlayerNodes {
                camera: Some(vec![(3, 0), (10, 0), (10, 0)]),
                game_state: Some(player_game_state(false, width)),
                ..PlayerNodes::default()
            },
        ),
    ] {
        sync_player(client, peer, object, width, nodes).await?;
        rows.extend(query(client, peer, stage).await?);
    }
    if remove_before_drop {
        send_clones(client, peer, &[(3, 3), (width, object), (16, 14)])?;
        next_kind(client, packet_type("msgPackedAcks")).await;
        let removed = query(client, peer, "removed").await?;
        assert_eq!(removed[0], "PLAYER-SYNC|removed|player-ped|false");
    }
    Ok(rows)
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock FXServer with the player sync fixture"]
async fn drives_stock_player_sync_positions() -> Result<()> {
    let server: SocketAddr = std::env::var("FX_PLAYER_SYNC_ADDRESS")?.parse()?;
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = 600_000 + u64::from(std::process::id());
    let form = format!(
        "method=initConnect&name=Player+Sync+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
    );
    let request = format!(
        "POST /client HTTP/1.0\r\nHost: rockstargames.com\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    );
    let mut http = tokio::net::TcpStream::connect(server).await?;
    http.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), http.read_to_end(&mut response)).await??;
    let body = response
        .windows(4)
        .position(|field| field == b"\r\n\r\n")
        .context("invalid initConnect response")?;
    let session: serde_json::Value = serde_json::from_slice(&response[body + 4..])?;
    let token = session["token"]
        .as_str()
        .with_context(|| format!("missing local session token: {}", session["error"]))?;
    let width = if session["onesync_lh"].as_bool() == Some(true) {
        16
    } else {
        13
    };
    let (mut client, peer) = connect_client(server, token, guid).await;
    let rows = drive_positions(&mut client, peer, width, false).await?;
    client.peer_mut(peer).disconnect_now(0);
    for row in &rows {
        println!("{row}");
    }
    assert_eq!(rows, EXPECTED.lines().collect::<Vec<_>>());
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Departure {
    Disconnect,
    Quit,
    Kick,
    Shutdown,
    Timeout,
}

#[tokio::test]
async fn exposes_player_sync_positions_through_clone_updates() -> Result<()> {
    for width in [13, 16] {
        for departure in [
            Departure::Disconnect,
            Departure::Quit,
            Departure::Shutdown,
            Departure::Kick,
        ] {
            for remove_before_drop in [false, true] {
                assert_eq!(
                    run_rust_probe(width, remove_before_drop, departure).await?,
                    EXPECTED.lines().collect::<Vec<_>>(),
                    "{width}-bit clone IDs, prior removal {remove_before_drop}, {departure:?}"
                );
            }
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "waits for the 30-second game packet timeout"]
async fn exposes_player_sync_positions_on_timeout() -> Result<()> {
    let cases = [(13, false), (13, true), (16, false), (16, true)];
    let probes = cases.map(|(width, removed)| run_rust_probe(width, removed, Departure::Timeout));
    for rows in futures_util::future::try_join_all(probes).await? {
        assert_eq!(rows, EXPECTED.lines().collect::<Vec<_>>());
    }
    Ok(())
}

async fn run_rust_probe(
    width: usize,
    remove_before_drop: bool,
    departure: Departure,
) -> Result<Vec<String>> {
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/player-sync-positions");
    let mut config = ServerConfig::default();
    config.start_resources.push("player_sync_probe".into());
    config.start_resources.push("drop_position".into());
    let catalog = ResourceCatalog::discover(&fixture)?;
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = socket.local_addr()?;
    let sessions = Sessions::new(1);
    let token = sessions
        .admit(Ipv4Addr::LOCALHOST.into(), 42, "Probe".into())
        .map_err(anyhow::Error::msg)?;
    let mut onesync = OneSync::for_test_with_id_width(1, width == 16);
    let world = onesync.create_script_world();
    let state = StartupState::new(&config);
    let (incoming, mut client_events) = mpsc::channel(32);
    let (server_events, outgoing) = mpsc::channel(32);
    let mut runtime = ScriptRuntime::start_with_state(
        &catalog,
        &config,
        state.clone(),
        Some(sessions.clone()),
        Some(server_events),
        Some(world.clone()),
    )?;
    let (shutdown, receiver) = tokio::sync::watch::channel(None);
    let transport = tokio::spawn(
        Transport::new(sessions.clone())
            .with_onesync(Some(onesync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state: state.clone(),
            }))
            .run_many(
                vec![socket],
                Discovery::new("OneSync", "", "", "1".into(), 0),
                receiver,
                || {},
            ),
    );
    let (commands, commands_rx) = mpsc::channel(1);
    let (output_tx, _output) = mpsc::channel(1);
    let (_http, http_rx) = mpsc::channel(1);
    let client = async {
        let (mut client, peer) = connect_client(address, &token, 42).await;
        let result = async {
            let rows = drive_positions(&mut client, peer, width, remove_before_drop).await?;
            match departure {
                Departure::Disconnect => client.peer_mut(peer).disconnect_now(0),
                Departure::Quit => {
                    let quit = message("msgIQuit", &[b"Position probe\0"]);
                    client.peer_mut(peer).send(GAME_CHANNEL, &quit)?;
                    client.flush();
                }
                Departure::Shutdown => shutdown.send(Some("Position probe".into()))?,
                Departure::Timeout => {}
                Departure::Kick => {
                    commands
                        .send(CommandRequest::Terminal("drop_position_kick 1".into()))
                        .await?
                }
            }
            let timeout = matches!(departure, Departure::Timeout);
            let deadline = Instant::now() + Duration::from_secs(if timeout { 40 } else { 3 });
            while sessions.player_name(1).is_some() || world.player_ped(1).is_some() {
                ensure!(
                    Instant::now() < deadline,
                    "player still present after {departure:?}"
                );
                if timeout {
                    client.service()?;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Ok::<_, anyhow::Error>(rows)
        }
        .await;
        commands
            .send(CommandRequest::Terminal("quit".into()))
            .await?;
        result
    };
    let (records, _) = tokio::join!(
        client,
        runtime.run(
            &config,
            commands_rx,
            output_tx,
            &mut client_events,
            http_rx,
            |_| {}
        ),
    );
    transport.abort();
    let rows = records?;
    let code = StartupState::read(&state).text_convar("drop_position_code");
    let drop = StartupState::read(&state).text_convar("drop_position_result");
    println!("{departure:?} width={width} removed={remove_before_drop} code={code} result={drop}");
    assert_eq!(
        code,
        match departure {
            Departure::Kick => "1",
            Departure::Quit | Departure::Disconnect => "2",
            Departure::Shutdown => "7",
            Departure::Timeout => "5",
        }
    );
    let fields = drop.split('|').collect::<Vec<_>>();
    ensure!(fields.len() == 4, "missing playerDropped result: {drop}");
    assert_eq!(fields[0], "1");
    let handle = fields[1].parse::<i32>()?;
    assert_ne!(handle, 0, "{drop}");
    assert_eq!(fields[2], "true");
    assert_eq!(fields[3], "-108.000,162.000,163.000");
    assert_eq!(world.player_ped(1), None);
    assert!(world.script_entity(handle).is_none());
    assert_eq!(world.entity_coordinates(handle), None);
    Ok(rows)
}
