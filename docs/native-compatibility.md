# FXServer native compatibility

The [server native inventory](server-native-inventory.csv) records the named
Lua native surface generated for **FXServer Windows build 38781**, upstream
revision `8cbec36a01aedf659430869cddaee6ac1c949d08`. This is the build used for
coverage counts and behavior comparisons.
[Official FXServer artifact](https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z)

## Coverage

| Artifact measure | Count |
| --- | ---: |
| Canonical wrappers with distinct server invocation hashes | 385 |
| Additional Lua aliases | 4 |
| Exported Lua names, including aliases | 389 |
| Canonical wrappers with direct OneSync RPC definitions | 78 |

The upstream build uses the server code-generation target to select server and
shared declarations and incorporate the OneSync RPC definitions. The inventory
compares the monolithic Lua wrapper definitions with both the lazy Lua wrapper
ZIP and the generated TypeScript declaration names from the same artifact. This
denominator covers generated named entry points. Runtime helpers and
undocumented hashes require their own evidence and coverage.
[Server build rules](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/Makefile) · [API set and RPC selection](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/codegen.lua) · [Lua wrapper generator](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/codegen_out_lua.lua)

Each CSV row identifies one canonical Lua wrapper. `server_hash` is the
invocation hash used by that wrapper. The `aliases` field uses `|` as a
separator. The RPC columns record the type and original client invocation
hash for the 78 direct records in `citizen/scripting/rpc_natives.json`. The
extractor resolves each record through its generated server hash and checks the
wrapper name. A blank RPC field means the wrapper has no direct RPC record.
[RPC definitions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/natives/rpc_spec_natives.lua)

## Port status

The Rust server has named Lua bindings for **376 of 385** canonical natives in
the Lua runtime. The same **376 of 385** server hashes are registered with
`Citizen.InvokeNative` and available to manifest `/native:` dependencies.
The other 9 are pending. These totals count registered entry points.
Behavioral comparisons are recorded separately below.

