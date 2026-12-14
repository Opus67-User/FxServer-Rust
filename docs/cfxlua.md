# CfxLua

## CfxLua syntax in vendored Lua 5.4.9

The lexer and parser use the same compilation path for server files and
resource `load` chunks. They emit ordinary Lua constants, arithmetic,
tests and jumps. Source text stays unchanged, including line numbers,
quoted strings and comments. All users of this Lua build accept the syntax.

The reference for these choices was the CitizenFX Lua
[lexer](https://github.com/citizenfx/lua/blob/4b086dc082da96a8e21aaa38ef7c0f4a7697f2a4/llex.c),
[parser](https://github.com/citizenfx/lua/blob/4b086dc082da96a8e21aaa38ef7c0f4a7697f2a4/lparser.c)
and [hash function](https://github.com/citizenfx/lua/blob/4b086dc082da96a8e21aaa38ef7c0f4a7697f2a4/lglm.cpp).

- Backticks produce signed Jenkins hashes with ASCII case folding. Lua
  escapes are decoded first and embedded zero bytes count toward the hash.
- Compound assignment supports `+=`, `-=`, `*=`, `/=`, `<<=`, `>>=`, `&=`,
  `|=` and `^=` (XOR). An indexed target keeps its receiver and key registers
  reserved across the read and right-hand expression until the final store.
  Const targets still use Lua's ordinary read-only check.
- A question mark before a field, index, method or call tests its receiver.
  A false or nil receiver supplies that value and skips the remaining suffixes.
  In a statement the jump skips the whole operation, including assignment.

Run `cargo test --locked cfxlua_syntax` to exercise resource startup and
dynamic loading. A separate local compilation check on 2026-12-12 passed
455 of 455 Lua files in the es_extended, esx_lib, ox_inventory, ox_lib,
oxmysql, pma-voice, qb-core and qbx_core verification snapshot. Each file
was read as bytes, stripped of an optional UTF-8 BOM and compiled with
`mlua` text mode via `into_function()`. This check did not execute those
files. No stock 38781 comparison was performed for this syntax change.

## CfxLua server vectors

[Lua records](resource-host-comparison.md#embedded-lua) from the Windows 38781 runs on December 13, 2026.

The [probe](../src/scripting/natives/vectors/probe.lua) checks 63 conditions in the
[resource VM](../src/scripting/natives/vectors.rs) and a separate build of
the Lua fork pinned by [CitizenFX 8cbec36](https://github.com/citizenfx/fivem/tree/8cbec36a01aedf659430869cddaee6ac1c949d08/vendor).
Both runs passed on Windows x64. Starting a temporary resource with the
same probe also passed all 63 conditions on the Rust server. No new observations from a running FXServer
38781 are included here. Existing stock records are described in the
[vector operations comparison](native-compatibility.md#resource-vector-operations).

### Behavior covered

- The [constructors](../src/scripting/natives/vectors/constructors.rs) accept
  scalar, vector and raw array input. Fixed sizes repeat a single scalar.
  They truncate a larger vector or array to the available space, reject a
  partially fitting quaternion and reject extra arguments once full.
  The tests distinguish the Lua scalar types returned by vec, ivec and bvec
  from the single-primitive fast path of their fixed-size variants.
- Quaternion inputs cover identity, copy, scalar-first components, vector
  plus scalar, degrees plus axis, Euler radians and rotation between two
  directions, including opposite and zero vectors. Two rotation comparisons
  use a tolerance of 0.00001.
- The [iteration helpers](../src/scripting/natives/vectors/iteration.lua)
  distinguish dimension from magnitude. They check one-based next, pairs
  and each, quaternion component order, raw access, terminal nil count,
  and iterator metamethods. With GRIT_COMPAT_IPAIRS enabled, ipairs returns
  a generator for raw table traversal. Its first call on a vector fails
  with a table-type diagnostic.
- Concatenation converts vectors, numbers and strings to text, preserving
  binary strings. A boolean on the right appends a component when space
  remains. Custom operands exercise 13 binary metamethods, including a
  protected metatable, callable object and error object identity.

### Reproduction

The reference uses [Lua 4b086dc](https://github.com/citizenfx/lua/tree/4b086dc082da96a8e21aaa38ef7c0f4a7697f2a4)
and [GLM c1b4c6b](https://github.com/citizenfx/glm/tree/c1b4c6b60135d5c286052b4affaf5b330a057c8c).
From the Rust checkout in PowerShell, use an unused temporary directory
and a Visual Studio x64 toolchain.

    $ref = Join-Path $env:TEMP fx-vectors-lua
    git clone --no-checkout https://github.com/citizenfx/lua.git $ref
    git -C $ref checkout 4b086dc082da96a8e21aaa38ef7c0f4a7697f2a4
    git -C $ref submodule update --init --depth 1
    cmake -S $ref -B "$ref/build" -A x64
    cmake --build "$ref/build" --config Release -j 4
    & "$ref/build/Release/lua.exe" -e "print(dofile('src/scripting/natives/vectors/probe.lua'))"
    cargo test --locked matches_pinned_cfxlua_vector_probe
    cargo test --locked --test native_startup matches_cfx_vector_operations

The first command after the build prints 63. For a live comparison, copy
the probe into a server resource as its server script and replace the final
return with a print of the count. Start the resource on both servers.

### Additional constructor comparison

A separate sweep matched all 576 ordered results between the standalone
Lua build and the Rust server on Windows. The sweep compares rejection
or the Lua type and formatted result. It does not compare error text or
binary floating-point values. To reproduce it, save the following as a
server script and run it with each runtime. Compare the lines beginning
with [case] in order, excluding the final completion marker.

~~~lua
local cases = {
    "", "1", "true", "false", "'1'", "nil", "{}", "{1}", "{false}", "{-1.6}",
    "{1,2}", "{1,2,3}", "{1,2,3,4,5}", "vec2(1,2)", "vec3(1,2,3)",
    "vec4(1,2,3,4)", "quat(4,1,2,3)", "vec2(1,2),3", "1,vec2(2,3)",
    "vec2(1,2), vec2(3,4)", "1, 2, 3, 4", "1, 2, 3, 4, 5", "1, 2, 3, 4, nil",
    "false, {}, true", "1,0/0", "1,math.huge", "-1,2.4,-3.6,4.2", "-2147483648",
    "2147483648.0", "2147483647", "0.1,1.3,1e15,1e-20", "0,quat()",
    "1,2,3,quat()", "vec3(0,0,1),vec3(0,1,0)", "vec3(1.5,2.8,-1.7)",
    "12.7,vec3(1.5,2.8,-1.7)"
}
local functions = {
    "vec", "vec1", "vec2", "vec3", "vec4",
    "ivec", "ivec1", "ivec2", "ivec3", "ivec4",
    "bvec", "bvec1", "bvec2", "bvec3", "bvec4", "quat"
}
for _, fn in ipairs(functions) do
    for _, args in ipairs(cases) do
        local expr = fn .. "(" .. args .. ")"
        local f = assert(load("return " .. expr))
        local ok, res = pcall(f)
        local value = ok and (tostring(math.type(res) or type(res)) .. "/" .. tostring(res)) or "rejected"
        print("[case] " .. expr .. " = " .. value)
    end
end
print("[case] done")
~~~

### Limits

The standalone build uses the Lua project's CMake defaults. See the
[server build flags](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/vendor/lua.lua)
and the [Lua runtime](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp)
for differences in library setup. Matrix constructors and conversion from a
matrix into a quaternion require a matrix type. Vectors still use userdata,
so raw equality, use as table keys and VM diagnostics can differ. The
probe checks diagnostic fragments. Call-site names, variable annotations,
line numbers, stack traces and iterator function identity need further
comparison. The optional GLM library and its metatables are outside this run.

## Server resource MessagePack

[Lua records](resource-host-comparison.md#embedded-lua) from the Windows 38781 runs on December 13, 2026.

The binding follows the [server Lua scheduler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua),
its pinned [lua-cmsgpack API](https://github.com/citizenfx/lua-cmsgpack/blob/f46b4a3a7f5fb9d9a05f994ae717a5bb9a3f7122/src/lua_cmsgpack.c),
[encoder](https://github.com/citizenfx/lua-cmsgpack/blob/f46b4a3a7f5fb9d9a05f994ae717a5bb9a3f7122/src/lua_cmsgpack.h)
and [msgpack-c cursor](https://github.com/msgpack/msgpack-c/blob/551308ae1068be1d122ec20e319fc9ead7900747/src/unpack.c).
Each resource owns its options, null function and extension registry. The host
transfer and state codecs keep their own policies.

### Resource API

* `pack_args(...)` encodes one array with the exact argument count, including
  trailing nil values. `pack(...)` concatenates records.
* `next(bytes, start, limit, end_position)` defaults to one result. Its first
  return value is the next one-based byte position, zero at completion or
  a negative position followed by nil on incomplete data. Zero as a limit
  reads the entire selected range.
* `getoption` and `setoption` cover 15 options. The four compatibility setters
  select string, array, integer and floating-point representations. The
  scheduler starts with compatible strings, unsigned positive integers,
  double precision and dense arrays including empty tables.
* `null` and `sentinel` refer to the same callable. With the sentinel option
  enabled, nil array entries and nil map keys decode to this function.
  Top-level nil and nil map values retain normal Lua semantics.
* `extend`, `extend_get`, `extend_clear`, `gettype` and `settype` manage signed
  byte tags and type associations. A table metatable can provide `__ext` and
  `__pack`. The latter may return bytes and a truthy flag for raw encoding.
  Registered `__unpack` functions receive the binary payload and tag.
  Tags 10 and 11 use the server function-reference bridge. Tags 20–23 are
  reserved for vectors and quaternions.
* `new()` captures the current options. Its userdata supports chained methods,
  the `packers` functions, length, string conversion, appending raw bytes
  with concatenation, encoding by call, addition or left shift, and Lua
  5.4 closing. The retained buffer lives in the resource Lua heap.

### Verification and limits

Run `cargo test --locked msgpack` for the
[Lua entry point tests](../src/scripting/msgpack/tests.rs), decoder error
records, bounds and startup checks. Run
`cargo run --locked -- tests/resource-msgpack.toml` and compare the ordered
marker lines with the [encoder records](../tests/fixtures/msgpack_pack_probe/stock.records),
[decoder records](../tests/fixtures/msgpack_unpack_probe/stock.records) and
[decoder diagnostics](../tests/fixtures/msgpack_unpack_probe/stock-errors.records).
All 20 encoder observations, 26 decoder observations and 26 diagnostics
matched the stored Windows FXServer 38781 records. The two completion
markers are excluded from those counts.

Six Lua test blocks from the entry point tests also passed when each
was run as the only server script in a separate temporary resource.
A Rust startup smoke check called each of the 52 names in `msgpack.packers`
with a new packer and decoded `tostring(packer)`. The inputs were
`vector3(1, 2, 3)` for the vector method, `{1}` for the four table methods
and `1` for the other methods. Each returned the original packer and
decoded to the corresponding value, including the boolean, nil and
string conversions. A packed and unpacked Lua callback also returned
12 when called with 11 and a body of `return i + 1`.

The added API tests check Rust against source-derived expectations. The original test pass did not include a stock run for the auxiliary calls, options, extension callbacks
or packer methods. Exact argument errors, malformed nested input with
callback side effects, aliases and numeric edge cases still need live
comparison. The full scheduler metatables for function references,
entities and players remain separate work. This change adds no native
names or hash dispatch entries.

Rust keeps the 1 MiB payload limit, 4,096 decoded result limit and existing
depth checks. It caps nested extension callbacks at eight. A failed
packer append leaves the previous bytes intact. Calls that re-enter the
same packer during an append are rejected.
