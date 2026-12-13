# Ox Core on Windows

Preview 4 runs a local development profile with one FiveM client. Use a
fresh database and trusted resources. The upstream LAN path shares a test
identity and has no hardware tokens. Keep this profile on loopback.
It does not authenticate players or provide production ban enforcement.

## Setup

1. Extract release.zip to a new directory and run txAdmin.cmd. Select a
   separate data folder containing server.cfg and resources, without a
   server.toml. Enable OneSync in txAdmin.
2. Install [Ox Core 1.5.14](https://github.com/overextended/ox_core/releases/tag/v1.5.14),
   [OxMySQL 2.14.4](https://github.com/overextended/oxmysql/releases/tag/v2.14.4),
   [ox_lib 3.36.4](https://github.com/overextended/ox/releases/tag/v3.36.4)
   and [Ox Inventory 2.48.2](https://github.com/overextended/ox_inventory/releases/tag/v2.48.2)
   from their built release archives under resources.
3. Use MariaDB 11.4 or newer on 127.0.0.1. Import the original install.sql
   from ox_core into a fresh instance. It creates the overextended database.
   Grant a dedicated local user access only to that database, including
   schema creation for startup. The upstream driver explicitly rejects MySQL.
4. Put the connection setting in a private db.cfg alongside server.cfg.
   Replace the placeholders and percent-encode credentials. Keep this file
   outside resources and version control. The FXSERVER_OXMYSQL_URL environment
   override takes precedence when present.

```cfg
set mysql_connection_string "mysql://USER:PASSWORD@127.0.0.1:3306/overextended?charset=utf8mb4"
```

Use these lines in server.cfg. The ACL entries allow the reviewed ox_lib
resource to manage the group permissions requested by Ox Core. Review them
before granting access. Use one client even if the configured slot limit
is higher.

```cfg
endpoint_add_tcp "127.0.0.1:30120"
endpoint_add_udp "127.0.0.1:30120"
exec db.cfg
setr inventory:framework "ox"
add_ace resource.ox_lib command.add_ace allow
add_ace resource.ox_lib command.remove_ace allow
add_ace resource.ox_lib command.add_principal allow
add_ace resource.ox_lib command.remove_principal allow
ensure oxmysql
ensure ox_lib
ensure ox_core
ensure ox_inventory
```

## Verification

A separate profile on port 30197 ran with txAdmin 8.1.2, Node 26.14.0
and MariaDB 11.4.5. The unmodified SQL installed 16 tables. Ox Core
created two additional tables. Both database clients connected.
Ox Inventory loaded 218 items.

On a disposable schema only, copy [framework_sql_probe](../tests/fixtures/framework_sql_probe)
under resources. Append `set audit_framework ox_core` and
`ensure framework_sql_probe` after the startup lines. Expect six FWSQL
markers ending in done. The probe reads three method tables, compares
licenses with SQL, creates and deletes a group with one grade, checks its
state bag, then saves, reloads and removes two water items in a test stash.

The server bundle must match SHA-256
`8b459e8452aa7f82da9166b01d73ffdca77c90dca226701cff34d68568ddb3d6`.
The pinned host loads the built-in MariaDB driver, limits database sockets
to the configured loopback port and supplies credentials when creating
the pool. No database URL is published to script convars. Per-statement
batch results are needed for single-grade inserts. General Node resources
retain the restricted module profile.

## Character test on December 13, 2026

A real GTA V Legacy 3889 client used a disposable client fixture with
`setr ox:characterSelect 0` to take the place of manual character selection.
On ox:startCharacterSelect the fixture sent ox:setActiveCharacter with
synthetic first name, last name, gender and date on the first run. On the
second run it sent the saved charId. The client acknowledged the active
character to a server probe. The probe checked GetPlayer and GetInventory
after three seconds. Remove the fixture and the override for normal use.

The first development run created character 1, an account and a player
inventory. The initial disconnect reproduced an invalid entity error.
The bridge now retains the last valid ped data sampled every 250 ms for the
drop handler. The packaged build loaded the same character on the next
connection with OneSync on. The server and client both reported character 1.
After the client process closed and timed out, SQL showed a newer lastPlayed,
health 200 and armour 0. No extra account, character or inventory was created.
Ox Core stayed started and the dashboard stayed ONLINE. Missing WMIC affected
only process statistics on this host. Node marked network permissions experimental.

The verified scope excludes the manual character dialog, public networking, simultaneous characters,
third-party phone integrations, full vehicle gameplay and stock parity.
