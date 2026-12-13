# Local MySQL with OxMySQL

[Transactions and framework results](resource-host-comparison.md#sql-and-frameworks) from the Windows 38781 runs on December 13, 2026.

## Setup

This optional profile runs the reviewed [OxMySQL 2.14.4 release](https://github.com/overextended/oxmysql/releases/download/v2.14.4/oxmysql.zip)
on the configured Node executable. Extract it under `resources/oxmysql`.
Use a dedicated local MySQL account with access only to the intended schema.
All trusted server resources that can call the exports can execute SQL with
that account. Keep framework installations and test data in separate schemas.
Back up any existing data before running framework migrations.

Add these top-level settings to the server TOML, before any tables. Merge the
start order and digest table into the existing configuration. Put dependent
resources after `oxmysql`.

```toml
node_executable = 'C:\Program Files\nodejs\node.exe'
local_oxmysql = true
start_resources = ['oxmysql']

[node_module_sha256]
oxmysql = '510f566ed3145d46a9c437daa0c52410f1995da44edb077d2c67637d3fbbfa0c'
```

Set `FXSERVER_OXMYSQL_URL` in the server process environment. The accepted
format is `mysql://user:password@127.0.0.1:3306/schema`. Percent-encode the
username, password and schema separately. The host can also be `localhost`.
The driver always connects to IPv4 loopback. The port defaults to 3306.
Only the optional query parameter charset=utf8mb4 is supported.
Keep credentials out of TOML, public convars, resource files, shell
history and command line arguments.

In a portable txAdmin profile without server.toml, a private CFG entry
`set mysql_connection_string "mysql://user:password@127.0.0.1:3306/schema"`
activates the reviewed OxMySQL profile automatically. Use a private file
outside resources, restrict file access and exclude it from version control.
The password above is a placeholder. The environment value takes precedence.
The alternative form `server=localhost;port=3306;user=user;password=password;database=schema`
also works with simple values. Preview 5 also accepts User Id, Username
and Initial Catalog. An empty password is accepted for local development
accounts on loopback. Prefer a dedicated password-protected account.
Run `node tests/local_database.cjs` to check URL and option parsing. Prefer a percent-encoded URL for special
characters. Do not use sets or setr. SQL credentials never become script
convars. The server rejects unreviewed OxMySQL bundles.

Example for a prebuilt Windows server in PowerShell, with a private prompt
for the full encoded URL:

```powershell
$secret = Read-Host 'Local MySQL URL' -AsSecureString
try {
    $env:FXSERVER_OXMYSQL_URL = [System.Net.NetworkCredential]::new('', $secret).Password
    & .\target\release\fxserver-rust.exe .\server.toml
} finally {
    Remove-Item Env:FXSERVER_OXMYSQL_URL -ErrorAction SilentlyContinue
    $secret.Dispose()
}
```

When a framework reads the database name from a convar, add a credential-free
hint such as `mysql_connection_string = 'mysql://127.0.0.1/fx_probe'` under
`[convars]`. Use only letters, digits and underscores in the schema name.
Match the schema to the real URL. Wait for `OxMySQL connected` and use the upstream
`@oxmysql/lib/MySQL.lua` wrapper and `MySQL.ready` before dependent work.
An invalid URL or modified bundle prevents the resource from starting.
A running HTTP listener alone does not establish database readiness.

## Host contract and limits

The default [Node profile](node-runtime.md) remains disconnected. Only
`oxmysql` with the exact single JavaScript file digest above can launch
the database host. Rust checks the digest on every start. The dedicated
child receives the connection data over stdin with a cleared environment
apart from Windows SystemRoot. Node 26.14.0 grants this process network
permission with the experimental `--allow-net` flag. This permission is
process-wide. The host supplies a loopback-only stream to the bundled
mysql2 driver and withholds ordinary socket and filesystem APIs from the
bundle. The reviewed driver necessarily handles credentials. The host
suppresses provider configuration dumps and reports connection status.
Use only trusted dependencies. Database errors can still contain query text
or parameters.

The host uses the bundle's own asynchronous exports for query, single,
scalar, insert, update, prepare, rawExecute, transaction, execute and fetch.
It handles callbacks in Lua, including the wrapper's error flag, and
supports `_async`, `Sync`, `isReady` and `awaitConnection`. Results return
on resource ticks. Up to 64 requests can be outstanding, with eight pool
connections, a ten-second readiness wait per call and a 512 KiB JSON limit
per result. Readiness timeouts do not cancel already running SQL. The
database profile uses a separate host from the general JS runtime. Arbitrary
Node packages, remote or TLS connections, update checks, provider commands,
event forwarding and arbitrary connection options are outside this check.

### Function transactions

`MySQL.startTransaction(function(query) ... end)` runs the Lua callback
against a single connection through the pinned bundle. The query function
waits for results on that transaction. Return false to roll back. A raised
callback error also requests rollback. The bridge closes the query handle
when the callback finishes and requests rollback after 30 seconds if the
callback does not finish. Do not retain the handle for later use.
See [transaction and connection interruption checks](runtime-verification.md#resource-runtime-comparisons-on-2026-12-12).

## SQL values on Windows

On 2026-12-13 the [value fixture](../tests/fixtures/mysql_values/) matched
all 33 ordered records, including the completion marker, on Windows FXServer
38781 and Rust with OxMySQL 2.14.4 and MySQL 8.4.13. Start oxmysql then
mysql_values against an empty local test schema. Compare the CHECK lines
with expected.txt. The DATETIME check uses the host time zone (Budapest).

The fixture covers embedded zeros, byte strings, BIT values, NULL,
unsigned 64-bit values, decimals, JSON, a date, callbacks and parameters.
Ordinary binary results arrive as zero-based byte tables. A prepared scalar
returns a one-based sequence. The bridge sends the paths of typed results
separately so a column named data or type cannot change its interpretation.
Invalid UTF-8 parameter strings use the single-byte fallback observed in
these probes. Use UNHEX with a hex parameter for precise binary inserts.

A separate Rust-only test on the same host used a temporary InnoDB table.
An explicit false return rolled back the first insert. A second callback
waited 31.5 seconds before requesting commit. The 30-second timeout returned
false and the row count stayed at zero after the late callback. Shutting down
the isolated MySQL process caused a query to fail. After starting the same
data directory on the same loopback port, the resource returned 42 from
SELECT 42 without restarting FXServer. This tests rollback and recovery,
not cancellation of a query already executing in MySQL.

## Reproduce the comparisons

Use disposable, isolated databases. These fixtures write rows and perform
DDL. Run one server at a time so the same fixture identifiers are free.
Use the [pinned framework sources](../tools/framework_manifests.py) and
[dependency versions and loopback settings](runtime-verification.md#repeat-the-integrated-checks).
Copy the named directories from [tests/fixtures](../tests/fixtures) under
the test resources root. Run the same resources in order on FXServer
38781 with a private temporary stock configuration, its own local database
connection string and `mysql_versioncheck` set to 0. Keep credentials and
unfiltered logs outside the repository. Stop after the last marker.

| Schema | Resources in start order | Verification |
| --- | --- | --- |
| Empty fx_probe | oxmysql, mysql_probe | 14 SQLPROBE markers including the final cleanup |
| fx_probe after importing qb-core/qbcore.sql | oxmysql, qb-core, qb_sql_probe | 3 QBSQL markers. Offline character FXRSQL001 changes cash from 12 to 81, keeps bank 150 and is deleted |
| es_extended from es_extended.sql | oxmysql, esx_lib, es_extended, framework_exports, framework_sql_probe | 2 FWSQL markers. The unemployed grade exists and its salary matches the database |
| Fresh Qbox schema prepared below | oxmysql, ox_lib, qbx_vehicles, ox_inventory, qbx_core, framework_exports, framework_sql_probe | 3 FWSQL markers. Two water items were saved, checked directly in SQL, reloaded through the inventory and deleted |

Use `audit_framework = 'es_extended'` or `'qbx_core'` under `[convars]` for
the last two runs. Give ESX its per-resource JSON setting. The initial Rust
ESX startup ran four migration versions. Restart after the migrations as
requested by ESX before comparing the two servers.

### Qbox 1.24.1 on MySQL 8.4

The pinned [Qbox revision](https://github.com/Qbox-project/qbx_core/tree/5e43f63e9cf484549074ced8fee470520d4973d7)
uses MariaDB-specific conditional DDL in its installer and startup scripts.
MySQL 8.4 rejected the installer and five subsequent startup statements.
For a **fresh MySQL installation only**, apply the optional
[compatibility patch](../tools/qbx-core-mysql8.patch) in a separate copy of
that resource with LF line endings. Run from the port repository:

```powershell
$patch = (Resolve-Path .\tools\qbx-core-mysql8.patch).Path
git -C C:\test\resources\qbx_core apply --check $patch
git -C C:\test\resources\qbx_core apply $patch
```

Import the patched `qbx_core.sql` once into an empty schema, then import
`qbx_vehicles/vehicles.sql`. The two installer columns must be absent.
The runtime patch waits for table creation and checks the actual indexes
and column before changing them. The SQL bridge does no query rewriting.
Use the same patched copy on both servers. Verified first startup and
repeat startup with all four user indexes and the inventory table present.

## Windows results on 2026-12-12

MySQL Community Server 8.4.13 used a temporary data directory and a
separate loopback port. Rust ran Node 26.14.0. The SQL probe exercised
readiness, arithmetic, Unicode and quotes, a Lua callback, prepared and
raw execution, empty results, named parameters, twelve concurrent callback
results with one argument each, an 8192-byte value, writes, transaction
commit, duplicate-key rollback, recovery after a rejected query and cleanup.
The [normalized marker streams](observations/2026-12-12/mysql-interop.txt)
compare these four scenarios. Each marker follows the fixture assertions.
The duplicate key and missing column are intentional negative cases.

In the original test, missing URL, missing password, remote host and URL options each prevented
the provider from starting. A closed local port left readiness false and
rejected the wait. The disconnected profile still passed the real bundle
test. The framework runs retained restricted ACE permissions and reported
denied add_ace commands. No game clients, live character login, concurrent
players or external listing were tested.
