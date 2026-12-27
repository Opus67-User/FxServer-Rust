use std::{
    fs::{self, File},
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha1::{Digest, Sha1};

const COMPLETION_GROUPS: [&str; 6] = [
    "IsDuplicityVersion, GetGameName, GetHashKey",
    "GetNumResources, GetResourceByFindIndex",
    "GetConvar, GetConvarInt, GetConvarBool",
    "GetGameBuildNumber, GetConvarFloat",
    "GetNumResourceMetadata, GetResourceMetadata",
    "GetGameTimer, GetInstanceId, GetResourcePath, LoadResourceFile, SaveResourceFile",
];
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const COLSHAPE_STOCK: &str = include_str!("fixtures/colshape-stock.txt");

struct ServerProcess(Child);

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn matches_stock_colshape_results_from_two_lua_resources() -> Result<()> {
    check_reference_records(
        "colshape-parity.toml",
        "colshape-parity ",
        COLSHAPE_STOCK,
        &[],
    )
}

#[test]
fn matches_stock_json_packed_table_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-pack.toml",
        "JSON-PACK|",
        include_str!("fixtures/json_pack_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_json_sparse_array_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-holes.toml",
        "JSON-HOLES|",
        include_str!("fixtures/json_holes_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_json_empty_table_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-empty-table.toml",
        "JSON-EMPTY|",
        include_str!("fixtures/json_empty_table_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_json_decoder_preset_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-preset.toml",
        "JSON-PRESET|",
        include_str!("fixtures/json_preset_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_json_module_option_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-options.toml",
        "JSON-OPTIONS|",
        include_str!("fixtures/json_options_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_json_binary_string_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-binary.toml",
        "JSON-BINARY|",
        include_str!("fixtures/json_binary_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_nested_json_nonfinite_records() -> Result<()> {
    check_reference_records(
        "cfxlua-json-nonfinite.toml",
        "JSON-NONFINITE|",
        include_str!("fixtures/json_nonfinite_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stable_stock_json_layout_and_keeps_rust_precedence() -> Result<()> {
    let rust_capture = include_str!("fixtures/json_layout_probe/rust.records");
    let expected = rust_capture.split("\n\n").next().unwrap();
    let stable = expected.lines().take(7).collect::<Vec<_>>();
    for stock in include_str!("fixtures/json_layout_probe/stock.records").split("\n\n") {
        assert_eq!(stock.lines().take(7).collect::<Vec<_>>(), stable);
    }
    check_reference_records("cfxlua-json-layout.toml", "JSON-LAYOUT|", expected, &[])
}

#[test]
fn matches_stock_json_vector_array_records() -> Result<()> {
    check_reference_records(
        "cfxlua-vectorarray.toml",
        "VECTORARRAY|",
        include_str!("fixtures/vectorarray_probe/stock.records"),
        &[],
    )
}

#[test]
fn matches_stock_local_events_across_lua_resources() -> Result<()> {
    check_reference_records(
        "local-event-parity.toml",
        "local-event ",
        include_str!("fixtures/local-event-stock.txt"),
        &["expected local event fixture error"],
    )
}

#[test]
fn resumes_yielding_event_handlers_in_the_receiving_lua_vm() -> Result<()> {
    check_reference_records(
        "yielding-local-event.toml",
        "yielding-local-event ",
        concat!(
            "yielding-local-event before\n",
            "yielding-local-event trigger-returned\n",
            "yielding-local-event after\n",
            "yielding-local-event complete\n",
        ),
        &["expected resumed event fixture error"],
    )
}

#[test]
fn matches_recorded_stock_scheduler_results_through_the_server_cli() -> Result<()> {
    check_reference_records(
        "roster-scheduler-parity.toml",
        "roster-scheduler ",
        concat!(
            "roster-scheduler cancel 3 string:integer|boolean:true|boolean:false\n",
            "roster-scheduler create 1 string:integer\n",
            "roster-scheduler before 0\n",
            "roster-scheduler after-nil-wait 0\n",
            "roster-scheduler after-number-wait 0\n",
            "roster-scheduler nested-timeout 0\n",
            "roster-scheduler complete 0\n",
        ),
        &[],
    )
}

#[test]
fn matches_stock_exports_and_function_references() -> Result<()> {
    check_reference_records(
        "export-parity.toml",
        "export-parity ",
        include_str!("fixtures/export-stock.txt"),
        &[
            "Execution of function reference in script host failed",
            "No such export missing_test_export in resource export_parity_provider",
            "expected export fixture error",
            "An error occurred while calling export `expected_failure`",
        ],
    )
}

#[test]
fn matches_stock_convar_listeners_across_lua_resources() -> Result<()> {
    check_reference_records(
        "convar-listener-parity.toml",
        "WATCH-PARITY|",
        include_str!("fixtures/convar-listener-stock.txt"),
        &["native 00000000ab7f7241: Argument at index 1 was null."],
    )
}

#[test]
fn matches_stock_player_queries_without_a_session() -> Result<()> {
    let expected = include_str!("fixtures/player-identity-stock.txt")
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    check_reference_records(
        "player-identity-parity.toml",
        "IDENTITY-PARITY|",
        &expected,
        &[
            "native 00000000e52d9680: Argument at index 0 was null.",
            "native 00000000fee404f9: Argument at index 0 was null.",
        ],
    )
}

#[test]
fn matches_stock_connection_metrics_without_a_session() -> Result<()> {
    let expected = include_str!("fixtures/player-connection-metrics-stock.txt")
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    check_reference_records(
        "player-connection-metrics-parity.toml",
        "CONNECTION-METRICS|",
        &expected,
        &["native 00000000427e8e6a: Argument at index 0 was null."],
    )
}

#[test]
fn matches_stock_identifiers_without_a_session() -> Result<()> {
    let expected = include_str!("fixtures/player-session-identifiers-stock.txt")
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    check_reference_records(
        "player-session-identifiers-parity.toml",
        "SESSION-IDENTIFIERS|",
        &expected,
        &["native 00000000ff7f66ab: Argument at index 0 was null."],
    )
}

#[test]
fn matches_stock_player_bag_lookup_without_a_session() -> Result<()> {
    let expected = include_str!("fixtures/player-bag-lookup-stock.txt")
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    check_reference_records(
        "player-bag-lookup-parity.toml",
        "PLAYER-BAG|",
        &expected,
        &["native 00000000a56135e0: Argument at index 0 was null."],
    )
}

#[test]
fn matches_stock_deprecated_commerce_bindings() -> Result<()> {
    check_reference_records(
        "deprecated-commerce.toml",
        "LEGACY-COMMERCE|",
        include_str!("fixtures/deprecated-commerce-native/stock.log"),
        &[
            "CAN_PLAYER_START_COMMERCE_SESSION is deprecated.",
            "DOES_PLAYER_OWN_SKU is deprecated. Use DOES_PLAYER_OWN_SKU_EXT instead.",
            "IS_PLAYER_COMMERCE_INFO_LOADED is deprecated. Use IS_PLAYER_COMMERCE_INFO_LOADED_EXT instead.",
            "LOAD_PLAYER_COMMERCE_DATA is deprecated. Use LOAD_PLAYER_COMMERCE_DATA_EXT instead.",
            "REQUEST_PLAYER_COMMERCE_SESSION is deprecated.",
        ],
    )
}

#[test]
fn matches_resource_messagepack_records() -> Result<()> {
    for (marker, records) in [
        (
            "[msgpack-pack]",
            include_str!("fixtures/msgpack_pack_probe/stock.records"),
        ),
        (
            "[msgpack-unpack]",
            include_str!("fixtures/msgpack_unpack_probe/stock.records"),
        ),
        (
            "[msgpack-unpack-error]",
            include_str!("fixtures/msgpack_unpack_probe/stock-errors.records"),
        ),
    ] {
        check_reference_records("resource-msgpack.toml", marker, records, &[])?;
    }
    Ok(())
}

#[test]
fn matches_cfx_vector_operations() -> Result<()> {
    for (marker, records) in [
        (
            "[vector-algebra]",
            include_str!("fixtures/cfx_vector_algebra/stock.records"),
        ),
        (
            "[vector-index]",
            include_str!("fixtures/cfx_vector_index/stock.records"),
        ),
        (
            "[vector-index-error]",
            include_str!("fixtures/cfx_vector_index/stock-errors.records"),
        ),
        (
            "[vector-math]",
            include_str!("fixtures/cfx_vector_math/stock.records"),
        ),
    ] {
        check_reference_records("cfx-vector-ops.toml", marker, records, &[])?;
    }
    Ok(())
}

fn matches_reference(actual: &str, expected: &str) -> bool {
    let number = |line: &str| {
        let (label, value) = line.split_once(" number:")?;
        value
            .contains('.')
            .then(|| Some((label.to_owned(), value.parse::<f64>().ok()?)))?
    };
    actual == expected
        || !cfg!(windows)
            && number(actual).zip(number(expected)).is_some_and(
                |((label, actual), (wanted, expected))| {
                    label == wanted && (actual - expected).abs() <= 2e-7 * expected.abs()
                },
            )
}

fn check_reference_records(
    config: &str,
    marker: &str,
    expected: &str,
    diagnostics: &[&str],
) -> Result<()> {
    let config = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(config);
    let logs = tempfile::tempdir()?;
    let log_path = logs.path().join("parity.log");
    let output = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(config)
            .current_dir(logs.path())
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?,
    );
    let expected: Vec<_> = expected.lines().collect();
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let contents = fs::read_to_string(&log_path)?;
        let trace: Vec<_> = contents
            .lines()
            .filter_map(|line| line.find(marker).map(|start| line[start..].trim_end()))
            .collect();
        if !trace.is_empty() && trace.last() == expected.last() {
            assert_eq!(trace.len(), expected.len(), "{contents}");
            for (actual, expected) in trace.iter().zip(&expected) {
                assert!(
                    matches_reference(actual, expected),
                    "{actual} instead of {expected}"
                );
            }
            for diagnostic in diagnostics {
                ensure!(
                    contents.contains(diagnostic),
                    "missing diagnostic {diagnostic}"
                );
            }
            return Ok(());
        }
        ensure!(
            server.0.try_wait()?.is_none() && Instant::now() < deadline,
            "Lua parity probe {marker:?} did not complete: {contents}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn starts_the_live_network_event_probe_and_compiles_its_client_script() -> Result<()> {
    mlua::Lua::new()
        .load(include_str!("fixtures/onesync_network_events/client.lua"))
        .set_name("network event probe client")
        .into_function()?;
    check_reference_records(
        "network-event-probe.toml",
        "NETWORK-PROBE|",
        "NETWORK-PROBE|ready|true",
        &[],
    )
}

#[test]
fn starts_the_live_state_bag_probe_and_compiles_its_client_script() -> Result<()> {
    mlua::Lua::new()
        .load(include_str!("fixtures/onesync-state-bags/client.lua"))
        .set_name("state bag probe client")
        .into_function()?;
    check_reference_records(
        "state-bag-probe.toml",
        "STATE-BAG-PROBE|",
        "STATE-BAG-PROBE|ready",
        &[],
    )
}

#[test]
fn scans_resources_through_both_lua_bindings_and_contains_paths() -> Result<()> {
    check_reference_records(
        "resource-scan.toml",
        "RESOURCE-SCAN|",
        include_str!("fixtures/resource-scan-expected.txt"),
        &[
            "native 00000000636f097f: Argument at index 0 was null.",
            "native 00000000636f097f: Argument at index 1 was null.",
        ],
    )
}

#[test]
fn matches_stock_resource_start_and_stop_from_lua() -> Result<()> {
    check_reference_records(
        "resource-control.toml",
        "RESOURCE-CONTROL|",
        include_str!("fixtures/resource-control-stock.txt"),
        &[
            "native 0000000029b440dc: Argument at index 0 was null.",
            "native 0000000021783161: Argument at index 0 was null.",
        ],
    )
}

#[test]
fn matches_stock_host_id_results_before_host_election() -> Result<()> {
    check_reference_records(
        "legacy-host-id.toml",
        "HOST-ID-PROBE|",
        include_str!("fixtures/legacy-host-id-stock.txt"),
        &[],
    )
}

#[test]
fn matches_stock_ped_vehicle_queries_without_an_entity() -> Result<()> {
    check_reference_records(
        "ped-vehicle-queries.toml",
        "PED-VEHICLE-QUERY|",
        include_str!("fixtures/ped-vehicle-queries-stock.txt"),
        &[],
    )
}

#[test]
fn matches_stock_structured_trace_lua_results_without_a_listener() -> Result<()> {
    check_reference_records(
        "structured-trace.toml",
        "STRUCTURED-PROBE|",
        include_str!("fixtures/structured-trace-stock.txt"),
        &[
            "PRINT_STRUCTURED_TRACE failed:",
            "native 0000000090892ded: Argument at index 0 was null.",
            "native 0000000090892ded: arg[0]: expected pointer, got non-zero integer",
        ],
    )
}

#[test]
fn runs_the_multi_native_lua_resource_through_the_server_cli() -> Result<()> {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native-parity.toml");
    let logs = tempfile::tempdir()?;
    let stdout_path = logs.path().join("stdout.log");
    let stderr_path = logs.path().join("stderr.log");
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(config)
            .current_dir(logs.path())
            .stdin(Stdio::null())
            .stdout(File::create(&stdout_path)?)
            .stderr(File::create(&stderr_path)?)
            .spawn()
            .context("could not launch the FXServer Rust executable")?,
    );

    let result = verify_startup(&mut server.0, &stdout_path);
    drop(server);

    result.with_context(|| {
        let read_log = |path| match fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => format!("<could not read log: {error}>"),
        };
        format!(
            "server startup smoke test failed\nstdout:\n{}\nstderr:\n{}",
            read_log(&stdout_path),
            read_log(&stderr_path),
        )
    })
}

#[test]
fn shares_startup_setters_across_vms_and_http_status_through_the_cli() -> Result<()> {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/startup-status-parity.toml");
    let logs = tempfile::tempdir()?;
    let stdout_path = logs.path().join("stdout.log");
    let stderr_path = logs.path().join("stderr.log");
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(&config)
            .current_dir(logs.path())
            .stdin(Stdio::null())
            .stdout(File::create(&stdout_path)?)
            .stderr(File::create(&stderr_path)?)
            .spawn()
            .context("could not launch the FXServer Rust executable")?,
    );

    let result = verify_startup_status(&mut server.0, &stdout_path);
    drop(server);
    result.with_context(|| {
        let read_log = |path: PathBuf| match fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => format!("<could not read log: {error}>"),
        };
        format!(
            "startup status integration failed\nstdout:\n{}\nstderr:\n{}",
            read_log(stdout_path),
            read_log(stderr_path),
        )
    })
}

#[test]
fn recovers_acknowledged_no_sync_mutations_after_process_termination() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("resources/kvp_recovery");
    fs::create_dir_all(&resource)?;
    for file in ["fxmanifest.lua", "probe.lua"] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/kvp_recovery")
                .join(file),
            resource.join(file),
        )?;
    }
    let config = root.path().join("server.toml");
    for phase in 1..=3 {
        fs::write(
            &config,
            format!(
                "bind = '127.0.0.1:0'\nstart_resources = ['kvp_recovery']\n[convars]\nrecovery_phase = '{phase}'\n"
            ),
        )?;
        let log = root.path().join(format!("phase-{phase}.log"));
        let output = File::create(&log)?;
        let mut server = ServerProcess(
            Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
                .arg(&config)
                .current_dir(root.path())
                .stdin(Stdio::null())
                .stdout(output.try_clone()?)
                .stderr(output)
                .spawn()?,
        );
        let marker = format!("KVP_RECOVERY_DONE_{phase}");
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            let contents = fs::read_to_string(&log)?;
            if contents.contains(&marker) {
                break;
            }
            ensure!(
                server.0.try_wait()?.is_none() && Instant::now() < deadline,
                "KVP recovery failed at phase {phase}: {contents}"
            );
            thread::sleep(Duration::from_millis(20));
        }
        server.0.kill()?;
        server.0.wait()?;
    }
    Ok(())
}

