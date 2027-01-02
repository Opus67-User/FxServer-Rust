use super::*;

#[test]
fn scalar_native_arguments_preserve_metamethods_and_error_hashes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("arguments");
    fs::create_dir(&resource)?;
    write_manifest(resource.join("fxmanifest.lua"), "server_script 'test.lua'")?;
    fs::write(
        resource.join("test.lua"),
        r#"
local hits = 0
local obj = setmetatable({}, {
    __metatable = false,
    __data = function()
        hits = hits + 1
        assert(GetEntityType(0) == 0)
        return 0
    end
})
assert(GetEntityHealth(obj) == 0 and hits == 1)
assert(Citizen.InvokeNative(0x8e3222b7, obj, Citizen.ResultAsInteger()) == 0 and hits == 2)
assert(SetVehicleColours(obj, obj, obj) == false and hits == 5)
assert(GetBlipSprite(obj) == 0 and hits == 6)
obj.__data = false
assert(GetEntitySpeed(obj) == 0 and hits == 6)
assert(IsEntityVisible(nil) == false)
assert(GetEntityVelocity(0) == vector3(0, 0, 0))
local function check(fn, value, expected)
    local ok, message = pcall(fn, value)
    assert(not ok and tostring(message):match("^[^\n]+") == expected, tostring(message))
end
check(GetEntityHealth, {}, "native 000000008e3222b7: invalid table argument")
check(GetEntityType, {}, "native 000000000b1bd08d: invalid table argument")
check(SetVehicleColours, function() end, "native 0000000057f24253: invalid lua type: function")
check(GetBlipSprite, setmetatable({}, {__data = {}}), "native 0000000072ff2e73: invalid lua type in __data")
check(function(value) return GetConvarInt("missing", value) end, {}, "native 00000000935c0ab2: invalid table argument")
local recursive = setmetatable({}, {__data = function()
    check(GetEntityType, {}, "native 000000000b1bd08d: invalid table argument")
    return {}
end})
check(GetEntityHealth, recursive, "native 000000008e3222b7: invalid lua type in __data")
fixture_verified = true
"#,
    )?;
    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["arguments"])?;
    verify_resource_assertions(&runtime)
}

#[test]
fn builtin_helpers_keep_debug_info_and_resource_local_state() -> Result<()> {
    let root = tempfile::tempdir()?;
    let names = ["first", "second"];
    for name in names {
        let resource = root.path().join(name);
        fs::create_dir(&resource)?;
        write_manifest(resource.join("fxmanifest.lua"), "server_script 'test.lua'")?;
        fs::write(resource.join("owner.txt"), name)?;
        fs::write(
            resource.join("test.lua"),
            r#"
owner = GetCurrentResourceName()
read_owner = assert(load("return owner"))
event_key = AddEventHandler("probe", function() end).key
file = assert(io.open("@" .. owner .. "/owner.txt"))
"#,
        )?;
    }
    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &names)?;
    let resources = runtime.lifecycle.resources.borrow();
    assert_eq!(resources.len(), names.len());
    let mut keys = Vec::new();
    for resource in resources.iter() {
        let lua = resource.test_lua();
        for (expression, source) in [
            ("AddEventHandler", "@citizen:/scripting/lua/scheduler.lua"),
            ("GetCurrentResourceName", "@GetCurrentResourceName.lua"),
            ("StartResource", "@StartResource.lua"),
            ("Citizen.Await", "@citizen:/scripting/lua/scheduler.lua"),
        ] {
            let info = lua.load(expression).eval::<Function>()?.info();
            assert_eq!(info.source.as_deref(), Some(source));
            assert!(info.line_defined.is_some_and(|line| line > 0));
        }
        let (owner, content, key): (String, String, i64) = lua
            .load("return read_owner(), file:read('*a'), event_key")
            .eval()?;
        assert_eq!(owner, resource.name.as_ref());
        assert_eq!(content, owner);
        keys.push(key);
    }
    assert_eq!(keys[0], keys[1]);
    Ok(())
}

