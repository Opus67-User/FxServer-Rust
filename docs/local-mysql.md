# Local MySQL

Install the [official OxMySQL release](https://github.com/overextended/oxmysql/releases) as a resource named `oxmysql`. Back up existing data and use a local account restricted to the target schema. Trusted resources using OxMySQL can run queries with that account.

In the active profile, create a private `db.cfg` outside resources and version control. Replace the placeholders and percent-encode credentials.

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@127.0.0.1:3306/SCHEMA?charset=utf8mb4"
```

Put `exec db.cfg` before `ensure oxmysql` in `server.cfg`. Start dependent resources afterwards. If set, `FXSERVER_OXMYSQL_URL` takes precedence.

The Windows launcher runs the installed server script. It does not replace the script or ask players to authorize resources. Standard resources use `@oxmysql/lib/MySQL.lua` or the database exports. MySQL grants apply to the shared account. A resource with access to the exports can submit SQL with those grants.

To restrict which database host can read the connection setting, put `add_convar_permission oxmysql read mysql_connection_string` before `ensure oxmysql`. This is a [convar permission](https://docs.fivem.net/docs/developers/sandbox/), not a per-query rule. The Rust host keeps credentials out of ordinary script convars. It only supports local database endpoints.

The portable build verifies 2.14.4 and 2.15.0 offline. For another numeric release, it compares the installed script to `oxmysql/dist/build.js` in the matching upstream GitHub archive. Only the digest is cached for the life of the process. This needs internet access on first use in each process. Modified bundles are rejected. Changes to the driver's required APIs may still need compatibility work.

## Packaged checks

A disposable Windows profile used an isolated MariaDB 13.1 schema and the installed ESX Legacy resources. Start `oxmysql`, a Lua resource importing `@oxmysql/lib/MySQL.lua`, `esx_lib`, `es_extended` and `esx_notify`. In `MySQL.ready`, run `MySQL.scalar.await('SELECT 40 + 2')`. The unmodified 2.15.0 resource returned 42 and ESX Legacy 1.16.3 initialized. Repeating the query with the 2.14.3 release exercised upstream verification and returned 42. A permission limited to a different resource prevented the database host from starting. These checks did not cover all ESX add-ons.

## Source builds

Add these settings to `server.toml` and supply the connection through `FXSERVER_OXMYSQL_URL`. The example pins 2.14.4. An explicit digest must match the installed release even in portable mode.

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
local_oxmysql = true
start_resources = ['oxmysql']

[node_module_sha256]
oxmysql = '510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c'
```

## Ox Core

Ox Core 1.5.14 requires MariaDB 11.4+ and OneSync. Import its `install.sql` into a fresh instance, select `overextended`, then start `oxmysql`, `ox_lib`, `ox_core` and `ox_inventory` in order. Set `setr inventory:framework "ox"` before startup. The LAN profile shares one identity, so use one client. [Version pins and required permissions](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/ox-core.md#setup)
