# Local MySQL

Install the [official OxMySQL release](https://github.com/overextended/oxmysql/releases) as a resource named `oxmysql`. Back up existing data and use a local account restricted to the target schema. Trusted resources using OxMySQL can run queries with that account.

In the active profile, create a private `db.cfg` outside resources and version control. Replace the placeholders and percent-encode credentials.

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@127.0.0.1:3306/SCHEMA?charset=utf8mb4"
```

Put `exec db.cfg` before `ensure oxmysql` in `server.cfg`. Start dependent resources afterwards. If set, `FXSERVER_OXMYSQL_URL` takes precedence.

The Windows launcher runs the installed server script. It does not replace the script or ask players to authorize resources. Standard resources use `@oxmysql/lib/MySQL.lua` or the database exports. MySQL grants apply to the shared account. A resource with access to the exports can submit SQL with those grants.

To restrict which database host can read the connection setting, put `add_convar_permission oxmysql read mysql_connection_string` before `ensure oxmysql`. This is a [convar permission](https://docs.fivem.net/docs/developers/sandbox/), not a per-query rule. The Rust host keeps credentials out of ordinary script convars. It only supports local database endpoints.

ESX Multicharacter reads the database name through `GetConvar`. With a connection set in the CFG, permitted scripts receive a schema-only URL such as `mysql://127.0.0.1/esx_test`. The user, password, port and query parameters are omitted. Use a schema name of up to 64 ASCII letters, digits, underscores or hyphens. When restricting reads, also grant `add_convar_permission esx_multicharacter read mysql_connection_string` before starting Multicharacter.

OxMySQL startup uses the installed JavaScript without checking GitHub, a version list or a mandatory digest. Install only trusted database resources. The host expects a single server bundle from the resource itself, the MySQL pool interface and the supported database exports. New APIs may require runtime changes.

## Packaged checks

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