#[test]
fn runtime_helpers_support_framework_startup_and_promise_waiters() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("helper");
    fs::create_dir(&resource)?;
    write_manifest(
        resource.join("fxmanifest.lua"),
        "server_script 'server.lua'",
    )?;
    fs::create_dir_all(resource.join("locales"))?;
    fs::write(resource.join("locales/en.json"), "{}")?;
    fs::write(
        resource.join("server.lua"),
        r#"
assert(os.getenv('PATH') == nil and os.execute('exit 0') == nil and os.remove('C:/Windows/win.ini') == nil and not io.open("C:/Windows/win.ini"))
assert(type(os.time()) == 'number' and type(os.date('%Y')) == 'string')
local root = GetResourcePath('helper'):gsub('//', '/'):gsub('\\', '/')
local dir = assert(io.popen('ls "'..root..'/locales/"'))
local listing = assert(io.readdir(GetResourcePath('helper')..'/locales'))
assert(listing:lines()() == 'en.json' and listing:close())
assert(not io.readdir(root..'/../') and not io.readdir('C:/Windows'))
local nextFile = dir:lines()
assert(nextFile() == 'en.json' and nextFile() == nil and dir:close())
assert(not io.popen('ls "'..root..'/../"') and not io.popen('echo test'))
assert(not io.popen('ls "'..root..'/locales/"', 'w'))
local mt = {}
local t = setmetatable({a=1,{},false}, mt)
local n = table.clone(t)
assert(n[1] == t[1] and n.a == 1 and not getmetatable(n))
assert(table.type(n) == 'mixed' and table.type({1}) == 'array' and table.type({k=true}) == 'hash')
assert(table.wipe(t) == t and getmetatable(t) == mt and table.type(t) == 'empty')
assert(table.type(table.create(0, 3)) == 'empty' and not pcall(table.create, -1, 0))
assert(string.strjoin('-', string.strsplit('ab','cabcbd')) == 'c--c-d')
assert(string.strjoin('|', string.strsplit(',', '1,2,3', 2)) == '1|2,3')
assert(select('#', string.strsplit('.', 'a..bc.d.')) == 5)
assert(string.strtrim('  AB 123  ') == 'AB 123')
assert(('\t\r\n\v\f AX 9 '):strtrim() == 'AX 9')
assert(string.strtrim('') == '' and string.strtrim('   ', nil) == '')
assert(string.strtrim('..-abc-.', '.-') == 'abc')
assert(string.strtrim('\0a\0b\0', '') == 'a\0b')
assert(string.strtrim('xyx', 'x\0y') == 'y')
assert(string.strtrim(1231, 1) == '23')
assert(select('#', string.strtrim('abc')) == 1)
assert(not pcall(string.strtrim, false) and not pcall(string.strtrim, 'abc', {}))
assert(pcall(TriggerClientEvent, 'test', -1, {callback = function() end}))
assert(joaat('ADDER') == -1216765807 and joaat('abc') == -317513893)
assert(joaat('a'..string.char(0)..'b') == 1528948502)
assert(joaat(string.char(195,169)) == 26298542)
assert(joaat(true) == 1 and joaat(false) == 0 and joaat(1.9) == 0)
assert(joaat(4294967295) == 4294967295 and not pcall(joaat, {}))
local function inspect()
    local frame = debug.getinfo(1, 'Sl')
    assert(frame.short_src == '@helper/server.lua' and frame.source == '@@helper/server.lua', frame.source)
    assert(frame.what == 'Lua' and frame.currentline > 0 and frame.func == nil)
    assert(debug.getinfo(999, 'S') == nil and debug.getlocal == nil and debug.getregistry == nil)
    assert(debug.getinfo(1, 'f').func == inspect)
end
inspect()
local function described(a, b, ...) return inspect end
for _, info in ipairs({debug.getinfo(described), debug.getinfo(coroutine.create(print), described, 'Slnutf')}) do
    assert(info.what == 'Lua' and info.source == '@@helper/server.lua' and info.func == described)
    assert(info.linedefined > 0 and info.linedefined == info.lastlinedefined and info.currentline == -1)
    assert(info.nparams == 2 and info.nups == 1 and info.isvararg and info.istailcall == false)
    assert(info.name == nil and info.namewhat == '')
end
for _, native in ipairs({string.char, debug.getinfo, coroutine.wrap, Citizen.Wait, pcall, load}) do
    local info = debug.getinfo(native)
    assert(info.what == 'C' and info.short_src == '[C]' and info.source == '=[C]' and info.func == native)
    assert(info.linedefined == -1 and info.lastlinedefined == -1 and info.nparams == 0 and info.isvararg)
end
assert(debug.getinfo(print, 'S').func == nil and not pcall(debug.getinfo, print, 'x'))
local seen
local self_check = function() return xpcall(getmetatable, function(message)
    seen = {message, debug.getinfo(1, 'f').func, debug.getinfo(2, 'f').func, debug.getinfo(3, 'f').func}
end) end
assert(not self_check() and seen[1] == "bad argument #1 to 'getmetatable' (value expected)", seen[1])
assert(seen[3] == getmetatable and seen[4] == xpcall)
assert(pcall(function() return assert(debug.getinfo(2, 'f').func == pcall) end))
for name, message in pairs({
    ipairs = "bad argument #1 to 'ipairs' (value expected)",
    next = "bad argument #1 to 'next' (table expected, got no value)",
    pairs = "bad argument #1 to 'pairs' (value expected)",
    pcall = "bad argument #1 to 'pcall' (value expected)",
    rawget = "bad argument #1 to 'rawget' (table expected, got no value)",
    rawlen = "bad argument #1 to 'rawlen' (table or string or vector expected, got no value)",
    type = "bad argument #1 to 'type' (value expected)",
    load = "bad argument #1 to 'load' (function expected, got no value)",
    tostring = "bad argument #1 to 'tostring' (value expected)",
}) do
    local fn, text, caller, outer = _G[name]
    xpcall(fn, function(problem)
        text, caller, outer = problem, debug.getinfo(2, 'f').func, debug.getinfo(3, 'f').func
    end)
    assert(text == message, text)
    assert(caller == fn and outer == xpcall, name)
end
for _, fn in ipairs({coroutine.create, coroutine.resume, coroutine.wrap, string.strsplit, table.clone, os.remove, io.open, math.cbrt}) do
    local caller
    xpcall(fn, function() caller = debug.getinfo(2, 'f').func end)
    assert(caller == fn)
end
assert(pairs({}) == next and select(2, pcall(rawget, vec3(1, 2, 3), 'y')) == 2)
assert(select(2, pcall(function() return rawget() end)):find('^@helper/server.lua:%d+: bad argument #1 to .rawget.'))
local yielding = coroutine.wrap(function() return pcall(function() return coroutine.yield(1), xpcall(coroutine.yield, print, 2) end) end)
assert(yielding() == 1 and yielding(3) == 2)
local finished = table.pack(yielding(4))
assert(finished[1] and finished[2] == 3 and finished[3] and finished[4] == 4)
local late = coroutine.create(function(a) local b = coroutine.yield(a + 1) error({b}) end)
assert(select(2, coroutine.resume(late, 1)) == 2 and select(2, coroutine.resume(late, 7))[1] == 7)
local upvalue, events = debug.getupvalue(AddEventHandler, 1)
local handle = AddEventHandler('probe:event', print)
assert(upvalue == 'eventHandlers' and events['probe:event'].handlers[handle.key] == print)
assert(select(2, debug.getupvalue(AddEventHandler, 2)) == handle.key and debug.getupvalue(AddEventHandler, 9) == nil)
RegisterNetEvent('probe:event')
assert(events['probe:event'].safeForNet == true)
RemoveEventHandler(handle)
assert(next(events['probe:event'].handlers) == nil)
assert(not pcall(debug.getupvalue, print, 1))
assert(getmetatable(vec3(1, 2, 3)) == nil and getmetatable(mat2(1)) == nil)
assert(getmetatable(io.stdout).__name == 'FILE*' and getmetatable('').__index == string and getmetatable({}) == nil)
assert(getmetatable(setmetatable({}, {__metatable = 'locked'})) == 'locked')
local _, problem = pcall(debug.getinfo, {})
assert(problem:find("bad argument #1 to 'debug.getinfo' (number expected, got table)", 1, true), problem)
local p, first, second = promise.new()
assert(p.state == 0)
assert(Citizen.CreateThreadNow(function() first = Citizen.Await(p) end))
assert(Citizen.CreateThreadNow(function() second = Citizen.Await(p) end))
assert(first == nil and second == nil)
local child = p:next(function(v) return v + 1 end)
assert(p:resolve(42) == p and p.state == 3 and p.value == 42)
assert(first == 42 and second == 42 and Citizen.Await(child) == 43)
assert(p:reject('late').value == 42)
local rejected = promise.new():reject('failure')
assert(rejected.state == 4 and not pcall(Citizen.Await, rejected))
assert(rejected:next(nil, function(e) return e end).value == 'failure')
assert(not Citizen.CreateThreadNow(function() first = 0 end) and first == 0)
local intervals, ref = {}
assert(Citizen.CreateThreadNow(function(id)
    ref = id
    intervals[id] = 0
    Wait(0)
    error('cancelled interval ran')
end))
assert(intervals[ref] == 0)
ClearTimeout(ref)
fixture_verified = true
"#,
    )?;
    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["helper"])?;
    verify_resource_assertions(&runtime)
}

