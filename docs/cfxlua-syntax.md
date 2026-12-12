# CfxLua syntax in vendored Lua 5.4.9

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
