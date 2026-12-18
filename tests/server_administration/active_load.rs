mod movement_acks;
mod network;
mod vehicle_replay;
use vehicle_replay::Replay;
mod streaming;
use movement_acks::{MovementAcks, PeerFrames};
use network::{Network, Profile};
use rusty_enet::PacketKind;
use std::{collections::BTreeSet, rc::Rc};
type LoadPeer = PlayerPeer<Network>;

use super::*;

fn packed_bits(fields: &[(usize, u64)]) -> Vec<u8> {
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

enum Route {
    Create,
    Movement(Option<u32>),
    Acks,
}

fn route_packet(route: Route, mut fields: Vec<(usize, u64)>) -> (Vec<u8>, PacketKind) {
    let name = match route {
        Route::Acks => "netacks",
        Route::Create | Route::Movement(_) => "netclones",
    };
    if let Route::Movement(Some(frame)) = route {
        fields.splice(..0, [(3, 6), (32, u64::from(frame))]);
    }
    fields.push((3, 7));
    let mut b = rage_hash(name).to_le_bytes().to_vec();
    b.extend(lz4_flex::block::compress(&packed_bits(&fields)));
    let mut pkt = rage_hash("msgRoute").to_le_bytes().to_vec();
    pkt.extend([255, 255]);
    pkt.extend((b.len() as u16).to_le_bytes());
    pkt.extend(b);
    let kind = match route {
        Route::Movement(_) => PacketKind::Unreliable { sequenced: true },
        Route::Create | Route::Acks => PacketKind::Reliable,
    };
    (pkt, kind)
}

fn route(p: &mut LoadPeer, route: Route, fields: Vec<(usize, u64)>) -> Result<()> {
    let (data, kind) = route_packet(route, fields);
    p.host.peer_mut(p.peer).send(1, &Packet::new(data, kind))?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Motion {
    Default,
    Walk,
    Fog,
}

fn movement(
    p: &mut LoadPeer,
    object_id: u64,
    frame: Option<u32>,
    i: usize,
    g: usize,
    k: u64,
    motion: Motion,
) -> Result<()> {
    let group = i / g;
    let sector = (
        412 + (group % 12) as u64 * 19,
        412 + (group / 12) as u64 * 19,
    );
    let ((sx, sy), x, y, z) = match motion {
        Motion::Default => (
            sector,
            (i % g * 15) as u64 % 2800 + 100 + (k * 22 % 1100),
            1200,
            900,
        ),
        Motion::Walk => {
            let slot = (i % g) as u64;
            let step = (k * 6 % 1200).abs_diff(600);
            (
                sector,
                100 + slot % 44 * 76 + step,
                100 + slot / 44 * 76,
                900,
            )
        }
        Motion::Fog => {
            let step = (k % 40).abs_diff(20);
            let side = if i % 8 < 4 { i % 2 } else { i / 2 % 2 };
            let lane = (i / 8 * 2 + side) as u64;
            match i % 8 {
                0 | 1 => ((517, 493), 2341 + step, 3472 + lane, 700),
                2 | 3 => ((517, 493), 2872 + step, 3472 + lane, 700),
                4 | 6 => ((517, 494), 2720 + step, 818 + lane, 700),
                _ => ((517, 494), 2720 + step, 439 + lane, 700),
            }
        }
    };
    let tree = vec![
        (3, 1),
        (3, 0),
        (1, 1),
        (16, 26),
        (10, sx),
        (10, sy),
        (6, 25),
        (1, 1),
        (16, 37),
        (1, 0),
        (12, x),
        (12, y),
        (12, z),
        (2, 0),
    ];
    let len = tree.iter().map(|(w, _)| *w).sum::<usize>();
    let mut fields = vec![
        (3, 2),
        (16, 14),
        (16, object_id),
        (12, len.div_ceil(8) as u64),
    ];
    fields.extend(tree);
    fields.push(((8 - len % 8) % 8, 0));
    route(p, Route::Movement(frame), fields)
}

fn shoot(p: &mut LoadPeer, other: u16, k: u16) -> Result<()> {
    let mut b = rage_hash("msgNetGameEventV2").to_le_bytes().to_vec();
    b.push(1);
    b.extend(other.to_le_bytes());
    b.extend(rage_hash("WEAPON_DAMAGE_EVENT").to_le_bytes());
    b.extend(k.to_le_bytes());
    b.extend([0, 192]);
    b.extend([0; 16]);
    p.host.peer_mut(p.peer).send(1, &Packet::reliable(b))?;
    Ok(())
}

#[derive(Default)]
struct Histogram {
    bins: Vec<usize>,
    count: usize,
}

impl Histogram {
    fn push(&mut self, value: u64) {
        let index = value.min(600_000) as usize;
        if index >= self.bins.len() {
            self.bins.resize(index + 1, 0);
        }
        self.bins[index] += 1;
        self.count += 1;
    }

    fn percentile(&self, percent: usize) -> usize {
        let mut rank = self.count * percent / 100;
        for (i, n) in self.bins.iter().enumerate() {
            if rank < *n {
                return i;
            }
            rank -= *n;
        }
        0
    }
}

#[test]
fn bounded_histogram_reports_order_statistics() {
    let mut h = Histogram::default();
    for x in (0..100).rev() {
        h.push(x);
    }
    assert_eq!(h.percentile(95), 95);
    h.push(u64::MAX);
    assert_eq!(h.percentile(99), 99);
    assert_eq!(h.bins.len(), 600001);
}

#[derive(Default)]
struct Stats {
    latencies: Histogram,
    window: Histogram,
    acks: MovementAcks,
    updates: u64,
    game: u64,
    bytes: u64,
    sequence_errors: u64,
}

struct Bot {
    p: LoadPeer,
    bucket_members: Option<Rc<BTreeSet<u16>>>,
    hidden_by_wall: Option<u16>,
    waiting_for_partner: Option<u16>,
    replay: Option<Replay>,
    vehicle_owner: bool,
    frames: PeerFrames,
    object_id: u64,
    sequence: u64,
    partner: u16,
    expected_damage: u64,
    k: u64,
    offset: u64,
    changed: bool,
    last: Option<f64>,
}

fn service(bot: &mut Bot, stats: &mut Stats, start: Instant) -> Result<()> {
    let p = &mut bot.p;
    p.host.socket_mut().advance()?;
    while let Some(ev) = p.host.service()?.map(rusty_enet::Event::no_ref) {
        let packet = match ev {
            EventNoRef::Receive { packet, .. } => packet,
            EventNoRef::Disconnect { .. } => anyhow::bail!("disconnect {}", p.id),
            _ => continue,
        };
        let b = packet.data();
        stats.bytes += b.len() as u64;
        let kind = u32::from_le_bytes(b[..4].try_into()?);
        if kind == rage_hash("msgObjectIds") && bot.object_id == 0 {
            bot.object_id = u16::from_le_bytes(b[6..8].try_into()?) as u64 + 1;
        }
        if kind == rage_hash("msgPackedAcks") {
            if bot.vehicle_owner
                && (10..=22).contains(&(u64::from_le_bytes(b[4..12].try_into()?) >> 8))
            {
                continue;
            }
            bot.frames
                .receive(&b[4..], bot.object_id, &mut stats.acks)?;
        }
        if kind == rage_hash("msgNetGameEventV2") {
            ensure!(b[4..6] == bot.partner.to_le_bytes(), "wrong damage source");
            ensure!(b[6..10] == rage_hash("WEAPON_DAMAGE_EVENT").to_le_bytes());
            let sequence = u16::from_le_bytes(b[10..12].try_into()?);
            ensure!(
                sequence == bot.expected_damage as u16,
                "damage sequence mismatch for {} from {}, expected {}, received {sequence}",
                p.id,
                bot.partner,
                bot.expected_damage as u16
            );
            bot.expected_damage += 20;
            stats.game += 1;
        }
        if kind == rage_hash("msgNetEvent") && b.get(8..17) == Some(b"load:out\0") {
            let (sequence, t, x): (u64, u64, f64) = rmp_serde::from_slice(&b[17..])?;
            if sequence != bot.sequence {
                stats.sequence_errors += 1;
            }
            bot.sequence = sequence + 1;
            if bot.last.is_some_and(|last| last != x) {
                bot.changed = true;
            }
            bot.last = Some(x);
            let latency = (start.elapsed().as_micros() as u64)
                .saturating_sub(t)
                .div_ceil(100);
            stats.latencies.push(latency);
            stats.window.push(latency);
        }
        if kind == rage_hash("msgPackedClones") {
            let header = u64::from_le_bytes(b[4..12].try_into()?);
            let bits = lz4_flex::block::decompress(&b[12..], 16384)?;
            let mut pos = 0;
            let mut read = |n: usize| {
                let mut x = 0u64;
                for i in pos..pos + n {
                    x = x << 1 | ((bits[i / 8] >> (7 - i % 8)) & 1) as u64;
                }
                pos += n;
                x
            };
            let mut acks = Vec::new();
            loop {
                match read(3) {
                    v @ (1 | 2) => {
                        let object_id = read(16);
                        let owner = read(16);
                        ensure!(
                            bot.hidden_by_wall != Some(owner as u16),
                            "received player {owner} behind concrete on {}",
                            p.id
                        );
                        if bot.waiting_for_partner == Some(owner as u16) {
                            bot.waiting_for_partner = None;
                        }
                        if let Some(members) = &bot.bucket_members {
                            ensure!(
                                members.contains(&(owner as u16)),
                                "out-of-bucket clone {object_id} from {owner} for {}",
                                p.id
                            );
                        }
                        if v == 1 {
                            read(36);
                        }
                        let uniqifier = read(16);
                        if v == 1 {
                            acks.extend([(3, 1), (16, object_id), (16, uniqifier)])
                        } else {
                            stats.updates += 1;
                        }
                        read(96);
                        let size = read(12);
                        let mut remaining = 8 * size as usize;
                        if let Some(replay) = &mut bot.replay {
                            replay.observe(object_id, owner, uniqifier, v == 1, &mut |width| {
                                remaining -= width;
                                read(width)
                            })?;
                        }
                        read(remaining);
                    }
                    3 => {
                        let culled = read(1) != 0;
                        let id = read(16);
                        let generation = read(16);
                        if let Some(replay) = &mut bot.replay
                            && !replay.remove(id, generation, culled)?
                        {
                            continue;
                        }
                        acks.extend([(3, 3), (16, id), (16, generation)]);
                    }
                    5 => {
                        read(64);
                    }
                    _ => break,
                }
            }
            if !acks.is_empty() {
                route(p, Route::Acks, acks)?;
            }
            if header & 1 == 1 {
                let mut msg = rage_hash("gameStateAck").to_le_bytes().to_vec();
                msg.extend((header >> 8).to_le_bytes());
                msg.extend([0, 0]);
                p.host.peer_mut(p.peer).send(1, &Packet::unreliable(msg))?;
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn usage(pid: u32) -> (u64, u64) {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let f: Vec<_> = s.split_whitespace().collect();
    (
        f[13].parse::<u64>().unwrap() + f[14].parse::<u64>().unwrap(),
        f[23].parse::<u64>().unwrap() / 256,
    )
}

#[cfg(windows)]
mod windows_metrics;
#[cfg(windows)]
use windows_metrics::{handles, usage};

#[cfg(target_os = "linux")]
fn handles(pid: u32) -> Result<usize> {
    Ok(fs::read_dir(format!("/proc/{pid}/fd"))?.count())
}

fn report_window(seconds: u64, pid: u32, window: &mut Histogram) -> Result<()> {
    println!(
        "WINDOW t={seconds} replies={} lua_p95_ms={:.1} lua_p99_ms={:.1} rss_mib={} handles={}",
        window.count,
        window.percentile(95) as f64 / 10.,
        window.percentile(99) as f64 / 10.,
        usage(pid).1,
        handles(pid)?
    );
    #[cfg(windows)]
    println!(
        "HOST_UDP t={seconds} ipv4_errors={}",
        windows_metrics::udp_errors()?
    );
    *window = Histogram::default();
    Ok(())
}

#[test]
#[ignore = "release load test with a pinned OneSync dictionary"]
fn active_onesync_load() -> Result<()> {
    drive(false)
}

#[test]
#[ignore = "release load test with authenticated stream downloads"]
fn active_onesync_streaming() -> Result<()> {
    drive(true)
}

#[cfg(windows)]
fn pin_current_thread(variable: &str) -> Result<()> {
    ensure!(
        std::env::var_os(variable).is_none(),
        "{variable} requires Linux taskset"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn pin_current_thread(variable: &str) -> Result<()> {
    let Some(cpus) = std::env::var_os(variable) else {
        return Ok(());
    };
    let task = fs::read_link("/proc/thread-self")?;
    let tid = task.file_name().context("missing thread ID")?;
    let status = Command::new("taskset")
        .args(["--pid", "--cpu-list"])
        .arg(&cpus)
        .arg(tid)
        .status()?;
    ensure!(status.success(), "cannot apply {variable}");
    Ok(())
}

fn reconnect(addr: SocketAddr, n: usize) -> Result<()> {
    let (mut client, _) = LoadPeer::connect_session(addr, addr, 800000, None)?;
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        client.host.service()?;
        thread::sleep(Duration::from_millis(5));
    }
    ensure!(
        info(addr, "/dynamic.json", "")?["clients"] == n + 1,
        "join count"
    );
    client.host.peer_mut(client.peer).disconnect_now(0);
    client.host.flush();
    let deadline = Instant::now() + TIMEOUT;
    while info(addr, "/dynamic.json", "")?["clients"] != n {
        ensure!(Instant::now() < deadline, "client did not leave");
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn assign_buckets(server: &mut Server, root: &Path, bots: &mut [Bot], group: usize) -> Result<()> {
    let mut commands = 0;
    for (index, peers) in bots.chunks_mut(group).enumerate() {
        let members = Rc::new(peers.iter().map(|bot| bot.p.id).collect::<BTreeSet<_>>());
        for batch in peers.chunks_mut(32) {
            let mut command = format!("load_bucket {}", index + 1);
            for bot in batch {
                bot.bucket_members = Some(Rc::clone(&members));
                command.push_str(&format!(" {}", bot.p.id));
            }
            server.send(&command)?;
            commands += 1;
        }
    }
    server.wait_for_count(root, "LOAD_BUCKET_READY", commands)?;
    Ok(())
}

fn drive(stream_assets: bool) -> Result<()> {
    let setting = |name, default| -> Result<usize> {
        match std::env::var(name) {
            Ok(value) => Ok(value.parse()?),
            Err(std::env::VarError::NotPresent) => Ok(default),
            Err(error) => Err(error.into()),
        }
    };
    let numbered = match setting("LOAD_NUMBERED", 0)? {
        0 => false,
        1 => true,
        _ => anyhow::bail!("LOAD_NUMBERED must be 0 or 1"),
    };
    let walk = std::env::var_os("LOAD_WALK").is_some();
    let fog = std::env::var_os("LOAD_FOG_ROOT");
    let n = setting("LOAD_PLAYERS", 1000)?;
    let g = setting("LOAD_GROUP", 16)?;
    let routed = match setting("LOAD_BUCKETS", 0)? {
        0 => false,
        1 => true,
        _ => anyhow::bail!("LOAD_BUCKETS must be 0 or 1"),
    };
    let position = |i: usize| if routed { i % g } else { i };
    let secs = setting("LOAD_SECONDS", 60)? as u64;
    let churn = setting("LOAD_REJOIN_SECONDS", 0)? as u64;
    let slots = n
        .checked_add(usize::from(churn > 0))
        .context("invalid player count")?;
    ensure!(
        slots <= 2048 && (churn == 0 || (3..=secs).contains(&churn)),
        "rejoins need a free slot and an interval of 3..={secs}s"
    );
    ensure!(
        (2..=2048).contains(&n)
            && n.is_multiple_of(2)
            && g >= 2
            && g.is_multiple_of(2)
            && (2..=86400).contains(&secs)
    );
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let motion = if let Some(directory) = &fog {
        ensure!(
            n.is_multiple_of(8) && n <= 128 && !routed && !walk,
            "the fog scene uses up to 128 players in groups of eight in one bucket"
        );
        let map = Path::new(directory).join("fog-of-war.bin");
        let dest = root.join("fog-of-war.bin");
        fs::hard_link(&map, &dest).or_else(|_| fs::copy(&map, &dest).map(|_| ()))?;
        Motion::Fog
    } else if walk {
        Motion::Walk
    } else {
        Motion::Default
    };
    let pack = stream_assets
        .then(|| streaming::Pack::prepare(root))
        .transpose()?;
    let resources = if stream_assets {
        "'load','wardrobe'"
    } else {
        "'load'"
    };
    let resource = root.join("resources/load");
    fs::create_dir_all(&resource)?;
    fs::write(resource.join("load.lua"), include_str!("load/load.lua"))?;
    fs::write(
        resource.join("fxmanifest.lua"),
        include_str!("load/fxmanifest.lua"),
    )?;
    fs::copy(
        std::env::var("FX_ONESYNC_DICTIONARY")?,
        root.join("dictionary.bin"),
    )?;
    fs::write(
        root.join("server.toml"),
        format!(
            "bind='127.0.0.1:0'\nlocal_game=true\nlocal_builtin_resources=false\nlocal_onesync=true\nlocal_onesync_extended_ids=true\nlocal_onesync_big=true\nonesync_dictionary='dictionary.bin'\nmax_clients={slots}\nstart_resources=[{resources}]\n"
        ),
    )?;
    let binary = std::env::var_os("LOAD_EXECUTABLE")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_fxserver-rust").into());
    let mut args = vec!["server.toml"];
    if fog.is_some() {
        args.extend(["+set", "sv_enableFogOfWar", "true"]);
    }
    let mut server = Server::launch_binary(Path::new(&binary), root, &args, &[])?;
    let log = if fog.is_some() {
        let log = server.wait_for_count_with_timeout(
            root,
            "UDP discovery listening on ",
            1,
            Duration::from_secs(120),
        )?;
        ensure!(
            log.contains("opaque triangles"),
            "fog of war was not loaded"
        );
        log
    } else {
        server.wait_for(root, "UDP discovery listening on ")?
    };
    let addr = addresses(&log, "FxServer-Rust UDP discovery listening on ")?[0];
    ensure!(addr.ip().is_loopback());
    let pid = server.child.id();
    pin_current_thread("LOAD_GAME_CPUS")?;
    println!(
        "START {n} group={g} seconds={secs} walk={walk} numbered={numbered} pid={pid} buckets={routed}"
    );
    #[cfg(windows)]
    println!(
        "HOST_UDP t=0 ipv4_errors={}",
        windows_metrics::udp_errors()?
    );
    #[cfg(windows)]
    let drops = || -1;
    #[cfg(target_os = "linux")]
    let endpoint = format!("0100007F:{:04X}", addr.port());
    #[cfg(target_os = "linux")]
    let drops = || {
        fs::read_to_string("/proc/net/udp")
            .unwrap()
            .lines()
            .find(|line| line.split_whitespace().nth(1) == Some(endpoint.as_str()))
            .and_then(|l| l.split_whitespace().last()?.parse::<i64>().ok())
            .unwrap_or(-1)
    };
    let mut tokens = Vec::new();
    let mut bots: Vec<Bot> = Vec::new();
    let mut stats = Stats::default();
    let setup = Instant::now();
    for i in 0..n {
        let (p, token) = LoadPeer::connect_session(addr, addr, 770000 + i as u64, None)
            .with_context(|| format!("join {}", i + 1))?;
        if stream_assets {
            tokens.push(token);
        }
        bots.push(Bot {
            p,
            bucket_members: None,
            hidden_by_wall: None,
            waiting_for_partner: None,
            object_id: 0,
            replay: None,
            vehicle_owner: false,
            frames: PeerFrames::new(numbered),
            k: 0,
            sequence: 0,
            partner: 0,
            expected_damage: ((i ^ 1) % 20) as u64,
            offset: (i * 50000 / n) as u64,
            changed: false,
            last: None,
        });
        if i % 4 == 0 {
            for bot in &mut bots {
                service(bot, &mut stats, setup)?;
            }
        }
    }
    if routed {
        assign_buckets(&mut server, root, &mut bots, g)?;
    }
    let wan = std::env::var_os("LOAD_WAN").is_some();
    let loss = setting("LOAD_LOSS_BPS", 5)? as u64;
    ensure!(
        loss <= 500 && (wan || std::env::var_os("LOAD_LOSS_BPS").is_none()),
        "LOAD_LOSS_BPS requires LOAD_WAN=1 and 0..=500 basis points"
    );
    if wan {
        for (i, bot) in bots.iter_mut().enumerate() {
            bot.p.host.socket_mut().configure(i);
        }
    }
    let mut ids = BTreeSet::new();
    if fog.is_some() {
        for i in 0..n {
            bots[i].waiting_for_partner = Some(bots[i ^ 1].p.id);
            if i % 8 < 4 {
                bots[i].hidden_by_wall = Some(bots[i ^ 2].p.id);
            }
        }
    }
    for i in 0..n {
        let bot = &mut bots[i];
        while bot.object_id == 0 {
            service(bot, &mut stats, setup)?;
            ensure!(setup.elapsed().as_secs() < 90);
        }
        ensure!(ids.insert(bot.p.id));
        route(
            &mut bot.p,
            Route::Create,
            vec![
                (3, 1),
                (16, 14),
                (16, bot.object_id),
                (32, 0),
                (4, 11),
                (12, 5),
                (16, 5),
                (5, 25),
                (14, 0),
                (5, 0),
            ],
        )?;
        movement(
            &mut bot.p,
            bot.object_id,
            bot.frames.warmup(),
            position(i),
            g,
            0,
            motion,
        )?;
        bot.p.host.flush();
        if i % 8 == 7 {
            if std::env::var_os("FAST_SPAWN").is_some() {
                thread::sleep(Duration::from_millis(2));
            } else {
                let until = Instant::now() + Duration::from_millis(60);
                while Instant::now() < until {
                    for b in &mut bots {
                        service(b, &mut stats, setup)?;
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
    let warm = Instant::now();
    while warm.elapsed().as_secs() < 3 {
        for bot in &mut bots {
            service(bot, &mut stats, setup)?;
        }
        thread::sleep(Duration::from_millis(1));
    }
    println!(
        "READY {} in {:.2}s acks={} sync={}",
        ids.len(),
        setup.elapsed().as_secs_f64(),
        stats.acks.matched(),
        stats.updates
    );
    for [left, right] in bots.as_chunks_mut::<2>().0 {
        left.partner = right.p.id;
        right.partner = left.p.id;
    }
    stats = Stats::default();
    let mut sent = 0;
    let mut scripts = 0;
    let mut shots = 0;
    let mut worst = 0;
    let mut cycles = 0;
    let mut pings: BTreeMap<u64, Histogram> = BTreeMap::new();
    if wan {
        for bot in &mut bots {
            bot.p.host.socket_mut().enable_loss(loss);
        }
    }
    let cpu = usage(pid).0;
    let driver_start = usage(std::process::id()).0;
    let start = Instant::now();
    let downloads = if let Some(pack) = pack {
        let launch = move || pack.start(addr, tokens, start, secs, wan);
        if std::env::var_os("LOAD_HTTP_CPUS").is_some() {
            Some(
                thread::spawn(move || {
                    pin_current_thread("LOAD_HTTP_CPUS")?;
                    Ok::<_, anyhow::Error>(launch())
                })
                .join()
                .map_err(|_| anyhow::anyhow!("download launcher failed"))??,
            )
        } else {
            Some(launch())
        }
    } else {
        None
    };
    if std::env::var_os("LOAD_VEHICLES").is_some() {
        ensure!(!numbered, "vehicle frames require unnumbered movement");
        bots[0].vehicle_owner = true;
        if g >= 4 && n >= 4 {
            bots[2].vehicle_owner = true;
        }
        bots[1].replay = Some(Replay::new(bots[0].object_id + 1));
    }
    let mut sample = 0;
    let mut rejoin = None;
    let mut joins = 0;
    while sent < n as u64 * secs * 20 {
        ensure!(
            start.elapsed().as_secs() < secs + 1,
            "driver missed send deadline"
        );
        if start.elapsed().as_secs() >= sample {
            if wan && sample > 0 {
                for (i, bot) in bots.iter().enumerate() {
                    let rtt = bot.p.host.peer(bot.p.peer).round_trip_time().as_millis();
                    pings
                        .entry(Profile::for_peer(i).rtt)
                        .or_default()
                        .push(rtt as u64);
                }
            }
            if sample > 0 && sample < secs && sample.is_multiple_of(300) {
                report_window(sample, pid, &mut stats.window)?;
            }
            if churn > 0 && sample % churn == churn / 2 && sample + 1 < secs {
                if let Some(task) = rejoin.take() {
                    finish_join(task)?;
                }
                rejoin = Some(thread::spawn(move || reconnect(addr, n)));
                joins += 1;
            }
            sample += 1;
            println!(
                "t={:.2} sent={sent} acks={} replies={}/{} forwarded={}/{} server_ticks={} driver_ticks={} socket_drops={}",
                start.elapsed().as_secs_f64(),
                stats.acks.matched(),
                stats.latencies.count,
                scripts,
                stats.game,
                shots,
                usage(pid).0 - cpu,
                usage(std::process::id()).0 - driver_start,
                drops()
            );
        }
        cycles += 1;
        let (owner, observers) = bots.split_at_mut(1);
        if let Some((observer, others)) = observers.split_first_mut()
            && let Some(replay) = &mut observer.replay
        {
            let recipient = others
                .first_mut()
                .filter(|bot| bot.vehicle_owner)
                .map(|bot| &mut bot.p);
            replay.advance(&mut owner[0].p, recipient)?;
        }
        for (i, bot) in bots.iter_mut().enumerate() {
            service(bot, &mut stats, start).with_context(|| {
                format!(
                    "t={:.3} socket_drops={} sent={sent} acks={} replies={}/{} forwarded={}/{}",
                    start.elapsed().as_secs_f64(),
                    drops(),
                    stats.acks.matched(),
                    stats.latencies.count,
                    scripts,
                    stats.game,
                    shots
                )
            })?;
            let now = start.elapsed().as_micros() as u64;
            let due = bot.k * 50000 + bot.offset;
            if now >= due && bot.k < secs * 20 {
                worst = worst.max(now - due);
                let k = bot.k;
                movement(
                    &mut bot.p,
                    bot.object_id,
                    bot.frames.next_frame(),
                    position(i),
                    g,
                    k + 1,
                    motion,
                )?;
                sent += 1;
                if k % 20 == (i % 20) as u64 {
                    shoot(&mut bot.p, bot.partner, k as u16)?;
                    shots += 1;
                }
                if k % 10 == (i % 10) as u64 {
                    bot.p.send_event("load:input", (k / 10, now))?;
                    scripts += 1;
                }
                bot.p.host.flush();
                bot.k += 1;
            }
        }
        thread::sleep(Duration::from_micros(350));
    }
    let elapsed = start.elapsed().as_secs_f64();
    let (end, rss) = usage(pid);
    let driver = usage(std::process::id()).0 - driver_start;
    let live = stats.latencies.count;
    let delta = end - cpu;
    let live_bytes = stats.bytes;
    let live_updates = stats.updates;
    let drain = Instant::now();
    while drain.elapsed().as_secs() < 2 {
        for bot in &mut bots {
            service(bot, &mut stats, start)?;
        }
        thread::sleep(Duration::from_millis(1));
    }
    if wan {
        for (target, samples) in pings {
            println!(
                "PING base_ms={target} samples={} p50_ms={} p95_ms={} p99_ms={}",
                samples.count,
                samples.percentile(50),
                samples.percentile(95),
                samples.percentile(99)
            );
        }
        println!(
            "NETWORK simulated_drops={}",
            bots.iter()
                .map(|b| b.p.host.socket().dropped())
                .sum::<u64>()
        );
    }
    if let Some(task) = rejoin {
        finish_join(task)?;
        println!("CHURN completed={joins}");
    }
    report_window(secs, pid, &mut stats.window)?;
    println!("end socket_drops={}", drops());
    println!(
        "LIVE_TRANSPORT updates={live_updates} bytes={live_bytes} MBps={:.3}",
        live_bytes as f64 / elapsed / 1e6
    );
    let pct = |x: usize| stats.latencies.percentile(x) as f64 / 10.;
    let count = info(addr, "/dynamic.json", "")?;
    println!(
        "RESULT n={n} g={g} secs={elapsed:.3} connected={} moves={sent} acks={} updates={} scripts={scripts} live={live} replies={} gaps={} shots={shots} forwarded={} moving={} p50={:.1} p95={:.1} p99={:.1} worst_send_ms={} cycles={cycles} cpu={:.1} driver={:.1} rss={rss} MBps={:.2}",
        count["clients"],
        stats.acks.matched(),
        stats.updates,
        stats.latencies.count,
        stats.sequence_errors,
        stats.game,
        bots.iter().filter(|b| b.changed).count(),
        pct(50),
        pct(95),
        pct(99),
        worst / 1000,
        delta as f64 / elapsed,
        driver as f64 / elapsed,
        stats.bytes as f64 / elapsed / 1e6
    );
    if numbered {
        println!(
            "MOVEMENT_ACKS unique={} duplicates={} gaps={} unexpected={}",
            stats.acks.unique,
            stats.acks.duplicates,
            stats.acks.gaps(sent),
            stats.acks.unexpected
        );
    } else {
        println!("MOVEMENT_ACKS unnumbered_sync={}", stats.acks.unnumbered);
    }
    if let Some(downloads) = downloads {
        downloads.finish(elapsed)?;
    }
    server.send("quit load")?;
    ensure!(server.exit()?.success());
    let log = fs::read_to_string(root.join("server.log"))?;
    for line in log.lines().filter(|l| l.contains("TICK_WINDOW")) {
        println!("{line}");
    }
    println!(
        "{}",
        log.lines()
            .rfind(|l| l.contains("TOTAL"))
            .unwrap_or("missing")
    );
    if let Some(replay) = &bots[1].replay {
        replay.verify(bots[0].p.id)?;
    }
    ensure!(count["clients"] == n);
    if fog.is_some() {
        ensure!(
            bots.iter().all(|b| b.waiting_for_partner.is_none()),
            "an observer never received the expected player on the same side or through glass"
        );
        println!(
            "FOG_SCOPE concrete_absent={} same_side_present={} glass_present={}",
            n / 2,
            n / 2,
            n / 2
        );
    }
    ensure!(
        bots.iter()
            .all(|b| b.changed && b.sequence == secs * 2 && b.expected_damage / 20 == secs)
    );
    ensure!(stats.latencies.count == scripts && stats.sequence_errors == 0);
    ensure!(stats.game == shots);
    ensure!(stats.updates > 0 && stats.acks.matched() * 100 >= sent * 99);
    Ok(())
}

fn finish_join(task: thread::JoinHandle<Result<()>>) -> Result<()> {
    task.join()
        .map_err(|_| anyhow::anyhow!("join worker failed"))?
}
