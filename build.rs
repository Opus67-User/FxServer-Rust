use std::collections::HashSet;
use std::fmt::Write;

fn generate_server_hashes() {
    println!("cargo:rerun-if-changed=docs/server-native-inventory.csv");
    let mut rows = include_str!("docs/server-native-inventory.csv").lines();
    assert_eq!(
        rows.next(),
        Some("name,server_hash,aliases,rpc_kind,rpc_client_hash")
    );
    let mut names = HashSet::new();
    let mut hashes = HashSet::new();
    let mut source = String::from("macro_rules! server_hash {\n");
    for row in rows {
        let mut fields = row.split(',');
        let name = fields.next().unwrap();
        assert!(
            name.starts_with(|c: char| c.is_ascii_alphabetic())
                && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "invalid server native name in {row}"
        );
        let hash = fields
            .next()
            .and_then(|field| field.strip_prefix("0x"))
            .and_then(|value| u32::from_str_radix(value, 16).ok())
            .unwrap_or_else(|| panic!("invalid server hash for {name}"));
        assert!(names.insert(name), "duplicate server native {name}");
        assert!(
            hashes.insert(hash),
            "duplicate server hash {hash:#010x} for {name}"
        );
        writeln!(source, "    ({name}) => {{ {hash} }};").unwrap();
    }
    source.push_str("}\n");
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(output.join("server_hashes.rs"), source).expect("write native server hashes");
}

fn compress_bundle_file(dir: &std::path::Path, name: &str, key: &str) {
    use sha2::{Digest, Sha256};

    let path = dir.join(name);
    println!("cargo:rerun-if-changed={}", path.display());
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 9);
    std::fs::write(output.join(format!("{name}.zlib")), compressed)
        .expect("write compressed bundle");
    println!("cargo:rustc-env={key}_SIZE={}", bytes.len());
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("cargo:rustc-env={key}_SHA256={hash}");
}

fn compile_node_functions() {
    let source = "src/scripting/node/functions.c";
    println!("cargo:rerun-if-changed={source}");
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let library = output.join("node_functions.node");
    let mut build = cc::Build::new();
    build.static_crt(true).opt_level(2).debug(false);
    let compiler = build.get_compiler();
    let mut command = compiler.to_command();
    command.current_dir(&output);
    let source = std::path::absolute(source).unwrap();
    if compiler.is_like_msvc() {
        command.arg("/LD").arg(&source);
        command.arg(format!("/Fe{}", library.display()));
        command.args(["/link", "/Brepro"]);
    } else {
        command.args(["-shared", "-fPIC", "-o"]);
        command.arg(&library).arg(&source).arg("-ldl");
    }
    let status = command.status().expect("start the C compiler");
    assert!(status.success(), "could not build {}", source.display());
}

fn add_resource(output: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    output.extend((data.len() as u32).to_le_bytes());
    output.extend(32_u32.to_le_bytes());
    for value in [u16::MAX, kind, u16::MAX, id] {
        output.extend(value.to_le_bytes());
    }
    output.extend([0; 16]);
    output.extend(data);
    output.resize(output.len().next_multiple_of(4), 0);
}

fn embed_icon(source: &str) {
    const ICON: u16 = 3;
    const ICON_GROUP: u16 = 14;
    println!("cargo:rerun-if-changed={source}");
    let icon = std::fs::read(source).expect("read the program icon");
    let count = usize::from(u16::from_le_bytes([icon[4], icon[5]]));
    let mut group = icon[..6].to_vec();
    let mut resources = Vec::new();
    add_resource(&mut resources, 0, 0, &[]);
    for (id, entry) in (1_u16..).zip(icon[6..6 + count * 16].as_chunks::<16>().0) {
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let (size, start) = (number(8), number(12));
        add_resource(&mut resources, ICON, id, &icon[start..start + size]);
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    add_resource(&mut resources, ICON_GROUP, 1, &group);
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("icon.res");
    std::fs::write(&output, resources).expect("write the program icon");
    println!("cargo:rustc-link-arg-bins={}", output.display());
}

fn main() {
    generate_server_hashes();
    compile_node_functions();
    println!("cargo:rerun-if-env-changed=CFX_ESCROW_BRIDGE");
    println!("cargo:rustc-check-cfg=cfg(cfx_escrow_bridge)");
    println!("cargo:rerun-if-env-changed=FXSERVER_BUNDLE");
    println!("cargo:rustc-check-cfg=cfg(fxserver_bundle)");
    println!("cargo:rustc-check-cfg=cfg(fxserver_escrow_host)");
    if let Some(dir) = std::env::var_os("FXSERVER_BUNDLE") {
        assert_eq!(std::env::var("TARGET").unwrap(), "x86_64-pc-windows-msvc");
        let dir = std::path::Path::new(&dir)
            .canonicalize()
            .expect("Windows package inputs");
        compress_bundle_file(&dir, "escrow-host.exe", "GAME_HOST");
        compress_bundle_file(&dir, "THIRD-PARTY.txt", "NOTICES");
        println!("cargo:rustc-env=FXSERVER_BUNDLE={}", dir.display());
        println!("cargo:rustc-cfg=fxserver_bundle");
    }
    let sources = [
        "src/scripting/json/fast.c",
        "src/scripting/msgpack/fast.c",
        "src/scripting/native_functions.c",
        "src/scripting/natives/invoke_fast.c",
        "src/scripting/natives/named_fast.c",
        "src/scripting/stock_functions.c",
        "src/structured_trace_fd.c",
        "src/thread_cpu.c",
    ];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    println!("cargo:rerun-if-changed=src/scripting/codec.h");
    println!("cargo:rerun-if-changed=src/scripting/lua_tables.h");
    cc::Build::new()
        .files(sources)
        .include("vendor/lua-src/lua-5.4.9")
        .compile("fxserver_native_dispatch");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:67108864");
        embed_icon("fxserver.ico");
        println!("cargo:rerun-if-changed=fxserver.manifest");
        let manifest = std::path::Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("fxserver.manifest");
        println!("cargo:rustc-link-arg-bin=fxserver-rust=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=fxserver-rust=/MANIFESTINPUT:{}",
            manifest.display()
        );
        if let Some(path) = std::env::var_os("CFX_ESCROW_BRIDGE") {
            let path = std::path::Path::new(&path)
                .canonicalize()
                .expect("compiled Cfx resource bridge");
            println!("cargo:rerun-if-changed={}", path.display());
            println!("cargo:rustc-env=CFX_ESCROW_BRIDGE={}", path.display());
            println!("cargo:rustc-cfg=cfx_escrow_bridge");
        }
        let bridge = "src/components/lifecycle.cpp";
        println!("cargo:rerun-if-changed={bridge}");
        println!("cargo:rerun-if-changed=src/components/server_create.cpp");
        println!("cargo:rerun-if-changed=vendor/cfx-event/EventCore.h");
        cc::Build::new()
            .cpp(true)
            .flag("/EHsc")
            .flag("/std:c++17")
            .define("_ITERATOR_DEBUG_LEVEL", "0")
            .include("vendor/cfx-event")
            .file("src/components/server_create.cpp")
            .file(bridge)
            .compile("fxserver_component_abi");
    }
}
