use super::*;
use crate::scripting::messagepack;

fn run(script: &str) -> Result<()> {
    let lua = Lua::new();
    register(&lua)?;
    lua.load(script).exec()
}

#[test]
fn iterates_concatenated_records_and_preserves_nil_arguments() -> Result<()> {
    run(r#"
        local m, b = msgpack, string.char
        assert(m.pack_args() == b(0x90))
        assert(m.pack_args(nil, 2, nil) == b(0x93, 0xc0, 2, 0xc0))
        local input = m.pack("a\0", nil, 3)
        local pos, text = m.next(input)
        assert(text == "a\0" and pos == 4)
        local values = table.pack(m.next(input, pos))
        assert(values.n == 2 and values[1] == 5 and values[2] == nil)
        local pos, n = m.next(input, 5)
        assert(pos == 0 and n == 3)
        local results = table.pack(m.next(input, 1, "2", 4))
        assert(results.n == 3 and results[1] == 0 and results[2] == "a\0" and results[3] == nil)
        assert(select('#', m.next(input, 1, 0)) == 4)
        assert(select('#', m.next("")) == 0)
        assert(m.next(input, 0) == 0)
        assert(m.next(input, 6) == -6)
        assert(m.next(b(0xcd,1)) == -2)
        assert(m.next(b(0x92,1)) == -3)
        assert(m.next(b(0x81,1)) == -3)
        assert(m.next(b(0xd5,1,1)) == -2)
        assert(m.next(b(1,0xa3,2), 1, 0) == -3)
        assert(not pcall(m.next, b(0xc1)))
        assert(not pcall(m.next, input, 7))
        assert(not pcall(m.next, input, 1, -1))
    "#)
}

#[test]
fn selects_wire_formats_and_restores_defaults() -> Result<()> {
    run(r#"
        local m, b = msgpack, string.char
        assert(m._VERSION == "luamsgpack-c 1.2.5" and not m.safe())
        for _, name in ipairs({"double","unsigned","string_compat","without_hole","full64bits","empty_table_as_array"}) do
            assert(m.getoption(name))
        end
        for _, name in ipairs({"integer","float","string_binary","with_hole","always_as_map","small_lua","long_double","sentinel","ignore_invalid"}) do
            assert(not m.getoption(name))
        end
        m.setoption("full64bits", false)
        assert(m.getoption("full64bits"))
        assert(not pcall(m.setoption, "float", 1))
        assert(not pcall(m.getoption, "missing"))
        assert(not pcall(m.set_number, "integer"))
        m.set_number("float")
        assert(m.pack(1.0,1) == b(0xca)..string.pack(">f",1)..b(1))
        m.setoption("integer", true)
        assert(m.pack(2.0,1.5) == b(2,0))
        m.setoption("integer", false)
        assert(m.getoption("double"))
        m.set_integer("signed")
        assert(m.pack(128,32768,0x80000000) == b(0xd1,0,128,0xd2,0,0,128,0,0xd3)..string.pack(">I8",0x80000000))
        m.set_integer("unsigned")
        assert(m.pack(128) == b(0xcc,128))
        m.set_string("string_binary")
        assert(m.pack("\0x") == b(0xc4,2,0,120))
        m.setoption("string_binary", false)
        assert(m.pack(("x"):rep(32)):byte() == 0xd9)
        m.set_string("string_compat")
        assert(m.pack(("x"):rep(32)):byte() == 0xda)
    "#)
}

#[test]
fn handles_holes_sentinels_and_invalid_values() -> Result<()> {
    run(r#"
        local m, b = msgpack, string.char
        assert(m.null == m.sentinel and m.null() == m.null)
        assert(m.pack(m.null) == b(0xc0))
        assert(m.pack(table.pack(1,2)) == b(0x92,1,2))
        m.set_array("with_hole")
        assert(m.pack({[3]=2}) == b(0x93,0xc0,0xc0,2))
        assert(m.pack({[17]=1}):byte() == 0x81)
        assert(m.pack(table.pack(nil,nil)) == b(0x92,0xc0,0xc0))
        assert(not pcall(m.pack, {n=math.maxinteger}))
        m.set_array("always_as_map")
        assert(m.pack({1}) == b(0x81,1,1))
        m.set_array("without_hole")
        assert(m.pack({}) == b(0x80))
        m.setoption("empty_table_as_array", true)
        assert(m.pack({}) == b(0x90))
        m.setoption("sentinel", true)
        local array, map, n = m.unpack(b(0x91,0xc0,0x82,0xc0,1,2,0xc0,0xc0))
        assert(array[1] == m.null and map[m.null] == 1 and map[2] == nil and n == nil)
        local unsupported = m.new()
        assert(not pcall(m.pack, unsupported))
        m.setoption("ignore_invalid", true)
        assert(m.pack(unsupported) == b(0xc0))
    "#)
}

#[test]
fn manages_extension_registration_and_metatable_precedence() -> Result<()> {
    run(r#"
        local m, b = msgpack, string.char
        assert(m.gettype("function") == m.extend_get(10))
        local ext = {
            __ext = -4,
            __pack = function(v, id) assert(id == -4) return v.x end,
            __unpack = function(bytes, id) return {x=bytes, id=id} end
        }
        assert(m.extend(ext) == ext and m.extend_get(-4) == ext)
        local value = setmetatable({x="\0x"}, {__ext=-4})
        local data = m.pack(value)
        assert(data == b(0xd5,252,0,120))
        local decoded = m.unpack(data)
        assert(decoded.x == "\0x" and decoded.id == -4)
        assert(m.settype("table", -4) == -4 and m.gettype("table") == ext)
        assert(m.pack({x="\0x"}) == data)
        assert(m.pack(setmetatable({}, {__pack=function(_, tag) assert(tag==0) return b(42),true end})) == b(42))
        assert(select('#', m.settype("table", nil)) == 0)
        assert(m.gettype("table") == nil)
        assert(m.settype("table", ext) == ext)
        m.extend_clear(-4)
        assert(m.gettype("table") == nil and m.unpack(data) == "\0x")
        assert(not pcall(m.pack, value))
        assert(not pcall(m.extend, {__ext=23}))
        assert(not pcall(m.extend_clear, 20))
        assert(not pcall(m.extend_get, 128))
        assert(not pcall(m.settype, "table", 70))
        assert(not pcall(m.extend, {__ext=12}))
        assert(not pcall(m.pack, setmetatable({}, {__pack=function() return "bad" end})))
    "#)
}

#[test]
fn buffers_chained_and_explicit_packers_with_snapshot_options() -> Result<()> {
    run(r#"
        local m, b = msgpack, string.char
        local p = m.new()
        assert(type(p) == "userdata" and #p == 0)
        m.set_string("string_binary")
        assert(p:t():f():null():string("x") == p)
        assert(m.packers.fix_int16(p,1) == p)
        assert(select('#', p(2,3)) == 0)
        local result = p .. "Z"
        assert(result == nil)
        local expected = b(0xc3,0xc2,0xc0,0xa1,120,0xd1,0,1,2,3,90)
        assert(tostring(p) == expected and #p == #expected)
        assert(not pcall(p.array,p,1))
        assert(not pcall(p.any,p,("x"):rep(64*1024*1024)))
        assert(tostring(p) == expected)
        local other = m.new()
        other:string("x"):int8(255):signed_int16(128):fix_uint32(0):array({1}):map({1})
        assert(tostring(other) == b(0xc4,1,120,255,0xd1,0,128,0xce,0,0,0,0,0x91,1,0x81,1,1))
        local closed
        do
            local item <close> = m.new()
            closed = item
        end
        assert(not pcall(function() return #closed end))
    "#)
}

#[test]
fn options_stay_inside_the_resource_codec_and_vm() -> Result<()> {
    let lua = Lua::new();
    register(&lua)?;
    lua.load("msgpack.set_array('always_as_map'); msgpack.set_string('string_binary')")
        .exec()?;
    let table = lua.create_table_from([(1, "a")])?;
    assert_eq!(
        messagepack::pack(mlua::MultiValue::from_iter([mlua::Value::Table(table)]))?,
        [0x91, 0x91, 0xa1, 97]
    );
    run("assert(msgpack.getoption('string_compat') and msgpack.getoption('without_hole'))")
}

#[test]
fn stops_recursive_extension_callbacks_and_recovers() -> Result<()> {
    run(r#"
        local m = msgpack
        local wire = string.char(0xd4, 7, 42)
        local ext = m.extend({
            __ext = 7,
            __pack = function(v) return m.pack(v) end,
            __unpack = function() return m.unpack(wire) end
        })
        local v = setmetatable({}, ext)
        assert(not pcall(m.pack, v))
        assert(not pcall(m.unpack, wire))
        ext.__pack = function() return "*" end
        ext.__unpack = function(bytes) return bytes end
        assert(m.pack(v) == wire and m.unpack(wire) == "*")
    "#)
}

#[test]
fn direct_and_general_paths_give_the_same_bytes_and_values() -> Result<()> {
    run(r#"
        local m = msgpack
        local seed = 7
        local function random(n) seed = (seed * 1103515245 + 12345) % 2147483648 return seed % n end
        local edges = {0, 1, 127, 128, 255, 256, 65535, 65536, 4294967295, 4294967296, math.maxinteger,
            -1, -32, -33, -128, -129, -32768, -32769, -2147483648, -2147483649, math.mininteger,
            0.0, -0.0, 1.5, 1e300, 1/0, -1/0, true, false, '', 'a\0b', ('x'):rep(31), ('x'):rep(32),
            ('x'):rep(255), ('x'):rep(256), ('x'):rep(65535), ('x'):rep(65536)}
        local function value(depth)
            local kind = random(depth > 2 and 4 or 8)
            if kind < 4 then return edges[random(#edges) + 1] end
            local t = {}
            for i = 1, random(18) do
                if kind == 4 then t[i] = value(depth + 1)
                elseif kind == 5 then t['k' .. random(30)] = value(depth + 1)
                elseif kind == 6 then t[random(12) + 1] = value(depth + 1)
                else t[random(2) == 0 and i or edges[random(17) + 1]] = value(depth + 1) end
            end
            if random(6) == 0 then t.n = random(9) end
            return t
        end
        local function same(a, b)
            if type(a) ~= type(b) or math.type(a) ~= math.type(b) then return false end
            if type(a) ~= 'table' then return a == b end
            for k, v in next, a do if not same(v, b[k]) then return false end end
            for k in next, b do if a[k] == nil then return false end end
            return #a == #b
        end
        local function general(fn, ...)
            m.setoption('ignore_invalid', true)
            local result = table.pack(pcall(fn, ...))
            m.setoption('ignore_invalid', false)
            assert(result[1], result[2])
            return table.unpack(result, 2, result.n)
        end
        local function line(message) return tostring(message):match('^[^\n]*') end
        local deep = {} for _ = 1, 20 do deep = {deep, 1} end
        for round = 1, 400 do
            local v = round == 1 and deep or value(0)
            local bytes = m.pack(v)
            assert(bytes == general(m.pack, v), round)
            assert(m.pack_args(v, nil, 3, nil) == general(m.pack_args, v, nil, 3, nil), round)
            assert(same(m.unpack(bytes), general(m.unpack, bytes)), round)
            local cut = bytes:sub(1, random(#bytes) + 1)
            local ok, first = pcall(m.unpack, cut)
            m.setoption('ignore_invalid', true)
            local expected, second = pcall(m.unpack, cut)
            m.setoption('ignore_invalid', false)
            assert(ok == expected and (ok and same(first, second) or line(first) == line(second)), round)
        end
        assert(m.pack_args() == '\x90' and not pcall(m.pack))
        assert(m.unpack('\x01\x02') == 1 and select('#', m.unpack('')) == 0)
    "#)
}

#[test]
fn nested_vectors_functions_and_extensions_match_the_general_path() -> Result<()> {
    let lua = Lua::new();
    register(&lua)?;
    crate::scripting::natives::vectors::register(&lua)?;
    lua.load(
        r#"
        local m = msgpack
        local function general(fn, ...)
            m.setoption('ignore_invalid', true)
            local result = table.pack(pcall(fn, ...))
            m.setoption('ignore_invalid', false)
            assert(result[1], result[2])
            return table.unpack(result, 2, result.n)
        end
        local function line(message) return tostring(message):match('^[^\n]*') end
        local codec = {__ext = 5, __unpack = function(bytes) return {wrapped = bytes} end}
        codec.__pack = function(v) return v.wrapped or m.pack(v.x) end
        m.extend(codec)
        m.settype('function', m.extend({
            __ext = 10,
            __pack = function(_, tag) return 'ref' .. #m.pack({tag, vector2(1, 2)}) end,
            __unpack = function(bytes) return setmetatable({__cfx_functionReference = bytes}, m.extend_get(10)) end
        }))
        local nested = {
            vector3(1, 2, 3), vector2(-0.0, 4), {vector4(1, 2, 3, 4), quat(1, 2, 3, 4)}, print,
            setmetatable({x = 1}, codec), setmetatable({x = {vector3(1, 2, 0 / 0)}}, codec),
            setmetatable({a = print, b = {5}}, {__index = {}}), {__cfx_functionReference = 'x'}, m.null
        }
        for _ = 1, 18 do nested[#nested + 1] = {nested[#nested], setmetatable({{}}, {})} end
        for round = 1, #nested do
            local v = {name = 'value', at = nested[round], after = {round, nested[1]}}
            local bytes = m.pack(v)
            assert(bytes == general(m.pack, v), round)
            assert(m.pack_args(print, v) == general(m.pack_args, print, v), round)
            assert(m.pack(m.unpack(bytes)) == general(function() return m.pack(m.unpack(bytes)) end), round)
            assert(rawequal(m.unpack(bytes).after[2], nested[1]), round)
        end
        for _, bad in ipairs({setmetatable({}, {__ext = 99}), setmetatable({}, {__pack = print}),
            setmetatable({}, {__pack = function() error('inner') end})}) do
            local function try() return pcall(function() m.pack({1, {bad}}) end) end
            local ok, message = try()
            local expected, second = general(try)
            assert(not ok and not expected and line(message) == line(second), message)
            assert(m.pack({1, {2}}) == '\x92\x01\x91\x02')
        end
        local ok, message = pcall(m.pack, {{coroutine.create(print)}})
        assert(not ok and tostring(message):find("type <thread> cannot be msgpack'd", 1, true), message)
        for _, bytes in ipairs({'\xc7\x04\x15abcd', '\x91\xd6\x15ab', '\xd4', '\xc7', '\x92\xd4\x63a',
            '\x92\xd4\x63ab', '\xc7\x00\x63', '\xc9\xff\xff\xff\xff\x15'}) do
            local ok, value = pcall(m.unpack, bytes)
            local expected, second = general(pcall, m.unpack, bytes)
            assert(ok == expected and (ok or line(value) == line(second)), value)
        end
        assert(m.unpack('\xc7\x00\x63') == '' and m.unpack('\x92\xd4\x63ab')[1] == 'a')
    "#,
    )
    .exec()
}

#[test]
fn encoders_may_change_the_tables_around_them() -> Result<()> {
    run(r#"
        for round = 1, 50 do
            local root = {list = {}, map = {}}
            local hostile = setmetatable({}, {__pack = function()
                for i = 1, #root.list do root.list[i] = nil end
                for key in pairs(root.map) do root.map[key] = nil end
                root.list, root.map = nil, nil
                for i = 1, 200 do root['new' .. i] = {i} end
                collectgarbage()
                return msgpack.pack('changed'), true
            end})
            for i = 1, 40 do
                root.list[i] = i == round % 40 + 1 and hostile or {tostring(i) .. 'value'}
                root.map['key' .. i] = i == round % 7 + 1 and hostile or {tostring(i) .. 'value'}
            end
            assert(type(msgpack.pack(root)) == 'string')
            assert(msgpack.unpack(msgpack.pack({a = 1})).a == 1)
        end
    "#)
}

#[test]
fn a_packed_key_may_remove_its_own_value() -> Result<()> {
    run(r#"
        for round = 1, 200 do
            local root, kept = {}, {}
            local key = setmetatable({}, {__pack = function()
                for name in pairs(root) do root[name] = nil end
                collectgarbage()
                for i = 1, 200 do kept[i] = {'other' .. i, round} end
                return msgpack.pack('key'), true
            end})
            root[key] = {'value' .. round, round}
            assert(msgpack.unpack(msgpack.pack(root)).key[1] == 'value' .. round)
        end
    "#)
}