#[test]
fn compares_resource_text_loading_with_stock_records() -> Result<()> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let catalog = ResourceCatalog::discover(&fixtures)?;
    let runtime = start_scripts(&catalog, &["cfxlua_host_probe"])?;
    let resources = runtime.lifecycle.resources.borrow();
    let lua = resources[0].test_lua();
    let records = lua
        .globals()
        .raw_get::<Table>("CfxLuaHostProbeRecords")?
        .sequence_values::<String>()
        .collect::<mlua::Result<Vec<_>>>()?;
    let stock = include_str!("../../../tests/fixtures/cfxlua_host_probe/stock.records")
        .lines()
        .collect::<Vec<_>>();
    assert_eq!(records, stock);

    lua.load(
            r#"
assert(assert(load("return 5"))() == 5)
assert(assert(load("return 5", nil, "bt"))() == 5)
assert(assert(load("return marker", nil, "t", {marker = 9}))() == 9)
assert(assert(load("return _ENV", nil, "t", nil))() == nil)
local chunk, message = load("return )", "=bad source", "t")
assert(chunk == nil and message:find("bad source:1:", 1, true))
chunk, message = load(string.char(27) .. "Lua", nil, "bt")
assert(chunk == nil and message == "binary string: bad binary format (forbidden)")
chunk, message = load(string.char(27) .. "Lua", "=name")
assert(chunk == nil and message == "name: bad binary format (forbidden)")
chunk, message = load(string.char(27) .. "Lua", "=name", "t")
assert(chunk == nil and message:find("binary chunk", 1, true))
chunk, message = load("return true", nil, "b")
assert(chunk == nil and message:find("text chunk", 1, true))
chunk, message = load("return true", nil, "b\0t")
assert(chunk == nil and message:find("text chunk", 1, true))
local source = "--" .. string.rep("x", 64 * 1024 * 1024 - 2)
assert(load(source))
chunk, message = load(source .. "x")
assert(chunk == nil and message == "Lua source exceeds the byte limit")
local pieces = {"return ", "marker + ", 2, ""}
local chunk = assert(load(function() return table.remove(pieces, 1) end, "=chunks", "t", {marker=40}))
assert(chunk() == 42 and #pieces == 0)
local first = true
chunk, message = load(function()
    if first then first = false return source end
    return "x"
end)
assert(chunk == nil and message == "Lua source exceeds the byte limit")
chunk, message = load(function() error("reader stopped", 0) end)
assert(chunk == nil and message == "reader stopped")
chunk, message = load(function() return string.char(27) .. "Lua" end)
assert(chunk == nil and message:find("binary chunk", 1, true))
local result = table.pack(pcall(function(...) return ... end, nil, 7, nil))
assert(result.n == 4 and result[1] and result[2] == nil and result[3] == 7 and result[4] == nil)
local marker = {}
local ok, err = pcall(error, marker, 0)
assert(not ok and err == marker and debug.traceback(marker) == marker)
assert(debug.sethook == nil and debug.getlocal == nil)
assert(debug.traceback("hello", 1):find("hello\nstack traceback:", 1, true))
local function runaway() return 1 + runaway() end
local overflow_start = os.clock()
local overflowed, overflow_trace = xpcall(runaway, debug.traceback)
assert(not overflowed and overflow_trace:find('stack overflow', 1, true), overflow_trace)
assert(select(2, overflow_trace:gsub('\n', '')) < 30 and overflow_trace:find('skipping %d+ levels'))
assert(os.clock() - overflow_start < 20)
"#,
        )
        .exec()?;
    Ok(())
}