#[test]
fn replays_cfg_commands_in_stock_startup_order() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path();
    fs::create_dir(directory.join("configs"))?;
    fs::create_dir(directory.join("base"))?;
    for (name, contents) in [
        (
            "server.cfg",
            include_str!("fixtures/startup_cfg/server.cfg"),
        ),
        (
            "second.cfg",
            include_str!("fixtures/startup_cfg/second.cfg"),
        ),
        ("grand.cfg", include_str!("fixtures/startup_cfg/grand.cfg")),
        (
            "configs/child space.cfg",
            include_str!("fixtures/startup_cfg/configs/child space.cfg"),
        ),
        (
            "base/server.toml",
            "bind = '127.0.0.1:0'\nresources_dir = '../resources'\n",
        ),
    ] {
        fs::write(directory.join(name), contents)?;
    }

    for name in [
        "cfg_first",
        "cfg_child_before",
        "cfg_child_after",
        "cfg_after",
        "cfg_second",
        "cfg_cli_end",
    ] {
        let resource = directory.join("resources").join(name);
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            resource.join("probe.lua"),
            include_str!("fixtures/startup_cfg/probe.lua"),
        )?;
    }

    let log_path = directory.join("startup.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .args([
                "base/server.toml",
                "+set",
                "cfg_cli",
                "first",
                "+set",
                "cfg_conflict",
                "cli before",
                "+exec",
                "server.cfg",
                "+sets",
                "cfg_cli_public",
                "from argv",
                "+set",
                "cfg_cli",
                "last value",
                "+set",
                "cfg_conflict",
                "cli after",
                "+exec",
                "second.cfg",
                "+ensure",
                "cfg_cli_end",
            ])
            .current_dir(directory)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, output) =
        wait_for_startup_listener(&mut server.0, &log_path, &["CFG_PROBE_DONE"])
            .with_context(|| fs::read_to_string(&log_path).unwrap_or_default())?;
    let observed: Vec<_> = output
        .lines()
        .filter(|line| line.starts_with("CFGPROBE|"))
        .collect();
    let expected: Vec<_> = include_str!("fixtures/startup_cfg/expected.log")
        .lines()
        .collect();
    assert_eq!(observed, expected);
    assert_eq!(output.matches("No such config file: nope.cfg").count(), 2);
    assert_eq!(
        output
            .matches("Argument count mismatch (passed 3, wanted 2)")
            .count(),
        2
    );

    let info = read_status_json(address, "/info.json")?;
    assert_eq!(info["vars"]["cfg_public"], "public value");
    assert_eq!(info["vars"]["cfg_cli_public"], "from argv");
    assert!(info["vars"].get("cfg_replicated").is_none());
    assert_eq!(
        read_status_json(address, "/dynamic.json")?["hostname"],
        "CFG parity host"
    );
    Ok(())
}

