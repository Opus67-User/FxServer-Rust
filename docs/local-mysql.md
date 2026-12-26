# Local MySQL

Install a trusted [OxMySQL release](https://github.com/overextended/oxmysql/releases). Back up data and use a local account limited to the target schema. Every resource that can call the exports can run queries with it. Only local database endpoints are supported.

Create a private `db.cfg` outside resources and Git, with percent-encoded credentials:

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@127.0.0.1:3306/SCHEMA?charset=utf8mb4"
```

Put `exec db.cfg` before starting the database resource, and start dependents after it. `FXSERVER_OXMYSQL_URL` takes precedence if set.

## Resource name

- Keep the name `oxmysql` for consumers that use `@oxmysql/lib/MySQL.lua` or `exports.oxmysql`.
- To embed it, declare one bundle directly in the owner's manifest:

```lua
server_scripts {
    'lib/oxmysql/build.js',
    'server.js'
}
```

Call the exports by the owner's name, for example `exports.framework:scalar_async('SELECT ? + 2', {40})`. No `oxmysql` alias is created. Imported JS helpers from other resources are allowed. The driver must come from its own resource.

The bundle runs in a separate Node process without version or digest checks. Heavily renamed builds may not work.

## Permissions

```cfg
add_convar_permission framework read mysql_connection_string
```

Put it before `ensure framework`, using your owner name. It limits who reads the setting. MySQL grants limit queries.

ESX Multicharacter reads only a redacted URL such as `mysql://127.0.0.1/SCHEMA`. Use a schema name of up to 64 letters, digits, `_` or `-`. If reads are restricted, also add `add_convar_permission esx_multicharacter read mysql_connection_string`.

## Source builds

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
local_oxmysql = true
start_resources = ['oxmysql']
```

Supply the connection in `FXSERVER_OXMYSQL_URL`. `node_module_sha256.oxmysql` optionally pins one file.

## Framework notes

- **Bundled `mysql2` pools** (NPWD 3.16.0): start `oxmysql` first. Only `query` and `execute` are delegated, without field metadata, dedicated connections or transactions.
- **Ox Core 1.5.14:** MariaDB 11.4+ and OneSync. Import `install.sql`, set `setr inventory:framework "ox"`, start `oxmysql`, `ox_lib`, `ox_core`, `ox_inventory` in order. With `sv_lan false`, start Ox Core before appearance, inventory, banking and NPWD.
- **ESX admin menu:** its `goto` and `bring` override needs `add_ace resource.es_extended command.remove_ace allow`. That also allows removing other ACEs.

Checked on loopback with MariaDB 13.1: OxMySQL 2.14.3, 2.14.4 and 2.15.0, as standalone and embedded. No live client.
