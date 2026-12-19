# Local MySQL

An oxmysql manifest can import ordinary JavaScript helpers from another resource alongside its own database bundle. Imported helpers run in the ordinary isolated worker. The database worker only accepts a driver from its own resource. When the bundle signature is unknown, the standalone resource must contain exactly one local JavaScript entry. Explicit SHA-256 pins still apply.

Install a trusted [OxMySQL release](https://github.com/overextended/oxmysql/releases) as a standalone resource or include its server bundle in an existing resource. Back up existing data and use a local account restricted to the target schema. Every resource that can call the database exports can run queries with that account.

In the active profile, create a private `db.cfg` outside resources and version control. Replace the placeholders and percent-encode credentials.

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@127.0.0.1:3306/SCHEMA?charset=utf8mb4"
```

Put `exec db.cfg` before starting the resource that owns the bundle in `server.cfg`. Start dependent resources afterwards. The Windows package enables database support when it reads the connection setting. If set, `FXSERVER_OXMYSQL_URL` takes precedence.

## Choosing the resource name

Keep the standalone name `oxmysql` and use `ensure oxmysql` for unmodified consumers that import `@oxmysql/lib/MySQL.lua` or call `exports.oxmysql`. For an embedded installation, declare one bundle in the owning resource's `fxmanifest.lua`. For example, a resource named `framework` can load both the driver and its own scripts.

```lua
server_scripts {
    'lib/oxmysql/build.js',
    'server.js'
}
```

Use `ensure framework` for this layout. Server scripts in the same resource or another resource can call the exports using the owner's name. In an asynchronous JavaScript handler, use `await exports.framework.scalar_async('SELECT ? + 2', [40])`. In a Lua thread, use `exports.framework:scalar_async('SELECT ? + 2', {40})`. An embedded driver does not create an alias named `oxmysql`.

The bundle can have any filename ending in `.js` inside the owning resource. Declare it directly as a server script. The loader looks for the pool and export identifiers `mysql_connection_string`, `require_promise`, `createPool`, `awaitConnection`, `startTransaction` and `isReady`. It runs the driver in a separate Node process from ordinary scripts. Startup uses the installed JavaScript without checking GitHub, a version list or a mandatory digest. Bundles that rename these identifiers or change the pool interface may need runtime changes.

## Database permissions

To restrict which resource can host the driver, put `add_convar_permission framework read mysql_connection_string` before `ensure framework`. Substitute the actual owner name in both commands. This [convar permission](https://docs.fivem.net/docs/developers/sandbox/) controls access to the setting. MySQL grants govern queries. The Rust host keeps credentials out of ordinary script convars and supports local database endpoints only.

ESX Multicharacter reads the database name through `GetConvar`. With a connection set in the CFG, permitted scripts receive a schema-only URL such as `mysql://127.0.0.1/esx_test`. The user, password, port and query parameters are omitted. Use a schema name of up to 64 ASCII letters, digits, underscores or hyphens. When restricting reads, also grant `add_convar_permission esx_multicharacter read mysql_connection_string` before starting Multicharacter.

## Bundled MySQL pools

Start `oxmysql` before the consuming resource. With local OxMySQL enabled and a configured schema, the Node bridge recognizes the bundled `mysql2/promise.js` loader used in NPWD 3.16.0. When a permitted script reads `mysql_connection_string`, a pool for that schema-only URL can delegate `query` and `execute` to the running OxMySQL resource. The caller receives results with an empty field metadata list. Closing this pool leaves the shared driver running. Explicit user, password, port, stream, socket or different host/database settings stay with the original driver.

This adapter covers the bundled promise loader named `require_promise`. Other bundle layouts, dedicated connections, transactions through that pool and mysql2 column metadata have not been implemented. The database credentials stay in the dedicated worker. Convar permissions control access to the schema URL. They do not restrict access to already exported OxMySQL functions.

## Packaged checks

The packaged game host ran three unmodified server bundles with Node 26.14.0 and a disposable MariaDB 13.1 schema on loopback.

| OxMySQL | Resource | Manifest server script |
| --- | --- | --- |
| 2.14.3 | `oxmysql` | `dist/build.js` |
| 2.14.4 | `framework` | `lib/oxmysql/build.js` |
| 2.15.0 | `customdb` | `server/packages/adapter.js` |

To reproduce, grant a test account `SELECT` on an empty schema, set the connection in the CFG, restrict the convar to the owner, then start the owner and a second resource. From the second resource, check that `GetConvar` returns the fallback and run parameterized scalar queries through Lua, a JavaScript callback and JavaScript `await`. In the two embedded layouts also declare a separate JS helper and a Lua script in the owner. Call the database from the helper and call a helper export from the consumer. Restart the owner and the consumer, then repeat. All 22 queries returned 42 across the two rounds. The helper also converted `'42'` to `'3432'` in hex using `node:buffer`. These profiles used test manifests and exercised the game host without a live dashboard or signed client.

For a separate write check, create a disposable table with an auto-increment primary key and a unique UTF-8 title. Grant the test account insert, update and delete on the test schema. From the consumer, insert and read back `árvíz`, update the title, then commit a transaction that updates it again and inserts a second row. Try another transaction that changes the first title and inserts a duplicate of the second. All three layouts preserved the two committed titles after the duplicate failed, then deleted both test rows. The JavaScript calls used `insert_async`, `single_async`, `update_async`, `transaction_async` and `query_async`.

A disposable Windows profile used an isolated MariaDB 13.1 schema and the installed ESX Legacy resources. Start `oxmysql`, a Lua resource importing `@oxmysql/lib/MySQL.lua`, `esx_lib`, `es_extended` and `esx_notify`. In `MySQL.ready`, run `MySQL.scalar.await('SELECT 40 + 2')`. The unmodified 2.15.0 resource returned 42 and ESX Legacy 1.16.3 initialized. The same query returned 42 after replacing the resource with 2.14.3, changing the manifest version to `offline-local-custom` and appending `void 42;` to the server bundle. Both runs pointed HTTP and HTTPS proxies at an unused loopback port. The test did not disable the system network. A permission limited to a different resource prevented the database host from starting. These checks did not cover all ESX add-ons.

## ESX startup regression check

Use a disposable ESX Legacy 1.16.3 profile and a separate MariaDB schema. Load the ESX core and add-on tables and insert a shared inventory named `fixture`. Start `oxmysql`, `esx_lib`, `es_extended`, `[core]`, `[standalone]` and `[esx_addons]` in order. With no players present, broadcast 512 chat suggestions from a probe, wait five seconds and check the resource states and `GlobalState.SharedInventories.fixture.name`.

The Windows package returned `started` for `esx_multicharacter`, `esx_property`, `esx_shops`, `esx_weather` and `esx_addoninventory` and returned `fixture` for the inventory. The replicated snapshot contains data only. Nested Lua functions become nil and the source table retains its methods. The check did not exercise a live client's UI or inventory actions.

The ESX admin menu overrides the core `goto` and `bring` commands. In this profile the operator granted `add_ace resource.es_extended command.remove_ace allow` before starting ESX so it could remove previous grants. This permission allows other ACE removals too. The runtime does not grant it by default.

## Source builds

Add these settings to `server.toml` and supply the connection through `FXSERVER_OXMYSQL_URL`. An optional `node_module_sha256.oxmysql` setting restricts the server to a specific local file digest. Omit it to allow upgrades without changing the configuration.

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
local_oxmysql = true
start_resources = ['oxmysql']
```

## Ox Core

Ox Core 1.5.14 requires MariaDB 11.4+ and OneSync. Import its `install.sql` into a fresh instance, select `overextended`, then start `oxmysql`, `ox_lib`, `ox_core` and `ox_inventory` in order. Set `setr inventory:framework "ox"` before startup. The LAN profile shares one identity, so use one client. [Version pins and required permissions](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/ox-core.md#setup)

### Startup with LAN mode disabled

The reviewed Ox Core bundle sets the inventory framework and NPWD database mapping during startup. Start it before appearance, inventory, banking and NPWD. If inventory queries `owned_vehicles` or NPWD asks for `users.identifier`, check the first Ox Core startup error before changing the schema.

For the Windows startup check, import the profile's Ox Core install script into a disposable MariaDB 13.1.2 instance. Enable OneSync and local OxMySQL, set `sv_lan` to false, load the connection string and ox_lib permissions through the startup CFG, and omit the explicit inventory override. Start the resources in the order above with their dependencies. After two seconds in a Lua thread, check the following values.

- `GetConvarInt("sv_lan", -1)` returned 0 and `GetConvar("inventory:framework", "")` returned `ox`.
- `npwd:database` selected `characters`, `charId` and `phoneNumber`.
- `GetResourceState` returned `started` for ox_core, illenium-appearance, ox_inventory, ox_banking, npwd and pe-basicloading. Inventory loaded 218 items.

This check covers startup only. Signed client admission, token handling and character ownership across accounts remain unverified.

### Vehicle inventory IDs

The vehicle branch in ox_inventory calls `string.strtrim` when plate trimming is enabled. The [Cfx Lua implementation](https://github.com/citizenfx/lua/blob/4b086dc082da96a8e21aaa38ef7c0f4a7697f2a4/lstrlib.c#L178) treats the optional second argument as a set of bytes. A NUL terminates that set and is itself removable at either end of the input. Run `cargo test --locked runtime_helpers_support_framework_startup_and_promise_waiters` for the Lua resource regression checks.

In a disposable resource, the installed ox_inventory server.lua lines 181–187 ran with `server.trimplate = true` and a stub returning `"  AB 123  "` from `GetVehicleNumberPlateText`. The two inventory types produced `gloveAB 123` and `trunkAB 123`. This checks ID construction only. It does not exercise a live vehicle or establish stock runtime parity.

### Repeated NPWD unloads

Ox Core calls NPWD's asynchronous `unloadPlayer` export from its logout event without awaiting it. NPWD also handles `playerDropped`. A second cleanup can read an absent player from the source map. The Node bridge observes ticket rejections while returning the original promise, so callers awaiting the export still receive the rejection. With `NODE_EXECUTABLE` set to the packaged Node binary, run `cargo test --locked --test resource_lifecycle node_awaits_concurrent_exports_and_recovers_from_rejection -- --ignored`. The consumer discards one failed call, observes another rejection and completes a later call.

The tested external NPWD installation also guards cleanup by player object, skips absent and in-progress unloads, and rechecks the source mapping after asynchronous cleanup. Preserve that change when updating the external resource. In a disposable profile, calling `exports.npwd.unloadPlayer(919)` twice concurrently for an absent source completed with ox_core and ox_banking still started. No live disconnect was tested.
