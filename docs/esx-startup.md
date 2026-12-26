# ESX startup on Windows

Checked with these versions on loopback, without players or a stock comparison.

| Part | Version |
| --- | --- |
| [ESX Legacy](https://github.com/esx-framework/esx_core/releases/tag/1.16.4) | 1.16.4 (`03c3fc7cf41c91663d24b55b7989bc12e39ebc98`; `es_extended` still says 1.16.3) |
| [OxMySQL](https://github.com/overextended/oxmysql/releases/tag/v2.15.0) | 2.15.0 |
| `spawnmanager` | cfx-server-data `bb4991a` |
| Node.js | 26.15.0 |
| MariaDB | 13.1.2 |

## Reproduction

1. Import the release's `legacy.sql` into a new `utf8mb4` schema and set up [MySQL](local-mysql.md).
2. Enable OneSync and add ESX grants for `add_ace`, `add_principal`, `remove_principal` and `stop`.
3. Ensure `chat`, `spawnmanager`, `oxmysql`, `esx_lib`, `es_extended`, then `[core]`.
4. From source, also set in `server.toml`:

```toml
local_oxmysql = true
node_executable = "C:/Program Files/nodejs/node.exe"
json_decode_bytes = { es_extended = 1300000 }
```

The first start runs database migrations, so it is slower than later starts. Set `FXSERVER_STARTUP_PROFILE=1` to see resource stage timings.
