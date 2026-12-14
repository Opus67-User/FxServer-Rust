fn main() {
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
        println!("cargo:rustc-env=FXSERVER_BUNDLE={}", dir.display());
        println!("cargo:rustc-cfg=fxserver_bundle");
    }
    let sources = [
        "src/scripting/natives/invoke_fast.c",
        "src/scripting/natives/named_fast.c",
        "src/structured_trace_fd.c",
    ];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    cc::Build::new()
        .files(sources)
        .include(std::env::var_os("DEP_LUA_INCLUDE").expect("vendored Lua headers"))
        .compile("fxserver_native_dispatch");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-msvc") {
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