#[test]
fn runs_table_finalizers_only_from_scripts() -> Result<()> {
    let lua = new_vm()?;
    lua.load("assert(setmetatable({}, {__index = { value = 42 }}).value == 42)")
        .exec()?;

    lua.load(
        r#"
        local value, runs, status = {}, 0
        setmetatable(value, {__gc = function(self)
            runs, status = runs + 1, self == nil
        end})
        value = nil
        collectgarbage()
        assert(runs == 1 and status == false)
        setmetatable({}, {__gc = function() error("ignored") end})
        collectgarbage()
        collected = 0
        for _ = 1, 10 do setmetatable({}, {__gc = function() collected = collected + 1 end}) end
        "#,
    )
    .exec()?;
    lua.gc_collect()?;
    assert_eq!(lua.globals().get::<i64>("collected")?, 0);
    lua.load("collectgarbage() assert(collected == 10)")
        .exec()?;

    let lua = new_limited_vm()?;
    let error = lua
        .load("setmetatable({}, { __gc = function() end })")
        .exec()
        .expect_err("the restricted VM must reject table finalizers");
    assert!(
        error
            .to_string()
            .contains("Lua table finalizers are disabled")
    );
    Ok(())
}

#[test]
fn caught_errors_are_text() -> Result<()> {
    let lua = new_vm()?;
    lua.globals()
        .set("typed", lua.create_function(|_, _: i64| Ok(()))?)?;
    lua.load(
        "local ok, message = pcall(typed, {}); assert(not ok and type(message) == 'string' and message:find('i64'))",
    )
    .exec()?;
    Ok(())
}