fn wait_for_startup_listener(
    server: &mut Child,
    log_path: &Path,
    markers: &[&str],
) -> Result<(SocketAddr, String)> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        if let Some(status) = server.try_wait()? {
            bail!("server exited before startup completed with {status}");
        }
        let output = String::from_utf8_lossy(&fs::read(log_path)?).into_owned();
        if markers.iter().all(|marker| output.contains(marker))
            && let Some(address) = output.lines().find_map(|line| {
                line.strip_prefix("FxServer-Rust HTTP status listening on http://")
            })
        {
            let address = address
                .split_whitespace()
                .next()
                .context("listener line did not contain its bound address")?
                .parse()?;
            return Ok((address, output));
        }
        ensure!(
            Instant::now() < deadline,
            "server did not report status startup within {STARTUP_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn verify_startup_status(server: &mut Child, stdout_path: &Path) -> Result<()> {
    let (address, stdout) = wait_for_startup_listener(
        server,
        stdout_path,
        &[
            "STARTUP_STATUS_CONVARS_DONE",
            "STARTUP_STATUS_OBSERVER_DONE",
        ],
    )?;
    for expected in [
        "[startup-status-probe] set_gametype_result boolean false",
        "[startup-status-probe] set_mapname_result boolean false",
        "[startup-status-probe] set_enhanced_false_result boolean false",
        "[startup-status-probe] set_enhanced_true_result boolean false",
        "[startup-status-probe] setconvar_result boolean false",
        "[startup-status-probe] setconvar_serverinfo_result boolean false",
        "[startup-status-probe] set_public_convar_result boolean false",
        "[startup-status-probe] set_private_convar_result boolean false",
        "[startup-status-probe] serverinfo_convar_readback string 0x7075626c697368",
        "[startup-status-probe] nul_gametype_readback string 0x70726f62652d74797065",
        "[startup-status-probe] mapname_coercion_readback string 0x74727565",
        "[startup-status-probe] convar_coercion_readback string 0x636f6572636564",
        "[startup-status-probe] nul_key_readback string 0x6e756c5f76616c7565",
        "[startup-status-probe] binary_value_readback string 0xff62797465",
        "[startup-status-probe] observer_gametype string 0x70726f62652d74797065",
        "[startup-status-probe] observer_mapname string 0x70726f62652d6d6170",
        "[startup-status-probe] observer_enhanced string 0x74727565",
        "[startup-status-probe] observer_convar string 0x66697273742d76616c7565",
        "[startup-status-probe] observer_public_convar string 0x75706461746564",
        "[startup-status-probe] observer_private_convar string 0x70726976617465",
    ] {
        ensure!(
            stdout.contains(expected),
            "missing startup result {expected}"
        );
    }

    let info = read_status_json(address, "/info.json")?;
    let dynamic = read_status_json(address, "/dynamic.json")?;
    ensure!(
        info["enhancedHostSupport"] == true,
        "enhancedHostSupport field changed"
    );
    ensure!(info["vars"]["sv_enhancedHostSupport"] == "true");
    ensure!(info["vars"]["ProbePublic"] == "updated");
    ensure!(info["vars"].get("plain_only").is_none());
    ensure!(dynamic["gametype"] == "probe-type");
    ensure!(dynamic["mapname"] == "probe-map");
    ensure!(dynamic["iv"] == info["version"].as_u64().unwrap().to_string());
    verify_client_entry_points(address, &dynamic)?;
    Ok(())
}

fn verify_client_entry_points(address: SocketAddr, dynamic: &Value) -> Result<()> {
    let udp = UdpSocket::bind("127.0.0.1:0")?;
    udp.set_read_timeout(Some(Duration::from_secs(5)))?;
    udp.connect(address)?;
    udp.send(b"\xff\xff\xff\xffgetinfo probe")?;
    let mut buffer = [0; 1500];
    let size = udp.recv(&mut buffer)?;
    let info = buffer[..size]
        .strip_prefix(b"\xff\xff\xff\xffinfoResponse\n")
        .context("invalid UDP discovery response")?;
    let info = std::str::from_utf8(info)?;
    ensure!(info.contains("\\challenge\\probe\\"));
    ensure!(info.contains("\\gametype\\probe-type\\mapname\\probe-map\\"));
    ensure!(info.ends_with(&format!("\\iv\\{}", dynamic["iv"].as_str().unwrap())));

    for (method, form, status, expected) in [
        ("GET", "", "405", "/client is POST only"),
        ("POST", "", "200", r#"{"error":"missing method"}"#),
        (
            "POST",
            "method=unknown",
            "200",
            r#"{"error":"invalid method"}"#,
        ),
        (
            "POST",
            "method=initConnect",
            "200",
            "{\"error\":\"fields missing\"}\r\n",
        ),
        (
            "POST",
            "method=initConnect&name=Probe+Player&guid=42&protocol=12&gameName=rdr3",
            "200",
            "{\"error\":\"Client/Server game mismatch: rdr3/gta5\"}\r\n",
        ),
        (
            "POST",
            "method=initConnect&name=Probe+Player&guid=42&protocol=12",
            "200",
            "{\"error\":\"FxServer-Rust detected your FiveM client, but game sessions are not available yet.\"}\r\n",
        ),
        (
            "POST",
            "method=getEndpoints&token=unknown",
            "200",
            "false\r\n",
        ),
    ] {
        let mut stream = TcpStream::connect(address)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            stream,
            "{method} /client HTTP/1.0\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        )?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        let (headers, body) = response
            .split_once("\r\n\r\n")
            .context("missing HTTP body")?;
        ensure!(
            headers.starts_with(&format!("HTTP/1.0 {status} ")),
            "{headers}"
        );
        ensure!(
            body == expected,
            "unexpected response for {method} {form}: {body:?}"
        );
    }
    Ok(())
}

#[test]
fn streams_connection_deferrals_and_releases_abandoned_requests() -> Result<()> {
    let directory = tempfile::tempdir()?;
    for (name, script) in [
        (
            "primary",
            include_str!("fixtures/player_connecting/primary/server.lua"),
        ),
        (
            "secondary",
            include_str!("fixtures/player_connecting/secondary/server.lua"),
        ),
    ] {
        let resource = directory.path().join("resources").join(name);
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'server.lua'\n",
        )?;
        fs::write(resource.join("server.lua"), script)?;
    }
    let config = directory.path().join("server.toml");
    fs::write(
        &config,
        "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 2\nstart_resources = ['primary', 'secondary']\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(config)
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
    let form = |name, guid| {
        format!("method=initConnect&name={name}&guid={guid}&protocol=12&gameName=gta5")
    };
    let post = |name, guid| -> Result<Vec<Value>> {
        let (status, body) = request_http(address, "POST", "/client", "", &form(name, guid))?;
        ensure!(status == 200);
        std::str::from_utf8(&body)?
            .lines()
            .map(|line| Ok(serde_json::from_str(line)?))
            .collect()
    };

    let denied = post("Denied", 41)?;
    assert_eq!(
        denied,
        [serde_json::json!({"error": "Fixture refused this connection."})]
    );
    let repeated = post("RepeatedDenied", 40)?;
    assert_eq!(
        repeated.last().unwrap()["error"],
        "Repeated fixture refusal."
    );
    assert!(repeated.iter().all(|record| record["token"].is_null()));
    let deferred = post("DeferredDenied", 42)?;
    assert_eq!(
        deferred.last().unwrap()["error"],
        "Deferred fixture refusal."
    );
    assert_eq!(deferred[0]["deferVersion"], 2);
    assert!(deferred.iter().all(|record| record["token"].is_null()));
    let accepted = post("Combined", 43)?;
    let (final_reply, progress) = accepted
        .split_last()
        .context("missing admission response")?;
    assert_eq!(progress.len(), 4);
    assert!(
        progress
            .iter()
            .all(|frame| frame["defer"] == true && frame["token"].is_null())
    );
    assert_eq!(
        progress[0]["message"],
        "primary: Deferring connection...\nsecondary: Deferring connection...\n"
    );
    assert_eq!(
        progress.last().unwrap()["message"],
        "secondary: Checking secondary\n"
    );
    assert_eq!(final_reply["handover"]["fixture"]["mode"], "deferred");
    assert_eq!(final_reply["handover"]["secondary"], 42);
    assert!(
        final_reply["token"]
            .as_str()
            .is_some_and(|token| !token.is_empty())
    );

    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let abandoned = form("Abandoned", 44);
    write!(
        stream,
        "POST /client HTTP/1.0\r\nHost: {address}\r\nContent-Length: {}\r\n\r\n{abandoned}",
        abandoned.len()
    )?;
    let mut reader = std::io::BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        ensure!(std::io::BufRead::read_line(&mut reader, &mut line)? > 0);
        if line.contains("Deferring connection...") {
            break;
        }
    }
    drop(reader);

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let response = post("Denied", 44)?;
        if response == denied {
            break;
        }
        ensure!(response[0]["error"] == "A client with this GUID already has a session.");
        ensure!(
            Instant::now() < deadline,
            "abandoned HTTP request still owns the temporary player"
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(read_status_json(address, "/dynamic.json")?["clients"], 0);
    Ok(())
}

fn start_http_fixture(root: &Path, settings: &str) -> Result<(ServerProcess, SocketAddr)> {
    fs::create_dir_all(root.join("resources"))?;
    let config = root.join("server.toml");
    fs::write(&config, format!("bind = '127.0.0.1:0'\n{settings}"))?;
    let log_path = root.join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(config)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
    Ok((server, address))
}

#[test]
fn redm_session_requires_explicit_title_and_serves_only_custom_resources() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/ranch");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'rdr3'\nrdr3_warning 'I acknowledge that this is a prerelease build of RedM, and I am aware my resources *will* become incompatible once RedM ships.'\nclient_script 'main.lua'",
    )?;
    fs::write(resource.join("main.lua"), "print('ranch')")?;
    let (_server, address) = start_http_fixture(
        directory.path(),
        "local_game = true\nstart_resources = ['ranch']\n[convars]\ngamename = 'rdr3'",
    )?;
    let info = read_status_json(address, "/info.json")?;
    assert_eq!(info["vars"]["gamename"], "rdr3");
    assert_eq!(info["vars"]["sv_defaultGameBuild"], "1491");
    assert_eq!(info["vars"]["sv_enforceGameBuild"], "1491");
    let connect = |suffix: &str| -> Result<Value> {
        let (_, data) = request_http(
            address,
            "POST",
            "/client",
            "",
            &format!("method=initConnect&name=Probe&guid=42&protocol=12{suffix}"),
        )?;
        Ok(serde_json::from_slice(&data)?)
    };
    assert_eq!(connect("")?["error"], "Client/Server game mismatch: /rdr3");
    assert_eq!(
        connect("&gameName=gta5")?["error"],
        "Client/Server game mismatch: gta5/rdr3"
    );
    let admitted = connect("&gameName=rdr3")?;
    let token = admitted["token"]
        .as_str()
        .context("missing RedM session token")?;
    let headers = format!("X-CitizenFX-Token: {token}\r\n");
    let (_, body) = request_http(
        address,
        "POST",
        "/client",
        &headers,
        "method=getConfiguration",
    )?;
    let config: Value = serde_json::from_slice(&body)?;
    let resources = config["resources"]
        .as_array()
        .context("missing resources")?;
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0]["name"], "ranch");
    assert_eq!(
        request_http(
            address,
            "GET",
            "/files/rust_client/resource.rpf",
            &headers,
            ""
        )?
        .0,
        404
    );
    Ok(())
}

