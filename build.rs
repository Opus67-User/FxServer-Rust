fn main() {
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