#[test]
fn manifest_code_cannot_continue_after_budget_exhaustion() -> Result<()> {
    for source in [
        "while true do pcall(function() while true do end end) end",
        "pcall(pcall, function() while true do end end)",
        "xpcall(function() while true do end end, function() handled = true end)",
        "xpcall(error, function() while true do end end, 'failure')",
        "load(function() while true do end end)",
        "pcall(function() while true do load(string.rep(' ', 65536)) end end)",
        "assert(load('while true do end'))()",
        "while true do end",
    ] {
        let lua = new_limited_vm()?;
        let error = lua.load(source).exec().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Lua instruction budget exceeded"),
            "{source}: {error}"
        );
        assert!(lua.globals().raw_get::<Value>("handled")?.is_nil());
    }
    Ok(())
}

#[test]
fn cfxlua_block_comments_in_resource_configs_and_text_loads() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("fuel");
    fs::create_dir(&directory)?;
    write_manifest(
        directory.join("fxmanifest.lua"),
        "server_scripts {'config.lua', 'test.lua'}",
    )?;
    fs::write(
        directory.join("config.lua"),
        "return {enabled=true,\n /*\n * 0 / 1 / 2\n **/\n mode=2}",
    )?;
    fs::write(
        directory.join("test.lua"),
        r#"
local config = assert(load(LoadResourceFile('fuel', 'config.lua'), '@fuel/config.lua', 't', {}))()
assert(config.enabled and config.mode == 2)
local value = 12/**//3
value /= 2
assert(value == 2 and 10//3 == 3)
assert("/* test */" == [[/* test */]])
assert(assert(load("return 1 /* hi */ + 2"))() == 3)
assert(assert(load("/*a\r\nb\n*/\nreturn 8"))() == 8)
assert(not pcall(assert(load("return 1 // hello\n", "=fuel", "t", {}))))
assert(assert(load("return 1 /* nested /* */ + 2"))() == 3)
assert(assert(load("return 1 /*\0**/ + 4"))() == 5)
local fn, message = load("\nreturn 1 /*a\r\nb", "=fuel")
assert(not fn and message:find("unfinished long comment (starting at line 2)", 1, true), message)
local bad, line = load("/*a\r\nb\n*/\nreturn )", "=fuel")
assert(not bad and line:find("fuel:2:", 1, true), line)
fixture_verified = true
"#,
    )?;
    let catalog = ResourceCatalog::discover(root.path())?;
    verify_resource_assertions(&start_scripts(&catalog, &["fuel"])?)
}