#[test]
fn perf_closes_cooling_peers_and_honors_live_proxy_ranges() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let (mut server, address) = start_http_fixture(
        directory.path(),
        "[convars]\nsv_proxyIPRanges = '192.0.2.0/24'\nrateLimiter_http_perf_rate = '0.1'\nrateLimiter_http_perf_burst = '1'",
    )?;
    let scrape = || -> Result<String> {
        let mut stream = TcpStream::connect(address)?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(b"GET /perf HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: 192.0.2.5\r\nConnection: close\r\n\r\n")?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        Ok(response)
    };
    assert!(scrape()?.starts_with("HTTP/1.1 200"));
    for _ in 0..2 {
        assert!(scrape()?.starts_with("HTTP/1.1 429"));
    }
    assert!(scrape()?.is_empty());
    writeln!(
        server.0.stdin.as_mut().context("missing console")?,
        "set sv_proxyIPRanges 127.0.0.0/8"
    )?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !scrape()?.starts_with("HTTP/1.1 200") {
        ensure!(Instant::now() < deadline, "proxy range update not applied");
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn client_endpoint_uses_live_endpoint_list_and_request_size_limit() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let log_path = directory.path().join("stdout.log");
    let (mut server, address) = start_http_fixture(directory.path(), "local_game = true\n")?;
    let post = |body: &str| request_http(address, "POST", "/client", "", body);
    let (_, admitted) = post("method=initConnect&name=Endpoint+Probe&guid=42&protocol=12")?;
    let admitted: Value = serde_json::from_slice(&admitted)?;
    let token = admitted["token"].as_str().context("missing local token")?;
    let query = format!("method=getEndpoints&token={token}");
    assert_eq!(post(&query)?, (200, b"[]\r\n".to_vec()));

    let input = server.0.stdin.as_mut().context("missing console input")?;
    let wait_for_response = |body: &str, expected: &[u8]| -> Result<()> {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            let (status, response) = post(body)?;
            assert_eq!(status, 200);
            if response == expected {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "unexpected client response: {}",
                String::from_utf8_lossy(&response)
            );
            thread::sleep(Duration::from_millis(20));
        }
    };
    writeln!(input, "sv_endpoints 192.0.2.10:30120")?;
    wait_for_response(&query, b"[\"192.0.2.10:30120\"]\r\n")?;
    writeln!(
        input,
        "set sv_endpoints \"192.0.2.12:30120  \t192.0.2.11:30121\""
    )?;
    let endpoints = b"[\"192.0.2.12:30120\",\"192.0.2.11:30121\"]\r\n";
    wait_for_response(&query, endpoints)?;
    assert_eq!(
        post("method=getEndpoints&token=invalid")?,
        (200, b"false\r\n".to_vec())
    );

    let limit = 128;
    let at_limit = format!("{query}&pad={}", "x".repeat(limit - query.len() - 5));
    let over_limit = format!("{at_limit}x");
    assert_eq!(post(&over_limit)?, (200, endpoints.to_vec()));
    writeln!(input, "sv_maxClientEndpointRequestSize {limit}")?;
    wait_for_response(&over_limit, br#"{"error":"POST data too big"}"#)?;
    assert_eq!(post(&at_limit[..127])?, (200, endpoints.to_vec()));
    assert_eq!(post(&at_limit)?, (200, endpoints.to_vec()));
    let rejected = br#"{"error":"POST data too big"}"#;
    for (new_limit, expected) in [(127, rejected.as_slice()), (129, endpoints.as_slice())] {
        let mut upload = TcpStream::connect(address)?;
        upload.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            upload,
            "POST /client HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: 128\r\nExpect: 100-continue\r\n\r\n"
        )?;
        let mut interim = [0; 25];
        upload.read_exact(&mut interim)?;
        assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
        upload.write_all(&at_limit.as_bytes()[..127])?;
        writeln!(input, "sv_maxClientEndpointRequestSize {new_limit}")?;
        wait_for_response(&at_limit, expected)?;
        upload.write_all(&at_limit.as_bytes()[127..])?;
        let mut response = Vec::new();
        upload.read_to_end(&mut response)?;
        assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
        assert!(response.ends_with(&[b"\r\n\r\n", expected].concat()));
    }
    writeln!(input, "onesync_showObjectIds")?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let log = fs::read_to_string(&log_path)?;
        if log.contains("Endpoint Probe^7: 0/0 object IDs used/sent (-nan percent)") {
            assert!(log.contains("GLOBAL: 0/0 object IDs used/sent (-nan percent)"));
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "missing admitted client in ID dump"
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn serves_client_configuration_and_archive_for_a_local_session() -> Result<()> {
    let digest = |bytes: &[u8]| -> String {
        Sha1::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let directory = tempfile::tempdir()?;
    let assets = directory.path().join("resources/local_clothing");
    fs::create_dir_all(assets.join("stream"))?;
    fs::create_dir_all(assets.join("data"))?;
    fs::write(
        assets.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nfiles { 'data/clothing.meta' }\ndata_file 'SHOP_PED_APPAREL_META_FILE' 'data/clothing.meta'\n",
    )?;
    let apparel = b"<ShopPedApparel />";
    fs::write(assets.join("data/clothing.meta"), apparel)?;
    let streams = [
        (
            "local_top.ydd",
            b"RSC7\x01\0\0\0\x02\0\0\0\x03\0\0\0".as_slice(),
        ),
        (
            "local_top.ytd",
            b"RSC7\x02\0\0\0\x03\0\0\0\x04\0\0\0".as_slice(),
        ),
        (
            "local_clothing.ymt",
            b"RSC7\x03\0\0\0\x04\0\0\0\x05\0\0\0".as_slice(),
        ),
    ];
    for (name, bytes) in streams {
        fs::write(assets.join("stream").join(name), bytes)?;
    }
    let config = directory.path().join("server.toml");
    fs::write(
        &config,
        "bind = '127.0.0.1:0'\nlocal_game = true\nmax_clients = 2\nstart_resources = ['local_clothing']\n[convars]\nsv_scriptHookAllowed = '1'\nsv_pureLevel = '2'\nsv_enhancedHostSupport = 'true'\n",
    )?;
    fs::write(
        directory.path().join("fileserver.cfg"),
        "fileserver_add clothing https://substring.example.test/files\nfileserver_add local_.+ https://startup.example.test/files\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .arg(config)
            .args(["+exec", "fileserver.cfg"])
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let address = loop {
        let log = fs::read_to_string(&log_path)?;
        if let Some(address) = log.lines().find_map(|line| {
            line.strip_prefix("FxServer-Rust HTTP status listening on http://")
                .and_then(|line| line.split_whitespace().next())
        }) {
            break address.parse()?;
        }
        ensure!(
            server.0.try_wait()?.is_none() && Instant::now() < deadline,
            "local session server did not start: {log}"
        );
        thread::sleep(Duration::from_millis(20));
    };

    let init = "method=initConnect&name=Local+Probe&guid=42&protocol=12&gameName=gta5";
    let (_, origin_response) = request_http(
        address,
        "POST",
        "/client",
        "Origin: http://example.test\r\n",
        init,
    )?;
    let denied: Value = serde_json::from_slice(&origin_response)?;
    ensure!(denied.get("token").is_none());
    ensure!(denied["error"].is_string());

    let (_, accepted) = request_http(address, "POST", "/client", "", init)?;
    let accepted: Value = serde_json::from_slice(&accepted)?;
    ensure!(accepted["sH"] == true);
    ensure!(accepted["pure"] == 2 && accepted["enhancedHostSupport"] == true);
    let (_, second) = request_http(
        address,
        "POST",
        "/client",
        "",
        "method=initConnect&name=Second+Probe&guid=43&protocol=12&gameName=gta5",
    )?;
    let second: Value = serde_json::from_slice(&second)?;
    ensure!(second["token"].is_string() && accepted["token"] != second["token"]);
    let (_, full) = request_http(
        address,
        "POST",
        "/client",
        "",
        "method=initConnect&name=Third+Probe&guid=44&protocol=12&gameName=gta5",
    )?;
    let full: Value = serde_json::from_slice(&full)?;
    ensure!(full["error"].is_string() && full.get("token").is_none());
    ensure!(accepted["maxClients"] == 2);
    ensure!(read_status_json(address, "/dynamic.json")?["sv_maxclients"] == "2");
    ensure!(accepted["netlibVersion"] == 2);
    ensure!(accepted["onesync"] == false);
    let token = accepted["token"].as_str().context("missing local token")?;
    let token_header = format!("X-CitizenFX-Token: {token}\r\n");

    let (_, no_configuration) =
        request_http(address, "POST", "/client", "", "method=getConfiguration")?;
    let no_configuration: Value = serde_json::from_slice(&no_configuration)?;
    ensure!(no_configuration["error"].is_string());
    let (_, endpoints) = request_http(
        address,
        "POST",
        "/client",
        "",
        &format!("method=getEndpoints&token={token}"),
    )?;
    ensure!(endpoints == b"[]\r\n");

    let (_, configuration) = request_http(
        address,
        "POST",
        "/client",
        &token_header,
        "method=getConfiguration",
    )?;
    let configuration: Value = serde_json::from_slice(&configuration)?;
    ensure!(configuration["fileServer"] == format!("http://{address}/files"));
    let resources = configuration["resources"]
        .as_array()
        .context("missing resources")?;
    ensure!(resources.len() == 1 && resources[0]["name"] == "local_clothing");
    let custom = &resources[0];
    ensure!(custom["files"]["resource.rpf"].is_string());
    ensure!(custom["fileServer"] == "https://startup.example.test/files");
    let (status, clothing_archive) = request_http(
        address,
        "GET",
        "/files/local_clothing/resource.rpf",
        &token_header,
        "",
    )?;
    ensure!(status == 200 && clothing_archive.starts_with(b"RPF2"));
    ensure!(
        clothing_archive
            .windows(apparel.len())
            .any(|bytes| bytes == apparel)
    );
    for (index, (name, expected)) in streams.into_iter().enumerate() {
        let entry = &custom["streamFiles"][name];
        ensure!(entry["size"] == expected.len() && entry["rscPagesPhysical"] == index + 3);
        ensure!(entry["rscFlags"] == expected.len());
        ensure!(entry["rscVersion"] == index + 1 && entry["e"] == false);
        ensure!(entry["hash"] == digest(expected));
        let (status, bytes) = request_http(
            address,
            "GET",
            &format!("/files/local_clothing/{name}"),
            &token_header,
            "",
        )?;
        ensure!(status == 200 && bytes == expected);
    }
    let (denied, _) = request_http(
        address,
        "GET",
        "/files/local_clothing/local_top.ytd",
        "",
        "",
    )?;
    ensure!(denied == 403);
    let (missing, _) = request_http(
        address,
        "GET",
        "/files/local_clothing/server.toml",
        &token_header,
        "",
    )?;
    ensure!(missing == 404);
    for (method, path, expected) in [
        ("GET", "/files", 400),
        ("GET", "/files/", 400),
        ("GET", "/files/local_clothing", 400),
        ("GET", "/files/local_clothing/", 404),
        ("GET", "/files/unknown/resource.rpf", 404),
        ("GET", "/files/local_clothing/..%2fserver.cfg", 404),
        ("GET", "/files/local_clothing/resource.rpf", 403),
        ("POST", "/files/local_clothing/resource.rpf", 405),
    ] {
        let (status, _) = request_http(address, method, path, "", "")?;
        ensure!(status == expected, "{method} {path}: {status}");
    }
    let input = server.0.stdin.as_mut().context("missing console input")?;
    let stream_path = "/files/local_clothing/local_top.ytd";
    let archive_path = "/files/local_clothing/resource.rpf";
    writeln!(
        input,
        "set sv_proxyIPRanges \"\"; set sv_httpFileServerProxyOnly true"
    )?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (status, body) = request_http(
            address,
            "GET",
            stream_path,
            &format!("{token_header}X-Forwarded-For: 10.1.2.3\r\n"),
            "",
        )?;
        if status == 403 {
            assert_eq!(
                body,
                b"Host 127.0.0.1 is not allowed to access this endpoint."
            );
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "proxy-only policy did not activate"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let (status, bytes) = request_http(address, "GET", archive_path, &token_header, "")?;
    assert_eq!((status, bytes), (200, clothing_archive));
    assert_eq!(request_http(address, "GET", archive_path, "", "")?.0, 403);

    writeln!(input, "set sv_proxyIPRanges 127.0.0.1/32")?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (status, bytes) = request_http(address, "GET", stream_path, &token_header, "")?;
        if status == 200 {
            assert_eq!(bytes, streams[1].1);
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "configured proxy was not admitted"
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(request_http(address, "GET", stream_path, "", "")?.0, 403);
    writeln!(
        input,
        "fileserver_add local_clothing https://live.example.test/files; fileserver_remove local_.+"
    )?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (_, updated) = request_http(
            address,
            "POST",
            "/client",
            &token_header,
            "method=getConfiguration&resources=local_clothing",
        )?;
        let updated: Value = serde_json::from_slice(&updated)?;
        let advertised = &updated["resources"][0];
        if advertised["fileServer"] == "https://live.example.test/files" {
            ensure!(advertised["files"] == custom["files"]);
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "file server update missing: {updated}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let updated_apparel = b"<ShopPedApparel>updated</ShopPedApparel>";
    fs::write(assets.join("data/clothing.meta"), updated_apparel)?;
    let updated_stream = b"RSC7\x07\0\0\0\x08\0\0\0\x09\0\0\0new";
    fs::write(assets.join("stream/local_top.ytd"), updated_stream)?;
    fs::remove_file(assets.join("stream/local_top.ydd"))?;
    let input = server.0.stdin.as_mut().context("missing console input")?;
    writeln!(input, "refresh; restart local_clothing")?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (_, updated) = request_http(
            address,
            "POST",
            "/client",
            &token_header,
            "method=getConfiguration&resources=local_clothing",
        )?;
        let updated: Value = serde_json::from_slice(&updated)?;
        let advertised = &updated["resources"][0];
        if advertised["files"]["resource.rpf"].is_string() && advertised["files"] != custom["files"]
        {
            ensure!(advertised["fileServer"] == "https://live.example.test/files");
            let stream = &advertised["streamFiles"]["local_top.ytd"];
            ensure!(stream["hash"] == digest(updated_stream));
            ensure!(stream["rscVersion"] == 7 && stream["rscPagesPhysical"] == 9);
            ensure!(advertised["streamFiles"].get("local_top.ydd").is_none());
            ensure!(
                request_http(
                    address,
                    "GET",
                    "/files/local_clothing/local_top.ytd",
                    &token_header,
                    ""
                )? == (200, updated_stream.to_vec())
            );
            ensure!(
                request_http(
                    address,
                    "GET",
                    "/files/local_clothing/local_top.ydd",
                    &token_header,
                    ""
                )?
                .0 == 404
            );
            let (status, archive) = request_http(
                address,
                "GET",
                "/files/local_clothing/resource.rpf",
                &token_header,
                "",
            )?;
            ensure!(status == 200);
            ensure!(
                archive
                    .windows(updated_apparel.len())
                    .any(|bytes| bytes == updated_apparel)
            );
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "archive did not refresh: {updated}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn registers_streamed_assets_through_named_and_hash_natives() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/asset_probe");
    for path in ["assets/a", "assets/b", "stream"] {
        fs::create_dir_all(resource.join(path))?;
    }
    let header = b"RSC7\xa5\0\0\0\x02\0\0\0\x03\0\0\0";
    let files = [
        ("assets/a/same.raw", b"\x09\0\x08".as_slice()),
        ("assets/b/same.raw", b"\x01\x02"),
        ("assets/b/header.ytd", header),
        ("assets/b/collide.ytd", b"\x07\x05\x03"),
        ("stream/collide.ytd", b"\x01\x02\x03\x04"),
        ("assets/a/paired.raw", b"\x06\0\x05\x04"),
        ("assets/a/paired.raw.stream_raw", header),
        ("assets/a/late.bin", b"c\0x"),
    ];
    for (name, bytes) in files {
        fs::write(resource.join(name), bytes)?;
    }
    fs::write(
        resource.join("fxmanifest.lua"),
        include_str!("fixtures/resource-asset/manifest.lua"),
    )?;
    fs::write(
        resource.join("server.lua"),
        include_str!("fixtures/resource-asset/server.lua"),
    )?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\nstart_resources = ['asset_probe']\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .stdout(log.try_clone()?)
            .stderr(log)
            .stdin(Stdio::piped())
            .spawn()?,
    );
    let (address, _) =
        wait_for_startup_listener(&mut server.0, &log_path, &["RESOURCE-ASSET|done"])?;
    let mut input = server.0.stdin.take().context("missing console input")?;
    let (_, admitted) = request_http(
        address,
        "POST",
        "/client",
        "",
        "method=initConnect&name=Asset+Probe&guid=18862&protocol=12&gameName=gta5&gameBuild=3889",
    )?;
    let admitted: Value = serde_json::from_slice(&admitted)?;
    let token = admitted["token"]
        .as_str()
        .context("missing asset session")?;
    let headers = format!("X-CitizenFX-Token: {token}\r\n");
    let client_configuration = || -> Result<Value> {
        let (status, body) = request_http(
            address,
            "POST",
            "/client",
            &headers,
            "method=getConfiguration&resources=asset_probe",
        )?;
        let body: Value = serde_json::from_slice(&body)?;
        assert_eq!(body["resources"][0]["name"], "asset_probe");
        Ok(serde_json::json!({
            "status": status,
            "streamFiles": body["resources"][0]["streamFiles"],
        }))
    };
    let stock: Value =
        serde_json::from_str(include_str!("fixtures/resource-asset/stock-http.json"))?;
    assert_eq!(client_configuration()?, stock["cold"]["config"]);
    let get_file = |name| {
        request_http(
            address,
            "GET",
            &format!("/files/asset_probe/{name}"),
            &headers,
            "",
        )
    };
    let mut downloads = Vec::new();
    let mut download = |name, expected: Option<&[u8]>| -> Result<()> {
        let (status, body) = get_file(name)?;
        if let Some(expected) = expected {
            assert_eq!(body, expected);
        }
        downloads.push(serde_json::json!([
            name,
            status,
            (status == 200).then_some(body.len())
        ]));
        Ok(())
    };
    download("same.raw", Some(files[0].1))?;
    download("header.ytd", Some(header))?;
    download("collide.ytd", Some(files[3].1))?;
    download("paired.raw", Some(files[5].1))?;
    download("missing.ytd", None)?;
    download("late.bin", None)?;
    writeln!(input, "asset_register_late")?;
    let (_, output) =
        wait_for_startup_listener(&mut server.0, &log_path, &["RESOURCE-ASSET|late|"])?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while get_file("late.bin")?.0 != 200 {
        ensure!(
            Instant::now() < deadline,
            "late asset did not become available"
        );
        thread::sleep(Duration::from_millis(20));
    }
    download("late.bin", Some(files[7].1))?;
    assert_eq!(client_configuration()?, stock["cold"]["late_config"]);
    let expected = include_str!("fixtures/resource-asset/stock.log")
        .lines()
        .collect::<Vec<_>>();
    let records = output
        .lines()
        .filter(|line| line.starts_with("RESOURCE-ASSET|"))
        .collect::<Vec<_>>();
    assert_eq!(records, expected);

    let stop_asset = |input: &mut std::process::ChildStdin| -> Result<()> {
        writeln!(input, "stop asset_probe")?;
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while get_file("same.raw")?.0 != 404 {
            ensure!(
                Instant::now() < deadline,
                "asset was still available after stop"
            );
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    };
    stop_asset(&mut input)?;
    download("same.raw", None)?;
    download("late.bin", None)?;
    assert_eq!(Value::Array(downloads), stock["downloads"]);

    let wait_for_configuration = |expected: &Value| -> Result<()> {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            let (status, body) = request_http(
                address,
                "POST",
                "/client",
                &headers,
                "method=getConfiguration&resources=asset_probe",
            )?;
            let body: Value = serde_json::from_slice(&body)?;
            if body["resources"][0]["name"] == "asset_probe" {
                assert_eq!(
                    serde_json::json!({
                        "status": status,
                        "streamFiles": body["resources"][0]["streamFiles"],
                    }),
                    *expected,
                );
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "asset resource did not restart");
            thread::sleep(Duration::from_millis(20));
        }
    };
    let index = fs::read_dir(directory.path().join(".fxserver-stream-index-v1"))?
        .next()
        .context("missing stream index")??
        .path();
    let mut legacy: Value = serde_json::from_slice(&fs::read(&index)?)?;
    for asset in legacy["paths"]
        .as_array_mut()
        .context("missing indexed assets")?
    {
        *asset = asset[0].take();
    }
    fs::write(&index, serde_json::to_vec(&legacy)?)?;
    writeln!(input, "start asset_probe")?;
    wait_for_configuration(&stock["warm"]["config"])?;
    assert_eq!(get_file("late.bin")?.0, 404);
    writeln!(input, "asset_register_late")?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while get_file("late.bin")?.0 != 200 {
        ensure!(
            Instant::now() < deadline,
            "late asset did not become available"
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(client_configuration()?, stock["warm"]["late_config"]);

    stop_asset(&mut input)?;
    fs::write(
        resource.join("stream/collide.ytd"),
        b"new physical stream file",
    )?;
    writeln!(input, "start asset_probe")?;
    wait_for_configuration(&stock["cold"]["config"])?;

    let edited_records = include_str!("fixtures/resource-asset/warm-edited-asset-http.jsonl")
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<serde_json::Result<Vec<_>>>()?;
    let expected_configuration = |label: &str| {
        edited_records
            .iter()
            .find(|row| row[0] == label && row[1].is_object())
            .map(|row| &row[1])
            .with_context(|| format!("missing stock configuration for {label}"))
    };
    stop_asset(&mut input)?;
    let script_path = resource.join("server.lua");
    let no_registration = "print('WARM-EDIT|no-register')\n";
    let edited = b"edited-asset\0";
    fs::write(&script_path, no_registration)?;
    fs::write(resource.join("assets/a/same.raw"), edited)?;
    fs::write(
        resource.join("assets/a/paired.raw.stream_raw"),
        b"RSC7\xaa\0\0\0\x04\0\0\0\x05\0\0\0",
    )?;
    writeln!(input, "start asset_probe")?;
    wait_for_configuration(expected_configuration("edited-without-registration")?)?;
    assert_eq!(get_file("same.raw")?, (200, edited.to_vec()));

    stop_asset(&mut input)?;
    fs::write(
        &script_path,
        include_str!("fixtures/resource-asset/server.lua"),
    )?;
    writeln!(input, "start asset_probe")?;
    wait_for_configuration(expected_configuration("edited-with-registration")?)?;

    stop_asset(&mut input)?;
    fs::write(&script_path, no_registration)?;
    writeln!(input, "start asset_probe")?;
    wait_for_configuration(expected_configuration("edited-saved-index")?)?;
    assert_eq!(get_file("same.raw")?, (200, edited.to_vec()));
    Ok(())
}

#[test]
fn verifies_signed_admission_before_publishing_provider_identifiers() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let vectors: Value = serde_json::from_str(include_str!("fixtures/audit-ticket.json"))?;
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources").join("audit_identity");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        include_str!("fixtures/audit_identity/fxmanifest.lua"),
    )?;
    fs::write(
        resource.join("server.lua"),
        include_str!("fixtures/audit_identity/server.lua"),
    )?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\nstart_resources = ['audit_identity']\n[convars]\nsv_lan = 'false'\nsv_authMaxVariance = '1'\nsv_enforceSteamAuth = 'true'\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .env("CFX_SERVER_ID", "fixture")
            .env("CFX_TICKET_PUBLIC_KEY", vectors["key"].as_str().unwrap())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
    let connect = |guid: u64, ticket: &str| -> Result<Value> {
        let form = form_urlencoded::Serializer::new(format!(
            "method=initConnect&protocol=12&name=Fixture&gameName=gta5&guid={guid}&steam=1234"
        ))
        .append_pair("cfxTicket2", ticket)
        .finish();
        let (status, body) = request_http(address, "POST", "/client", "", &form)?;
        assert_eq!(status, 200);
        Ok(serde_json::from_slice(&body)?)
    };
    let linked = vectors["linked"].as_str().unwrap();
    let original = STANDARD.decode(linked)?;
    for offset in [0, 20, 24, 152, 156, original.len() - 1] {
        let mut bytes = original.clone();
        bytes[offset] ^= 1;
        assert!(connect(42, &STANDARD.encode(bytes))?["error"].is_string());
    }
    let mut expired = original.clone();
    expired[12..20].fill(0);
    assert!(
        connect(42, &STANDARD.encode(expired))?["error"]
            .as_str()
            .unwrap()
            .contains("expired")
    );
    assert!(connect(42, &STANDARD.encode(&original[..152]))?["error"].is_string());
    assert_eq!(
        connect(41, linked)?["error"],
        "Ticket authorization failed. Mismatching GUID."
    );
    assert_eq!(
        connect(44, vectors["game"].as_str().unwrap())?["error"],
        "CitizenFX ticket authorization failed. (3)"
    );
    assert_eq!(
        connect(45, vectors["server"].as_str().unwrap())?["error"],
        "CitizenFX ticket authorization failed. (4)"
    );
    assert!(
        connect(43, vectors["unlinked"].as_str().unwrap())?["error"]
            .as_str()
            .unwrap()
            .starts_with("No linked Steam")
    );
    let result = connect(42, linked)?;
    assert!(result["token"].is_string(), "{:?}", result["error"]);
    assert_eq!(
        result["handover"]["audit"],
        serde_json::json!({"license":true, "steam":true, "ip":true, "count":3})
    );
    assert_eq!(
        connect(42, linked)?["error"],
        "Ticket authorization failed. Reused ticket."
    );
    Ok(())
}

#[test]
fn applies_live_identity_policy_to_lan_admission() -> Result<()> {
    let directory = tempfile::tempdir()?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nlocal_game = true\n\n[convars]\nsv_enforceSteamAuth = '1'\nsv_authMinTrust = '5'\nsv_authMaxVariance = '4'\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .env_remove("CFX_TICKET_PUBLIC_KEY")
            .env_remove("CFX_SERVER_ID")
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
    let input = server.0.stdin.as_mut().context("missing console input")?;
    let init =
        "method=initConnect&name=Auth+Probe&guid=42&protocol=12&gameName=gta5&gameBuild=3889";
    let asserted =
        format!("{init}&steam=76561198000000000&identifiers=steam%3A123&cfxTicket2=unverified");
    let connect = |form: &str| -> Result<Value> {
        let (status, body) = request_http(address, "POST", "/client", "", form)?;
        ensure!(status == 200);
        Ok(serde_json::from_slice(&body)?)
    };
    let update =
        |input: &mut std::process::ChildStdin, command: &str, marker: &str| -> Result<()> {
            writeln!(input, "{command}; sets auth_probe {marker}")?;
            let deadline = Instant::now() + STARTUP_TIMEOUT;
            while read_status_json(address, "/info.json")?["vars"]["auth_probe"] != marker {
                ensure!(
                    Instant::now() < deadline,
                    "admission policy update was not published"
                );
                thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        };

    ensure!(read_status_json(address, "/info.json")?["enforceSteamAuth"] == true);
    ensure!(
        connect(&asserted)?["error"]
            == "No linked Steam account was found while this server requires one. Please try restarting your game."
    );

    update(
        input,
        "set sv_enforceSteamAuth false; set sv_authMaxVariance 6",
        "variance",
    )?;
    ensure!(
        connect(&asserted)?["error"]
            == "You can not join this server due to your identifiers being insufficient. Please try starting Steam or another identity provider and try again."
    );

    update(input, "set sv_authMaxVariance 5", "allow_ip")?;
    ensure!(connect(init)?["token"].is_string());

    update(input, "set sv_lan 0", "signed_only")?;
    ensure!(connect(init)?["error"] == "No authentication ticket was specified.");
    ensure!(
        connect(&asserted)?["error"] == "Signed Cfx.re admission is unavailable on this server."
    );
    Ok(())
}

#[test]
fn routes_http_to_the_monitor_only_on_a_dedicated_local_instance() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    for name in ["monitor", "other"] {
        let resource = root.join("resources").join(name);
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            resource.join("probe.lua"),
            "SetHttpHandler(function(req, res) res.send(GetCurrentResourceName() .. '|' .. req.path) end)",
        )?;
    }
    for (mode, game) in [(0, false), (1, false), (1, true)] {
        fs::write(
            root.join("server.toml"),
            format!(
                "bind = '127.0.0.1:0'\nlocal_game = {game}\nstart_resources = ['monitor', 'other']\n[convars]\nmonitorMode = '{mode}'\n"
            ),
        )?;
        let log_path = root.join(format!("http-{mode}-{game}.log"));
        let log = File::create(&log_path)?;
        let mut server = ServerProcess(
            Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
                .current_dir(root)
                .stdin(Stdio::piped())
                .stdout(log.try_clone()?)
                .stderr(log)
                .spawn()?,
        );
        let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
        let get = |path| request_http(address, "GET", path, "", "");
        if mode == 1 && !game {
            for path in [
                "/",
                "/test/abc?x=3",
                "/other/abc",
                "/monitor/",
                "/info.json",
                "/client",
            ] {
                let (status, body) = get(path)?;
                assert_eq!(status, 200);
                assert_eq!(body, format!("monitor|{path}").as_bytes());
            }
        } else {
            assert!(
                serde_json::from_slice::<serde_json::Value>(&get("/")?.1)?["version"].is_string()
            );
            assert_eq!(get("/?x=3")?.0, 404);
            writeln!(
                server.0.stdin.as_mut().context("missing console input")?,
                "set web_baseUrl fixture-x-abc123.users.cfx.re"
            )?;
            let deadline = Instant::now() + STARTUP_TIMEOUT;
            loop {
                let (status, body) = get("/")?;
                if status == 302 {
                    assert_eq!(body, b"Redirecting...");
                    break;
                }
                ensure!(Instant::now() < deadline, "join redirect did not activate");
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(get("/other")?.1, b"other|/");
            assert_eq!(get("/Other/abc")?.1, b"other|/abc");
            assert_eq!(get("/other?x=3")?.0, 404);
            assert_eq!(get("/monitor/abc?x=3")?.1, b"monitor|/abc?x=3");
            assert!(
                serde_json::from_slice::<serde_json::Value>(&get("/info.json")?.1)?.is_object()
            );
        }
    }
    Ok(())
}

#[test]
fn serves_resource_http_through_the_script_vm() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/http_fixture");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        include_str!("fixtures/resource-http/probe.lua"),
    )?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['http_fixture']\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let variants = ["X-MixTest", "X-MIXTEST", "x-mixtest", "x-MixTEST"];
    for (index, key) in variants.iter().enumerate() {
        let connection = if index == variants.len() - 1 {
            "close"
        } else {
            "keep-alive"
        };
        write!(
            stream,
            "GET /http_fixture/case HTTP/1.1\r\nHost: localhost\r\nConnection: {connection}\r\nContent-Type: text/plain\r\n{key}: v\r\n\r\n"
        )?;
    }
    let mut replies = String::new();
    stream.read_to_string(&mut replies)?;
    assert_eq!(replies.matches("HTTP/1.1 200 OK").count(), variants.len());
    let mut replies = replies.as_str();
    for key in variants {
        replies = replies
            .split_once(&format!("Content-Type=text/plain|{key}=v"))
            .context("missing original HTTP/1.1 header spelling")?
            .1;
    }
    let (status, body) = request_http(
        address,
        "GET",
        "/http_fixture/nested%20path?tag=1",
        "x-fixture: value\r\n",
        "",
    )?;
    ensure!(status == 201 && body == b"GET|/nested%20path?tag=1|value|true");
    let (status, body) = request_http(address, "POST", "/http_fixture/binary", "", "a\0b")?;
    ensure!(status == 202 && body == b"string|610062");
    let (status, body) = request_http(
        address,
        "POST",
        "/http_fixture/callback-registration",
        "",
        "registered",
    )?;
    ensure!(status == 200 && body == b"registered");
    let input = server.0.stdin.as_mut().context("missing console input")?;
    writeln!(input, "stop http_fixture")?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (status, body) = request_http(address, "GET", "/http_fixture/after-stop", "", "")?;
        if status == 404 {
            ensure!(body == b"Route /http_fixture/after-stop not found.");
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "resource HTTP endpoint survived stop"
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn delivers_outbound_http_responses_to_the_requesting_resource() -> Result<()> {
    use std::sync::Arc;
    use tokio_rustls::rustls::{
        ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer,
    };

    let remote = TcpListener::bind("127.0.0.1:0")?;
    let remote_address = remote.local_addr()?;
    remote.set_nonblocking(true)?;
    let certificate = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
    let tls = Arc::new(
        ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![certificate.cert.der().clone()],
                PrivatePkcs8KeyDer::from(certificate.signing_key.serialize_der()).into(),
            )?,
    );
    let fixture = thread::spawn(move || -> Result<()> {
        let accept = || -> Result<TcpStream> {
            let deadline = Instant::now() + STARTUP_TIMEOUT;
            loop {
                match remote.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false)?;
                        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                        return Ok(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        ensure!(
                            Instant::now() < deadline,
                            "outbound fixture was not contacted"
                        );
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        };
        let mut stream = accept()?;
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            ensure!(
                request.len() < 4096,
                "outbound headers exceed the fixture limit"
            );
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            request.push(byte[0]);
        }
        ensure!(request.starts_with(b"GET /probe HTTP/1.1\r\n"));
        stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-Probe: one\r\nX-Probe: two\r\nConnection: close\r\n\r\na\0\xff",
        )?;
        drop(stream);

        let stream = accept()?;
        let mut tls = StreamOwned::new(ServerConnection::new(tls)?, stream);
        let mut request_byte = [0];
        ensure!(
            !matches!(tls.read(&mut request_byte), Ok(1)),
            "outbound fixture received HTTP data over TLS with an untrusted certificate"
        );
        Ok(())
    });
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/outbound");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        format!(
            r#"
CreateThread(function()
    local status, body, headers, err = PerformHttpRequestAwait('http://{remote_address}/probe')
    assert(status == 200 and body == string.char(97, 0, 255) and err == nil)
    assert(table.concat(headers['X-Probe'], ',') == 'one,two')
    status, body, headers, err = PerformHttpRequestAwait('https://{remote_address}/probe')
    assert(status == 0 and body == nil and next(headers) == nil)
    assert(type(err) == 'string' and (err:lower():find('certificate') or err:lower():find('untrusted')), err)
    print('OUTBOUND-PROBE|done')
end)
"#
        ),
    )?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['outbound']\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let result = wait_for_startup_listener(&mut server.0, &log_path, &["OUTBOUND-PROBE|done"]);
    fixture
        .join()
        .map_err(|_| anyhow::anyhow!("outbound fixture panicked"))??;
    result?;
    Ok(())
}

#[test]
fn matches_stock_console_output_and_listener_cleanup() -> Result<()> {
    let directory = tempfile::tempdir()?;
    for (name, manifest, script) in [
        (
            "console_probe",
            include_str!("fixtures/console_output/console_probe/fxmanifest.lua"),
            include_str!("fixtures/console_output/console_probe/server.lua"),
        ),
        (
            "console_watch",
            include_str!("fixtures/console_output/console_watch/fxmanifest.lua"),
            include_str!("fixtures/console_output/console_watch/server.lua"),
        ),
    ] {
        let resource = directory.path().join("resources").join(name);
        fs::create_dir_all(&resource)?;
        fs::write(resource.join("fxmanifest.lua"), manifest)?;
        fs::write(resource.join("server.lua"), script)?;
    }
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['console_probe', 'console_watch']\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let expected = [
        "CONSOLE-PROBE|ready",
        "CONSOLE-PROBE|register|false",
        "CONSOLE-PROBE|register-hash|false",
        "CONSOLE-PROBE|named|script:console_probe|before",
        "CONSOLE-PROBE|hash|script:console_probe|before",
        "CONSOLE-PROBE|buffer|before|false|true",
        "CONSOLE-PROBE|buffer|after|true|true",
    ];
    wait_for_startup_listener(&mut server.0, &log_path, &expected[..3])?;
    let mut input = server.0.stdin.take().context("missing console input")?;
    writeln!(input, "console_fixture_emit before")?;
    wait_for_startup_listener(&mut server.0, &log_path, &expected[3..6])?;
    writeln!(input, "stop console_watch")?;
    writeln!(input, "console_fixture_emit after")?;
    let (_, output) = wait_for_startup_listener(&mut server.0, &log_path, &expected[6..])?;
    let records: Vec<_> = output
        .lines()
        .filter(|line| line.starts_with("CONSOLE-PROBE|"))
        .collect();
    assert_eq!(records, expected);
    Ok(())
}

#[test]
fn captures_and_exports_lua_resource_profile() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/profiler_fixture");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        include_str!("fixtures/resource-profiler/probe.lua"),
    )?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['profiler_fixture']\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let mut records = include_str!("fixtures/resource-profiler/expected.log").lines();
    let before = records.next().context("missing initial profiler result")?;
    let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[before])?;
    assert_eq!(
        request_http(address, "GET", "/profileData.json", "", "")?,
        (404, b"[]".to_vec())
    );
    let mut input = server.0.stdin.take().context("missing console input")?;
    writeln!(input, "profiler record start")?;
    let capture: Vec<_> = records.by_ref().take(2).collect();
    wait_for_startup_listener(&mut server.0, &log_path, &capture)?;
    writeln!(input, "profiler record stop")?;
    let after = records.next().context("missing stopped profiler result")?;
    wait_for_startup_listener(&mut server.0, &log_path, &[after])?;

    writeln!(input, "set sv_profileDataToken profile-fixture-token")?;
    writeln!(input, "profiler view")?;
    writeln!(input, "profiler saveJSON saved.json")?;
    wait_for_startup_listener(
        &mut server.0,
        &log_path,
        &["Building profile results", "Save complete"],
    )?;
    for route in ["/profileData.json", "/profileData.json?token=wrong"] {
        assert_eq!(request_http(address, "GET", route, "", "")?.0, 401);
    }
    let (status, trace) = request_http(
        address,
        "GET",
        "/profileData.json?token=profile-fixture-token",
        "",
        "",
    )?;
    assert_eq!(status, 200);
    assert_eq!(fs::read(directory.path().join("saved.json"))?, trace);
    let trace: Value = serde_json::from_slice(&trace)?;
    let events = trace["traceEvents"]
        .as_array()
        .context("missing trace events")?;
    let mut spans = Vec::new();
    for event in events {
        if let (Some(name), Some(phase)) = (event["name"].as_str(), event["ph"].as_str())
            && (name.starts_with("fixture.") || name == "tick (profiler_fixture)")
        {
            spans.push((name, phase));
        }
    }
    let nested = [
        ("tick (profiler_fixture)", "B"),
        ("fixture.outer", "B"),
        ("fixture.inner", "B"),
        ("fixture.inner", "E"),
        ("fixture.outer", "E"),
        ("tick (profiler_fixture)", "E"),
    ];
    ensure!(spans.windows(nested.len()).any(|window| window == nested));
    Ok(())
}