The startup test compares missing bindings with the [open native list](../TODO.md#missing-lua-natives)
and checks named registrations against hash support. All four inventory aliases resolve to the same Lua
function as their canonical name. Run
`cargo test --locked startup_native_bindings_match_the_canonical_checklist`.

`SetEntityIgnoreRequestControlFilter` is available by name and hash.
[Stock Lua and V2 control-request comparison](onesync-lua-gameplay.md#request-control-filtering-per-entity)

The remote synchronized scene getter and setter are available by name
and by hash. [Stock Lua and V2 event comparison](onesync-lua-gameplay.md#remote-synchronized-scene-permissions)

| Lua natives | Behavior covered locally |
| --- | --- |
| `GetCurrentResourceName`, `GetResourceState` | Owning resource, startup states, and manifest `provide` aliases. Stop and restart transitions are covered by the [lifecycle tests](../tests/resource_lifecycle.rs). |
| `IsDuplicityVersion`, `GetGameName`, `GetGameBuildNumber`, `GetHashKey` | Server identity, build and hash behavior, including Lua result types and conversion edge cases derived from the reference build. |
| `GetGameTimer` | Elapsed monotonic server time in integer milliseconds, shared across Lua resource VMs. |
| `GetInstanceId` | Opaque pseudorandom integer per Lua resource VM, using the Windows reference range of 0 through 32767. |
| `GetNumResources`, `GetResourceByFindIndex` | Resource enumeration in Windows registry order and a snapshot shared across Lua VMs. |
| `GetConvar`, `GetConvarInt`, `GetConvarBool`, `GetConvarFloat` | Reads from configured startup variables, live console updates, and Lua mutations. |
| `AddConvarChangeListener`, `RemoveConvarChangeListener` | Ordered synchronous notifications for Lua convar mutations, with pattern matching and explicit removal. |
| `RegisterCommand`, `ExecuteCommand`, `GetRegisteredCommands`, `GetResourceCommands`, `IsAceAllowed`, `IsPrincipalAceAllowed`, `IsPlayerAceAllowed` | Live command registration, execution, enumeration, and ACE checks for the console, resources, and admitted players. |
| `AddStateBagChangeHandler`, `RemoveStateBagChangeHandler`, `GetEntityFromStateBagName` | Filtered callbacks for server-written state, callback cleanup, and lookup of an entity's script handle by bag name. [Stock callback comparison](onesync-lua-gameplay.md#state-bag-change-handlers) |
| `GetEntitiesInRadius` | Read model-filtered OneSync handles in creation or distance order. [Entity radius comparison](onesync-server-entities.md#entity-radius-query) |
| `GetPedStealthMovement`, `IsPedStrafing`, `IsPedUsingActionMode`, `IsPedHandcuffed`, `IsPedRagdoll` | Queries over accepted OneSync ped movement and game-state nodes. [Ped movement and restraint state](onesync-lua-gameplay.md#ped-movement-and-restraint-state) |
| `GetCurrentPedWeapon`, `GetSelectedPedWeapon`, `IsFlashLightOn` | Current weapon hash and flashlight state from the accepted OneSync ped game-state node. [Ped equipment queries](onesync-lua-gameplay.md#ped-equipment-queries) |
| Player control and wanted-level setters | Five named and hash RPCs target an admitted player session. [Stock comparison](onesync-transform-rpc.md#player-control-and-wanted-level-setters) |
| Vehicle property setters | Ten named and hash RPC calls with typed payloads sent to the owning client. [Vehicle setters](onesync-transform-rpc.md#vehicle-setters) |
| Ped appearance setters | Eleven named and hash RPC calls for ped components, props, eyes, face, head blend, and overlays. [Ped appearance setters](onesync-transform-rpc.md#ped-appearance-setters) |
| Ped animation tasks | Two named and hash RPCs forward animation arguments to the entity owner. [Ped animation tasks](onesync-transform-rpc.md#ped-animation-tasks) |
| Ped inventory RPCs | Seven named and hash RPC calls for giving, removing, selecting, and setting ammunition for GTA V inventory items. [Ped inventory RPCs](onesync-transform-rpc.md#ped-inventory-rpcs) |
| Ped movement task RPCs | Four named and hash RPCs that send movement and hands-up tasks to the ped owner. [Ped movement tasks](onesync-transform-rpc.md#ped-movement-tasks) |
| Ped combat and flee task RPCs | Five named and hash RPCs that send combat and flee tasks to the ped owner. [Ped combat and flee tasks](onesync-transform-rpc.md#ped-combat-and-flee-tasks) |
| Train state queries | Ten named and hash reads of replicated train state, including linked carriage lookup. [Train state queries](onesync-server-entities.md#train-state-queries) |
| Helicopter condition queries | Thirteen named and hash reads of helicopter health, rotor damage scales, and condition flags. [Helicopter condition queries](onesync-lua-gameplay.md#helicopter-condition-queries) |
| Aircraft controls, landing gear, and thruster state | Eight named and hash reads of the helicopter controls and plane game-state and control nodes. [Stock aircraft comparison](onesync-lua-gameplay.md#aircraft-controls-and-landing-gear) |
| Boat condition queries | Three named and hash reads of boat anchoring and wreck state. [Boat comparison](onesync-server-entities.md#boat-condition-queries) |
| `HasVehicleBeenDamagedByBullets`, `IsVehicleWindowIntact` | Bullet damage and the window flags on an accepted OneSync vehicle. [Vehicle damage queries](onesync-lua-gameplay.md#vehicle-damage-queries) |
| `GetPedScriptTaskCommand`, `GetPedScriptTaskStage`, `GetPedSpecificTaskType` | Queries over accepted OneSync player and ped task nodes. [Ped script task queries](onesync-lua-gameplay.md#ped-script-task-queries) |
| Aircraft lock-on state and target | Two named and hash reads of the accepted plane game-state. [Stock lock-on comparison](onesync-lua-gameplay.md#aircraft-lock-on-queries) |
| Player wanted-state queries | Five named and hash reads of wanted levels, pursuit durations, center position, and evasion. [Stock comparison](onesync-lua-gameplay.md#player-wanted-state-queries) |
| `GetEntityAttachedTo` | Resolves the attachment target to a live script handle. [Entity attachment comparison](onesync-lua-gameplay.md#entity-attachment-query) |
| `GetPedRelationshipGroupHash` | Reads the signed relationship-group hash from the accepted ped AI node. [Ped relationship group comparison](onesync-lua-gameplay.md#ped-relationship-group-query) |
| `HasEntityBeenMarkedAsNoLongerNeeded` | Read the ambient population type and pending removal state. [Entity release comparison](onesync-server-entities.md#entity-release-state-query) |
| `DeleteTrain` | Removes the linked train from the OneSync registry. [Linked train deletion](onesync-server-entities.md#linked-train-deletion) |
| `GetAllObjects`, `GetAllPeds`, `GetAllVehicles`, `GetGamePool`, `GetNetTypeFromEntity`, `GetVehicleType` | Pool and type queries over the local OneSync registry. [Entity pool and type queries](onesync-lua-gameplay.md#entity-pool-and-type-queries) |
| `GetNumResourceMetadata`, `GetResourceMetadata` | Ordered, case-sensitive metadata queries, including plural manifest entries and the associated `_extra` JSON values. |
| `GetResourcePath`, `LoadResourceFile`, `SaveResourceFile` | Physical paths, binary reads and writes, and resource-scoped write permissions with explicit startup grants. |

The [native parity probe](../tests/fixtures/native_parity/) exercises named Lua
calls through real resource startup. The same probe can run on the pinned
stock build using the [reproduction steps](#reproduce-the-native-parity-probe).

A parity result should identify the upstream build and exercise input
conversion, return values and types, errors, side effects, and state
transitions where applicable. Native families that interact with clients,
entities, state bags, or OneSync RPC need coverage in those environments as
well as standalone tests. Hash-based invocation also needs separate coverage.
[Resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp) · [Console variable handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp) · [Metadata and file handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/MetadataScriptFunctions.cpp)

## Script host coverage

The 385-name inventory measures generated server Lua native entry points.
The runtime facilities below have their own compatibility status.

| Facility | Reference FXServer | FxServer-Rust |
| --- | --- | --- |
| Lua resource host | CfxLua with a scheduler and per-resource script environments. | Isolated Lua 5.4 VMs execute local shared and server scripts at startup with source, memory, and instruction limits. |
| CfxLua helpers | Scheduler functions such as `Citizen.Wait`, `CreateThread` and `SetTimeout`, event registration, exports, and the `Citizen.InvokeNative` bridge. | The VM runs Lua threads and timers and resumes yielding local handlers and exports. Callable and vector payloads transfer between resource VMs. See [network event tests](latent-resource-events.md) and [CfxLua coverage](cfxlua.md). |
| JavaScript host | Node.js server resource runtime. | [Node, CommonJS, cross-runtime events and state bags](node-runtime.md#stock-windows-38781-comparison) have scoped comparisons. |
| C# host | Mono server resource runtime. | [Classic managed host](mono-runtime.md) with limited coverage. |

[Lua scheduler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua) · [Lua native loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/natives_loader.lua) · [Node.js host](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-node/src/NodeScriptRuntime.cpp) · [C# host](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-mono-v2/src/MonoScriptRuntime.cpp)

### CfxLua host probe

The [host fixture](../tests/fixtures/cfxlua_host_probe/) now matches all
23 saved Windows FXServer 38781 records in a Rust resource VM. The original
run matched four. Coverage includes script order and resource identity,
vector arithmetic, JSON and MessagePack round trips, text compilation,
the absence of file loaders, and protected errors. The last five records
verify that `xpcall` returns the original error and that `debug.traceback`
includes a stack heading and the resource script name. This does not
compare full stack formatting or Lua source positions.

Run `cargo run --locked -- tests/cfxlua-host-probe.toml` locally. For the
stock comparison, put the same `cfxlua_host_probe` directory under
`resources` and run `ensure cfxlua_host_probe`. Capture the
`[cfxlua-host] value` records through the completion marker on both servers.
The fixture prints value types and hex-encodes strings to preserve binary
observations.
[Stock Lua library registration and bootstrap](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp)

#### Bounded resource text loading

The resource VM accepts source strings and reader functions with optional
chunk names, text mode and explicit environments. A reader can return
successive fragments until nil or an empty string. Reader failures return
nil and the error value. Binary chunks are rejected. The 1 MiB source cap
applies across fragments. Each fragment costs one instruction per 16 bytes
rounded up, with a minimum of one. Execution uses the same VM and budget.

`pcall` and `xpcall` preserve result counts and nil slots. The wrappers
check the remaining instruction budget after protected execution and
before entering a custom error handler. The loader also checks it after
calling readers and returning from the Lua parser. Native runtime errors
reach the handler as strings. Arbitrary Lua error objects retain their
identity. The debug table exposes `traceback` and limited `getinfo`. File loaders,
debug hooks, local variables and registry access remain unavailable.

Run `cargo test --locked compares_resource_text_loading_with_stock_records`
for the [23 reference observations](../tests/fixtures/cfxlua_host_probe/stock.records)
and local reader, mode, size and result checks. Run
`cargo test --locked protected_calls_cannot_resume_after_budget_exhaustion`
for nested calls, handlers, infinite readers and repeated compilation.
The [embedded Lua comparison](resource-host-comparison.md#embedded-lua)
matched all 116 library records including reader behavior and all 24
additional traceback records on Windows 38781.

### Resource vector operations

Three resource fixtures matched 414 ordered observations on Windows
FXServer 38781 and Rust. The 293 indexing cases cover numeric and named
components, aliases, swizzles and quaternion axis and angle. The 96
arithmetic cases cover component operations, scalar operand order,
integer and bitwise operations, quaternion products and rotations. The
25 math records cover `dot`, `cross`, `inv`, `norm`, `slerp` and
vector and quaternion formatting. The four-component normalization
fixture compares three decimal places. Only the x86-64 path was tested.

Run `cargo run --locked -- tests/cfx-vector-ops.toml` on Rust. On stock,
start the same three resources listed in that configuration. Compare the
ordered marker lines with each resource's `stock.records`. The startup
test separately matches 44 [invalid index reads and writes](../tests/fixtures/cfx_vector_index/stock-errors.records)
after the fixture removes source positions and variable annotations. Seven math argument
checks compare the diagnostic text within the VM error. Constructor
overloads, concatenation, iterator behavior and custom operand
metamethod dispatch still need independent comparison.

### Resource MessagePack

The resource VM registers `msgpack.pack` and `msgpack.unpack`. On Windows
FXServer 38781 the two resource fixtures matched Rust on 20 encoder and
26 decoder observations. Both the isolated test and the startup resource now
match all 26 [stock unpack errors](../tests/fixtures/msgpack_unpack_probe/stock-errors.records).

The default encoder concatenates the supplied values. A single array is
encoded as one value. The fixtures exercise integer width boundaries,
64-bit floats, binary Lua strings, table layout, nested tables and Cfx
vector and quaternion extensions. The function-reference case checks
the extension header and payload length. Reference identifiers depend
on the running resource.

The decoder accepts concatenated values, an optional starting position,
a result limit and an ending position. The fixture checks Lua result
counts, including nil values, numeric coercion, binary strings and
malformed records. Rust bounds payloads to 1 MiB and
limits resource unpacking to 4,096 results per call.

To reproduce the comparison, start the
[pack](../tests/fixtures/msgpack_pack_probe/) and
[unpack](../tests/fixtures/msgpack_unpack_probe/) resources on stock
Windows FXServer 38781. Run `cargo run --locked -- tests/resource-msgpack.toml`
on Rust. Compare each resource's ordered marker lines with its
`stock.records`. The unpack fixture also captures stock diagnostics in
`stock-errors.records`. Module configuration, user-defined extensions
and custom pack hooks remain open.

### Resource JSON conversion

The resource VM provides `json.encode`, `json.decode`, `json.null`,
`json.array`, `json.object`, `json.isarray`, and `json.isobject`. The
Windows FXServer 38781 comparison matched 28 records covering scalar
types, arrays, sparse-array holes, object markers, explicit decode
metatables, null substitution, byte strings, byte positions, numeric
input coercion, duplicate object keys, and selected malformed inputs.
With `sort_keys` enabled, stock omitted numeric keys in a mixed table.
Both encoders preserved the invalid UTF-8 byte in the tested Lua string.

Twelve further records cover per-call formatting, bringing the fixture
to 40 records. Rust gives `pretty` precedence over `indent`, including an explicit
false. The original stock capture showed the same result. Later stock
launches varied when both options were supplied with conflicting values. A truthy string for `indent`
selects the same four-space layout. Empty containers and scalar strings
keep their compact form. With pretty printing enabled, `single_line`
separates array elements with a comma and space while objects retain
their multiline layout. The fixture hex-encodes the resulting strings
to compare whitespace and escapes byte for byte.

Eight further records cover finite vector and quaternion values, for a
total of 48 observations. Vector objects use the component names in
`x`, `y`, `z`, `w` order up to their dimension. The stock quaternion
constructor takes the scalar first: `quat(1, 2, 3, 4)` encoded as
`{"x":2.0,"y":3.0,"z":4.0,"w":1.0}`, including with `sort_keys`.
The probe also checks a nested vector and formatted objects with
`pretty` and `single_line`.

#### Conflicting layout options

The [layout resource](../tests/fixtures/json_layout_probe/) encoded
`{1, 2}` on eight fresh Windows FXServer 38781 processes and eight fresh
Rust `1681144` processes. All used IPv4 loopback and alternated launch order
by pair. Each of the nine calls returned one string. All 56 paired
observations for the default, standalone, and agreeing options matched.
The default and false settings produced compact JSON. The standalone
true settings and the agreeing true pair produced four-space multiline JSON.

| Conflict | Stock, 7 launches | Stock, 1 launch | Rust, 8 launches |
| --- | --- | --- | --- |
| `pretty = true, indent = false` | Compact | Multiline | Multiline |
| `pretty = false, indent = true` | Multiline | Compact | Compact |

Rust retains its explicit `pretty` precedence. Callers needing a portable
layout can supply either option alone or give both the same value.
The [stock capture](../tests/fixtures/json_layout_probe/stock.records)
and [Rust capture](../tests/fixtures/json_layout_probe/rust.records)
retain each process's byte-exact results as hex, in launch-pair order.
The regression checks the stable stock cases and the explicit Rust rule.
Run `cargo test --locked --test native_startup matches_stable_stock_json_layout_and_keeps_rust_precedence`.
To reproduce the stock capture, ensure `json_layout_probe` in an isolated
stock process and capture the `JSON-LAYOUT|` markers. For Rust use
`cargo run --locked -- tests/cfxlua-json-layout.toml`.

#### Vector arrays

The Rust resource VM also supports the per-call `vectorarray` option.
Vectors and quaternions use an array of components in `x`, `y`, `z`, `w`
order, including when nested in a table. Fresh loopback runs on Windows
FXServer 38781 and Rust `32d9c09` matched all 11 records. Each call
returned one string and matched its bytes across both servers. The probe
covers vector dimensions two through four, quaternion component order,
finite and non-finite components, nesting, the default and disabled
object form, and multiline and single-line arrays. A numeric zero option
value selects the array form through Lua truthiness.

Copy the [shared resource](../tests/fixtures/vectorarray_probe/) into a
local stock server's resources and run `ensure vectorarray_probe`. Capture
the `VECTORARRAY|` lines through `complete` and compare them with
`cargo run --locked -- tests/cfxlua-vectorarray.toml`. The startup regression
`cargo test --locked --test native_startup matches_stock_json_vector_array_records`
uses the captured stock output. The tested module-wide options are
described below.
[Pinned option parser](https://github.com/citizenfx/lua-rapidjson/blob/60f4dd4e3f04c64e04d74b69c1ff41397fc01e53/src/lua_rapidjson.cpp#L640-L657) · [Pinned vector writer](https://github.com/citizenfx/lua-rapidjson/blob/60f4dd4e3f04c64e04d74b69c1ff41397fc01e53/src/lua_rapidjson.hpp#L888-L916)

Twelve key-order records bring the Windows build 38781 comparison to
60 matching resource records. Per-call `keyorder` applies to nested
objects. Requested keys use Lua indexing, including `__index`. Missing
keys are skipped, repeated keys produce repeated members, and numeric
keys retain their Lua string spelling. With a nonempty order, remaining
string keys follow, sorted when requested. An object's `__jsonorder`
metatable field takes precedence and can be a table or a function that
receives the object. Arrays retain their indexed order. Two separate
error checks compared the diagnostic text for a boolean order entry
and an invalid metatable order. The stock probe used `pcall`; the
Rust test caught those errors at the VM boundary.

Fifteen malformed container records matched on all five fresh launches
of Windows FXServer 38781. Each compares the three Lua results: nil,
the zero-based byte offset relative to the selected input slice, and the
diagnostic text. Cases cover missing colons, separators and closing
delimiters, mismatched closers, and missing keys or values at end of input.
The fixture includes nested objects and arrays, newlines, a multibyte
key, and a non-default starting position. For ambiguous end-of-input
errors the Rust decoder uses a non-JSON token to distinguish the expected
delimiter while reporting the offset from the original input.

Across the full 75-record fixture, two stock launches matched all records.
The other three matched 73, differing only on the two conflicting
`pretty` and `indent` settings. Three additional fixture records cover trailing commas in arrays and
objects, nested containers, a string containing comma and bracket bytes,
and the returned position when decoding from a non-default offset. The
Rust decoder replaces trailing separators outside strings with spaces on
retry, preserving byte positions.

Run `cargo run --locked -- tests/cfxlua-json-probe.toml` on Rust. Copy
`cfxlua_json_probe` into the stock server's resource directory and add
`ensure cfxlua_json_probe` to its configuration. Capture the
`[cfxlua-json]` records through `complete` on both hosts, ignoring console
prefixes. The automated test checks the same records through resource
startup. The historical host probe matched 7 of 23 observations on main
before this change and 11 of 23 after it.

The Rust implementation caps JSON input and encoded output at 1 MiB,
limits object conversion work, bounds nesting, and rejects table
finalizers on JSON metatables. Remaining differences include global
options and the full RapidJSON error
catalog. Unsorted object ordering depends on Lua table iteration.
[Lua probe](../tests/fixtures/cfxlua_json_probe/probe.lua) · [Stock records](../tests/fixtures/cfxlua_json_probe/stock.records)

### Nested non-finite JSON numbers

Two fresh Windows FXServer 38781 launches returned identical records for
the [shared Lua probe](../tests/fixtures/json_nonfinite_probe/). Before the
change Rust matched one of 16 observations. Two fresh corrected Rust
launches matched all 16. The successful cases compare the Lua float
type and numeric classification of `NaN`, signed NaN, `Infinity`,
`-Infinity`, and the short infinity spellings. They also cover nested
tables, offsets, NUL termination, duplicate keys, strings, null
substitution, and trailing commas. Six invalid inputs compare Lua return
counts, error text and byte positions.

The decoder preserves token byte positions in its temporary JSON buffer.
It restores non-finite values by the original offset of each parsed
number. The local regression also exercises the existing JSON input and
nesting limits. Run
`cargo test --locked --test native_startup matches_stock_nested_json_nonfinite_records`.
[Stock records](../tests/fixtures/json_nonfinite_probe/stock.records)

### Binary JSON strings and keys

Two fresh loopback launches of stock Windows FXServer 38781 produced
identical results for the [shared binary probe](../tests/fixtures/json_binary_probe/).
The prior Rust build matched five of 16 observations. Two fresh corrected
Rust launches matched all 16. Quoted values preserve invalid UTF-8 bytes
and standalone continuation bytes, and decoded object keys use the same
byte representation. The probe checks valid multibyte text, escaped NUL,
the input terminator, proper surrogate pairs, and the three bytes
returned for an isolated low surrogate. Invalid syntax cases compare the
Lua result count, byte offset, and exact error text.

The extended decode path uses a same-length temporary buffer and restores
binary strings and keys by source byte offset. The JSON input and nesting
limits also apply to this path. Run
`cargo test --locked --test native_startup matches_stock_json_binary_string_records`.
[Stock records](../tests/fixtures/json_binary_probe/stock.records)

### JSON module defaults

The [JSON options resource](../tests/fixtures/json_options_probe/) checks
`json.getoption` and `json.setoption` for `pretty` / `indent`, `sort_keys`,
`single_line`, `vectorarray`, and `null`. The layout options default to
false and `null` defaults to true. `pretty` and `indent` share one setting.
Setters return zero values. Explicit encode options override the default
for one call. With `null` disabled, a decode that omits its third argument
returns the `json.null` sentinel for JSON null. An explicit third argument
is used as supplied, including Lua `nil` and `false`.

Two fresh Windows FXServer 38781 launches produced identical results.
Two corrected Rust launches matched all 18 observations, including result
counts, values and byte-exact encoded output. Run
`cargo test --locked --test native_startup matches_stock_json_module_option_records`
against the captured Windows FXServer 38781 records. A separate local
test checks per-VM isolation and boolean setter validation. The other
module options remain pending.
[Stock records](../tests/fixtures/json_options_probe/stock.records)

### JSON decoder presets

The `decoder_preset` module option defaults to `"default"` and can be
set to `"extended"` or reset to `"default"`. Both modes accept trailing
commas and non-finite numeric tokens. Extended mode also accepts line
and block comments outside strings and uses full-precision conversion
for decimal and exponent forms.

Two fresh Windows FXServer 38781 runs produced identical results for
the [preset fixture](../tests/fixtures/json_preset_probe/). The 23 records
cover the option values, comment placement, offsets, error diagnostics,
trailing commas, infinity, and the binary float difference between modes
for `0.12345678901234567`. The output from two fresh corrected Rust
runs matched those records. The regression also checks that the JSON
input and nesting limits still apply in extended mode. Run
`cargo test --locked --test native_startup matches_stock_json_decoder_preset_records`.
[Stock records](../tests/fixtures/json_preset_probe/stock.records)

### JSON empty table shape

The `empty_table_as_array` module option defaults to true. An explicit
boolean in the options passed to `json.encode` overrides it for that call.
When enabled, plain and array-tagged empty tables encode as `[]`.
When disabled, both encode as `{}`, including empty arrays returned
by `json.decode`. Explicit objects encode as `{}` in either mode.
The same rules apply at the root and inside objects and arrays.
[Pinned table classification](https://raw.githubusercontent.com/citizenfx/lua-rapidjson/60f4dd4e3f04c64e04d74b69c1ff41397fc01e53/src/lua_rapidjson.cpp)

Two fresh Windows FXServer 38781 launches and two fresh corrected Rust
launches produced identical results for the
[empty table fixture](../tests/fixtures/json_empty_table_probe/).
The 20 observations check the default, both setter values, return counts,
per-call overrides in both directions, explicit shapes, and nonempty
controls. Run
`cargo test --locked --test native_startup matches_stock_json_empty_table_records`
to check the captured records. The VM test checks that one resource can
change its default without changing another resource's output and that
the setter rejects a numeric value while preserving the prior setting.
[Stock records](../tests/fixtures/json_empty_table_probe/stock.records)

### JSON sparse arrays

The `with_hole` module option defaults to true. A boolean in the
options passed to `json.encode` overrides it for one call. Contiguous
positive integer keys encode as an array in both modes. With holes
enabled, a sparse array uses `null` for missing elements. At a highest
index of 11 or above, it needs at least half that index, rounded down,
in populated elements to encode as an array. With holes disabled or
below the density threshold, it encodes as an object with stringified
keys. The test at index 11 distinguishes four from five populated
elements. [Pinned array classification](https://raw.githubusercontent.com/citizenfx/lua-rapidjson/60f4dd4e3f04c64e04d74b69c1ff41397fc01e53/src/lua_rapidjson.cpp#L143-L199)

The [sparse array fixture](../tests/fixtures/json_holes_probe/) covers
leading and interior holes, nested tables, array tags, both override
directions, and the density cutoff. It compares values by decoded key
when stock can vary the order of object members. Two fresh Windows
FXServer 38781 runs and two fresh corrected Rust runs matched all 29
observations.
Run `cargo test --locked --test native_startup matches_stock_json_sparse_array_records`
against those records. The VM test checks that one resource can disable
holes while another retains the default. The output-limit regression
checks the 1 MiB limit with a small array containing a long string.
[Stock records](../tests/fixtures/json_holes_probe/stock.records)

### JSON encoding of packed Lua tables

Windows FXServer 38781 encodes the tested `table.pack` results as objects.
The `n` member preserves the number of input arguments, including nil
arguments. Populated positions use stringified integer keys. Nil
positions are absent from the object. Empty input encodes as `{"n":0}`.
The tested `with_hole` and `empty_table_as_array` settings leave these
objects intact. Adding an array tag also leaves the object shape intact.
Small tables with a manually supplied `n` field follow the same object
rules without interpreting that field as an array length.

Two fresh Windows FXServer 38781 launches and two fresh Rust launches
matched all 27 observations from the
[packed table fixture](../tests/fixtures/json_pack_probe/). The existing
Rust encoder needed no change. The fixture checks decoded object fields
for the top-level cases so their member order does not affect the comparison.
Run `cargo test --locked --test native_startup matches_stock_json_packed_table_records`.
[Stock records](../tests/fixtures/json_pack_probe/stock.records)

## Bundled system resources

The Windows 38781 artifact ships four resources under
`citizen/system_resources`. A server launched with `+exec` scans the instance's
`resources` directory first and then its bundled system directory. The extended
stock parity run enumerated all four and reported startup for its two local
fixtures.
[Windows packaging](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/tools/ci/psm1/cfxPackServer.psm1#L17-L20) · [Registry scan](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp#L159-L171)

| Resource | Role | Stock startup |
| --- | --- | --- |
| `chat` | Baseline in-game NUI chat with client and server Lua scripts. | Starts on a resource request such as `ensure chat`. The scan selects bundled `chat` by default and selects local `chat` when `resources_useSystemChat` is false. [Chat manifest](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/chat/fxmanifest.lua) · [Scan filters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResourceList.cpp#L37-L100) |
| `monitor` | txAdmin 8.1.2, the web and in-game server management platform. | For normal launches without `+exec`, the launcher selects the dedicated monitor component, which sets `monitorMode` and starts the bundled resource directly. For the game-server launch, the presence of `txAdminServerMode` in the global console context triggers `start monitor` before the configured command list executes. [Pinned txAdmin artifact](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/manifest.json) · [Launcher](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/server/launcher/src/Server.cpp#L53-L63) · [Dedicated monitor](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorInstance.cpp#L199-L203) · [Monitor startup](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorInstance.cpp#L275-L291) · [Game-server startup](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp#L230-L255) |
| `yarn` | Registers a JavaScript build task that installs a resource's `package.json` dependencies when the installation marker is missing or stale. | Starts on a resource request or as a manifest dependency, including when `webpack` starts. [Yarn build task](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/yarn/yarn_builder.js) |
| `webpack` | Registers a JavaScript build task that builds assets identified by `webpack_config` metadata. | Starts on a resource request or as a manifest dependency. Its manifest declares `yarn`, which the dependency loader starts first. [Webpack build task](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/webpack/webpack_builder.js) · [Webpack manifest](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/system-resources/resources/webpack/fxmanifest.lua) · [Dependency loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp#L25-L88) |

The bundled `monitor/entrypoint.js` loads the txAdmin dashboard when
`monitorMode` is `true` and loads the game server's heap reporter when
`txAdminServerMode` is `true`. The startup trigger in the game-server source
checks for the entry's presence. The scan reserves `yarn` and `webpack` for the
system directory, and their registered build tasks can run when a resource
starts.
[Scan filters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResourceList.cpp#L83-L101) · [Resource build tasks](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceBuildTasks.cpp#L171-L199)

### FxServer-Rust distribution and lifecycle

Stock system resources are distributed by Cfx.re. FxServer-Rust ships its own
example and test resources. To use the stock resources, set
`system_resources_dir` in TOML to the extracted FXServer artifact's
`citizen/system_resources` directory. Relative paths resolve from the TOML
file. With the setting omitted, discovery uses the sibling
`citizen/system_resources` location. Both startup and `refresh` scan the
selected system directory after the local registry. Set
`resources_useSystemChat` to `false` at startup to select local chat.

Externally supplied `chat` uses normal Lua resource commands and can also be
listed in `start_resources`. The catalog exposes the other three stock names
for enumeration. A start request for a system resource with a declared
JavaScript server or shared script reports the missing runtime. Its state
returns to `stopped`, and its client package and start notifications are absent.
The runtime rejects those requests before starting dependencies, so a failed
`webpack` request cannot leave a placeholder `yarn` resource running.
[Rust discovery](../src/resources.rs) · [Rust lifecycle](../src/scripting/lifecycle.rs)

To reproduce the Windows check, extract the pinned artifact and configure
`system_resources_dir`, `local_game = true`, and `bind = "127.0.0.1:0"`.
Start a local Lua observer using this server script in a `cerulean` resource for
`gta5`.

```lua
RegisterCommand('probe_system', function()
    print('SYSTEM_STATE ' .. table.concat({
        GetResourceState('chat'), GetResourceState('monitor'),
        GetResourceState('webpack'), GetResourceState('yarn')
    }, ','))
end, false)
AddEventHandler('chatMessage', function(player, author, message)
    print(('SYSTEM_CHAT %d %s %s'):format(player, author, message))
end)
```

| Console sequence | Observed on Rust with the four 38781 system resources |
| --- | --- |
| `probe_system` | All four states were `stopped` at startup. |
| `ensure chat`, `probe_system`, `say first` | Chat reached `started` and dispatched one `chatMessage` from console with text `first`. |
| `refresh`, `restart chat`, `say second` | The catalog refreshed and the restarted resource dispatched one `chatMessage` with text `second`. |
| `stop chat`, `probe_system` | Chat returned to `stopped`. |
| `ensure monitor`, `ensure yarn`, `ensure webpack`, `probe_system` | Each command named the missing JavaScript runtime and the offending script. All four resources stayed stopped. |

The stock executable comparison reported earlier covers discovery. This
lifecycle check used the original 38781 assets on Rust. Fresh stock executable
lifecycle comparison, connected-client chat UI, txAdmin startup modes, and
JavaScript builds are unverified here.


## Startup CFG command processing

The CLI accepts `+exec` and `+set` with an optional leading TOML path.
Plain `+set` arguments are applied in argument order before processing
configuration files. A separate early pass visits queued files in
breadth-first order and supplies initial convars for resource discovery
and startup. The later pass executes each local `exec` inline and applies
convar writes and named `start` or `ensure` commands in order. Startup
resources share the resulting convar state.

The Windows FXServer 38781 comparison produced 96 matching observations
from six Lua resource starts. The fixture covers duplicate CLI and file
values, ordinary and early-only reads, nested configs with a quoted path,
empty quoted values, Unicode, escaped quotes, JSON tokens, semicolons,
comments, a file with no final newline, and duplicate `ensure`. Both
servers reported the invalid `set` argument count and the missing nested
file twice and continued through startup. The compared `/info.json`
values matched for two `sets` assignments and the absence of a `setr`
assignment from the public vars. [Startup phase implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp) · [CLI tokenizer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/OptionTokenizer.h) · [Console tokenizer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/console/Console.cpp)

Run `cargo test --locked --test native_startup replays_cfg_commands_in_stock_startup_order`
for the Rust CLI comparison against the captured stock rows. For a live
stock rerun, copy the four CFG files from the
[fixture directory](../tests/fixtures/startup_cfg/) into an isolated
working directory. Use `probe.lua` as a server script in each of
`cfg_first`, `cfg_child_before`, `cfg_child_after`, `cfg_after`,
`cfg_second`, and `cfg_cli_end`. Start stock with its loopback
endpoints, LAN mode and private license config. Append these arguments.

```text
+set cfg_cli first +set cfg_conflict "cli before" +exec server.cfg +sets cfg_cli_public "from argv" +set cfg_cli "last value" +set cfg_conflict "cli after" +exec second.cfg +ensure cfg_cli_end
```

Compare lines starting at the `CFGPROBE|` marker to the
[captured observations](../tests/fixtures/startup_cfg/expected.log).
The Rust loader caches local configs by command path, rejects circular includes
and bounds file sizes, include depth, and command count. Known credential
convars such as the stock license key are left out of the Rust script and
status state. Startup supports [`exec @resource/file.cfg`](txadmin.md#load-configuration-from-a-resource). The CFG probe does not test client replication of `setr`.

## Server configuration and administration

On Windows, FXServer 38781 and FxServer-Rust produced the same **29 ordered
records** for two TCP listeners, UDP discovery on two ports, command dispatch,
ACE mutations, resource cleanup, and a reasoned shutdown. The TCP probes
queried `/info.json`. Each UDP discovery request elicited replies from both
bound UDP ports. A LAN ENet client admitted through `initConnect` used the
second UDP endpoint and received `Server shutting down: fixture shutdown`.
[Ordered capture](server-administration-38781.log) · [Stock discovery and ENet](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServerNet.ENet.cpp)

In two separate occupied-port runs, both servers reported a TCP bind
failure and kept the other TCP listener available. Both reported an
occupied UDP endpoint without bringing the HTTP fixture into service.
Stock prints a libuv address-in-use diagnostic for TCP and a fatal
address diagnostic for UDP. Rust includes the protocol, socket address,
and system error in its diagnostics.

The command fixture used standard input in both processes. It recorded
source `0` for the console and resource calls and the admitted player's
network ID for player calls. The observations include a quoted argument,
raw command text, command owner and arity, denial and restoration through
console and resource inheritance, player grant and revocation, and
unregistration on resource stop. The peer captured command prints and
denials through `__cfx_internal:serverPrint`.
[Fixture resources](../tests/fixtures/server-administration/) · [Stock player command handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/packethandlers/ServerCommandPacketHandler.cpp)

To run the Rust integration scenarios, use
`cargo test --locked --test server_administration`. To repeat the stock
comparison, copy the same two resources to an isolated FXServer instance,
configure two loopback endpoints per protocol, and start `admin_owner`
and `admin_worker`. Use LAN mode with OneSync off and supply the
registration key through private temporary configuration. The ignored
`drives_admin_comparison_peer` test reads `FX_ADMIN_TCP`, `FX_ADMIN_UDP`,
and `FX_ADMIN_STEPS`. It publishes the network ID, sends the scripted
commands in the `initial`, `granted`, and `revoked` phases, and saves the
server's printed replies and final disconnect reason.
[Scenario and console sequence](../tests/server_administration.rs)

The comparison uses named Lua calls. Hash dispatch covers
`RegisterCommand`, `ExecuteCommand`, `IsAceAllowed`,
`IsPrincipalAceAllowed`, and `IsPlayerAceAllowed`. Command enumeration
returns Lua tables through its named bindings. External identity
providers, remote console, and the stock unknown-player-command fallback
event remain outside this coverage. Rust keeps replacement of a registered
command within its owning resource.

### Lua console output

The named Lua entry points and the canonical hashes for `GetConsoleBuffer`
(`0xE57429FA`) and `RegisterConsoleListener` (`0x281B5448`) are available.
The stock implementation retains the most recent 1,500 fragments.
[Pinned console buffer and listener handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerBufferReplay.cpp)

Seven records matched live Windows FXServer 38781: probe startup, a false
registration result for each binding, delivery through each listener with
channel `script:console_probe` and fragment `before`, and buffer results before
and after stopping the listener resource. The initial listener output
interleaves with the original print in the retained buffer. After stop,
the full tab-delimited line is contiguous and neither listener fires.

Stage the two resources from `tests/fixtures/console_output/` in each
server's resource directory. Start `console_probe` followed by
`console_watch`, then run these server console commands in order.

```text
console_fixture_emit before
stop console_watch
console_fixture_emit after
```

Compare the `CONSOLE-PROBE|` records after stripping stock console prefixes.
The Rust startup integration test checks the same records via piped server
commands. No game client is needed.

Stock collects the process-wide console stream. Rust records Lua `print`
fragments and administration diagnostics routed through the shared console.
Rust also limits retained data to 1 MiB and records nested output without
delivering it recursively to listeners.

## Client resource packages

The client configuration publishes archives for started resources, including
manifest files, client and shared scripts, and files selected by manifest globs.
A `server_only` entry keeps the resource out of the client configuration.
Files are snapshotted at resource start. A stopped resource disappears from
the configuration and a restart publishes the new archive and hash together.

Windows FXServer 38781 and Rust matched five ordered records for a resource with
binary data, nested manifest files, a client script and a shared script. The
captures compare the archive members, contents, and SHA-1 published by
`getConfiguration` before an edit, while the initial package was still live
after the edit, and after `refresh; restart`. Two resources with
`server_only` declarations were excluded, and stopping the public resource
removed it from the configuration. The stock capture reads the generated
archive from its local cache. The Rust capture reads the package through
its authenticated download route. Stock transmits a transformed payload,
so this comparison covers archive bytes and advertised hashes. Transmitted
bytes and the real client cache refresh sequence remain separate checks.
[Ordered package records](resource-packages-38781.log) · [Stock package builder](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceFilesComponent.cpp)

## Per-resource file servers

`fileserver_add`, `fileserver_remove`, and `fileserver_list` share the live
console's command permissions. A resource's advertised URL comes from the
first inserted expression that matches its complete name. Removing an
expression removes every entry with that exact spelling. Requests see the
current mappings and keep the original file hashes.

Windows FXServer 38781 and Rust returned six matching ordered URL records
from authenticated loopback `POST /client` requests. The comparison covers a
startup mapping, overlapping and duplicate patterns, the optional resource
filter, and fallback to the next mapping or global URL after removal.
The advertised addresses were fixture values.

To reproduce, start three client resources named `fileserver_alpha`,
`fileserver_beta`, and `fileserver_xalpha` with a minimal client script.
Configure the alpha mapping as captured in the startup record, use a LAN
`initConnect` request, and send the returned token as `X-CitizenFX-Token`
with each `getConfiguration` request. Add `fileserver_(alpha|beta)` and
two `fileserver_beta` mappings, then remove the startup, group, and beta
patterns in order. The Rust executable test also checks that the advertised
archive hash survives a live update.
[Ordered URL records](file-servers-38781.log) · [Stock client configuration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GetConfigurationMethod.cpp)

## Outbound script HTTP requests

`PerformHttpRequest` and `PerformHttpRequestAwait` use the named object
binding. Resources can also submit a JSON request or pass MessagePack
request data through the pinned hashes. Each completion reaches the
resource that submitted it. Stopping that resource cancels its pending
transfers and discards late results.

Windows FXServer 38781 and Rust matched nine ordered records from a
controlled loopback HTTP server. The fixture follows one redirect, keeps
another, checks repeated response headers and a four-byte binary body,
posts an input with an embedded NUL, receives an HTTP 418 error and a
connection refusal, and exercises the JSON hash and named object
binding. Both servers sent only the bytes preceding the POST's embedded NUL.
The stopped resource received no callback from a request held open by the
fixture. The HTTP error text matched and the connection check records
the presence of an error. Cfx.re relay URL rewriting remains open.
[Lua fixture and ordered records](../tests/fixtures/outbound-http/)

The Rust startup test also contacts a loopback HTTPS fixture with an
untrusted certificate. The awaiting Lua resource receives status zero,
a nil body, an empty header table, and a certificate diagnostic. The
test uses a temporary certificate and the runtime's normal verification
settings. Run `cargo test --locked --test native_startup delivers_outbound_http_responses_to_the_requesting_resource`.

On Windows 38781 and Rust, `PerformHttpRequestAwait` returned 200, a
string containing Object and a populated header table for the trusted
FiveM pool limits URL in [server pools](server-pools.md). For an independent
loopback HTTPS server with a fresh self-signed RSA certificate including
127.0.0.1 in its subject alternative names, stock returned 200 and the
fixture body. Rust reported the certificate failure above. A second check
against each server's own HTTPS info endpoint showed the same difference.
Rust keeps certificate verification enabled.

## Resource-scoped HTTP handlers

The Windows 38781 follow-up sent four HTTP/1.1 GETs to a Lua handler
with `Content-Type: text/plain` and a single value `v` under `X-MixTest`,
`X-MIXTEST`, `x-mixtest` and `x-MixTEST` in turn. All returned 200. Stock
preserved both header names as sent. Looking up `x-mixtest` returned
`v` only on the third request. Rust exposed lowercase keys in all four
requests and returned `v` every time. HTTP/1.1 key spelling remains open.

`SetHttpHandler` registers a Lua function under the active resource's URL
prefix. The callback receives the request method, resource-relative path
and query, peer address, headers, and body and cancellation hooks.
`writeHead`, `write`, and `send` set the response metadata and stream the
body without moving Lua functions out of their owning VM. Stopping a resource
releases its handler and pending request state.

Windows FXServer 38781 and Rust matched five ordered records from loopback
requests. The fixture checks an escaped path with a query string, the method
and peer address, two cookies, text containing NUL, binary bytes including
`ff`, the callback after an interrupted upload, and the 404 after resource
stop. Rust exposes lowercase request header keys. FXServer preserves the
sent spelling, so the comparison uses a lowercase request header.
[Lua fixture and ordered records](../tests/fixtures/resource-http/)

### Monitor HTTP routing and server root

Use an isolated copy of build 38781 without its bundled monitor. In each
runtime start two Lua resources called `monitor` and `other` that respond
through `SetHttpHandler` with their own name and `req.path`. Set
`web_baseUrl` to `fixture-abc123.users.cfx.re`. Start fresh instances
with `monitorMode` set to 0 and 1 before starting either resource. Wait
for both resources to start before sending requests.

All 30 status and handler-path observations matched across both modes.
The 15 GET targets were `/`, `/other?x=3`, `/Other/abc`, `/other//x`,
`/monitor/x?y=z`, `/test`, `/test/abc?x=3`, `/monitor/abc`, `/other/abc`,
`/info.json`, `/other`, `/players.json`, `/metrics`, `/client` and `/monitor/`.
Normal routing stripped the resource name, preserved repeated slashes and
queries, accepted a bare resource name and rejected a bare name with a query.
Monitor mode delivered all targets unchanged to the monitor. The comparison
checked only the status on responses outside the fixture handlers.

Rust restricts the catch-all handler to a dedicated loopback instance with
`local_game = false` and a monitor started at boot. Only use this option with
a trusted monitor, which receives the full request including headers. A
script changing the convar at runtime cannot take over a game server's
HTTP endpoints. A stock restart after changing the flag from 1 to 0 kept
the catch-all route but stripped the monitor prefix length from unrelated
paths. Rust keeps its startup route selection until process exit.

Seven separate root probes matched the status, presence of the version key,
redirect destination and redirect body. Start with `web_baseUrl` set to
`fixture.invalid` and GET `/`. Set it successively to
`fixture-abc123.users.cfx.re`, `fixture.invalid` and
`fixture-x-abc123.users.cfx.re`. GET `/` and `/?x=3` after each change.
The two matching hosts returned a 302 to `https://cfx.re/join/abc123` with
`Redirecting...`. The queried URLs returned 404. The 200 response identifies
the actual runtime, so the version string differs. Rust only forms a redirect
for an alphanumeric join code. No redirect was followed.

For the rate comparison, register two Lua handlers named probe and
observer that send `ok`. Use a persistent HTTP/1.1 connection and empty
`sv_proxyIPRanges`. Windows 38781 and Rust both accepted 31 of 32 rapid
requests to probe at default settings. A separate observer GET and all
four probe GETs 250 ms later succeeded. With `rateLimiter_http_probe_burst`
set to 3 and `rateLimiter_http_probe_rate` to 1, the first six requests
returned 200, 200, 200, 429, 200, 200. The other handler returned 200.
After 1150 ms three of four requests succeeded. Each denial sent
`Rate limit exceeded.` as `text/plain; charset=utf-8`. Repeating both
trials with `127.0.0.1/32` trusted returned 200 throughout. Token refill
depends on elapsed time. These counts describe the observed bursts only.
Run `cargo test --locked limits_script_http` for deterministic clock inputs.

## Live server metrics

`GET /perf` returns Prometheus text with the `tickTime` histogram. The
`svMain` series measures the Lua scheduler tick and its deferred work.
`svNetwork` samples peer maintenance when local game transport is enabled.
`svSync` samples OneSync replication updates when local OneSync is enabled.
Rust also exposes `resourceTickTime` for scheduled Lua work, keyed by
resource name. Stopping a resource removes its series.

Set `sv_prometheusBasicAuthUser` and `sv_prometheusBasicAuthPassword` using
startup convars or console `set` commands to enable HTTP Basic
authentication. Requests use the current credentials immediately. Clearing
both values reopens the endpoint. Rust keeps both values out of the Lua
convar view, replication, and public status.

Windows FXServer 38781 and Rust matched eight ordered records. Both returned
`200` with `text/plain` and exposed `tickTime` with 14 finite bucket bounds
plus `+Inf`, cumulative counts, and positive sample counts for each of the
three loops. Both returned 401 for missing or incorrect credentials and 200
after supplying the configured credentials. After a password change, both
rejected the previous password and accepted the replacement. Seven
sequential unauthenticated requests each from `127.0.0.1` and
`127.0.0.2` returned 200. The test compares histogram structure and
invariants. Counts and durations depend on scheduler and transport
cadence. The test also verified that a looping Lua resource produced a
nonzero Rust duration and that its histogram disappeared after stop.

To reproduce, start a Lua resource with a `CreateThread` callback that
performs work and calls `Wait(0)` in a loop. Enable OneSync and fetch
`/perf` after the server starts. Check the histogram bucket labels and the
`+Inf` and count values. Set and rotate the Prometheus credentials in the
server console and repeat the requests with missing, incorrect, and
current credentials. The local executable test also exercises TOML
credentials and verifies the Lua and HTTP visibility rules.

A ninth record matched when the same host accessed the endpoint through
its private IPv4 interface. Both servers accepted all six public requests
in the burst and the follow-up request. Rust exempts loopback, the
listener's own bound IP, and authenticated requests. Other peers still
use the per-IP limiter. Stock's broader proxy exemptions and socket
cooldown behavior remain unverified.
[Ordered metric and HTTP records](../tests/fixtures/server-metrics/) · [Stock performance handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PerfHttpHandler.cpp)

## Structured script trace output

`PrintStructuredTrace` and `Citizen.InvokeNative(0x90892DED, ...)` submit
JSON payloads to inherited writable descriptor 3. Both return one Lua
boolean `false` on a successful call or a JSON parse warning. A missing
argument raises a native error. With no descriptor, valid input produces no
trace and malformed JSON still reports a diagnostic.
[Pinned native handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp) ·
[Pinned descriptor writer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/StructuredTraceImpl.cpp)

On Windows, FXServer 38781 and Rust matched 18 normalized records. The
comparison covered eight Lua probe lines, one descriptor handshake, six
trace payloads, and three native errors. The payload cases included named
and hash calls, a NUL-terminated string, invalid UTF-8 replaced with
U+FFFD, a leading UTF-8 BOM, and number-to-string coercion through the
named binding. Each runtime also reported one parse warning and emitted
no trace for the malformed input.

For reproduction, start `structured_probe` from
`tests/fixtures/structured_trace/` on both hosts. Use a launcher that gives
each process a writable descriptor 3 and captures the console output separately.
For Rust, use `tests/structured-trace.toml`. Decode the descriptor capture
as consecutive JSON values. Compare the handshake and each event's
`channel` and `data` fields for `script_structured_trace`. Strip colored
console prefixes for the `STRUCTURED-PROBE|` lines and compare the Lua error
text from one script diagnostic per exception.

The source metadata (`file`, `func`, `line`) identifies the originating
implementation. Parse diagnostics use their respective JSON parser's text.
Rust bounds the output queue to 32 records and skips records larger than
1 MiB or arriving while that queue is full.

## Server loop watchdog

The Rust watchdog samples monitored work on a separate OS thread. The main lane
covers script startup, the runtime's active poll and resource shutdown.
The network lane covers the ENet game transport poll, with an `svSync` label
during OneSync replication. A task waiting for input, a timer, or a suspended
Lua coroutine leaves the watchdog lane idle between polls. Progress through
each long-lived loop resets its timing. When Lua is active, diagnostics report
the innermost known resource and the event name or callback kind.

The defaults are 45 seconds to warn and 300 seconds to terminate. The watchdog
writes a line to stderr for the warning and a second line before terminating
with exit code `70`. Forced exit works while the main future is blocked in
synchronous code. It skips resource shutdown callbacks and queued persistence
work. Set `shutdown_after_ms = 0` for warning-only operation.

```toml
[watchdog]
warn_after_ms = 45000
shutdown_after_ms = 300000
```

The Windows integration test starts a separate Rust server on an ephemeral
port. It configures a 150 ms warning and a 700 ms shutdown, waits for a 900 ms
Lua coroutine timer, then runs a local event handler that repeatedly calls
the synchronous password hash native. It verifies the absence of warnings
while waiting, one `svMain` warning naming the resource and event, one
termination message with the same context, and exit code `70`. A separate
warning-only run set a 100 ms warning and ran two successive console callbacks
that each spent at least 400 ms in password hashing. Both completed, each
printed a single resource-attributed warning, and `quit` exited normally.

```powershell
cargo test --locked --test resource_lifecycle watchdog_ignores_waiting
cargo test --release --locked --test resource_lifecycle watchdog_ignores_waiting
```

The Rust watchdog test runs a child process with controlled work on the
network lane. It checks a warning-only `svNetwork` stall and the warning
and exit sequence for an `svSync`-labelled stall, including exit code 70.
Run `cargo test --locked reports_network_and_sync_watchdog_diagnostics`.

The pinned stock source uses periodic loop check-ins, warnings after 45 and
90 seconds, and a fatal platform exception after 300 seconds outside Windows
desktop. The Rust implementation monitors its active script and transport
work and applies the configured exit threshold across platforms. Stock crash
dumps, upload, the stock default loop, and independent Tokio HTTP and UDP
discovery tasks are outside the Rust watchdog scope. The stall test ran on
Rust. This comparison of stock watchdog behavior comes from the source.
[FXServer 38781 watchdog](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerWatchdog.cpp#L318-L415)

## Script profiler recording and export

The console accepts `profiler record start`, `profiler record stop`, and
`profiler record <frames>`. `profiler view` publishes the retained capture
at `/profileData.json`, and `profiler saveJSON <filename>` writes the
capture in Chrome Trace Event JSON. `sv_profileDataToken` restricts access
to the HTTP trace through the `token` query parameter.

Windows FXServer 38781 and Rust matched eight ordered records. The Lua
fixture checks the named recording query and its integer hash result
before, during, and after the capture. It nests a named and a hash scope
around a loop whose sum is 2001000. The comparison also checks the
unpublished 404, CORS on the published capture, equality of the endpoint
trace and the saved trace on each runtime, and HTTP 401 responses for
missing and wrong tokens. Perfetto Trace Processor 57.2 imported both
captures and resolved the `fixture.outer` and `fixture.inner` slices
inside `tick (profiler_fixture)`.

To reproduce, start the resource as `profiler_fixture`. Record until
`PROFILER|work|2001000` appears, stop, and publish the capture. Fetch
`/profileData.json` and run `profiler saveJSON saved.json`. Import the
JSON in Perfetto and query the three slice names. Set a fixture token
and repeat the HTTP request with a missing, wrong, and correct token.
The Rust trace records the main Lua scheduler, resource startup, and
script event scopes. Stock runtime-specific resource profiling,
screenshots, and allocator counters remain outside this capture.
[Lua fixture and ordered records](../tests/fixtures/resource-profiler/) · [Perfetto Chrome JSON support](https://perfetto.dev/docs/getting-started/other-formats)

### Resource timing and allocation probe

Start [profile_memory](../tests/fixtures/profile_memory/) on a fresh instance.
Run `profiler record 16`, wait for `CHECK|bytes|131072` and the end of the
recording, then run `profiler saveJSON memory.json`. Inspect `traceEvents`
by name and phase. The Lua thread keeps eight 16 KiB strings until the
final concatenation. Both Windows 38781 and Rust returned the expected
byte count. Two captures per runtime produced the same event counts.

| Trace field or slice | Stock 38781 | Rust |
| --- | ---: | ---: |
| Total events | 148 | 83 |
| BeginFrame / DrawFrame | 16 / 15 | 16 / 16 |
| Resource Manager Tick begin / end | 16 / 15 | 0 / 0 |
| tick (profile_memory) begin / end | 9 / 9 | 16 / 16 |
| fixture.allocate begin / end | 8 / 8 | 8 / 8 |
| Screenshot | 15 | 0 |
| UpdateCounters | 0 | 0 |

The second pair had median `fixture.allocate` durations of 119 and 158.5
microseconds respectively, and median resource tick durations of 338 and
285 microseconds. These are trace observations from a Windows host during
other builds with a debug Rust executable. The different tick populations
and host load preclude speed conclusions. Stock emitted the source thread
slices and had `id` and snapshot fields absent on Rust. The recording ended
with one more manager begin than end. Neither capture supplied allocator
totals for the Lua workload. The [stock writer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/Profiler.cpp)
conditions `UpdateCounters` on a nonzero memory sample. This trace cannot
establish memory accounting parity.

## Client resource downloads and streaming

The authenticated client configuration reports each streamed file's SHA-1,
byte size, resource flags, and resource header version. RSC7 assets also
advertise the virtual and physical page fields and the unencrypted
resource flag. Opaque files report version 0.

Three ordered stream-download records matched Windows FXServer 38781 with
an RSC7 test file and an opaque file containing a NUL byte. Both servers
advertised the same SHA-1 and metadata, returned HTTP 200 with the expected
length for both files, and returned 404 for a missing asset. Rust served
the fixture bytes directly. Stock applied its file filter to the response
body. The SHA-1 in the comparison is taken from client configuration
and verified against the files on disk.
[Ordered stream records](../tests/fixtures/resource-downloads/stream-expected.log)

One Windows GTA V Legacy 3889 client used the same local cache over three
connections to one Rust server process. A resource with a unique name
contained a client script and a text payload. The script checked the
mounted payload and printed its revision. A loopback file-server relay
counted requests and recorded SHA-1 over each returned archive.

| Connection | Archive requests in this phase | Mounted revision | Downloaded archive SHA-1 |
| --- | ---: | ---: | --- |
| First connection | 1 | 1 | `c65e21a6510821d237c52aecf2e197fb54cbbd9b` |
| Relaunch with the same cache | 0 | 1 | Reused the first archive |
| Relaunch after stop, refresh, and start | 1 | 2 | `897b57a45a209f571d454ccd66e1a1da957cb68e` |

Both downloads returned HTTP 200 and 10,240 bytes. During the first
connection, the same Rust process recorded the resource's Lua activity,
delivered a binary outbound HTTP response, and published the trace at
`/profileData.json`.

A repeat on the integrated Rust build and the saved Windows FXServer 38781
run matched all four ordered records. The GTA V Legacy 3889 client
downloaded one archive on the first connection, reused its cache after
relaunch without fetching that archive, and downloaded one replacement
after refresh and restart. The two Rust archive responses had SHA-1
values `ddfd1025496c7b53870b956e9752e7362176dd90` and
`688f207ea7d573678317a7acc54cbd4c5522538d`. The missing-asset request
returned 404 on both servers.
[Ordered cache records](../tests/fixtures/resource-downloads/cache-expected.log)

Reproduce the cache sequence with a new client resource name, a unique
payload, and a client script that checks it with `LoadResourceFile`.
Connect once, quit and relaunch FiveM without clearing its cache, then
update the payload and script and run `stop`, `refresh`, and `start`
before the third connection. Use a loopback `fileserver_add` relay to
count requests under that resource's archive URL. The native-startup test
`serves_client_configuration_and_archive_for_a_local_session` also
checks SHA-1 and RSC7 metadata, replacement of a streamed file, and a 404
after a streamed file is removed from the refreshed package.

### Lua stream registration

`RegisterResourceAsset(resourceName, fileName)` and the canonical hash
`0x9862B266` return the target asset's cache metadata as a Lua string.
The SHA-1 and size describe the file bytes. A `.stream_raw` companion can
supply the resource header fields. The first file registered under a basename
wins. A startup registration that shares a basename with a file in
`stream/` supplies the advertised entry. Other manual registrations are
available by basename on the file endpoint. Stopping the target resource clears
its downloads. Rust resolves filenames within the named resource's canonical
root and applies the existing per-file and aggregate download budgets.
[Pinned native handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp#L1051-L1077) · [Stock stream index](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceStreamComponent.cpp)

A cold-cache Windows FXServer 38781 probe and Rust matched eight Lua returns,
eight error messages, one startup marker, two authenticated configuration
responses, and nine download status and size records. The Lua cases include RSC7 metadata,
an opaque file containing a NUL byte, duplicate names, argument conversion,
missing files and resources, a raw header companion, and late registration.
Both runtimes now capture all eight errors directly with `pcall`.
The Rust test verifies the exact bytes for each successful download. The
stock file filter transforms the response bodies.
[Lua records](../tests/fixtures/resource-asset/stock.log) · [Cold and warm HTTP records](../tests/fixtures/resource-asset/stock-http.json)

A follow-up on Windows matched 32 ordered authenticated HTTP records
between FXServer 38781 and Rust. The cold start advertised only the
colliding stream basename. After an in-process stop and start and after a
full process restart, the configuration also advertised the three other
startup registrations with matching hashes, sizes, and header fields.
The late registration was downloadable until resource stop and stayed
outside the advertised list. Changing the file under `stream/` restored
the cold listing on the next start. Starting again with the rebuilt
index restored the warm listing.
[Ordered HTTP records](../tests/fixtures/resource-asset/warm-index-http.jsonl)

Rust keeps its own index under `.fxserver-stream-index-v1` in the server
configuration directory. The index records startup asset paths, their
advertised metadata, and the stream directory snapshot. Rust reopens
assets within the canonical resource root and applies the download budget
to the bytes served. A missing, stale, or unreadable index causes a fresh
scan. An existing paths-only Rust index is upgraded from the file metadata
available when it is first reopened.

A second Windows FXServer 38781 comparison modified an opaque asset outside
`stream/` from 3 to 13 bytes and changed a different asset's sidecar from
resource version 165 to 170. The original Rust implementation differed in
three configuration responses. The corrected Rust build matched all 18
HTTP records. With startup registration disabled, the in-process restart
and full server restart both advertised the old SHA-1, size and resource
header fields while the file endpoint served 13 bytes. Re-registering at
startup advertised the new metadata for that activation. The next restart
without registration reused the previously saved metadata. Deleting the
indexed file invalidated the index and left only the physical stream file
in the advertised list. The Rust probe also checked the exact download bytes.
Replacing the opaque asset with a rename produced the same 18 records
as editing the file in place.
[Ordered edit and restart records](../tests/fixtures/resource-asset/warm-edited-asset-http.jsonl)

The stock installation matched 512 files from the pinned Windows archive
by SHA-256, including the executable, server components, and bundled
resources. The extracted test installation omitted the archive's
`.gitignore`.

Run `cargo test --locked --test native_startup registers_streamed_assets_through_named_and_hash_natives`.
To repeat the stock capture, use the same resource files and binary inputs
from the test on a private loopback instance with `sv_lan 1` and an empty
`sv_master1`. Copy the manifest fixture as `fxmanifest.lua` into a fresh
resource directory for the cold run. Admit a
loopback HTTP session using protocol 12 and game build 3889, send its token as
`X-CitizenFX-Token`, and query `getConfiguration` with `resources=asset_probe`.
Check the file routes, run `asset_register_late`, and repeat the queries
before and after `stop asset_probe`. For the warm run, start the resource
again with the original fixture and cache, then restart the server with
the same configuration and cache. Replace `stream/collide.ytd` with the
literal bytes `new physical stream file` while the resource is stopped,
then start it twice, stopping it between starts. Compare the
`getConfiguration` stream map and the status and byte count from each
download.

For the edit case, seed a fresh cache from the original fixture, then stop
`asset_probe`. Replace `server.lua` with
`print('WARM-EDIT|no-register')`, replace `assets/a/same.raw` with the
ASCII bytes `edited-asset` followed by a NUL, and write an RSC7 header to
`assets/a/paired.raw.stream_raw` with version 170, virtual pages 4, and
physical pages 5. Start the resource, capture its configuration and the
`same.raw` and `paired.raw` downloads, then restart the server and repeat.
Restore the original script for one activation, then use the script without
registration again. Finally, stop the resource, remove
`assets/a/same.raw`, and capture the responses after starting it again.

## Live comparison on Windows

The Windows parity audit used the original FXServer build 38781 and the Rust
runtime with matching local resource directories. The Rust test setup included
the stock `citizen/system_resources` directory for discovery.

| Comparison | Result |
| --- | --- |
| Checked-in startup fixture | 63 of 63 typed outcomes and all completion markers matched across the 19 bound names. The fixture checks timer and instance ID properties, resource paths, reads from active and stopped resources, and the write result for a missing resource. |
| Extended startup fixture | 39 of 39 typed outcomes matched, including full six-resource ordering, aliases, manifest metadata, path spelling, and binary file operations. |
| Registry growth | Both runtimes enumerated 73 resources in the same order. |
| Lua binding errors and coercion | 14 of 14 values and errors matched in the stock startup VM and an isolated Rust binding VM with protected calls enabled. |
| HTTP status | Public JSON values and ordering matched with the build identity, per-response checksum and stock license-derived field excluded. HTTP/1.1 GET and POST used chunked framing without a content type. Uppercase route names and suffixes were accepted. HEAD returned 200 and an empty body. |

The runtime emits the Rust build identity and derives its own checksum. Stock
can also advertise a license-derived value and redirect the root route using
Cfx registration. Stock and Rust use different HTTP HEAD framing and
connection limits. `/healthz` is a Rust extension. [Stock status routes](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp)

The startup runtime covers local Lua scripts selected by explicit paths,
manifest globs, and explicit `@resource/path` references in a restricted VM.
The resource console, dependency loading, and live notifications are covered
in the [lifecycle results](#live-resource-lifecycle-and-script-hosting).
Enumeration for identical discovery sequences uses the Windows
registry rules. Other filesystems can supply a different discovery sequence.

The Windows registry uses 64-bit FNV-1a string hashes and groups entries by
MSVC hash-table bucket iteration order. A failed manifest mount occupies a
slot during discovery and can trigger bucket growth before it is removed.
The Lua state snapshot remains shared across resource VMs, and each VM's
prepared own-state slot updates at the Lua memory limit.
[Cfx.re resource manager](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceManager.cpp) · [MSVC STL hash container](https://github.com/microsoft/STL/blob/vs-2022-17.14/stl/inc/xhash)

### Expanded typed probe

The first expansion covered 45 typed outcomes with equivalent resource
registries. The integrated 50-case fixture covers integer build number and result count, float
convar prefixes and defaults, and metadata from a stopped resource. The stock
build returned integer zero with both the default enforced game build and
`sv_enforceGameBuild 3258`. The float probe includes signed zero, NaN,
infinity, underflow, subnormal values and values on either side of a
rounding midpoint. A separate float comparison matched the 32-bit results of
15 boundary inputs, including a long hexadecimal significand.
[Console variable conversion](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp#L135-L203) · [Game build native](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/MetadataScriptFunctions.cpp#L322-L325)

### Hexadecimal convar rounding

Ten additional inputs matched FXServer 38781 bit for bit when read through
`GetConvarFloat()` with a default of 9.25. The main-branch comparison covers
normal halfway rounding, the smallest subnormal's rounding boundary, the
maximum finite value, overflow and underflow defaults, signed zero, and a long
significand with a compensating exponent. The Rust parser retains the leading
bits and a sticky bit, then rounds directly to f32.

### Decimal convar boundaries

Two startup probes compared 46 typed results bit for bit with Windows
FXServer 38781. The inputs cover signs, decimal prefixes, rounding ties,
subnormals, overflow, underflow, long significands, and explicit exponents.
The Windows reference retains the first 768 significant digits and accepts
explicit exponents from -5200 through 5200 for nonzero decimal inputs. A
digit beyond that precision changed one halfway result before the fix.
[Stock console conversion](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ConsoleScriptFunctions.cpp#L135-L203)

### Special convar float values

A startup Lua resource called `SetConvar` with 16 inputs and compared the
named `GetConvarFloat` result by packing it as a 32-bit float. All 16 matched
Windows FXServer 38781 after the change. The inputs covered signed and
case-insensitive NaN tokens, `nan(ind)`, `nan(snan)`, incomplete tokens,
infinity prefixes and the default for an invalid input. The [Lua regression
test](../src/scripting/natives/convars.rs) uses the recorded bit patterns.

The same probe matched all 16 raw integer results through
`Citizen.InvokeNative`. The bridge keeps the 32-bit word returned by the
convar reader. For `nan(snan)` and `-nan(snan)` that word is
`0x7f800001` and `0xff800001`, respectively. The implicit and
`ResultAsInteger()` modes interpret it as a signed 32-bit integer.
`ResultAsLong()` zero-extends the word. `ResultAsFloat()` widens it to
a Lua number, producing the quiet NaN bits observed on stock.

All 80 observations in the [hash startup probe](../tests/native_invoke/hash_probe/probe.lua)
matched Windows FXServer 38781. The 16 new checks include both NaN signs,
explicit and implicit results, raw default bits, marker order, and
string-form hashes. In a separate Windows Rust A/B check of the unchanged
mixed hash workload, 24 alternating launch pairs gave pooled medians of
0.903 and 0.889 ms across 216 samples per build. All batches produced the
same checksum of 735157513.

#### Typed reads after live console writes

The Windows FXServer 38781 console fixture and Rust matched **41 ordered
records** for live string, boolean, integer and floating-point reads.
The same record captures the named read and the raw hash result where
float or integer representations matter. Inputs include missing and
empty values, non-ASCII text, signed and overflowing integers, partial
exponents, NaN and infinity, and decimal and hexadecimal values at
single-precision boundaries.

The reference's hexadecimal conversion can round a subnormal mantissa up
to the normal boundary. Its exponent in that case depends on the number
of bits in the retained hexadecimal mantissa. The fixture records
`0x0.ffffffp-126` as zero, `0x1.fffffep-127` as `0x00800000`, and
`0x0.ffffff000001p-126` as `0x02000000`. Rust preserves the same word for
hash invocation and the matching float for the named getter.
[Inputs, Lua probe, and stock records](../tests/fixtures/live-typed-convars/)

Run `cargo test --locked --test server_administration matches_stock_typed_reads_after_live_console_assignments`.
To reproduce on stock, start the fixture as a Lua resource. Send
`typed_convar_read missing never_set_fixture` on standard input, then
send `set typed_fixture "<value>"` and
`typed_convar_read <label> typed_fixture` for each case in order. Collect
the lines starting at `TYPED-LIVE|`.

### Explicit resource script references

Both runtimes loaded shared and server scripts from a stopped provider
into the declaring resource's Lua VM. The probes matched script ordering,
the consuming resource identity, discovery through a `provide` alias, and
continuation after reporting a missing file or resource. Rust keeps the
same text-only loading, quotas, and canonical directory boundary for these
paths. Cross-resource exports remain a separate milestone.
[Stock manifest entries](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceMetaDataComponent.cpp#L444) · [Stock loading order](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptingComponent.cpp#L310-L345)

### Game timer

The same two-resource startup probe ran through Windows FXServer 38781 and
the Rust executable. Both returned one nonnegative Lua integer per call,
accepted extra arguments, and advanced monotonically in milliseconds
within and across the two Lua VMs. The tested readings reflect each
process's own startup timeline. Rust initializes the shared monotonic clock
at its entry point. Stock initializes its clock on the first internal timer
read.
[Stock native handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/scripting-server/src/ScriptEngine.cpp#L35-L45) · [Stock server timer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-instance/src/ServerTime.cpp)

### Local manifest script globs

Stock FXServer 38781 and Rust matched **24 of 24** Windows startup scenarios
and the order of all **108** script executions. The cases cover recursive
patterns, single-byte `?` matching, hidden files, case-sensitive wildcard
matching, literal directory lookup, path separators, repeated declarations,
shared scripts running before server scripts, and loading subsequent files
after a Lua error. Each declaration sorts and deduplicates its matching
paths by byte order. Both `**/*.lua` and `**.lua` include files directly in
the selected directory and its descendants. [Resource manifest documentation](https://docs.fivem.net/docs/scripting-reference/resource-manifest/#globbing) · [Pinned metadata implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceMetaDataComponent.cpp)

Rust uses its own startup diagnostics for unmatched globs. It limits each
pattern to 4096 bytes, 4096 matches, an expansion depth of 256, and 100,000
directory entries and expansion steps combined. Directory reads and source
loading enforce canonical resource-root containment.

### Lua instance IDs

Both Windows FXServer 38781 and the Rust startup executable returned one Lua
integer from 0 through 32767 in two resource VMs across two test
configurations. Repeated calls returned the VM's original value, and extra
arguments left the result intact. The streams of generated values differed
between runtimes. The ID range permits collisions.
[Lua runtime initialization](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/include/LuaScriptRuntime.h#L205) · [Native handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ResourceScriptFunctions.cpp#L237) · [Windows CRT range](https://learn.microsoft.com/en-us/cpp/c-runtime-library/reference/rand?view=msvc-170)

The [hash startup probe](../tests/native_invoke/hash_probe/probe.lua) matched
all 64 observations on both runtimes, including eight new calls to
`0x9F1C4383`. Each call returned one value. The probe checked the unmarked
result, explicit integer, long and float results, an extra argument, a
string-form hash, multiple result markers and a repeated call. It used the
named binding in the same VM as the expected ID for each server.

### Resource file write grants

The same three-resource fixture produced 16 matching typed outcomes on
Windows FXServer 38781 and Rust. With default permissions, both rejected
writes to a separate resource by either its name or its alias and preserved
the original file bytes. With an explicit write grant to the target by its
name, both accepted writes through the name and alias and preserved an
embedded NUL in the resulting bytes. Both configurations allowed writing
through the caller's own alias and denied writes to an unrelated resource.
[Stock filesystem permissions](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/FilesystemPermissions.cpp) · [Stock file native](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/MetadataScriptFunctions.cpp#L255)

### Resource streams and live mounts

On Windows on 2026-12-13, the [resource I/O fixture](../tests/fixtures/resource_io/)
matched 69 of 69 ordered records on FXServer 38781 and Rust. The
[permission fixture](../tests/fixtures/resource_grants/) matched 32 of 32.
Each count includes one completion marker. For either fixture, copy its
resource folders under a fresh server data directory's `resources`, execute
its `server.cfg` and compare the `CHECK|` lines with `expected.txt`. Run
`cargo test --locked --test resource_lifecycle match_stock` to replay the
committed observations against the Rust executable.

- `io.readdir` and `io.open` recognize exact `@name` mounts and paths from
  `GetResourcePath`. A provided name can resolve through the file natives
  without creating another directory mount.
- File handles support binary reads, numeric and line formats, seeking,
  writes, flushing, iteration and close. On this build `file:lines()` reads
  the file and `io.lines(path)` yields no records. Opening an existing file
  for writing leaves its bytes intact until the first write. Each ordinary
  write truncates at the new cursor. Append writes start at the current end.
- Use `add_filesystem_permission observer write target` in the startup CFG
  to grant writes to another resource. A later `read` replaces that grant.
  Existing writable handles retain their rights until closed or remounted.
  The tests cover the grant, an unknown operation, revocation, attempts
  to grant a provided name, regranting, and writes from a running observer.
  Rust accepts these changes only from trusted startup configuration.

For the live move, place `moving` under `[former]`, give it version 1.2,
`provide 'moving_alias'`, a shared script printing the phase and `data.txt`
containing `before`. Grant the observer write access to `moving`. Capture
the two names' states, alias path and metadata, direct and aliased native
file reads, an aliased save, stream reads from both mounts and the full
path, a stream write and the resulting native read. Repeat before starting
`moving`, after starting, stopping, starting and refreshing in place,
then after moving to `[new]`, changing the phase to `after` and refreshing.
Repeat after ensuring `moving`, restarting the observer and refreshing again.

With `@moving/shared.lua` the two runtimes matched 110 of 110 ordered
records. With `@moving_alias/shared.lua` they matched 109 of 109.
These counts include readiness and end markers. Both loaded the new script
by the actual name. After the move the old alias still reported its
original path and metadata with state `uninitialized`. Its script failed
to load, its reads returned nil and its saves returned false. The Rust
[console lifecycle test](../tests/resource_lifecycle.rs) also recreates
the old path, rejects access through a previously opened handle and checks
that a late console command cannot grant new write access.

Only mounted resources are accessible. The port verifies canonical paths,
limits a VM to 128 open files, restricts files to 16 MiB and bounds a
directory listing to 4,096 entries and 1 MiB of names. A Windows junction
to an unmounted test folder yielded no file or directory contents and
allowed no writes. The limited `io.popen` directory patterns never run
a shell. Host standard streams, arbitrary paths and temporary host files
remain unavailable. These measurements do not cover every virtual device,
network share, character encoding, concurrent writer or multiple providers
of the same alias.

### Password hashing

The Windows FXServer 38781 and Rust startup probes matched the `$2a$11$`
hash format, independent salts, verification against a fixed hash, Lua
integer `1` for a match, Lua boolean `false` for a mismatch, C-string
termination, and the 72-byte bcrypt input boundary. Verification accepts
`$2a$`, `$2b$`, and `$2y$`. The tests also cover the pinned build's handling
of null arguments, invalid work factors, malformed salts, and malformed
digests. [Password native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PasswordScriptFunctions.cpp)

### Startup status and convar setters

`SetGameType`, `SetMapName`, `EnableEnhancedHostSupport`, `SetConvar`, and
`SetConvarServerInfo` update the shared startup state. Stock FXServer 38781
and Rust matched 22 Lua observations and the selected `/dynamic.json` and
`/info.json` fields. The cases cover a second resource reading the same
values, server-info visibility, string coercion, NUL truncation, binary
values, and the single boolean `false` returned by each setter. Protected
stock calls and native unit tests also cover null argument errors. A separate
12-case probe matched the boolean and integral convar assignment forms.

The HTTP status is serialized after startup scripts finish. Replication,
listeners, and changes made from post-startup callbacks require the live
console and resource runtime. [Server resource native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp)

### Loopback UDP status

The local listener responds to `getstatus` when `sv_enableGetStatus` is
enabled. The response includes the capacity, connected count, optional
player names controlled by `sv_returnClientsListInGetStatus`, and the
published server-info variables. It uses a five-request burst and refills
one token per second per loopback address. Rust bounds the response to a
UDP datagram and filters control characters and delimiters from fields.

Run `cargo test --locked udp_status` for the connected-player, limit and
local startup checks. The loopback test enables the handler through the
running console and distinguishes published server info from internal
convars. The Windows 38781 comparison used capacity 8, `sets fixture_test pass`
and the ignored `drives_public_status_comparison_peer` test with its
`FX_ADMIN_TCP`, `FX_ADMIN_UDP` and `FX_ADMIN_STEPS` settings. Query with
four FF bytes followed by `getstatus sample` before joining, after the
test writes `joined`, and after disabling the player list. Create `drop`
to disconnect. All three snapshots matched on framing, capacity, count
(0, 1, 1), published marker and the presence of `0 0 "Administration Probe"`
only in the second snapshot. This is a local ENet peer. Stock publishes
additional variables including registration metadata that Rust withholds.

On loopback, configure `set rcon_password` privately in the startup CFG.
RCON transmits cleartext over UDP and grants console authority. It is
disabled by default. Rust also accepts a live terminal change and stores
only the digest. The Lua and public convar APIs cannot retrieve it.
Prefix `rcon <password> fixturecheck hello` with the same four FF bytes.
Register a restricted command which prints `CHECK|rcon|`, the numeric
source, a pipe and the first argument. Five replies matched 38781 byte
for byte, including the `print ` prefix and final newline. They covered
disabled RCON, an invalid password, `hello` without and `hi` with a
trailing newline (both source 0), and an unknown command. Rust also
captures ACL output, but the stock server has a different default ACL.
Rust limits packets to 4096 bytes and rate limits unsuccessful requests
even from configured proxies. Run `cargo test --locked routes_authenticated_loopback_rcon`
for both the standalone listener and the game socket.
[Stock handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/outofbandhandlers/GetStatusOutOfBand.h)

### Per-address TCP connection limit

`net_tcpConnLimit` sets the number of open TCP connections allowed per
source IP across listeners. The default is 16. IPv4 loopback and
configured proxy addresses are exempt. Closing the accepted connection
releases its slot. The same listener policy applies before HTTP and
Mumble TLS traffic are distinguished.

Run `cargo test --locked caps_tcp_connections_by_source_across_listeners`
to verify that the second IPv6 loopback listener closes an excess socket
and accepts it after the first connection is closed.

The paired Windows 38781 check used loopback IPv4 and IPv6 endpoints
with `net_tcpConnLimit 1` and `sv_tcpConnectionTimeoutSeconds 2`.
Hold a GET without the final blank line. Request `/info.json` on a second
connection, close the first, then reconnect. All eight outcomes matched.
With empty proxy ranges the second IPv6 socket closed without an HTTP
reply. With `::1/128` trusted it returned 200. Both IPv4 attempts and
all four reconnects returned 200. Windows reported either reset or abort
on the rejected socket. Empty sockets and unfinished headers reached EOF
at 2.00 s on stock and 2.00–2.02 s on Rust. Run
`cargo test --locked closes_idle_and_partial_requests`.

On the same TCP endpoint offer the following ALPN lists, first with the
default configuration and then with `+set sv_netHttp2 true` at startup.
All six negotiated HTTP protocols matched. Each connection served
`/info.json`, including an HTTP/2 HEADERS request on stream 1.

| Offered | Default | HTTP/2 enabled |
| --- | --- | --- |
| h2, http/1.1 | http/1.1 | h2 |
| http/1.1 | http/1.1 | http/1.1 |
| No ALPN | HTTP/1.1 without ALPN | HTTP/1.1 without ALPN |

Stock selected TLS 1.2 and Rust selected TLS 1.3. Rust generates an
ephemeral local certificate and accepts TLS on loopback only. Plain
HTTP/1.1 stays available. With local voice enabled and no ALPN, Rust
waits 150 ms for an HTTP method before sending the Mumble greeting.
Slow clients in this case, long-running handlers, HTTP/2 idle timers,
and production certificates are outside this comparison. The Rust
tests trust the generated certificate directly. Run
`cargo test --locked negotiates_tls_http_versions` and
`cargo test --locked multiplexes_http_and_tunnels_voice`.
[Stock listener](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-net/src/TcpListenManager.cpp)

### Proxy-only resource downloads

When `sv_httpFileServerProxyOnly` is enabled, stream files require a peer
address in `sv_proxyIPRanges`. The `resource.rpf` archive is exempt from
the proxy rule. Both paths retain the local session-token check.

Run `cargo test --locked --test native_startup serves_client_configuration_and_archive_for_a_local_session`.
The local process test changes the proxy configuration during a session,
checks the stream bytes, verifies the archive exception, and confirms that
a forwarded header does not replace the connection's peer address.

Windows 38781 and Rust returned the same eight status codes and lengths.
Set the proxy range to `127.0.0.2/32` before startup, enable proxy-only
delivery and serve a client script and a 1900-byte `stream/local_top.ytd`.
Use separate LAN sessions for a direct connection from 127.0.0.1 and a
forwarder connecting from 127.0.0.2. Complete `initConnect` and
`getConfiguration` from the corresponding address before requesting the
two files with that session's token. Repeat with `X-Forwarded-For: 10.1.2.3`.

| Request | Direct | Proxy |
| --- | --- | --- |
| Stream, either header case | 403, 54-byte host denial | 200, 1900 bytes |
| Archive, either header case | 200, 8192 bytes | 200, 8192 bytes |

This verifies the policy only. The stock download bytes differed from the
source stream and the advertised archive digest. Rust served the advertised
bytes. Stock also served the archive without a token from the admitted
address. Rust keeps its token and address checks, including at the proxy.
Forwarding only the file request from a different address fails in Rust.
[Stock file handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/FilesHttpHandler.cpp)

### Convar change listeners

The [driver](../tests/fixtures/convar_watch_driver/probe.lua) and
[observer](../tests/fixtures/convar_watch_observer/probe.lua) exercise named
and raw hash registration and removal in two Lua VMs. All 81 ordered records
and the invalid callback diagnostic matched stock FXServer 38781. The
comparison covers registration order, no-op writes, new variables, preserved
variable spelling, `SetConvarServerInfo`, and anchored name patterns with `*`
wildcards, space and `+` alternatives, and literal punctuation. It also checks
retained raw references, self-removal, nested writes, and NUL truncation.

Callbacks run before the setter returns. They receive the registered convar
name and an empty string as the second argument. `GetConvar` sees the new
value, and `GetInvokingResource` identifies the resource that wrote it.
Console-originated updates, convar access grants, and resource stop cleanup
remain pending.

To reproduce, start the observer and then the driver on stock Windows
FXServer 38781 after setting `audit_existing` to `initial`. Collect the
`WATCH-PARITY|` records and compare them with
`cargo test --locked --test native_startup matches_stock_convar_listeners_across_lua_resources`.

#### Live console variables and replication

Windows FXServer 38781 and Rust matched **31 ordered records** in the
live convar fixture. Two resources exercised console `set`, `setr` and
`sets`, named `SetConvar`, `SetConvarServerInfo`, and named and hash
`SetConvarReplicated`. Both servers published the tested `sets` and
`SetConvarServerInfo` values through `/info.json`.

A read grant restricted the variable to the designated resource.
A console write to the restricted variable updated it without notifying
listeners. A write by the permitted resource notified matching listeners.
An unprivileged listener saw its getter's fallback. Stopping that resource
removed its listener and starting it registered a fresh listener. Both
servers also accepted the tested read grant entered after startup.

An admitted LAN ENet peer received the configured replicated value on join
and then three updates from the console, named native, and hash invocation.
A second peer received the latest values on join. The restricted fixture
variable was absent from those packets. The comparison used OneSync off.
[Fixture and ordered records](../tests/fixtures/live-convars/)

#### Live status and player privacy

Windows FXServer 38781 and Rust matched **12 ordered observations** with
an admitted LAN ENet peer. `/players.json` showed an anonymous record for
unauthenticated requests and returned the peer's ID, name, IP identifier,
loopback endpoint, and an integer ping with a valid token. Header and
percent-encoded query credentials both worked. Rotating the token
invalidated the old one.

After a live `sets` write and a resource stop, `/info.json` changed its
version and resource list. `/dynamic.json` and UDP discovery both reported
the new version and hostname. The matching version observations compare
the relationship between endpoints on each implementation. Advertised
server metadata can produce different hash values between implementations.
After the peer disconnected the roster emptied and the client count was zero.
[Ordered observations](../tests/fixtures/live-public-status/expected.log)

Run `cargo test --locked --test server_administration publishes_live_status_and_protects_connected_player_details`
for the Rust process test. For a live comparison, start the
`admin_owner` fixture on two isolated loopback servers in LAN mode with
OneSync off and configure `set sv_playersToken` privately. The ignored
`drives_public_status_comparison_peer` test reads `FX_ADMIN_TCP`,
`FX_ADMIN_UDP`, and `FX_ADMIN_STEPS`. It publishes the network ID to
`joined` and disconnects when the driver creates `drop`.

Rust keeps the token out of Lua, public status, and replicated convars.
The stock probe waits for the reference's periodic roster update. Rust
builds the roster from current local sessions.

#### Public status request policy

Windows FXServer 38781 and Rust matched **152 of 152 observations** for
HTTP status, the rejection body, and connection closure. Rejection returns
HTTP 403 with the body `Nope.` on `/info.json`, `/dynamic.json`, and
`/players.json`. The table assumes an HTTP/1.1 request with keep-alive.

| `sv_requestParanoia` | Headers that cause rejection | Rejected connections closed after the response |
| --- | --- | --- |
| 0 or lower (default 0) | None | None |
| 1 | Nonempty `Via` | None |
| 2 | Nonempty `Via` or `Upgrade-Insecure-Requests` | None |
| 3 or higher | Nonempty `Via` or `Upgrade-Insecure-Requests` | Info and players |

The IPv4 loopback comparison sent each of five header sets (neither, Via,
Upgrade, both, and both empty) to each status route, then checked an
unrelated path at each of eight console settings (default, −1, 0, 1, 2,
3, 4, and invalid after 4). Four additional requests checked empty,
whitespace-only and duplicate header values. Fourteen requests checked
signed decimal prefixes and integer conversion by sending Via and Upgrade
separately after each setting of `2suffix`, `0x2`, `+2`, `2147483648`,
`-2147483649`, `4294967298`, and `9223372036854775808`. A duplicate
header uses its first value.

The six IPv6 observations used a separate LAN-mode listener on `::1`.
At level 1, a Via request to `/dynamic.json` returned 403, a clean
request on that same connection returned 200, and a fresh connection from
the blocked address received no HTTP response. With
`set sv_proxyIPRanges "::1/128"` configured at startup, the fresh
connection received 200. Blocks last for the lifetime of the process.
IPv4 loopback and configured proxy addresses are exempt from the TCP
block and remain subject to HTTP rejection.

Of the 152 observations, 134 also matched the `Connection` field value.
In the 18 level-3-or-higher forced closures, stock sent
`Connection: keep-alive` before closing the socket. Rust sends
`Connection: close` before closing it. The comparison used HTTP/1.1
requests on the server host with no game clients admitted.

To reproduce, start each runtime with identical LAN-mode endpoint settings
and no custom resources. Set each level through the console while the
server runs. Use a fresh HTTP/1.1 TCP connection and
`Connection: keep-alive` for each matrix request. Read the full response,
then check for EOF. Restart each runtime between IPv6 configurations and
reuse the initial rejected socket for a clean request before testing a
fresh connection. The Rust socket tests are available through
`cargo test --locked server::status::tests`.

[Stock HTTP policy](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InfoHttpHandler.cpp) · [Stock TCP listener](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-net/src/TcpListenManager.cpp)

### Resource key-value storage

All 15 inventoried resource KVP bindings are available at Lua startup.
The Windows comparison with FXServer 38781 matched 55 observations across
typed reads and writes, NUL termination and binary values, missing keys,
deletion, iterator snapshots and slot reuse, cross-resource isolation,
and reopening flushed values in a second server process. The numeric
cases include integer and float argument slots, integral float storage,
and negative-zero normalization. [Server KVP handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerKVScriptFunctions.cpp) · [Pinned MessagePack float encoder](https://github.com/msgpack/msgpack-c/blob/8824c626b4c05698ec94ed77ababd64457f5574e/include/msgpack/v1/pack.hpp#L1055-L1073)

Rust opens an SQLite database on the first KVP operation, in
`db/<sv_kvsName>/kvp.sqlite3` relative to the server configuration directory.
The startup probe confirmed that a Lua assignment before the first KVP call
selects the database and that later assignments keep the open database.
The running server owns that database exclusively for the lifetime of the
KVP store, following stock's single-owner database model. Maintenance with
a separate SQLite connection requires a stopped server. The bounded read
cache is shared by the resource VMs and invalidates the affected key after
a successful write or deletion, including the no-sync variants.
The store also reuses the most recent small prefix snapshot across search
handles. A write or deletion under that prefix invalidates the cached
snapshot for the next search. Open handles continue to enumerate the keys
captured when they were opened.
Small no-sync writes and deletes append one checksummed record to
`kvp.redo-v1` in the same directory. The OS receives the record before the
native returns. Reads and new prefix searches include pending changes.
An explicit flush synchronizes the journal file before returning. SQLite
uses FULL synchronization for its own commits. The journal holds up to
1 MiB. A full journal, a synchronous mutation or an orderly shutdown applies pending keys in one
SQLite transaction. Records larger than the journal limit go straight to
SQLite after pending records are committed. On reopen, complete records
are replayed and an incomplete trailing record is discarded. A complete
record with an invalid checksum reports an error. After an interrupted
shutdown, keep the whole database directory together and run this version
once before opening it with an older release or SQLite maintenance tool.

The [recovery probe](../tests/kvp_recovery/probe.lua) matched 13
observations over three launches of each server. Set `recovery_phase` to
1, 2 and 3 on successive launches of the same server directory. Terminate
the process after each `KVP_RECOVERY_DONE_<phase>` marker. Both servers
recovered an unflushed insert, overwrite and deletion with the same
types and enumeration order. They also agreed after a synchronous
overwrite, a flushed delete and a later unflushed insert. Each of 2,000
distinct integers written before the flush was checked after process
termination and restart, yielding a checksum of 2,001,000. The updated
Rust release passed the same restart sequence with its first phase run
by the previous SQLite-based release. Power loss and live resource restart
remain untested.

#### Stock KVP import

Stop both servers. Copy the entire stock database directory containing
`CURRENT`, including its logs, and back up the Rust destination. If Rust
was interrupted with pending redo records, access KVP once in Rust and
shut down cleanly before importing. From the repository root, run these
commands with an isolated Python environment:

```sh
python -m pip install rocksdict==0.3.29
python -B -m unittest discover -s tests -p test_stock_kvp_import.py
python tools/import_stock_kvp.py <stock-copy> <rust-root>/db/<sv_kvsName>
```

The importer opens the copy read-only and copies each default-family
`res:` key and its stored bytes into SQLite in one transaction. Other
namespaces are skipped. Existing identical pairs are counted. A differing
value for the same key aborts the transaction and leaves the existing
store intact. The optional Python dependency is only used for import.

The four optional tests use temporary RocksDB stores. They check raw
resource bytes, namespace filtering, repeated imports, conflict rollback,
pending journal preservation and destination containment. On 2026-12-12
a separate Rust-only round trip copied eight Lua-seeded SQLite records
through RocksDB into a fresh store. Both resources reproduced the same
two output lines after each import (eight inserted, then eight unchanged).

On Windows, install the [probe](../tests/fixtures/stock-kvp-import) as
both `import_alpha` and `import_beta`. On FXServer 38781 start both
with `set kvp_import_seed 1`, then stop stock and copy its store.
The first import inserted eight keys. Start both resources on Rust with
the seed convar unset. Both Lua output records matched stock, including
the distinct resource names read from the same key, bytes 128 and 255,
integer -321, float 1.25, and all four prefix results in order. Stop
Rust and repeat the import and readback. The second import inserted zero
keys, found eight identical pairs and again matched both records. A
conflict introduced after deleting the first key rolled back the attempted
reinsertion and retained the seven destination keys.

#### Live resource KVP lifecycle

Windows FXServer 38781 and Rust returned the same nine ordered records
when the console seeded one resource's KVP, stopped and started that
resource, and then restarted it. The fixture checks typed reads, a string
containing a NUL byte, unsynchronized writes and deletes, and the sorted
keys returned by a prefix scan. The stop handler adds an integer and
flushes it. Both subsequent starts read the expected value. A second
resource observes an empty namespace before and after the first stop.
It receives the KVP integer through a local event whose payload comes
from the hash-based binding. Its event and command handlers read back
the values written from the console while the resources are running.

Three additional records verify registry snapshot timing. The observer
calls `GetNumResources` and records the indexed names. A new manifest is
then added and `refresh` discovers it. The old indexes retain their names,
and the first index past the snapshot still returns nil. The next
`GetNumResources` adds one entry and makes the new name visible in the
indexed results.
[Fixture and stock records](../tests/fixtures/live-kvp-lifecycle/)

Run `cargo test --locked --test resource_lifecycle preserves_resource_kvp_across_live_stop_and_restart`
to replay the recorded stock result through the Rust console. For a live
stock rerun, install each Lua script as the server script of a resource
named after the file stem. Start both resources, then send
`set kvp_fixture_round 7`, `kvp_seed`, `kvp_observe`, `stop kvp_owner`,
`set kvp_fixture_round 8`, `kvp_observe`, `start kvp_owner`, and
`restart kvp_owner` on standard input. Run `kvp_snapshot seed`, add a valid
manifest under `resources/kvp_new_resource`, then send `refresh`,
`kvp_snapshot cached`, and `kvp_snapshot refresh`. Capture the lines
beginning at `KVP-LIVE|` before terminating either server.

Process termination is a separate lifecycle case. When given `quit` after
the probe, Rust ran the resource's stop handler once more. Stock exited
without that final handler record.

### Startup native hash dispatch

The original startup comparison covered 87 Lua natives by their pinned hashes.
The dispatcher uses the same implementations as named Lua calls. It
recognizes `ResultAsInteger`, `ResultAsLong`,
`ResultAsFloat`, `ResultAsString`, and `ReturnResultAnyway`. Colshape getters
use `PointerValueFloat` and `PointerValueFloatInitialized` for their float
outputs. Their primary result is included when a result marker requests it.

The dispatcher checks eligible fixed-arity calls on the Lua C stack, with
or without a trailing result marker. Its registry key encodes the 32-bit
native hash, argument shape, and result mode. Without a marker, the low
32 bits of the result yield a signed Lua integer when nonzero and boolean
`false` when zero. Float results use their single-precision bit pattern.
A non-null string result yields `0x7fedcafe`. Other call shapes use the
general Lua dispatcher. String arguments in the tested raw hash,
console-variable and resource-state calls bypass Lua string `__tostring`,
matching stock. The named wrappers retain their normal conversion.

The Windows FXServer 38781 comparison matched all 56 recorded startup
observations. It covered Lua result types and counts, default return slots,
string arguments and nulls, `__data` conversion, shared resource state, and
unknown hashes. The markerless cases include negative and zero convars,
integer truncation, signed float zero, string hits and misses, an extra
argument, and a table with a protected metatable. The probe also checks
a result marker placed before the arguments. Rust tests check five
additional errors against stock messages. [Native argument and result handling](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/include/ScriptInvoker.h) · [Lua invoker](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptNatives.cpp)

```sh
cargo run --locked -- tests/native-invoke.toml
```

To compare with stock, copy `tests/native_invoke/hash_probe` into its
resources directory. Set `mixed` to `-17suffix` and `decimal` to `1.25`
before `ensure hash_probe`, then compare the `HASH-PROBE` records.

The extended probe covers the 27 additional hashes. Its 58 recorded
observations matched between Windows FXServer 38781 and the Rust release
build. It checks metadata and paths, binary resource file round trips,
convar and status setters, typed KVP operations and result coercion, and
bcrypt hashing and verification. In a separate observation, stock crashed
when a completed KVP search handle was reused after closing it. Rust returns
`nil` for a closed handle. The shared probe ends iteration after closing
the handle.

Run `cargo test --locked invokes_startup_mutations_and_reads_by_hash` for
the isolated Rust test. To compare both executables, copy
`tests/native_invoke/hash_extended_probe` into the resources directory of
each temporary server instance. Run `ensure hash_extended_probe` on stock
and set `start_resources = ["hash_extended_probe"]` in the Rust instance's
TOML configuration. Compare the `HASH-EXTRA` rows and check that both runs
emit `HASH_EXTENDED_DONE`. The probe writes a file and resource KVP data
inside each test instance.

Output pointers, vector and object results, and dispatch for the other native
families are tracked in the [roadmap](../TODO.md).

#### Object results through the native bridge

The bridge accepts `Citizen.ResultAsObject2` for the two command enumerators,
`GetStateBagKeys`, `GetStateBagValue`, `GetAllPeds`,
`GetAllVehicles`, `GetAllObjects`, and `GetGamePool`. The named functions and the hash
dispatch use the same Lua representations. The legacy `ResultAsObject()`
contributes no marker, as on the reference.

The startup probe matched **15 ordered Windows FXServer 38781 records**.
It checks command owner and arity, an empty result for a missing resource,
state bag map values including an embedded NUL, missing entries, empty
ped and vehicle lists, implicit result words, and type mismatch diagnostics for
string, vector, and object markers. A separate local replication test
verifies that the populated ped and vehicle tables match the named queries.
Vector-producing natives and the pinned aliases are tracked separately.
[Fixture and stock records](../tests/fixtures/native-object-results/)

### Live colshape events

The server samples supported OneSync clones with decoded coordinates every
50 milliseconds while shapes exist. Lua receives `onColshapeEnter(entity,
shape)` and `onColshapeExit(entity, shape)` with the script entity handle and
numeric shape ID. Movement, entity type filters, and disappearance change
membership. A resource stop frees the resource's shapes. Deleting a shape
during callback dispatch also invalidates pending events for that shape
generation.

The [pinned FXServer entity feed](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ColshapeEntityFeed.cpp)
samples entity positions and forwards enter and exit callbacks. Rust runs
shape comparisons from the script tick and caps one pass at 4,096 transitions.
The current feed uses the decoded clone position for players, peds, cars,
and bikes. Attachment-relative positions remain open.

On Windows, FXServer 38781 and Rust each received four matching callbacks
from two GTA V Legacy build 3889 clients in fixed-slot OneSync sessions.
Each client moved its player ped into and then out of an 8-meter sphere.
The Lua fixture verified that each callback carried the matching player
ped handle and sphere ID. The event order matched on both servers.

Install `tests/fixtures/onesync_colshape_events` on both servers, enable
OneSync with fixed slots, and disable population. On stock, place
`src/server/client_resources/spawn.lua` in the fixture resource and load it
before `client.lua`. Rust serves its local spawn resource when `local_game`
is enabled. Start the fixture, connect two Legacy build 3889 clients to each
server in turn, and compare the ordered `COLSHAPE-PROBE|` lines through
`complete`.

Run `cargo test --locked replicated_positions_drive_colshape_lua_events_and_owner_cleanup`
to feed automobile clone updates into two Lua resources. The test checks
vertical movement across a sphere, the raw type filter, exit after
disconnect, and cleanup when the creating resource stops.

### Colshape natives

The startup runtime shares a collision shape registry across Lua resources.
It supports circle, cuboid, cylinder, polygon, rectangle, and sphere geometry,
including creation, deletion, type tests, geometry lookup, point containment,
and entity-type filters. All 23 bindings are available by name and hash.

The Windows FXServer 38781 comparison matched 72 ordered observations and
two completion records across two resource VMs. It covered boundary inclusion,
missing IDs, mismatched getters, float output slots, table and MessagePack
polygon data, ID recycling, signed zero, and cross-resource visibility.
Stock returns integer `1` for true and boolean `false` for false in the tested
bool results. Successful deletion preserves the stock integer sentinel
for this declared-void native. The reference handlers are in
[ColshapeScriptFunctions.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ColshapeScriptFunctions.cpp).

Run the local reproduction with `cargo test --locked --test native_startup matches_stock_colshape_results_from_two_lua_resources`.
On stock, copy the `tests/fixtures/colshape_parity` and
`tests/fixtures/colshape_parity_observer` directories into the stock
server's resources directory. Start `colshape_parity` and then
`colshape_parity_observer`. Compare the lines starting at the
`colshape-parity ` marker against `tests/fixtures/colshape-stock.txt`.

The Rust registry accepts at most 1,048,576 live polygon vertices across
resources to bound geometry memory outside Lua. Live entity tracking,
enter and exit events, and resource-stop cleanup await the event and
lifecycle integration.

### FormatStackTrace

The named binding and hash `0xd70c3bca` format supplied frames before the
active startup Lua frames. Output uses the stock color codes, resource
paths, function names and line numbers. Repeated calls with a supplied
object are suppressed within a script load. A null raw argument still
walks the current stack, and the next script load resets suppression.
The [pinned stack formatter](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ScriptHost.cpp)
and [Lua stack walker](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua)
define the reference behavior.

The Windows FXServer 38781 comparison matched nine ordered results by
type, return count and string bytes, including supplied frame lists,
non-array MessagePack, a null payload, and the markerless raw return.
Run `cargo test --locked startup_stack_trace_matches_stock` or
`cargo run --locked -- tests/format-stack-parity.toml`. On stock, copy
`tests/fixtures/format_stack_trace` into the resource directory and start
it. The normalized reference is recorded in
`tests/fixtures/format-stack-stock.txt`.

The fixture exercises startup Lua frames. Scheduled callbacks and
cross-runtime frames remain pending. For externally supplied frames,
Rust defaults an omitted line to zero and bounds the formatted trace
by the Lua VM memory limit.

### Legacy host ID

`GetHostId` and canonical hash `0x5F70F5A3` read the current legacy host
from the player registry. The ID is a decimal string. Binding the host
entry to its session lifetime clears the lookup when that session ends
and prevents reused player IDs from reviving an old host.
[Pinned player native](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp)

With no connected host, Windows FXServer 38781 and Rust matched all
three Lua calls and the completion marker from
`tests/fixtures/legacy_host_id/`. The named call and the hash with
`ResultAsString` each return one nil. The default hash call returns
one false. Run the same resource on stock with OneSync disabled and
use `cargo run --locked -- tests/legacy-host-id.toml` for Rust.

Four more records matched during legacy host migration with two admitted
loopback ENet peers on each runtime. The Lua name and string-result hash
agreed when the first peer was elected, when it disconnected and the host
cleared, and when the second peer took over with a different net ID. Run
with `host_probe_live=1`, OneSync disabled, and room for two clients. Set
`FX_ADMIN_TCP` and `FX_ADMIN_UDP` to the loopback listeners and run
`cargo test --locked --test server_administration drives_host_id_comparison_peers -- --ignored`.
Compare the `HOST-ID-LIVE|` lines. The Rust transport regression also
checks host cleanup after shutdown.

### Player roster

`GetNumPlayerIndices` refreshes a server-wide snapshot of connected players.
`GetPlayerFromIndex` reads that snapshot, returns the network ID as a Lua
string, and returns nil for a missing index or an expired connection. A later
occupant of the same network ID gets a separate lifetime. `DoesPlayerExist`
and `GetPlayerName` query the current connected sessions. All four bindings
also support their pinned hashes. The reference handlers are in
[PlayerScriptFunctions.cpp](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp).

On Windows FXServer 38781 and Rust, ten typed observations and two completion
records matched through the empty and single-client stages. With two live
GTA V Legacy 3889 clients, the Rust OneSync server also reported both players
and cleared both departed players from existing snapshots and direct lookups.
The session test covers reuse of a released slot. The live reconnect stage
remains open.
The stock OneSync run reached HTTP admission for both clients, which remained
without connected network IDs during that run.

The Lua VM supports `CreateThread`, `Wait`, `SetTimeout`, and `ClearTimeout`
to sample the roster after startup. Scheduled threads share the owning
resource's instruction budget per tick. The scheduler uses a 15 ms minimum
between resumes and returns opaque timer handles. The broader roadmap covers
resource stop and restart, scheduler boundary traces, and player events.
The `tests/fixtures/roster_scheduler_parity` resource matched six ordered
records and its completion marker on Windows FXServer 38781. It exercises
timer cancellation, thread creation, `Wait()`, `Wait(0)`, and a timeout
scheduled from inside the resumed thread.

For a live comparison, copy `tests/fixtures/player_roster_parity` to the
resource directory of each server. Add it to the Rust local OneSync preset
and `ensure player_roster_parity` on stock with the same game build. Start
two GTA V Legacy 3889 FiveM clients. Connect them one at a time, disconnect
them one at a time, and then reconnect one client. Wait for the
`stage-N-complete` record after each transition. Compare the `player-roster`
records after removing server log prefixes and trailing whitespace.
The fixture reports Lua types and consistency checks for player IDs and names
so comparisons can use different network IDs and display names.

### Player administration

`SetPlayerName` updates the registry immediately for connecting and admitted
players. It truncates the input at the first NUL, limits the remaining input
to 200 bytes, and then repairs malformed UTF-8. A successful rename returns
Lua number `1`. Missing players, empty names, and names that are unchanged
after normalization return `false`. The deferred server event
`onPlayerNameChanged` carries a numeric source, the old and new names, and the
calling resource. Admitted players also receive the client event.

`DropPlayer` accepts admitted players. It defaults an empty reason to
`Dropped.` and sends the reason in an out-of-band error packet. While the
synchronous `playerDropped` handler runs, the player remains available to
lookup natives. Its arguments are the reason, the calling resource, and
drop code `1`. A recursive drop of the same player returns the stock
success value without dispatching another event. The registry then removes
the player and reserves the old network ID until transport cleanup finishes.
The connected roster, pending player lookup, and peer notifications use the
same session registry as the other player natives.

Windows FXServer 38781 and Rust matched 34 ordered Lua records with two
admitted loopback ENet peers per server and OneSync disabled. The comparison
also verified the authenticated HTTP roster before and after mutations, the
observer's rename and drop packets, and delivery of both drop reasons to the
target peers. The named and hash entry points were exercised on each
runtime. [Fixture and captured records](../tests/fixtures/player-administration/) ·
[Stock player native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp) ·
[Stock name normalization](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/PlayerName.h) ·
[Stock drop lifecycle](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L1027-L1104)

Run `cargo test --locked --test server_administration renames_and_drops_admitted_players_through_lua`
for the Rust process test. For a live stock comparison, copy
`tests/fixtures/player-administration/player_admin_probe` into an isolated
stock resource directory, include the bundled system resources, and
`ensure player_admin_probe`. Set `sv_lan 1` and
`sv_playersToken player-admin-fixture`, bind the test endpoints to IPv4
loopback, and launch with `+set onesync off +set onesync_enableInfinity false +set onesync_enableBeyond false`
before the configuration file. Set `FX_ADMIN_TCP` and `FX_ADMIN_UDP` to
the isolated server addresses and run
`cargo test --locked --test server_administration drives_stock_player_administration -- --ignored`.
Strip stock log prefixes and compare the `PLAYER-ADMIN|` records to the
fixture.

Rust queues `playerJoining` separately from the transport's join
announcement. A mutation initiated inside that event may therefore
reach peers after the original join announcement. BigMode and GTA client
name display remain outside the verified comparison.

### Player identity queries

`GetPlayerGuid` returns the connected session's GUID as a decimal Lua string.
`GetPlayerEndpoint` returns the TCP peer's IP address without a port. Both
lookups return nil for an unknown or disconnected player and raise the
stock native argument error when the player argument is null. The lookup
uses the network ID string and accepts the same numeric prefix as the roster
queries.

The [player identity fixture](../tests/fixtures/player_identity_parity)
records types and consistency checks without printing the player's GUID.
All seven records and both null-argument diagnostics matched between Rust
and stock Windows FXServer 38781 with a real GTA V Legacy 3889 client on each
server. Start the fixture on both servers with that game build and OneSync off.
Wait for `IDENTITY-PARITY|ready`, connect one client over IPv4 loopback,
then disconnect after `IDENTITY-PARITY|connected`. Compare the records and
the two null-argument diagnostics with the
[stock trace](../tests/fixtures/player-identity-stock.txt). Auth-provider
identifiers, tokens, and non-loopback endpoint behavior are pending.

### Player connection metrics

`GetPlayerPing` reports ENet's smoothed round-trip time in milliseconds.
The Lua runtime samples the RTT through the transport service. `GetPlayerLastMsg`
returns the age in milliseconds of the last application message received.
`GetPlayerTimeOnline` returns the elapsed whole seconds from admission to the
most recent message, including the initial game handshake.

An unrecognized or disconnected player returns 0 for ping and online time
and 2147483647 for last message age. The [live fixture](../tests/fixtures/player_connection_metrics)
compares the named and raw hash calls with a GTA V Legacy 3889 client over
IPv4 loopback in legacy mode. As the timings vary with traffic and scheduling,
the fixture compares integer types, ranges, and online time progression. All
eight records and the null-argument diagnostic matched Windows FXServer 38781.
Start the resource, connect at `CONNECTION-METRICS|ready`, and disconnect
after `CONNECTION-METRICS|progress` to reproduce the [stock trace](../tests/fixtures/player-connection-metrics-stock.txt).
### Player ENet peer statistics

`GetPlayerPeerStatistics(playerSrc, peerStatistic)` and hash `0x9A928294`
read the live session's ENet snapshot. Indices 0 through 7 select loss,
loss variance, loss epoch, smoothed RTT, RTT variance, last RTT, last RTT
variance, and throttle epoch. Loss and variance use ENet's 65,536 scale.
RTT and epoch values use milliseconds. The epoch fields track updates
against the server clock. `GetPlayerPing` reads the same smoothed RTT.
[Pinned Lua handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp) · [Stock ENet fields](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServerNet.ENet.cpp)

A missing player returns zero before checking the statistic. A player in
admission has zero-valued statistics and receives the same range error as
an active player. An omitted index selects 0. Stock uses the low byte of
the native argument, so 259 and -253 select the RTT. The named Lua wrapper
returns an integer. A zero result from the unmarked hash call is Lua
`false`. A null source and invalid indices on present players raise the
native diagnostics.

Windows FXServer 38781 and Rust each ran the same fixture with an admitted
loopback ENet peer across two snapshots scheduled 11.35 seconds apart. The comparison
checks 67 Lua records, including values, result counts, diagnostics and
markers. It checks the sampled RTTs, variances, and epochs by their types
and relationships because they depend on timing. On stock, the observed
loss and throttle epochs advanced by 10,023 ms and 11,096 ms respectively.
The initial loopback captures recorded zero loss and loss variance.
A later Rust release run recorded loss 282 and variance 564 during shared-host
tests. The process test checks the live counters against the ENet scale. It
compares both invocation paths, checks that the unmarked hash encodes the
sampled loss as false for zero and an integer otherwise, checks the RTT
aliases against `GetPlayerPing`, and verifies both epochs advance. Both
runtimes capture errors with `pcall` and compare their types and exact native
diagnostics.
[Stock capture](../tests/fixtures/peer-statistics/stock.log)

The transport extends the existing batched ping update at admission and
on the network maintenance tick. Each session stores eight 32-bit ENet
values in one optional snapshot. The tick adds seven counter reads per
connected player and retains the same registry lock and cadence. The
vendored, MIT-licensed `rusty_enet` 0.4.1 adds four read-only accessors for
the existing epoch and last-RTT fields. The game transport supplies a
monotonic server-uptime clock to ENet.
[Upstream crate revision](https://github.com/jabuwu/rusty_enet/tree/226e6ad303f5b1b4dd4887f3068b7be31b7f3f2e)

Run `cargo test --locked --test server_administration snapshots_peer_statistics_for_lua_over_an_admitted_enet_peer`
for the Rust process comparison. To repeat the stock capture, install the
same Lua fixture as an ordinary resource, copying `manifest.lua` as
`fxmanifest.lua`. Run build 38781 in legacy LAN mode with TCP and UDP bound
to the same loopback address, set `FX_PEER_STATS_ADDRESS` to that address,
and run `cargo test --locked --test server_administration drives_peer_statistics_comparison_peer -- --ignored --exact`.
Capture the `PEER-STATS` records from the stock console.

### Player session identifiers

The local session exposes one identifier derived from its validated TCP peer
address. `GetNumPlayerIdentifiers` returns one for that connected player and
zero for unknown or disconnected sessions. `GetPlayerIdentifier` uses a
zero-based index and defaults to the first identifier. `GetPlayerIdentifierByType`
selects the first identifier with the case-sensitive prefix, including the
empty prefix. Account-backed identifiers and token providers remain pending.

Use the [fixture](../tests/fixtures/player_session_identifiers) with a real
GTA V Legacy 3889 client over IPv4 loopback in legacy mode. Connect at
`SESSION-IDENTIFIERS|ready` and disconnect after `SESSION-IDENTIFIERS|progress`.
The [stock trace](../tests/fixtures/player-session-identifiers-stock.txt)
covers named and hash calls, index defaults and bounds, prefix matching,
NUL truncation, and results after disconnect. All nine records and both
null-argument diagnostics matched Windows FXServer 38781.

### Authenticated player tokens

`GetNumPlayerTokens` (`0x619E4A3D`) reads the size of the connected client's
token vector. `GetPlayerToken` (`0x54C06897`) uses a zero-based signed index
and returns a null string pointer outside the vector bounds. The stock
license identity provider appends entries in order from the `hw` array
in the verified entitlement. This vector is distinct from the server-generated
connection token used for the ENet handshake.
[Pinned native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/PlayerScriptFunctions.cpp#L142-L157) ·
[Pinned identity provider](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/LicenseIdentityProvider.cpp#L34-L66) ·
[Pinned admission flow](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp#L628-L795)

Stock build 38781 returned one Lua integer `0` for the count on both an
admitted LAN session and an absent player. Its token query returned one Lua
`nil` for index zero, a negative index, a large out-of-range index, and
omitted or explicit nil indices in both contexts. A numeric player source
gave the same count as the string source through the named entry point.
Omitting the source or passing nil raised `Argument at index 0 was null.`
The capture contains 25 return rows, four normalized diagnostics, and two
markers. [Stock capture](../tests/fixtures/player-token-availability/stock.log)

A signed FiveM client joined Windows FXServer 38781 on loopback with
`sv_lan 0` and GTA V build 3889. A control admission request without a
ticket was rejected. Both joins returned six tokens through both count
entry points. Index zero returned a nonempty string and matched between
the named and hash call. The named call returned nil at index -1 and at
index six. The capture records counts and boolean comparisons only.

To reproduce, install the [probe resource](../tests/fixtures/signed-player-token/signed_player_token_probe)
as `signed_player_token_probe`. Set `sv_lan 0` and empty master settings,
bind TCP and UDP to the same loopback port, and use GTA V build 3889.
Provide the registration key through a temporary configuration outside
the repository. Connect a signed-in test client, disconnect, and connect
again. Compare the `SIGNED-PROBE|` records with the
[stock capture](../tests/fixtures/signed-player-token/stock.log). The
token count may depend on the test identity.

Rust now verifies [signed test tickets and account identifiers](server-audit-comparisons.md#signed-providers-and-registration)
with an operator-pinned public key. An issued Rust identity, hardware
token storage, full token ordering and post-disconnect token cleanup
remain unverified.

Install the [probe resource](../tests/fixtures/player-token-availability/player_token_probe/)
on Windows FXServer 38781. Bind TCP and UDP to the same loopback port,
set `sv_lan 1`, disable public listing and OneSync for the fixture, and
start `player_token_probe`. The driver admits two ENet peers without an
entitlement. The second peer runs the client command, which checks
`DoesPlayerExist` server-side and sends a boolean completion event.

```powershell
$env:FX_PLAYER_TOKEN_ADDRESS = '127.0.0.1:46601'
cargo test --locked --test server_administration drives_stock_lan_player_token_queries -- --ignored --exact
```

Compare the ordered `PLAYER-TOKEN|` records with the stock capture. The
fixture redacts string payloads and numeric values other than zero.

### Player state bag name lookup

`GetPlayerFromStateBagName` checks the case-sensitive `player:` prefix, reads
the numeric network ID, and resolves it through the connected session
registry. It returns an integer network ID or zero. The lookup works before
any key exists in that bag. State bag storage, replication, and change
handlers remain pending.

The [fixture](../tests/fixtures/player_bag_lookup) checks the named and hash
calls against a live GTA V Legacy 3889 client over IPv4 loopback. It covers
prefix matching, whitespace, an explicit positive sign, a numeric suffix,
NUL truncation, and lookup after disconnect. Connect at `PLAYER-BAG|ready`
and disconnect after `PLAYER-BAG|progress` to reproduce the
[stock trace](../tests/fixtures/player-bag-lookup-stock.txt). All seven
records and the null-argument diagnostic matched Windows FXServer 38781.

### Player camera, focus, and voice positions

`GetPlayerCameraRotation`, `GetPlayerFocusPos`, and
`NetworkGetVoiceProximityOverrideForPlayer` are available by name and hash.
They read the player clone through the shared OneSync world. Rotation reports
the camera's X and Z in radians, with Y set to zero. Focus follows the player
in normal mode, uses the absolute position in free camera mode, and adds a
relative offset in offset mode. The player position follows the current
vehicle when available. Voice proximity uses the player's override position
until a sync update clears it.

One admitted loopback ENet peer with a live player clone produced all 32
matching [records](../tests/fixtures/player-sync-positions/expected.log) on
Windows FXServer 38781 and Rust. The comparison covered unknown players,
admitted players before clone creation, clone defaults, position updates,
free camera, relative camera offsets, movement with that offset, and reset.
The named wrappers and hashes with `Citizen.ResultAsVector()` each returned
one `vector3`. The fixture also compared untyped hash results, including the
stock sentinel integer when the first vector component was nonzero. The Rust
test replayed both 13-bit and 16-bit object ID layouts. Actual GTA client
camera behavior, occupied-vehicle focus, and older game-build layouts for the
voice node remain unverified.

Run `cargo test --locked exposes_player_sync_positions_through_clone_updates`
for the Rust replay. To repeat the stock comparison, start the
[`player_sync_probe`](../tests/fixtures/player-sync-positions/player_sync_probe)
resource on an isolated loopback stock server with LAN admission, OneSync,
and GTA V build 3889. Set `FX_PLAYER_SYNC_ADDRESS` to that server's loopback
address and run `cargo test --locked drives_stock_player_sync_positions --
--ignored --nocapture`. Use the
[pinned native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp)
and [sync nodes](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h)
for the reference implementation.

### Player protection and team

`GetPlayerInvincible`, `GetPlayerMaxArmour`, `GetPlayerMaxHealth`, and
`GetPlayerTeam` read the accepted player game-state node through the same
player ID conversion as the position queries. Missing players, admitted
players without a clone, and a clone before its first player game-state
node expose zero or false. A parsed node without custom limits sets both
limits to 100. On GTA V build 3889, FXServer 38781 consumes 16 bits for
custom health and 12 bits for custom armour despite the pinned source's
13-bit health read. Team is a six-bit value.

The player sync fixture adds 32 protection and team records. It observes
43,210 health, 1,614 armour, team 37 and the invincibility bit with an
admitted player clone. Unrelated clone updates preserve the game state.
The next player game-state update clears invincibility, resets both
limits to 100, and sets team 63. The named invincibility query returns Lua
integer 1 or boolean false. Its hash with `Citizen.ResultAsInteger()`
returns 1 or 0. For the other three queries the named and typed hash
results are integers, while zero is boolean false through the untyped
hash. The fixture compares all three entry forms with both Rust clone ID
widths. Older game-build layouts and GTA client gameplay effects remain
unverified.

### Player gameplay modifiers and free camera

The five modifier queries return a Lua float by name and with `Citizen.ResultAsFloat()`.
Through an untyped hash call they return the float's 32-bit word, or boolean false
when the word is zero. Super-jump and free-camera flags return integer 1 or
boolean false by name. Their typed integer hashes return 1 or 0. Free-camera
mode includes both an absolute camera and the relative offset mode.

The expanded player sync probe matched 120 ordered records against Windows
FXServer 38781 with one admitted ENet peer and both Rust clone ID widths.
It adds 56 records for the seven new natives, including missing and pre-clone
players, zero values before the first game-state node, custom modifier values,
retention through camera and position updates, and reset. The defence scales
and the two optional damage modifiers use their quantized wire values.
The Lua fixture records exact float words. The decoded values follow the
reference executable's scaled multiplication, including observed one-bit
rounding differences from a divide-then-multiply calculation. GTA client
gameplay effects and older build layouts remain unverified.

Use the [player sync comparison](#player-camera-focus-and-voice-positions)
with the [expanded fixture](../tests/fixtures/player-sync-positions/).

### Local Lua events

The startup Lua host supports `AddEventHandler`, `RemoveEventHandler`, and
`TriggerEvent` across resources. `CancelEvent`, `WasEventCanceled`,
`RegisterResourceAsEventHandler`, and `TriggerEventInternal` also work through
their pinned hashes. Each destination receives its own MessagePack-decoded
arguments. Local delivery sets `source` to an empty string and restores the
previous value afterward. Nested events have separate cancellation state.

The Windows FXServer 38781 probe matched 29 ordered observations and one
completion record. It covered binary strings, mixed tables, argument holes,
numeric types, handler removal, errors followed by successful handlers,
wildcard delivery, cancellation, and named and hash return slots. Both
servers reported the deliberately failed callback. The Rust error log uses
its regular Lua traceback formatting. The pinned behavior is in the
[event natives](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/EventScriptFunctions.cpp)
and [resource event dispatch](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceEventComponent.cpp).

Run `cargo test --locked --test native_startup matches_stock_local_events_across_lua_resources`
or `cargo run --locked -- tests/local-event-parity.toml`. On stock, copy
`tests/fixtures/local_event_observer` and `tests/fixtures/local_event_driver`
to the resources directory and start the observer before the driver.
Compare normalized `local-event` records to
`tests/fixtures/local-event-stock.txt`.

The Rust host bounds MessagePack payloads to 1 MiB and bounds nested
payloads and recursive dispatch. A yielding handler resumes in its owning
VM. Stop removes its event routes and pending work. Local delivery supports
vector and callable values. Network delivery remains pending.

### Resource exports and function references

The startup Lua host supports `server_export` metadata and Lua
`exports(name, callback)` registration. Exports cache resolved functions in
the caller's resource VM and transfer arguments and results through
MessagePack. The native bindings for `GetInvokingResource`,
`DuplicateFunctionReference`, and `DeleteFunctionReference` also work by
hash. The caller context is restored after each nested call. The reference
format uses the owning resource, its Lua instance ID, and the callback ID.
Duplicating a live reference increments its count. Deleting its last copy
releases the callback.

The Windows FXServer 38781 probe matched 27 ordered observations and one
completion record. It covered binary strings and table copies, nested VM
calls, Lua return counts, the export cache, raw MessagePack invocation,
and shared reference counts across named and hash calls. The missing
export, missing runtime, and failed callback diagnostics were checked
separately. Rust prints its regular Lua traceback. The reference behavior
is defined by the [function reference handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/RefScriptFunctions.cpp)
and [Lua export wrapper](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua).

Run `cargo test --locked --test native_startup matches_stock_exports_and_function_references`
or `cargo run --locked -- tests/export-parity.toml`. On stock, copy
`tests/fixtures/export_parity_provider` and `tests/fixtures/export_parity_driver`
to the resources directory and start the provider first. Compare the
normalized `export-parity` records to `tests/fixtures/export-stock.txt`.

The bridge accepts canonical reference identities and bounds payload
bytes and recursion. Yielding exports can transfer callable and vector
arguments and results. The caller must be in a scheduled coroutine when
the provider yields. A stopped provider invalidates existing callable
references and cached exports. A fresh lookup can resolve the next VM.

## Live resource lifecycle and script hosting

The standard-input console exposes `refresh`, `start`, `ensure`, `stop`
and `restart`. Resource categories expand in name order. Refresh retains
entries for resource directories that disappeared from disk. If the same
resource name moves to another path, refresh stops the original instance
and replaces its registration. The status route follows the started
resource list. Local client asset packages still load at server startup.
[Pinned server commands and refresh](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp) · [Pinned scanner](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResourceList.cpp)

The dependency loader starts providers before their dependants and stops
dependants before their providers. A cyclic edge to a resource that is
already starting satisfies that edge. The loader retries deferred dependants
before the provider leaves `starting`. Restart starts the requested resource
again. Its stopped dependants remain stopped until requested. Discovery
order determines the Rust selection among competing alias providers.
Admission checks the manifest game and version, server build, OneSync,
enforced game build, and the Rust-dispatched native hashes.
[Pinned dependency loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp)

`onResourceStarting` can reject startup. Observers see `starting` during
the immediate `onResourceStart` event and `started` during the immediate
`onResourceStop` event. The server-specific start and stop events run on
the scheduler turn after the transition. Factory registration works through
the named Lua binding and hash `0x285B43CA`. Startup waits for build-task
completion and reads generated Lua after success. A failed build leaves
the resource stopped. Stopping the provider unregisters its factories.
[Pinned resource state machine](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/Resource.cpp) · [Pinned events](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceEventComponent.cpp) · [Pinned build task gate](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ResourceBuildTasks.cpp)

Run `cargo test --locked --test resource_lifecycle` for the four process
tests covering console transitions, dependencies and admission, deferred
builds, and event and export transfers across a restart. The Rust suite
also checks seven previously recorded scheduler rows, 29 local-event
observations and one completion marker, and 27 export observations and
one completion marker against the stored Windows FXServer 38781 records.

The live comparison ran the same Lua fixtures on authenticated Windows
FXServer 38781 and on Rust. Both ran on IPv4 loopback with OneSync off,
game build 3889, and the same reference
system resources. The stock command driver called `ExecuteCommand` with
an ACE grant scoped to the driver. Rust received the same commands on
standard input. Both granted the build provider permission to write to the
generated resource. The capture preserves Lua record order within each
command phase, selected diagnostic text, and resource membership from
`/info.json`. [Initial ordered records](../tests/fixtures/resource-lifecycle-live-38781.json) · [Ordered records after both fixes](../tests/fixtures/resource-lifecycle-live-38781-after-fixes.json)

| Fixture | Initial matches | Matches after fixes | Observed result after fixes |
| --- | ---: | ---: | --- |
| Lifecycle commands and events | 67 / 67 | 67 / 67 | Category commands, cancellation, visible states, reload after a move, retention after deletion, and status membership matched. |
| Dependencies and admission | 21 / 21 | 21 / 21 | Dependency and cycle order, provider restart, and five rejection diagnostics matched. Both selected `provider_one` in this discovery order. |
| Build-task factories | 11 / 12 | 12 / 12 | Both loaded the generated file, started the waiting dependant while the provider was still `starting`, rejected the failed build, and started it after the factory owner stopped. |
| Callable and vector transfers | 4 / 5 | 5 / 5 | Both completed the export before the local event on startup and after restart, transferred the expected values, and rejected the old callback after restart. |
| Scheduler | 7 / 7 | 7 / 7 | The timer cancellation result, thread handle type, two waits, and nested timeout matched. |

The Rust release at `1e197ed` matched all 112 records across all 14
phases. The supplemental probe matched all 36 records across four phases.
Both servers reported `starting` in the waiting script, accepted
`/gameBuild:3889`, and rejected `/gameBuild:4000` with the same
requirement diagnostic. The tests now assert the previously divergent
provider state and initial completion order. Rust resumes the waiting
caller when the provider completes the function reference. Zero-delay
coroutines become eligible for the shared scheduler turn, whose cutoff
is sampled after queued lifecycle events. [Pinned dependency loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-resources-core/src/ResourceDependencyLoader.cpp) · [Pinned Lua runtime](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp)

Stock admitted the OneSync-constrained resource with its default
configuration. Both rejected it after OneSync was explicitly disabled on
stock.

For a repeat capture, copy the resource declarations and Lua bodies from
`tests/resource_lifecycle.rs` to an isolated resource directory and apply
the commands in fixture order. The scheduler script is
`tests/fixtures/roster_scheduler_parity/probe.lua`. Provide the stock
registration key through `CFX_BENCH_LICENSE_KEY` and use a temporary config
outside the repository. Start stock with `+set onesync off` before the
config, and use the same game build and system resources in Rust. Compare
the prefixed Lua records and the HTTP resource membership at each phase.
These runs exercise the Lua vector and callable wire values. Full CfxLua
primitive behavior remains pending.

### Asynchronous resource discovery from Lua

`ScanResourceRoot` and canonical hash `0x636F097F` schedule an isolated
scan and return one Lua boolean `false`. A callback receives counters,
resource paths and manifest metadata, and structured diagnostics. Scanning
does not start resources or refresh the running registry. The Rust scanner
only reads within the configured resources directory and delivers callbacks
on the owning Lua runtime. It limits each scan to 1,024 directory entries
and 4 MiB of manifest metadata, with up to four concurrent scans.
[Pinned scan handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorScripting.ResourceList.cpp)

The Windows FXServer 38781 gameplay executable exposed the native to an
ordinary resource. Both entry points returned false before the callback.
Both callbacks reported a newly discovered resource, its author metadata,
and a diagnostics array in a simple scan. The stock process crashed during
ordinary-resource callback testing, including a separate attempt launched
from a console command. The broader Rust fixture covers legacy manifests,
warning identifiers, a missing directory, path containment, and nil argument
errors through `cargo run --locked -- tests/resource-scan.toml`. Those
results were checked locally and the full stock comparison remains open.

### Deprecated commerce natives

The five legacy names `CanPlayerStartCommerceSession`, `DoesPlayerOwnSku`,
`IsPlayerCommerceInfoLoaded`, `LoadPlayerCommerceData`, and
`RequestPlayerCommerceSession` retain the behavior measured on Windows
FXServer 38781. Each named and untyped hash call returns false. An integer
result marker returns 0. The named wrapper applies the Lua string
conversion to the player value, and each binding emits its own deprecation
warning once per process.

The [fixture](../tests/fixtures/deprecated-commerce-native/commerce_legacy_probe)
matched 20 return results, the five string conversions, the completion
marker, and five diagnostic texts with no connected players. Run it on
stock as a startup resource or on Rust with
`cargo run --locked -- tests/deprecated-commerce.toml`.
The [normalized stock capture](../tests/fixtures/deprecated-commerce-native/stock.log)
contains the ordered Lua results. The three Ext bindings depend on
Tebex-backed commerce state and remain pending.
[Pinned legacy handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerCommerce.cpp) ·
[Pinned Ext handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerExtCommerce.cpp)

### Unverified listing and ban effects

#### Server listing privacy

The prior Windows FXServer 38781 probe exposed `FlagServerAsPrivate`
(`0x13B6855D`) as a Lua function. The named and canonical hash calls each
returned boolean `false` with the tested boolean argument. Result counts,
additional argument forms, and any local status or listing effect still
need executable evidence. [Pinned privacy declaration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/native-decls/FlagServerAsPrivate.md)

The pinned stock heartbeat starts with `private = true`. It changes that
value to `false` when the configured masters include the default Cfx
ingress. It calls the default ingress after processing the master list
whenever the license token is populated. Loopback-only listeners, LAN mode,
and empty master convars therefore still allow that outbound HTTP request.
The local environment rejected the proposed isolated, license-free launch,
so this audit adds source evidence and the existing Lua result remains the
only executable observation for the privacy native. [Pinned heartbeat implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L966-L1077)

The Rust heartbeat captures its destinations and their privacy values at
startup. Keep the Lua binding pending until a stock test can compare the
heartbeat privacy field before and after the call through an authorized
listing session or a listener with outbound access to the default ingress
blocked. For a local comparison, also capture the Lua return count and
default and coercion cases and check the loopback `/info.json`,
`/dynamic.json`, and `/players.json` responses before and after the same
calls. [Server listing heartbeat](#server-listing-heartbeat)

#### Temporary player ban

The prior Lua probe exposed `TempBanPlayer` as a function. Its named and
hash calls returned false for an invalid player ID.

In a separate loopback LAN test, two ENet peers joined Windows FXServer
38781 with `sv_lan 1`. The named and hash ban calls both returned false
for the admitted target. `DoesPlayerExist` returned numeric 1 immediately,
after 1.5 seconds before the hash call, and after another 1.2 seconds.
The independent peer still saw the target in the HTTP player list.
The default fixture tests LAN admission. The effects on a signed-in
client and on subsequent admission remain unverified. The binding remains
pending.

Install the [temporary ban fixture](../tests/fixtures/temporary-player-ban/temp_ban_probe)
on a loopback-only legacy stock listener and set
`sv_playersToken player-admin-fixture`. Bind HTTP and UDP to the same port
and keep the server running until the driver reports success.

```powershell
$env:FX_TEMP_BAN_ADDRESS = '127.0.0.1:46594'
cargo test --locked --test server_administration drives_stock_lan_temporary_ban -- --ignored --nocapture
```
[Pinned privacy declaration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/native-decls/FlagServerAsPrivate.md) ·
[Pinned ban declaration](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/ext/native-decls/TempBanPlayer.md)

### Lua resource start and stop

`StartResource` (`0x29B440DC`) and `StopResource` (`0x21783161`)
accept a resource name and return integer `1` for success or boolean
`false` for failure. Both Lua names and canonical hashes use the
same lifecycle as console commands. A successful call updates resource
state before returning. The stock managed names and the calling resource
are protected from direct native stop requests. [Pinned native handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp)

Windows FXServer 38781 and Rust matched 34 normalized records from
`tests/fixtures/resource_control/`. This includes the 32 probe markers
and two null-argument diagnostics. The probe checks missing and managed
resources, self-stop, start cancellation, repeated start and stop,
the state observed from startup scripts, the order of dependency and
lifecycle events, nested calls across resource VMs, and C-string truncation
in a named call. It also checks that stopping a dependency stops its
dependant before the native returns.

Stage the resources from the fixture directory on stock and run
`ensure resource_control` after discovery. Run Rust with
`cargo run --locked -- tests/resource-control.toml`. Compare the
`RESOURCE-CONTROL|` lines after stripping stock console prefixes and
compare one script diagnostic per missing-argument call.
`tests/fixtures/resource-control-stock.txt` stores the stock probe markers
for the startup regression test.

Rust refuses a native stop if it would interrupt an in-progress resource
start or stop, or reach the calling resource through a dependency. Rust
also limits nested native lifecycle calls to 32 and suppresses new starts
during shutdown. Those guards were outside the stock comparison. The
resource scheduler and scanning natives have separate checklist entries.

### Ped mount queries

Windows FXServer 38781 exposes `GetMount` (`0xDD31EC4E`) and `IsPedOnMount`
(`0x43103006`) in both GTA V and RDR3 modes. The named and hash calls
returned one number `0` and one boolean `false`, respectively, for the zero
handle in both modes and for a live server-created GTA V ped. The fixture
recorded eight GTA V call results and four RDR3 call results. No RDR3
mounted-client scenario was exercised.
[GTA V stock capture](../tests/fixtures/ped-mount-availability/stock-gta5.log) ·
[RDR3 stock capture](../tests/fixtures/ped-mount-availability/stock-rdr3.log)

The stock handlers read `GetPedVehicleData()`. The GTA V sync tree always
returns a null pointer for that accessor. In RDR3 the handlers read the
replicated `onHorse` and `curHorse` fields. `IsPedOnMount` reports the
flag, while `GetMount` also requires the referenced horse to resolve to
a valid entity before it returns the script handle.
[Pinned handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp#L2657-L2687) ·
[GTA V sync tree](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/state/SyncTrees_Five.h#L4219-L4222)

Rust has no named mount bindings. The two hash calls used the generic
unmapped-hash fallback, returning zero and false with the respective
result markers. A loopback `initConnect` request for `rdr3` returned
`Client/Server game mismatch: rdr3/gta5`. The two bindings remain
pending until Rust can admit RDR3 clients and read replicated mount state.
[Rust capture](../tests/fixtures/ped-mount-availability/rust-gta5.log)

Install the [probe resource](../tests/fixtures/ped-mount-availability/ped_mount_probe/)
on each server. On stock, bind TCP and UDP to loopback, set `sv_lan 1`
and `onesync on`, then use `set gamename gta5` or `set gamename rdr3` before
`ensure ped_mount_probe`, and capture the ordered `MOUNT-AVAILABILITY|`
records. The GTA V run used game build 3889. On Rust, start the resource
with `local_game = true` and send a form-encoded POST to `/client` with
`method=initConnect`, `name=Mount Probe`, `guid=625335`, `protocol=12`,
and `gameName=rdr3` to reproduce the rejection.

## Reproduce the native parity probe

The [native parity probe](../tests/fixtures/native_parity/) exercises server
identity, hashing, resource enumeration, resource metadata, and console
variable reads.

```sh
cargo run --locked -- tests/native-parity.toml
```

For the same probe on stock FXServer build 38781, place `native_parity` and
`native_parity_stopped` in its resources directory. Run the following server
commands in order.

```text
set fxserver_rust_parity_value "-17suffix"
set parity_decimal "  -12.5suffix"
set parity_hex "0x1.8p+2suffix"
set parity_hex_invalid "0x"
set parity_hex_negative_zero "-0x.z"
set parity_hex_above_midpoint "0x1.00000100000000000001p0"
set parity_hex_below_midpoint "0x1.000002ffffffffffffffp0"
set parity_underflow "1e-60"
set parity_subnormal "1e-44"
set parity_overflow "1e80"
set parity_nan "NaN(payload)"
set parity_infinity "-Infinitytail"
ensure native_parity
```

Capture each server's console output as a separate UTF-8 log. For a matched
registry, create a temporary Rust data directory with `native_parity` and
`native_parity_stopped` inside `resources` and copy the reference build's
`citizen/system_resources` directory alongside `resources`. Copy
`tests/native-parity.toml` there, change its `resources_dir` to `"resources"`,
and pass that copy as the Rust server's configuration path. The probe logs
the Lua type and value of each scenario. It encodes
string values as hexadecimal bytes so their content survives console logging.

```sh
python tools/native_parity.py stock.log rust.log
```

## Verify or regenerate

Use Python 3.11 or newer. The offline check verifies the checked-in snapshot
against its SHA-256 checksum.

```sh
python tools/native_inventory.py
```

For a source check, download the linked `server.7z` and pass its local path.
The extractor checks the archive and four member checksums before comparing
the regenerated CSV. It reads the members as data.

```sh
python tools/native_inventory.py --archive path/to/server.7z
```

Use `--write` with `--archive` to recreate the same snapshot. The archive
commands require a `tar` implementation that reads 7z, such as the one bundled
with Windows. On systems using GNU tar by default, select libarchive with
`--tar bsdtar`.

| File | SHA-256 |
| --- | --- |
| `server.7z` | `f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624` |
| `server-native-inventory.csv` (UTF-8 with LF) | `3f928edee1368f6fad253c00fbf91a08c03c4f27ab1561ba91353d18303bf9f6` |


## Scheduler stack traces

The same probe ran against Windows FXServer 38781 and Rust through the
live Lua scheduler. It calls `FormatStackTrace` in a thread, after a
yield, in a local event before and after a yield, in a timer, inside an
export in a second resource VM, and in the callback through that export.
Three of seven results matched. The initial local event, timer, and
export callback returned nil in both runs. The first thread produced a
trace on both servers, but stock named the scheduler frame `fn` and
Rust used `[global chunk]`. Stock produced traces after the thread and
event resumed, while Rust returned nil. Rust produced a trace in the
export provider VM, while stock returned nil. The run order differed.
The stock console strips colors from trace output. The Rust host does
not provide JavaScript or C# runtime transitions.
[Stock trace](../tests/fixtures/scheduler-stack/stock.log) and
[Rust trace](../tests/fixtures/scheduler-stack/rust.log)

Run the Rust probe with `cargo run --locked -- tests/scheduler-stack.toml`.
Copy the `scheduler-stack` and `scheduler-stack-provider` resource
directories to an isolated stock server. Start the provider first and
capture the `SCHEDULER-STACK|` records from each console.

## Server listing heartbeat

A private Windows FXServer 38781 instance and Rust each sent an HTTP
heartbeat to a loopback receiver. The comparison matched the request
path and content type, the primary listener port in each process, the
privacy flag, the IP override, the host override, the indirect-listing
flag, and the fallback object structure and empty roster. The two
runtimes publish their own server identity and status version. Rust
omits the stock license token convar from the fallback info object and
uses the public player roster so private player identifiers stay out
of the listing snapshot. The controlled comparison used empty servers.
Both executables sent the same legacy UDP datagram from their primary
UDP listeners.
The datagram contained four `0xff` bytes, `heartbeat DarkPlaces` and a
newline.

For an opt-in Rust heartbeat, set an HTTP or HTTPS `sv_master1`,
`sv_master2` or `sv_master3` in the startup configuration and supply
the listing token issued by a registration service through
`CFX_LISTING_TOKEN`. This is a listing token, separate from the
FXServer license key. The server takes master destinations from startup
configuration before resources run. The default Cfx endpoint is used
only when named explicitly. Each heartbeat uses the latest status
snapshot and listing overrides, sends immediately after startup and
repeats every three minutes. The `heartbeat` console command requests an
immediate send. A master configured as a hostname or IP address uses
legacy UDP, with default destination port 30110 when no port is
configured. UDP masters can be used without a listing token. HTTP
requests do not follow redirects.

The local process test `posts_private_listing_heartbeat_with_the_public_status_snapshot`
uses a fixture token, confirms that the fallback data agrees with all
three status routes and checks that the token stays out of them. The test
checks the legacy datagram and source port, and triggers a second HTTP and UDP
heartbeat through the console. Supported Cfx registration and public
listing visibility remain open.

### Public directory observation

On 2026-12-11, stock Windows FXServer 38781 ran on the authorized test
host with a temporary configuration, the host's stock registration key,
TCP and UDP port 30120, and a fresh random marker in both the hostname
and project name. Local `/info.json` returned the marker and reported
`FXServer-master SERVER v1.0.0.38781 win32`. Two snapshots of the public
directory during this run contained no record with the marker.
Inbound reachability from a separate network remains unverified.

To repeat, use a distinct random ASCII hostname marker for each runtime,
check the local build and marker first, then run
`python -B tools/public_listing_probe.py "<marker>"` while that instance
is online. The probe checks the public Cfx directory's length-prefixed
server records. Exit 0 means a record contained the marker, 1 means the
snapshot lacked it, and 2 means the check failed. Record the observation
time. A single negative snapshot cannot establish that registration failed.

The Rust private-heartbeat process test passed on the same host. The
process, user and machine environments supplied no `CFX_LISTING_TOKEN`.
The public stock interface obtains that token through
`ServerLicensingComponent::GetListingToken`. The Rust port still needs
a supported registration integration before its normal public listing
can be verified. No stock or Rust public-listing match is claimed.

## Server entity hash dispatch

The [entity fixture](../tests/fixtures/native_bridge_entities/) declares
seven server hash dependencies. It starts in a local OneSync test world
with no connected client. The Rust test recorded eleven results across
`CreateVehicleServerSetter`, `CreateObjectNoOffset`, `GetEntityOrphanMode`,
`SetEntityOrphanMode`, `SetEntityDistanceCullingRadius`,
`SetPlayerCullingRadius` and `DeleteEntity`. It checks creation with a
coordinate vector, raw 32-bit model and float slots, markerless zero versus
explicit integer zero, invalid inputs, named readback and deferred removal.
The culling test separately applies both overrides to a simulated peer
and checks the resulting clone visibility and squared radii.

Run `cargo test --locked invokes_entity_hashes` and
`cargo test --locked lua_culling_overrides`. The reference contracts are
[server setters](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerSetters.cpp),
[game state handlers](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/state/ServerGameState_Scripting.cpp)
and the [native invoker](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-core/src/ScriptInvoker.cpp).
To compare, start the same fixture under stock 38781 with fixed-slot OneSync
and compare the ordered `ENTITY-HASH|` records. On 2026-12-13, all 11
[reference records](../tests/fixtures/native_bridge_entities/stock-38781.txt)
matched in a fresh stock and Rust comparison. See the [reproduction
steps](onesync-control.md#reproduction).

## OneSync RPC hash dispatch

`Citizen.InvokeNative` dispatches the canonical server hashes for
`SetEntityCoords`, `SetEntityHeading`, `SetEntityRotation`,
`SetEntityVelocity`, `FreezeEntityPosition`, `AddPedDecorationFromHashes`,
`SetPedHairTint`, and `AddBlipForArea`. The named Lua aliases retain their
existing wrappers. The raw decoration hash uses the numeric native argument
path directly. Vector arguments occupy consecutive native argument slots.

The `native_bridge_rpc` fixture matched 26 of 26 Lua result cases on Windows
FXServer 38781 and Rust with fixed OneSync slots and zero connected clients.
Each hash was exercised with scalar arguments, no arguments, and an explicit
integer result marker. The additional cases used a coordinate vector and
strings passed directly to the decoration hash. The area-blip cases compare
positive integer handles because handle allocation varies between processes.
The ENet regression also checks the coordinate-vector and velocity payloads
emitted for replicated entities after a hash call.

Copy `tests/fixtures/native_bridge_rpc` to each server's resource directory,
start it with OneSync enabled, and compare the ordered `BRIDGE-PROBE|` lines
from the two server logs. The last line is the completion marker.

### Original client hashes and pointer outputs

The [alias fixture](../tests/fixtures/native_bridge_aliases/probe.lua)
matched all 40 [stock records](../tests/fixtures/native_bridge_aliases/stock-38781.txt)
on Windows build 38781. Run the same resource on each server with OneSync
enabled and no clients. Compare the ordered `CHECK|` payloads through
`CHECK|DONE`, excluding the final marker from the count.

The three original client hashes for the four Lua aliases returned false
for omitted and scalar arguments and zero for an explicit integer result.
They still returned output slots. An explicit vector result for an unknown
hash returned a zero vector, even with nonzero scalar inputs. These observations
do not establish client execution or add handlers to the server inventory.

The test includes integer and float initializer validation, nil and marker
arguments, numeric strings, repeated pointers, vector outputs and result order
with a false or nil primary value. An untouched initialized float returned
0.0 even in the canonical heading and coordinate calls. The integer in the
hair tint call retained 42. The [pinned Lua runtime](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-lua/src/LuaScriptRuntime.cpp)
checks the float argument and reads the zero-initialized storage. Error text
was compared through `pcall` on the initializer itself. Direct caller locations
and live client side effects remain unverified.

## Local player connection deferrals

Loopback `initConnect` dispatches the server-side `playerConnecting` event
after request validation and before issuing a session token. The temporary
numeric `source` starts at 65,536. Lua can query its player name, GUID,
endpoint and IP identifier. An event cancellation rejects the request,
with the reason supplied by `setKickReason` when present. Deferred
requests stream protocol version 2 progress records, wait for the pending
resources to finish and include handover data in the acceptance reply.
The ENet join carries the temporary ID into `playerJoining(oldID)` with
the final player ID as its numeric `source`.

This follows the pinned [admission path][admission-reference] and
[deferral callbacks][deferral-reference]. The temporary reservation is
released when the HTTP response ends or the client closes the connection.
The local server bounds simultaneous attempts by session capacity and
expires deferrals after 120 seconds. Deferred responses send a null-message
heartbeat when no progress arrives for a second.

The fixture in `tests/fixtures/player_connecting` matched 15 ordered JSON
records across seven HTTP cases on Windows FXServer 38781 and Rust.
It checks immediate acceptance, default and custom cancellation,
immediate handover, deferred acceptance, deferred rejection, and combined
progress and handover from two resources. Each initial callback observed
a numeric temporary source and could read its player name. The comparison
replaces each random acceptance token with a boolean indicating its
presence. The Rust integration test also closes a request during deferral
and verifies that a new request can reuse the same GUID before the
abandoned callback finishes.

Install the `primary` and `secondary` fixture resources, start them in
that order, and use loopback listeners and 12 slots on both servers.
Use GTA V build 3889, legacy fixed-slot OneSync, and disable population.
For stock, enable `sv_lan`. For Rust, enable `local_game` and
`local_onesync` with the regular dictionary. Run
`python -B tests/fixtures/player_connecting/probe.py PORT` once against
each fresh server and compare the JSON documents. Restart the servers
before rerunning with the same test GUIDs. Run
`cargo test --locked streams_connection_deferrals_and_releases_abandoned_requests`
for the Rust cleanup check.

Two live GTA V Legacy 3889 clients per server also matched both
`playerJoining` records after a deferred admission. The fixture checks that
the final `source` is numeric, `oldID` is a string, the IDs differ, and
`oldID` maps to the name returned during `playerConnecting`. It also
checks that the final source resolves to the same player name. Connect
both clients after startup and compare the two `ADMISSION-JOIN|` lines.
Use the normal stock spawn resource or stage the repository's local
`spawn.lua` in a separate client resource when also checking spawn.

Signed Cfx.re admission and full player-registry parity remain open. The
local drop callback is covered by the [player roster fixture](#live-player-roster).

[admission-reference]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/InitConnectMethod.cpp
[deferral-reference]: https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ClientDeferral.cpp

### Live player roster

On Windows FXServer 38781 with two GTA V Legacy 3889 clients, the joining
player was enumerable and had a name during `playerJoining`. The string
argument was the previous ID. The secondary player's normal disconnect
reduced the enumerated roster from two players to one before
`playerDropped`. The player name was still available by ID inside the
callback. After the callback, a console command confirmed that the name
had also been cleared. The callback reported `Disconnected.`,
`__cfx_internal:client`, and code 2.

The first Rust run matched four of the five ordered records. It reused
network ID 2 when the second client rejoined. Stock assigned ID 3. Rust
`2e76a25` separates the OneSync network ID from the reusable client slot.
The retest matched all five ordered records. The returning client received
ID 3 and retained the available fixed slot 127. The stock run used
`onesync on` and the Rust run used fixed slots. The records compare
the Lua roster and the assigned network IDs.

The CLI test sends a voluntary quit with a custom reason through two
ENet peers. It also checks cleanup and code 7 callbacks during server
shutdown. Separate registry tests verify immediate token revocation and
ID wraparound.

Install [the roster fixture](../tests/fixtures/server-administration/roster.lua)
as a server script on both runtimes. Use LAN mode with OneSync on, and start
the repository spawn script as a client script on stock. Connect the
primary 3889 client, then the secondary client started with `-cl2 -b3889`.
Issue `disconnect` on the secondary client, run `roster_after ID` from the
server console, then reconnect the secondary. Compare the `ROSTER|`
lines with the [ordered records](../tests/fixtures/server-administration/roster_expected.log).

```sh
cargo test --locked --test server_administration hides_departing_player_from_enumeration_before_clearing_player_details
```

#### Server-initiated removal with two GTA V clients

On December 9, 2026, two GTA V Legacy 3889 clients ran the server-drop
probe on Windows FXServer 38781 and Rust `4c21fd5`. Both runtimes used
fixed-slot OneSync. All [seven ordered records](../tests/fixtures/server-administration/roster_server_drop_expected.log)
matched. The target received the same reason in its FiveM log. During
`playerDropped`, the target was absent from the roster and its name
remained available. After the callback, the name and loopback IP
identifier were gone. Both HTTP rosters went from two clients to one
and back to two. The returning client received network ID 3.

Use the same roster fixture and start both game clients. With the
secondary client in the game, run `roster_identifiers ID`,
`roster_remove ID`, `roster_after ID`, and `roster_identifiers ID`
from the server console. Reconnect the removed client. The stock capture
enumerated identifiers with the Lua convenience helper. The checked-in
fixture directly uses the same indexed natives and records only whether
the loopback identifier is present. Account identifiers are tracked
with signed admission. [Pinned Lua helper](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/data/shared/citizen/scripting/lua/scheduler.lua)

### Adaptive Card deferrals

After `defer()`, `presentCard` can send a Lua table or serialized JSON in a
version 2 deferral frame. The loopback `submitCard` method uses the pending
connection's token and delivers the parsed JSON and original JSON text to
the resource callback. The token grants a game session only after admission
succeeds.

Windows FXServer 38781 and Rust matched two end-to-end HTTP cases in
`tests/fixtures/admission_card`. A table card accepted the user and
preserved the token in the final reply. A serialized card rejected the
user with the callback's reason. Both cases compared the card JSON,
missing fields, an unknown token, and malformed submission JSON before a
valid submission. The acceptance case also checks the reply to a later
submission with the accepted token.

Install and start `admission_card` on both servers. Use loopback with
`sv_lan` and GTA V build 3889 on stock and `local_game = true` on Rust.
Run `python -B tests/fixtures/admission_card/probe.py PORT` against each
server and compare the normalized JSON. An optional second argument changes
the base GUID for repeated runs.

The same fixture was exercised from the FiveM connection UI with GTA V
Legacy build 3889 against stock Windows FXServer 38781 and Rust. Both
servers displayed the Local admission card with Continue and Decline.
Each server produced one `CARD-UI|no|true` callback and displayed
`Card declined.` when Decline was submitted. Continue produced one
`CARD-UI|yes|true` callback on each server and both clients reached
the GTA V loading phase. The Rust client also spawned. Both HTTP probe
cases still matched with the two-button card.

For the live check, connect to each loopback server and activate Decline.
Reconnect and activate Continue. The buttons can be selected with reverse
Tab navigation and activated with Space. Compare the callback lines with
the client connection messages. The stock acceptance run required a
FiveM client restart after the ticket service rejected the previous
client version. Signed Cfx.re admission remains a separate verification
item.

## Explicit resource tick scheduling

`ScheduleResourceTick` and hash `0xb88a73ad` request a deferred scheduler
pass for the resolved resource. The main loop can service that request
between normal ticks, using the target VM's existing instruction budget
and the scheduler's normal deadline checks. Requests for an already queued
resource coalesce. A stopped resource drops any pending request. The pinned
monitor-mode guard suppresses the request when `monitorMode` exists and differs
from `0`.

The Windows FXServer 38781 probe returned one Lua false for the missing,
self, and cross-resource requests through named and hash entry points.
A caller's zero-delay work and a separate resource's zero-delay work both
remained pending during the call and completed later. Null arguments returned
the same diagnostic through both entry points. The comparison covers ten
observable rows and one completion marker. Scheduler latency and interactions
with additional stock script runtimes remain unmeasured.
[Fixture and capture](../tests/fixtures/resource-tick/)
## Tebex-backed commerce natives

The three Ext natives address the per-client commerce component.
The loader uses the admitted player's Cfx.re identity to request a
package list from Tebex's Plugin API. The query natives read the
component's loaded flag and owned package IDs, respectively. A missing
player reaches the shared native default before any commerce lookup.
An admitted LAN player without a Cfx.re identity has an empty commerce
component and cannot start the package request.
[Pinned native handlers and package cache](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerExtCommerce.cpp#L450-L650) · [Shared client lookup](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/MakeClientFunction.h)

Windows FXServer 38781 with an empty store configuration returned exactly
one Lua `false` for all 20 recorded calls. Both named and hash entry points
were exercised for a missing player and for an admitted LAN ENet peer
without a Cfx.re identity. Each case queried loaded and owned state before
and 200 milliseconds after invoking the loader by both entry points.
Both completion markers were present. These cases required no Tebex requests.
The three Rust bindings remain pending because the loaded and owned
states depend on the authenticated package cache.
[Fixture and normalized stock capture](../tests/fixtures/extended-commerce/)

To reproduce the stock capture, start the probe on a fresh loopback
Windows FXServer 38781 instance with LAN mode enabled, OneSync off, and
the store secret unset. The probe records the missing-player results
at startup. Admit the test peer and run the LAN case with the following
driver, then extract the `EXT-COMMERCE|` rows from the stock log.

```powershell
$env:FX_EXT_COMMERCE_ADDRESS = '127.0.0.1:46600'
cargo test --locked --test server_administration drives_stock_lan_extended_commerce -- --ignored --nocapture
```

The loader is asynchronous. A successful response replaces the owned
package set and marks the component loaded, including for an empty list.
A refresh clears the loaded flag while the request is pending and leaves
the previous package set in place until the next successful response.
The source blocks refreshes during the ten seconds after a successful
update while the component is loaded. Authentication errors, response
parse failures, and retry behavior need executable evidence.

An authenticated comparison requires an authorized private FiveM test
store, its linked game server, a game-server secret supplied through
private configuration, and an admitted test player with a genuine
Cfx.re identity. Use prearranged non-production package ownership so
the test can check one owned and one absent package, as well as an empty
package list. Record only result types, flags, and scenario names.
Measure initial loading, a repeat within ten seconds, a refresh after
the delay, lookup during refresh, reconnect, and failure recovery. A
local HTTP fixture can exercise errors and response decoding on Rust.
The stock package lookup uses the fixed Tebex HTTPS endpoint. Enabling
the secret also activates stock's separate store polling and client
events, so use an isolated authorized test store for stock verification.
[FiveM integration](https://docs.tebex.io/creators/tebex-control-panel/game-servers/fivem) · [Plugin API authentication](https://docs.tebex.io/developers/game-server-api/authentication) · [Private store test mode](https://docs.tebex.io/creators/tebex-control-panel/how-to-create-packages/how-to-test-a-package)

## Configured local admission fields

Four loopback HTTP admissions matched Windows FXServer 38781 on 2026-12-10.
Each row used a fresh server process. The client read the final JSON record
from the normal admission endpoint.

| Pure level | Enhanced host support requested | OneSync | Reply `pure` | Reply `enhancedHostSupport` |
| --- | --- | --- | --- | --- |
| 0 | false | off | 0 | false |
| 1 | false | off | 1 | false |
| 2 | true | off | 2 | true |
| 2 | true | legacy | 2 | false |

To reproduce, use a temporary stock CFG with LAN admission, both endpoints
bound to loopback, build 3889, four player slots and public listing disabled.
Set `sv_pureLevel` and `sv_enhancedHostSupport` as shown and choose the
OneSync mode before executing the CFG. On Rust use `local_game = true`
and the same two values as strings in the TOML convar table. For the last
row enable local OneSync and configure the GTA V dictionary. Send a
form-encoded POST to `/client` with
`method=initConnect&protocol=12&guid=42&name=AdmissionProbe&gameName=gta5&gameBuild=3889`.
Compare the integer and boolean types as well as their values. The OneSync
reply flag was false in the first three runs and true in the fourth on
both servers. Enforcement in the GTA client remains open.

Two additional fresh eight-slot LAN runs used build 3889, pure level 2,
enhanced host support, OneSync off, population off and ScriptHook first
disabled and then enabled. Both replies had protocol 5, bitVersion
35343302721536, netlibVersion 2, gamename gta5, maxClients 8, empty
handover, a nonempty token, the requested sH and pure values, enhanced
host support enabled and both onesync and onesync_population false.
Stock also sent onesync_big and onesync_lh true while Rust sent false.
These flags select client wire layouts. Rust continues to advertise
its implemented modes pending an actual joining-client comparison.

### ScriptHook admission flag

Four fresh server launches per runtime compared the boolean `sH` in the
final HTTP admission reply. Use the same loopback POST described above.
For each OneSync mode set `sv_scriptHookAllowed` to `0` and then `1`
in separate launches. Set the stock convar in the CFG and the corresponding
Rust convar as a TOML string.

| OneSync mode | Configured value | FXServer 38781 | Rust |
| --- | --- | --- | --- |
| Off | 0 | false | false |
| Legacy | 0 | false | false |
| Off | 1 | true | true |
| Legacy | 1 | true | true |

These comparisons exercised HTTP admission. ScriptHook behavior inside a
joined GTA client remains open.

## Server icons

The console and startup CFG accept `load_server_icon <path>`. The Rust loader
resolves local files under the server root, checks the PNG signature, IHDR
and 96 by 96 dimensions, and publishes the original bytes as Base64 in the
top-level `/info.json` icon field. A successful load also updates `sv_icon`.
It preserves the last published value when loading fails.

Six independent CFG launches per runtime on Windows compared FXServer 38781
with Rust. The first run checked that the icon field was absent. The
remaining five checked its complete encoded contents after an initial
load, a successful replacement, and attempted replacements with a missing
file, a 95 by 95 PNG and a text file. All six HTTP results matched.

Run the [probe](../tests/server_icon_probe.py) with
`python -B tests/server_icon_probe.py stock <path-to-FXServer.exe>`
and `python -B tests/server_icon_probe.py rust <path-to-fxserver-rust.exe>`.
The stock run reads `CFX_BENCH_LICENSE_KEY`. Each scenario uses a fresh
temporary server root and loopback endpoint. Paths outside the server
root and stock VFS mounts were outside this comparison.