#[test]
fn cfxlua_syntax_in_server_files_and_loaded_chunks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("syntax");
    fs::create_dir(&directory)?;
    write_manifest(directory.join("fxmanifest.lua"), "server_script 'test.lua'")?;
    fs::write(
        directory.join("test.lua"),
        r#"
assert(`ADDER` == -1216765807 and `adder` == GetHashKey("adder"))
assert(`` == 0 and `a\0b` ~= `a`)
assert(type `adder` == "number" and "`a`" == [[`a`]])
local calls, t = 0, { count = 3, [1] = 4 }
local function key()
    calls += 1
    return "count"
end
local function receiver()
    calls += 1
    return t
end
receiver()[key()] *= 1 + 2
assert(t.count == 9 and calls == 2)
receiver()[1] -= 2
receiver().count /= 3
assert(t.count == 3 and t[1] == 2 and calls == 4)
local missing, disabled = nil, false
missing?[key()].value += receiver()
disabled?:method(key())
assert(missing?.field.sub == nil and disabled?.field == false and calls == 4)
assert(receiver()?[key()] == 3 and calls == 6)
assert(t?.missing?.field == nil)
assert(not pcall(function() return t?.missing.field end))
local chunk = assert(load([[
    local flags = 3
    flags <<= 2
    flags |= 1
    flags >>= 1
    flags &= 5
    flags ^= 3
    return (...)?.count, flags, `ADDER`
]], "=syntax", "t", {}))
local count, flags, hash = chunk(t)
assert(count == 3 and flags == 7 and hash == -1216765807)
assert(not load("local x <const> = 1 x += 2"))
assert(not load("return x?"))
assert(not load("return `unterminated"))
fixture_verified = true
"#,
    )?;
    let catalog = ResourceCatalog::discover(root.path())?;
    verify_resource_assertions(&start_scripts(&catalog, &["syntax"])?)
}