#[test]
fn exposes_live_tick_metrics_and_keeps_credentials_private() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/perf_fixture");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
    )?;
    fs::write(
        resource.join("probe.lua"),
        r#"
assert(GetConvar('sv_prometheusBasicAuthUser', 'hidden') == 'hidden')
assert(GetConvar('sv_prometheusBasicAuthPassword', 'hidden') == 'hidden')
print('PERF_CREDENTIALS_HIDDEN')
CreateThread(function()
    while true do Wait(0) end
end)
"#,
    )?;
    fs::write(
        directory.path().join("server.toml"),
        "bind = '127.0.0.1:0'\nstart_resources = ['perf_fixture']\n\
         [convars]\nsv_prometheusBasicAuthUser = 'fixture'\n\
         sv_prometheusBasicAuthPassword = 'first'\n",
    )?;
    let log_path = directory.path().join("stdout.log");
    let log = File::create(&log_path)?;
    let mut server = ServerProcess(
        Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    let (address, _) =
        wait_for_startup_listener(&mut server.0, &log_path, &["PERF_CREDENTIALS_HIDDEN"])?;
    let initial = "Authorization: Basic Zml4dHVyZTpmaXJzdA==\r\n";
    let rotated = "Authorization: Basic Zml4dHVyZTpzZWNvbmQ=\r\n";
    assert_eq!(
        request_http(address, "GET", "/perf", "", "")?,
        (401, b"Unauthorized.".to_vec()),
    );
    assert_eq!(request_http(address, "GET", "/perf/", rotated, "")?.0, 401);
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (status, body) = request_http(address, "GET", "/perf/", initial, "")?;
        assert_eq!(status, 200);
        let body = String::from_utf8(body)?;
        if body.contains("resourceTickTime_count{resource=\"perf_fixture\"}") {
            assert!(body.contains("# TYPE tickTime histogram"));
            assert!(body.contains("tickTime_bucket{name=\"svMain\",le=\"+Inf\"}"));
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "Lua tick histogram did not appear"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let input = server.0.stdin.as_mut().context("missing console input")?;
    writeln!(input, "set sv_prometheusBasicAuthPassword second")?;
    writeln!(input, "stop perf_fixture")?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let (status, body) = request_http(address, "GET", "/perf", rotated, "")?;
        if status == 200 && !String::from_utf8(body)?.contains("resourceTickTime_count") {
            assert_eq!(request_http(address, "GET", "/perf", initial, "")?.0, 401);
            break;
        }
        ensure!(Instant::now() < deadline, "metrics state did not update");
        thread::sleep(Duration::from_millis(20));
    }
    let info = read_status_json(address, "/info.json")?;
    assert!(info["vars"].get("sv_prometheusBasicAuthUser").is_none());
    assert!(info["vars"].get("sv_prometheusBasicAuthPassword").is_none());
    Ok(())
}

