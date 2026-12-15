use super::*;
use curl::easy::{Easy, List};
use sha1::{Digest, Sha1};
use std::sync::Arc;

const FILES: [(&str, usize); 8] = [
    ("mp_m_freemode_01^jbib_001_u.ydd", 512),
    ("mp_m_freemode_01^jbib_diff_001_a_uni.ytd", 1024),
    ("mp_f_freemode_01^feet_002_u.ydd", 256),
    ("mp_f_freemode_01^feet_diff_002_a_uni.ytd", 512),
    ("custom_car.yft", 2048),
    ("custom_car.ytd", 3072),
    ("custom_prop.ydr", 512),
    ("custom_block.ymap", 256),
];

struct Asset {
    name: String,
    size: usize,
    hash: String,
}

pub(super) struct Pack {
    assets: Vec<Asset>,
    workers: usize,
    rounds: usize,
    rate: u64,
}

struct Batch {
    files: usize,
    bytes: usize,
    latencies: Vec<Duration>,
    last: Duration,
}

pub(super) struct Downloads {
    handles: Vec<thread::JoinHandle<Result<Batch>>>,
    peers: usize,
    rounds: usize,
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(40);
    for byte in bytes {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

impl Pack {
    pub(super) fn prepare(root: &Path) -> Result<Self> {
        let resource = root.join("resources/wardrobe");
        let stream = resource.join("stream");
        fs::create_dir_all(&stream)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nclient_script 'wardrobe.lua'\n",
        )?;
        fs::write(resource.join("wardrobe.lua"), "local wardrobe = {}\n")?;
        if let Some(folder) = std::env::var_os("FX_LOAD_STREAM_DIR") {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                if entry.file_type()?.is_file()
                    && matches!(
                        entry.path().extension().and_then(|e| e.to_str()),
                        Some("ydd" | "ytd" | "ydr" | "yft" | "ymap" | "ytyp" | "ybn" | "ycd")
                    )
                {
                    fs::copy(entry.path(), stream.join(entry.file_name()))?;
                }
            }
        } else {
            for (i, (name, kib)) in FILES.into_iter().enumerate() {
                let mut bytes = vec![0; kib * 1024];
                let mut state = i as u32 + 1;
                for chunk in bytes.as_chunks_mut::<4>().0 {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    chunk.copy_from_slice(&state.to_le_bytes());
                }
                bytes[..16].copy_from_slice(b"RSC7\xa5\0\0\0\x02\0\0\0\x03\0\0\0");
                fs::write(stream.join(name), bytes)?;
            }
        }
        let mut assets = Vec::new();
        for entry in fs::read_dir(&stream)? {
            let entry = entry?;
            let bytes = fs::read(entry.path())?;
            ensure!(!bytes.is_empty());
            assets.push(Asset {
                name: entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("non-UTF8 file name"))?,
                size: bytes.len(),
                hash: digest(&Sha1::digest(&bytes)),
            });
        }
        ensure!(!assets.is_empty(), "no stream files found");
        assets.sort_by(|a, b| a.name.cmp(&b.name));
        let workers = std::env::var("LOAD_WORKERS")
            .unwrap_or_else(|_| "16".into())
            .parse()?;
        ensure!((1..=64).contains(&workers));
        let rounds = std::env::var("LOAD_DOWNLOAD_ROUNDS")
            .unwrap_or_else(|_| "1".into())
            .parse()?;
        ensure!((1..=288).contains(&rounds));
        let rate = std::env::var("LOAD_BYTES_PER_SEC")
            .unwrap_or_else(|_| "0".into())
            .parse()?;
        Ok(Self {
            assets,
            rounds,
            workers,
            rate,
        })
    }

    fn fetch(
        &self,
        addr: SocketAddr,
        token: &str,
        profile: Profile,
        batch: &mut Batch,
    ) -> Result<()> {
        let mut http = Easy::new();
        http.proxy("")?;
        http.max_recv_speed(if self.rate == 0 {
            profile.rate
        } else {
            self.rate
        })?;
        profile.http_delay();
        profile.http_delay();
        http.timeout(Duration::from_secs(10))?;
        http.fail_on_error(true)?;
        let mut headers = List::new();
        headers.append(&format!("X-CitizenFX-Token: {token}"))?;
        http.http_headers(headers)?;
        http.url(&format!("http://{addr}/client"))?;
        http.post_fields_copy(b"method=getConfiguration&resources=wardrobe")?;
        let mut body = Vec::new();
        {
            let mut transfer = http.transfer();
            transfer.write_function(|data| {
                body.extend_from_slice(data);
                Ok(data.len())
            })?;
            transfer.perform()?;
        }
        ensure!(http.response_code()? == 200);
        let config: Value = serde_json::from_slice(&body)?;
        let resource = &config["resources"][0];
        ensure!(
            resource["name"] == "wardrobe",
            "missing wardrobe configuration"
        );
        let streams = resource["streamFiles"]
            .as_object()
            .context("missing stream list")?;
        ensure!(streams.len() == self.assets.len(), "wrong stream count");
        http.get(true)?;
        let archive = resource["files"]["resource.rpf"]
            .as_str()
            .context("missing archive hash")?;
        profile.http_delay();
        download(&mut http, addr, "resource.rpf", archive, None, batch)?;
        for asset in &self.assets {
            let meta = streams.get(&asset.name).context("missing stream entry")?;
            ensure!(
                meta["size"] == asset.size && meta["hash"] == asset.hash,
                "wrong metadata for {}",
                asset.name
            );
            profile.http_delay();
            download(
                &mut http,
                addr,
                &asset.name,
                &asset.hash,
                Some(asset.size),
                batch,
            )?;
        }
        Ok(())
    }

    pub(super) fn start(
        self,
        addr: SocketAddr,
        tokens: Vec<String>,
        start: Instant,
        seconds: u64,
        wan: bool,
    ) -> Downloads {
        let pack = Arc::new(self);
        let peers = tokens.len();
        let tokens = Arc::new(tokens);
        let workers = pack.workers.min(peers);
        let rounds = pack.rounds;
        let packs = peers * rounds;
        let burst = std::env::var_os("LOAD_BURST").is_some();
        println!(
            "STREAM_START workers={workers} burst={burst} bytes_per_sec_per_worker={}",
            pack.rate
        );
        let handles = (0..workers)
            .map(|worker| {
                let tokens = tokens.clone();
                let pack = pack.clone();
                thread::spawn(move || {
                    let mut batch = Batch {
                        files: 0,
                        bytes: 0,
                        latencies: Vec::new(),
                        last: Duration::ZERO,
                    };
                    for index in (worker..packs).step_by(workers) {
                        let i = index % peers;
                        if !burst {
                            let due = Duration::from_secs_f64(
                                seconds as f64 * 0.9 * index as f64 / packs as f64,
                            );
                            thread::sleep(due.saturating_sub(start.elapsed()));
                        }
                        let before = Instant::now();
                        let profile = if wan {
                            Profile::for_peer(i)
                        } else {
                            Profile::default()
                        };
                        pack.fetch(addr, &tokens[i], profile, &mut batch)
                            .with_context(|| format!("download for peer {}", i + 1))?;
                        batch.latencies.push(before.elapsed());
                        batch.last = start.elapsed();
                    }
                    Ok(batch)
                })
            })
            .collect();
        Downloads {
            handles,
            peers,
            rounds,
        }
    }
}

