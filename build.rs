fn main() {
    let source = "src/scripting/natives/invoke_fast.c";
    println!("cargo:rerun-if-changed={source}");
    cc::Build::new()
        .file(source)
        .include(std::env::var_os("DEP_LUA_INCLUDE").expect("vendored Lua headers"))
        .compile("fxserver_native_dispatch");
}