#[test]
fn oal_resources_get_stock_native_result_types() -> Result<()> {
    let root = tempfile::tempdir()?;
    let named = "native 00000000ff1290d4: Argument at index 0 was null.";
    let failed = "Native invocation failed.";
    for (name, manifest, truthy, results, missing) in [
        ("plain", "", "1", 1, named),
        ("oal", "use_experimental_fxv2_oal 'no'", "true", 0, failed),
        ("other", "use_fxv2_oal 'yes'", "1", 1, named),
    ] {
        let resource = root.path().join(name);
        fs::create_dir(&resource)?;
        write_manifest(
            resource.join("fxmanifest.lua"),
            &format!("server_script 'test.lua'\n{manifest}"),
        )?;
        fs::write(
            resource.join("test.lua"),
            format!(
                r#"
assert(_VERSION == "LuaGLM 5.4")
assert(IsDuplicityVersion() == {truthy})
assert(DoesEntityExist(0) == false)
assert(Citizen.InvokeNative(0xcf24c52e, Citizen.ReturnResultAnyway()) == 1)
assert(select('#', SetConvar("probe", "value")) == {results})
assert(GetConvar("probe", "") == "value")
assert(select('#', RegisterCommand("probe_{name}", function() end, false)) == 1)
local shape = CreateColshapeSphere(1.0, 2.0, 3.0, 4.0)
local found, x, y, z, radius = GetColshapeSphereData(shape)
assert(found == {truthy} and x == 1.0 and y == 2.0 and z == 3.0 and radius == 4.0)
assert(rawget(_G, "GetPlayerPing") == nil and type(GetPlayerPing) == "function")
assert(rawget(_G, "GetPlayerPing") == GetPlayerPing and undefined_native == nil)
assert(rawget(_G, "GetCurrentResourceName") ~= nil)
local accepted, problem = pcall(GetPlayerPing)
assert(not accepted and tostring(problem) == "{missing}", tostring(problem))
assert(pcall(PerformHttpRequest, "http://127.0.0.1:1/", function() end))
assert(pcall(AddStateBagChangeHandler, "probe", nil, function() end))
assert(pcall(AddConvarChangeListener, "probe", function() end))
AddEventHandler("probe_{name}", function() CancelEvent() end)
TriggerEvent("probe_{name}")
assert(WasEventCanceled() == {truthy})
fixture_verified = true
"#
            ),
        )?;
    }
    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["plain", "oal", "other"])?;
    assert_eq!(runtime.lifecycle.resources.borrow().len(), 3);
    verify_resource_assertions(&runtime)
}

#[test]
fn every_function_reported_as_native_is_native() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (name, manifest) in [
        ("normal", ""),
        ("direct", "use_experimental_fxv2_oal 'yes'\n"),
    ] {
        let resource = root.path().join(name);
        fs::create_dir(&resource)?;
        write_manifest(
            resource.join("fxmanifest.lua"),
            &format!("{manifest}server_script 'probe.lua'"),
        )?;
        fs::write(
            resource.join("probe.lua"),
            include_str!("../../../tests/fixtures/lua_runtime/native_functions.lua"),
        )?;
    }
    let catalog = ResourceCatalog::discover(root.path())?;
    let runtime = start_scripts(&catalog, &["normal", "direct"])?;
    let names: Vec<_> = crate::scripting::natives::native_signatures()
        .map(|(_, name, ..)| name)
        .collect();
    for resource in runtime.lifecycle.resources.borrow().iter() {
        let check: Function = resource.test_lua().globals().get("disguised")?;
        assert_eq!(check.call::<Vec<String>>(names.clone())?, [""; 0]);
    }
    Ok(())
}

