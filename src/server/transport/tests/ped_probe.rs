use super::*;
use anyhow::{Context, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) type Fields = Vec<(usize, u64)>;

fn encode_flags(game: Option<Fields>, movement: Option<Fields>, width: usize) -> Fields {
    let mut fields = vec![(1, 0), (1, 1), (1, u64::from(game.is_some()))];
    if let Some(game) = game {
        fields.extend([(1, 1), (1, 0), (1, 0), (1, 0)]);
        put_node(&mut fields, Some(game), width);
        fields.extend([(1, 0), (1, 0)]);
    }
    fields.push((1, 0));
    put_node(&mut fields, movement, width);
    fields.extend([(1, 0); 6]);
    fields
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

pub(super) async fn sync_player(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    object: u64,
    width: usize,
    game: Option<Fields>,
    movement: Option<Fields>,
) -> Result<()> {
    let mut tree = encode_flags(game, movement, width);
    let bytes = pad_tree(&mut tree);
    let mut fields = vec![(3, 2), (16, 14), (width, object), (12, bytes)];
    fields.extend(tree);
    send_clones(client, peer, &fields)?;
    next_kind(client, packet_type("msgPackedAcks")).await;
    Ok(())
}

pub(super) async fn query(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    stage: &str,
    [event, receipt]: [&[u8]; 2],
) -> Result<Vec<String>> {
    let args = rmp_serde::to_vec(&(stage,))?;
    let request = message(
        pistol::SERVER_EVENT,
        &[&(event.len() as u16).to_le_bytes(), event, &args],
    );
    client.peer_mut(peer).send(GAME_CHANNEL, &request)?;
    client.flush();
    let event = receipt;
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

pub(super) async fn player_object(client: &mut Host<StdUdpSocket>) -> Result<u64> {
    next_kind(client, HANDSHAKE).await;
    let (_, ids) = next_kind(client, packet_type("msgObjectIds")).await;
    let (_, grant) = read_message(ids.data()).context("missing ID grant")?;
    let start = grant.get(2..4).context("missing granted object range")?;
    Ok(u64::from(u16::from_le_bytes(start.try_into()?)) + 1)
}

pub(super) async fn create_player(
    client: &mut Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    object: u64,
) -> Result<()> {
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
    Ok(())
}

pub(super) async fn connect_stock(address: &str) -> Result<(Host<StdUdpSocket>, PeerID, usize)> {
    let server: SocketAddr = std::env::var(address)?.parse()?;
    ensure!(server.ip().is_loopback(), "fixture is loopback-only");
    let guid = 600_000 + u64::from(std::process::id());
    let form = format!(
        "method=initConnect&name=Ped+Probe&guid={guid}&protocol=12&gameName=gta5&gameBuild=3889"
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
    let (client, peer) = connect_client(server, token, guid).await;
    Ok((client, peer, width))
}

pub(super) async fn run_rust_probe(
    width: usize,
    fixture: &str,
    resource: &str,
    drive: impl AsyncFnOnce(Host<StdUdpSocket>, PeerID, usize) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture);
    let mut config = ServerConfig::default();
    config.start_resources.push(resource.into());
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
        Some(world),
    )?;
    let transport = tokio::spawn(
        Transport::new(sessions)
            .with_onesync(Some(onesync))
            .with_script_events(Some(GameEvents {
                incoming,
                outgoing,
                state,
            }))
            .run(socket, Discovery::new("OneSync", "", "", "1".into(), 0)),
    );
    let (commands, commands_rx) = mpsc::channel(1);
    let (output_tx, _output) = mpsc::channel(1);
    let (_http, http_rx) = mpsc::channel(1);
    let client = async {
        let (client, peer) = connect_client(address, &token, 42).await;
        let result = drive(client, peer, width).await;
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
    records
}
