MsgpackPackProbeRecords = {}

local function record(case, outcome)
    local line = ('[msgpack-pack] %s %s'):format(case, outcome)
    MsgpackPackProbeRecords[#MsgpackPackProbeRecords + 1] = line
    print(line)
end

local function hex(bytes)
    return (bytes:gsub('.', function(byte)
        return ('%02x'):format(byte:byte())
    end))
end

local function bytes(case, ...)
    local result = table.pack(msgpack.pack(...))
    record(case, ('%d %s %s'):format(result.n, type(result[1]), hex(result[1])))
end

local function failure(case, expected, ...)
    local ok, err = pcall(msgpack.pack, ...)
    record(case, tostring(not ok and tostring(err):find(expected, 1, true) ~= nil))
end

failure('missing', 'MessagePack pack needs input')
bytes('nil', nil)
bytes('booleans', false, true)
bytes('multiple', 1, nil, 'foo', nil, false)
bytes('unsigned-integers', 127, 128, 255, 256, 65535, 65536, 0xffffffff, 0x100000000, math.maxinteger)
bytes('signed-integers', -32, -33, -128, -129, -32768, -32769, -2147483648, -2147483649, math.mininteger)
bytes('floats', 0.0, -0.0, 1.0, 1.5, 1.234567890123, math.huge, -math.huge)
bytes('binary-string', 'a\0\255z', '')
bytes('strings-at-boundaries', ('a'):rep(31), ('b'):rep(32))
local long = msgpack.pack(('x'):rep(65536))
record('long-string', ('%d %s %s'):format(#long, hex(long:sub(1, 5)), long:sub(-1)))
bytes('empty-table', {})
bytes('array', { 3, 5, 8 })
bytes('map', { x = 7 })
bytes('sparse-table', { [3] = 4 })
bytes('zero-key', { [0] = 9 })
bytes('nested', { { false }, { name = 'abc' } })
bytes('table-pack-marker', table.pack(nil, nil))
bytes('array-with-metatable', setmetatable({ 3 }, {
    __pairs = function() error('unexpected __pairs call') end,
    __index = function() error('unexpected __index call') end,
    __len = function() error('unexpected __len call') end,
    __call = function() error('unexpected __call call') end,
}))
bytes('vectors', vector2(1, -2), vector3(1, -2, 3), vector4(1, -2, 3, -4), quat(4, 1, -2, 3))
local function_ref = msgpack.pack(function() end)
local marker, length, tag = function_ref:byte(1, 3)
record('function-reference', tostring(marker == 0xc7 and length == #function_ref - 3 and tag == 10))
failure('thread', "type <thread> cannot be msgpack'd", coroutine.create(function() end))
local cycle = {}
cycle[1] = cycle
bytes('cycle', cycle)
MsgpackPackProbeRecords[#MsgpackPackProbeRecords + 1] = '[msgpack-pack] complete'
print('[msgpack-pack] complete')
