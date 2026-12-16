use super::*;

#[test]
fn rejects_invalid_resource_msgpack_writes_without_losing_the_vm() -> Result<()> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let catalog = ResourceCatalog::discover(&fixtures)?;
    let runtime = start_scripts(&catalog, &["msgpack_pack_probe"])?;
    let resources = runtime.lifecycle.resources.borrow();
    let lua = resources[0].test_lua();
    assert!(
        lua.load("return msgpack.pack()")
            .exec()
            .unwrap_err()
            .to_string()
            .contains("MessagePack pack needs input")
    );
    assert!(
        lua.load("return msgpack.pack(string.rep('x', 1024 * 1024))")
            .exec()
            .is_err()
    );
    assert_eq!(
        lua.load("return string.byte(msgpack.pack(true))")
            .eval::<i64>()?,
        0xc3
    );
    Ok(())
}

#[test]
fn catalog_decode_limit_is_local_to_the_configured_resource() -> Result<()> {
    let root = tempfile::tempdir()?;
    for name in ["catalog", "default"] {
        let resource = root.path().join(name);
        fs::create_dir(&resource)?;
        write_manifest(resource.join("fxmanifest.lua"), "server_script 'test.lua'")?;
        fs::write(
            resource.join("test.lua"),
            r#"
local ok, result = pcall(json.decode, '[]' .. string.rep(' ', 1145657))
assert(ok == (GetCurrentResourceName() == 'catalog'))
assert(not ok or type(result) == 'table')
assert(not pcall(json.decode, string.rep(' ', 1200001)))
fixture_verified = true
"#,
        )?;
    }
    let catalog = ResourceCatalog::discover(root.path())?;
    let mut config = ServerConfig::default();
    config
        .start_resources
        .extend(["catalog".into(), "default".into()]);
    config.json_decode_bytes.insert("catalog".into(), 1200000);
    verify_resource_assertions(&ScriptRuntime::start(&catalog, &config)?)
}

#[test]
fn compares_resource_json_with_stock_records() -> Result<()> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let catalog = ResourceCatalog::discover(&fixtures)?;
    let runtime = start_scripts(&catalog, &["cfxlua_json_probe"])?;
    let resources = runtime.lifecycle.resources.borrow();
    let lua = resources[0].test_lua();
    let records = lua
        .globals()
        .raw_get::<Table>("JsonProbeRecords")?
        .sequence_values::<String>()
        .collect::<mlua::Result<Vec<_>>>()?;
    let expected = include_str!("../../../tests/fixtures/cfxlua_json_probe/stock.records")
        .lines()
        .collect::<Vec<_>>();
    assert_eq!(records, expected);
    for (script, message) in [
        (
            "json.encode(1, {keyorder = {false}})",
            "type 'boolean' is not supported as a keyorder by JSON",
        ),
        (
            "json.encode(setmetatable({x = 1}, {__jsonorder = false}))",
            "Invalid __jsonorder result",
        ),
        (
            "json.decode(string.rep('[', 64) .. 'NaN' .. string.rep(']', 64))",
            "maximum table nesting depth exceeded",
        ),
        (
            "json.decode('[NaN]' .. string.rep(' ', 1024 * 1024))",
            "JSON input exceeds the byte limit",
        ),
    ] {
        let error = lua.load(script).exec().unwrap_err();
        assert!(error.to_string().contains(message));
    }
    let error = lua
        .load("json.decode('{}', 1, nil, {__gc = function() end})")
        .exec()
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Lua table finalizers are disabled")
    );
    let error = lua
        .load("json.encode({string.rep('x', 1024 * 1024)})")
        .exec()
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("JSON output exceeds the byte limit")
    );
    lua.load(
        "local t = json.decode('[0,NaN,0]'); assert(t[1] == 0 and t[2] ~= t[2] and t[3] == 0)",
    )
    .exec()?;
    lua.load(
        r#"
local a, b = string.char(255), string.char(254)
local t = json.decode(('{"%s":1,"%s":2," ":3,"%s":4}'):format(a, b, a))
assert(t[a] == 4 and t[b] == 2 and t[' '] == 3)
"#,
    )
    .exec()?;
    Ok(())
}

#[test]
fn keeps_rust_json_pretty_precedence_in_both_insertion_orders() -> Result<()> {
    for _ in 0..8 {
        let lua = new_vm()?;
        json::register(&lua)?;
        lua.load(
            r#"
local input = {1, 2}
local compact = "[1,2]"
local formatted = "[\n    1,\n    2\n]"
for _, first in ipairs({"pretty", "indent"}) do
    for _, pretty in ipairs({true, false}) do
        local options = {}
        if first == "pretty" then
            options.pretty = pretty
            options.indent = not pretty
        else
            options.indent = not pretty
            options.pretty = pretty
        end
        local result = table.pack(json.encode(input, options))
        assert(result.n == 1)
        assert(result[1] == (pretty and formatted or compact), first .. " first, pretty=" .. tostring(pretty))
        assert(json.encode(input) == compact)
    end
end
"#,
        )
        .exec()?;
    }
    Ok(())
}

#[test]
fn keeps_resource_json_options_local_to_the_vm() -> Result<()> {
    let configured = new_vm()?;
    let independent = new_vm()?;
    json::register(&configured)?;
    json::register(&independent)?;
    configured
            .load(
                "json.setoption('pretty', true); json.setoption('null', false); json.setoption('empty_table_as_array', false)",
            )
            .exec()?;
    for option in ["pretty", "empty_table_as_array"] {
        let error = configured
            .load(format!("json.setoption('{option}', 0)"))
            .exec()
            .unwrap_err();
        assert!(error.to_string().contains("boolean expected, got number"));
    }
    configured
        .load("assert(json.getoption('pretty') and not json.getoption('null'))")
        .exec()?;
    independent
        .load("assert(not json.getoption('pretty') and json.getoption('null'))")
        .exec()?;
    configured
        .load("assert(not json.getoption('empty_table_as_array') and json.encode({}) == '{}')")
        .exec()?;
    independent
        .load("assert(json.getoption('empty_table_as_array') and json.encode({}) == '[]')")
        .exec()?;
    configured
        .load(
            r#"
json.setoption('with_hole', false)
assert(not json.getoption('with_hole') and json.encode({[2] = 2}, {pretty = false}) == '{"2":2}')
"#,
        )
        .exec()?;
    independent
        .load("assert(json.getoption('with_hole') and json.encode({[2] = 2}) == '[null,2]')")
        .exec()?;
    configured
            .load("json.setoption('decoder_preset', 'extended'); assert(json.decode('/* note */ 5') == 5)")
            .exec()?;
    independent
            .load("assert(json.getoption('decoder_preset') == 'default' and json.decode('/* note */ 5') == nil)")
            .exec()?;
    for (script, message) in [
        (
            "json.decode('/* note */' .. string.rep('[', 64) .. '1.2' .. string.rep(']', 64))",
            "maximum table nesting depth exceeded",
        ),
        (
            "json.decode('/*' .. string.rep(' ', 1024 * 1024) .. '*/ 5')",
            "JSON input exceeds the byte limit",
        ),
    ] {
        let error = configured.load(script).exec().unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
    Ok(())
}
