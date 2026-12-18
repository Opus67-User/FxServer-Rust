use super::*;
use std::sync::OnceLock;

fn copy_node(root: &Path, node: &[u8], rate: usize) -> Result<()> {
    install_node(root, None, node.len() as u64, NODE_HASH, |path| {
        let mut file = fs::File::create(path)?;
        let start = Instant::now();
        let mut sent = 0;
        for chunk in node.chunks(256 * 1024) {
            sent += chunk.len();
            if rate != 0 {
                let due = Duration::from_secs_f64(sent as f64 / rate as f64);
                std::thread::sleep(due.saturating_sub(start.elapsed()));
            }
            file.write_all(chunk)?;
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires CFX_RUNTIME_ARCHIVE, FX_SETUP_NODE and FX_SETUP_GAME"]
fn compare_dashboard_preparation() -> Result<()> {
    let archive = env::var_os("CFX_RUNTIME_ARCHIVE").context("Missing CFX_RUNTIME_ARCHIVE")?;
    let node = fs::read(env::var_os("FX_SETUP_NODE").context("Missing FX_SETUP_NODE")?)?;
    let game = fs::read(env::var_os("FX_SETUP_GAME").context("Missing FX_SETUP_GAME")?)?;
    ensure!(digest(Path::new(&archive), "fixture")? == ARCHIVE_HASH);
    ensure!(hex(&Sha256::digest(&node)) == NODE_HASH);
    ensure!(!game.is_empty());
    static BUNDLE: OnceLock<(Vec<u8>, String, String)> = OnceLock::new();
    let (compressed, size, sha256) = BUNDLE.get_or_init(|| {
        (
            miniz_oxide::deflate::compress_to_vec_zlib(&game, 9),
            game.len().to_string(),
            hex(&Sha256::digest(&game)),
        )
    });
    let binary = BundledFile {
        compressed,
        size,
        sha256,
    };
    for pair in 0..=6 {
        for rate in [0, 8 * 1024 * 1024] {
            for staged in [pair % 2 == 0, pair % 2 != 0] {
                let dir = tempfile::tempdir()?;
                let root = dir.path();
                let runtime = root.join("txRuntime");
                fs::copy(&archive, root.join(".fxserver-runtime.7z"))?;
                let start = Instant::now();
                let mut node_time = Duration::ZERO;
                let mut prepared = Duration::ZERO;
                dashboard_base(
                    root,
                    &runtime,
                    HOST_HASH,
                    |path| {
                        unpack_cached_runtime(path, ARCHIVE_HASH, 256 * 1024 * 1024, |_| {
                            anyhow::bail!("unexpected archive download")
                        })
                    },
                    || {
                        copy_node(root, &node, rate)?;
                        node_time = start.elapsed();
                        Ok(())
                    },
                    |path| {
                        if staged {
                            prepare_dashboard(path, &binary)?;
                            prepared = start.elapsed();
                        }
                        Ok(())
                    },
                )?;
                if !staged {
                    prepare_dashboard(&runtime, &binary)?;
                    prepared = start.elapsed();
                }
                let total = start.elapsed();
                assert_eq!(fs::read(runtime.join("FXServer.exe"))?, game);
                assert_eq!(fs::read(root.join("node.exe"))?, node);
                dashboard_resources(&runtime)?;
                println!(
                    "DASHBOARD pair={pair} rate={rate} staged={staged} node_us={} prepared_us={} total_us={}",
                    node_time.as_micros(),
                    prepared.as_micros(),
                    total.as_micros()
                );
            }
        }
    }
    Ok(())
}
