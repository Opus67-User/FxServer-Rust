# Server resource MessagePack

[Lua records](resource-host-comparison.md#embedded-lua) from the Windows 38781 runs on December 13, 2026.

The binding follows the [server Lua scheduler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua),
its pinned [lua-cmsgpack API](https://github.com/citizenfx/lua-cmsgpack/blob/f46b4a3a7f5fb9d9a05f994ae717a5bb9a3f7122/src/lua_cmsgpack.c),
[encoder](https://github.com/citizenfx/lua-cmsgpack/blob/f46b4a3a7f5fb9d9a05f994ae717a5bb9a3f7122/src/lua_cmsgpack.h)
and [msgpack-c cursor](https://github.com/msgpack/msgpack-c/blob/551308ae1068be1d122ec20e319fc9ead7900747/src/unpack.c).
Each resource owns its options, null function and extension registry. The host
transfer and state codecs keep their own policies.

## Resource API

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

## Verification and limits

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
