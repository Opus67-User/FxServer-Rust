# Local MySQL

Install [OxMySQL 2.14.4](https://github.com/overextended/oxmysql/releases/download/v2.14.4/oxmysql.zip) in `resources/oxmysql`. Back up existing data and use a local account restricted to the target schema. Trusted resources using OxMySQL can run queries with that account.

In the active profile, create a private `db.cfg` outside resources and version control. Replace the placeholders and percent-encode credentials.

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@127.0.0.1:3306/SCHEMA?charset=utf8mb4"
```

Put `exec db.cfg` before `ensure oxmysql` in `server.cfg`. Start dependent resources afterwards. If set, `FXSERVER_OXMYSQL_URL` takes precedence.

## Source builds

Add these settings to `server.toml` and supply the connection through `FXSERVER_OXMYSQL_URL`.

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
local_oxmysql = true
start_resources = ['oxmysql']

[node_module_sha256]
oxmysql = '510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c'
```

## Ox Core

Ox Core 1.5.14 requires MariaDB 11.4+ and OneSync. Import its `install.sql` into a fresh instance, select `overextended`, then start `oxmysql`, `ox_lib`, `ox_core` and `ox_inventory` in order. Set `setr inventory:framework "ox"` before startup. The LAN profile shares one identity, so use one client. [Version pins and required permissions](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/ox-core.md#setup)
