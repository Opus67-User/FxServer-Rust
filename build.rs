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
}