#[test]
fn direct_natives_convert_arguments_by_their_declared_type() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("direct");
    fs::create_dir(&resource)?;
    write_manifest(
        resource.join("fxmanifest.lua"),
        "use_experimental_fxv2_oal 'yes'\nserver_script 'probe.lua'",
    )?;
    fs::write(
        resource.join("probe.lua"),
        r#"
function check()
    local function fails(fn, ...)
        local ok, message = pcall(fn, ...)
        return not ok and message == 'Native invocation failed.'
    end
    for _, value in ipairs({{}, true, print, 0}) do
        assert(fails(GetConvar, value, 'x') and fails(GetHashKey, value))
    end
    assert(fails(GetHashKey) and GetHashKey(1.5) == 210746778 and GetHashKey('77') == -714838870)
    assert(GetConvarInt('missing', 'text') == 1 and GetConvarInt('missing', {}) == 1 and GetConvarInt('missing', 2.9) == 2)
    assert(GetConvarFloat('missing', 'text') == 0.0 and GetConvarFloat('missing', 1) == 1.0)
    assert(GetConvarBool('missing', 0) == false and GetConvarBool('missing', 0.0) == true)
    assert(GetEntityHealth() == 0 and GetEntityHealth(false) == 0)
    assert(fails(GetEntityHealth, {}) and fails(GetEntityHealth, 'a') and fails(GetEntityHealth, 77))
    assert(GetConvar('missing', vector3(1, 2, 3)) == 'vec3(1.000000, 2.000000, 3.000000)')
    assert(select('#', SetConvar('probe', 1)) == 0 and GetConvar('probe', '') == '1')
    assert(select('#', SetCanSeePlayer(1, true)) == 0 and fails(SetCanSeePlayer, nil, true))
    for _, duration in ipairs({0, 60000}) do
        local started = SetPlayerDecoy(1, duration, 1.0, 2.0, 3.0)
        assert(not started or started == 0)
    end
    assert(fails(SetPlayerDecoy, nil, 60000))
    assert(not fails(SetPlayerDecoy, 1, 60000, 1.0, 2.0, 3.0, false, false, function() end))
end
"#,
    )?;
    let runtime = start_scripts(&ResourceCatalog::discover(root.path())?, &["direct"])?;
    let resources = runtime.lifecycle.resources.borrow();
    let check: Function = resources[0].test_lua().globals().get("check")?;
    check.call::<()>(())?;
    Ok(())
}

#[test]
fn debug_info_has_every_field_and_option_of_the_original() -> Result<()> {
    let root = tempfile::tempdir()?;
    let resource = root.path().join("info");
    fs::create_dir(&resource)?;
    write_manifest(resource.join("fxmanifest.lua"), "server_script 'probe.lua'")?;
    fs::write(
        resource.join("probe.lua"),
        r#"
local function sample(a, ...)
    return a
end
local function keys(info)
    local list = {}
    for key in pairs(info) do list[#list + 1] = key end
    table.sort(list)
    return table.concat(list, ' ')
end
local shared = 'currentline ftransfer func istailcall isvararg lastlinedefined linedefined '
function check()
    assert(keys(debug.getinfo(sample)) == shared .. 'namewhat nparams ntransfer nups short_src source what')
    assert(keys(debug.getinfo(print)) == shared .. 'namewhat nparams ntransfer nups short_src source what')
    assert(keys(debug.getinfo(1)):find('ftransfer', 1, true))
    assert(debug.getinfo(sample, 'r').ftransfer == 0 and debug.getinfo(print, 'L').activelines == nil)
    local lines = debug.getinfo(sample, 'L').activelines
    assert(lines[3] and lines[4] and not lines[2])
    assert(select(2, pcall(debug.getinfo, sample, 'x')) == "bad argument #2 to 'debug.getinfo' (invalid option)")
    assert(select(2, pcall(debug.getinfo, sample, '>S')) == "bad argument #2 to 'debug.getinfo' (invalid option '>')")
    assert(debug.getinfo(coroutine.create(print), 5, 'L') == nil)
end
"#,
    )?;
    let runtime = start_scripts(&ResourceCatalog::discover(root.path())?, &["info"])?;
    let resources = runtime.lifecycle.resources.borrow();
    let check: Function = resources[0].test_lua().globals().get("check")?;
    check.call::<()>(())?;
    Ok(())
}
