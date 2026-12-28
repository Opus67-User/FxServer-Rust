# MySQL

Use an [OxMySQL release](https://github.com/overextended/oxmysql/releases) as it is. It runs like any other JavaScript resource, so updates, remote databases, `mysql-async`, `ghmattimysql` and its own settings work as on the original server. The host needs [Node.js](guide.md#script-runtimes), which the portable setup includes.

## Setup

1. Create a database account that can only use your schema.
2. Put the connection in a private `db.cfg` outside resources and Git, with percent-encoded credentials:

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@HOST:3306/SCHEMA?charset=utf8mb4"
```

3. Add `exec db.cfg`, then `ensure oxmysql`, then the resources that need it.

`FXSERVER_OXMYSQL_URL` replaces the setting if it is set.

## Who can read the password

As on the original server, every server script can read `mysql_connection_string` and use the exports. To let only some resources read the setting, name each of them before the first `ensure`:

```cfg
add_convar_permission oxmysql read mysql_connection_string
```

Resources with their own connection, such as Ox Core and NPWD, need the same line. So does ESX Multicharacter, which reads the schema name.

## Framework notes

- **Ox Core 1.5.14:** MariaDB 11.4+ and OneSync. Import `install.sql`, set `setr inventory:framework "ox"`, start `oxmysql`, `ox_lib`, `ox_core`, `ox_inventory` in order.
- **ox_lib:** keeps its data in `ox.db` inside its own folder. Back up that file and the ones next to it before you replace the folder.
- **ESX admin menu:** its `goto` and `bring` override needs `add_ace resource.es_extended command.remove_ace allow`. That also allows removing other ACEs.

## Checked

Windows, MariaDB 13.0, Node 26.15, no players: OxMySQL 2.14.4 and 2.15.0 with queries, prepared statements, both kinds of transactions, errors, 500 queries at once and a result of 20,000 rows, ox_lib 3.43.2 and Ox Core 1.5.14 up to their first database access. The remote address was a relay on the same computer. [Speed](benchmarks.md#database).