fn request_http(
    address: SocketAddr,
    method: &str,
    route: &str,
    headers: &str,
    body: &str,
) -> Result<(u16, Vec<u8>)> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "{method} {route} HTTP/1.0\r\nHost: {address}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    )?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .context("missing response headers")?;
    let status = std::str::from_utf8(&response[..end])?
        .split_whitespace()
        .nth(1)
        .context("missing HTTP status")?
        .parse()?;
    Ok((status, response.split_off(end + 4)))
}

fn read_status_json(address: SocketAddr, path: &str) -> Result<Value> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: rockstargames.com\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (headers, body) = response
        .split_once("\r\n\r\n")
        .context("invalid HTTP response")?;
    ensure!(
        headers.starts_with("HTTP/1.1 200 OK"),
        "status endpoint failed: {headers}"
    );
    Ok(serde_json::from_str(body)?)
}

fn verify_startup(server: &mut Child, stdout_path: &Path) -> Result<()> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        if let Some(status) = server.try_wait()? {
            bail!("server exited before startup completed with {status}");
        }
        let output = fs::read(stdout_path)?;
        let stdout = String::from_utf8_lossy(&output);
        if let Some(startup_line) = stdout
            .lines()
            .position(|line| line.starts_with("FxServer-Rust HTTP status listening on "))
        {
            let script_output = stdout.lines().take(startup_line);
            for group in COMPLETION_GROUPS {
                let expected = format!("[native-parity] passed {group}");
                ensure!(
                    script_output
                        .clone()
                        .filter(|line| *line == expected)
                        .count()
                        == 1,
                    "expected one completion marker for {group} before the listener started"
                );
            }
            ensure!(
                script_output.clone().any(|line| line
                    == "[native-parity] value resource.state_own string 0x7374617274696e67"),
                "expected GetResourceState to return 'starting' during the startup script"
            );
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "server did not report startup within {STARTUP_TIMEOUT:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn lua_relay_requests_reach_the_ephemeral_primary_listener() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let resource = directory.path().join("resources/relay");
    fs::create_dir_all(&resource)?;
    fs::write(
        resource.join("fxmanifest.lua"),
        "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'main.lua'",
    )?;
    fs::write(
        resource.join("main.lua"),
        r#"
CreateThread(function()
    local code, body = PerformHttpRequestAwait("https://fixture.users.cfx.re:443/healthz?probe=1")
    assert(code == 200 and json.decode(body).status == 'ok')
    print('relay-check-complete')
end)
"#,
    )?;
    let (mut server, _) = start_http_fixture(directory.path(), "start_resources = ['relay']")?;
    wait_for_startup_listener(
        &mut server.0,
        &directory.path().join("stdout.log"),
        &["relay-check-complete"],
    )?;
    Ok(())
}