fn download(
    http: &mut Easy,
    addr: SocketAddr,
    name: &str,
    hash: &str,
    size: Option<usize>,
    batch: &mut Batch,
) -> Result<()> {
    let path = http.url_encode(name.as_bytes());
    http.url(&format!("http://{addr}/files/wardrobe/{path}"))?;
    let mut bytes = 0;
    let mut sha = Sha1::new();
    {
        let mut transfer = http.transfer();
        transfer.write_function(|data| {
            bytes += data.len();
            sha.update(data);
            Ok(data.len())
        })?;
        transfer.perform().with_context(|| format!("GET {name}"))?;
    }
    ensure!(
        http.response_code()? == 200
            && bytes > 0
            && size.is_none_or(|s| s == bytes)
            && digest(&sha.finalize()) == hash,
        "invalid download {name}"
    );
    batch.bytes += bytes;
    batch.files += 1;
    Ok(())
}

impl Downloads {
    pub(super) fn finish(self, elapsed: f64) -> Result<()> {
        let workers = self.handles.len();
        let mut times = Vec::new();
        let mut bytes = 0;
        let mut files = 0;
        let mut last = Duration::ZERO;
        for handle in self.handles {
            let batch = handle
                .join()
                .map_err(|_| anyhow::anyhow!("download worker failed"))??;
            times.extend(batch.latencies);
            bytes += batch.bytes;
            files += batch.files;
            last = last.max(batch.last);
        }
        ensure!(times.len() == self.peers * self.rounds);
        times.sort_unstable();
        let seconds = last.as_secs_f64();
        println!(
            "STREAM workers={workers} peers={} files={files} bytes={bytes} end_s={seconds:.3} MBps={:.2} pack_p95_ms={:.2} rounds={}",
            self.peers,
            bytes as f64 / seconds / 1e6,
            times[times.len() * 95 / 100].as_secs_f64() * 1000.,
            self.rounds
        );
        ensure!(
            seconds <= elapsed,
            "downloads exceeded active traffic window"
        );
        Ok(())
    }
}