mod resource_http_limits {
    use super::*;

    #[test]
    fn rejects_excess_requests_before_dispatching_to_lua() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("resources/probe");
        fs::create_dir_all(&resource)?;
        fs::write(
            resource.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'\n",
        )?;
        fs::write(
            resource.join("probe.lua"),
            "local calls = 0
            SetHttpHandler(function(req, res)
                calls = calls + 1
                res.send(tostring(calls))
            end)",
        )?;
        fs::write(
            root.join("server.toml"),
            "bind = '127.0.0.1:0'
            start_resources = ['probe']
            [convars]
            sv_proxyIPRanges = ''
            rateLimiter_http_probe_rate = '0.02'
            rateLimiter_http_probe_burst = '2'",
        )?;
        let log_path = root.join("stdout.log");
        let log = File::create(&log_path)?;
        let mut server = ServerProcess(
            Command::new(env!("CARGO_BIN_EXE_fxserver-rust"))
                .current_dir(root)
                .stdin(Stdio::piped())
                .stdout(log.try_clone()?)
                .stderr(log)
                .spawn()?,
        );
        let (address, _) = wait_for_startup_listener(&mut server.0, &log_path, &[])?;
        for (status, body) in [
            (200, "1"),
            (200, "2"),
            (429, "Rate limit exceeded."),
            (200, "3"),
        ] {
            assert_eq!(
                request_http(address, "GET", "/probe/test", "", "")?,
                (status, body.as_bytes().to_vec())
            );
        }
        Ok(())
    }
}
