# Custom commands and settings

Commands and settings that FxServer-Rust adds. The original FXServer does not have them.

## server.cfg

```cfg
set onesync on
set sv_enableFogOfWar true

add_ace group.admin bypassFOW allow

add_unsafe_csharp_permission vMenu.Enhanced
ensure vMenu.Enhanced
```

| Command | What it does | Default |
| --- | --- | --- |
| `set sv_enableFogOfWar true` | Turns on [Fog of War](fog-of-war.md). Needs OneSync. The first start downloads the map files, then restart once. | `false` |
| `set sv_syncThreads 4` | The most processor cores that prepare player updates. A small server uses one, more join only when the work needs them. With Fog of War it is always one. Can be changed while the server runs. | `4`, at most the number of cores |
| `set sv_monitorEditWarning false` | Hides the warning that the [bundled txAdmin files](txadmin.md#edit-the-bundled-txadmin) were edited. | `true` |
| `add_ace group.admin bypassFOW allow` | The group sees players through cover. | Nobody |
| `add_unsafe_csharp_permission RESOURCE` | Lets a [C# resource](csharp.md) run. | Not allowed |

> C# code has full access to the computer. Allow only resources you trust.

Put `add_unsafe_csharp_permission` in `server.cfg`. It cannot be added from the console of a running server.

## Console

| Command | What it does |
| --- | --- |
| `set sv_enableFogOfWar false` | Turns Fog of War off while the server runs. `true` turns it back on if the server started with it. |
| `remove_ace group.admin bypassFOW allow` | Takes the right away at once. |

## Server natives

| Native | What it does |
| --- | --- |
| `SetCanSeePlayer(player, visible, bypassFOW)` | Hides a player from everyone, or lets that player see through cover. [Details](fog-of-war.md#control-who-is-visible). |

## Starting FXServer.exe

| Command | What it does |
| --- | --- |
| `FXServer.exe --network-setup` | Asks again for Local or Online mode, then exits. |
| `FXServer.exe --escrow` | Starts without txAdmin, with [protected resources](asset-escrow.md) and the [Cfx Portal profile](guide.md#server-name-and-logo). |
| `FXServer.exe --setup` | Only creates the starter files. |
| `FXServer.exe --txadmin-cfx` | Runs txAdmin in the original Cfx host. |
| `FXServer.exe --install-wmic` | Installs the Windows tool txAdmin uses for process statistics. |
| `FXServer.exe --pack-fog-of-war INPUT OUTPUT` | Packs a [custom Fog of War map](fog-of-war.md#build-a-custom-collision-file). |

## server.toml

Optional. Most servers never need to change these.

| Setting | What it does |
| --- | --- |
| `escrow_lua_resources = ["ox_lib"]` | Lists the trusted Lua resources that [protected resources](asset-escrow.md#trusted-lua-resources) use. |
| `[node_versions]` | Picks the [Node.js](guide.md#script-runtimes) executable for a `node_version` in a manifest. |
| `[watchdog]` | `warn_after_ms` (45000) warns about a frozen server, `shutdown_after_ms` (300000) stops it. Set the second to `0` to never stop it. |

## Environment variables

| Variable | What it does |
| --- | --- |
| `FXSERVER_STARTUP_PROFILE=1` | Shows how long each startup step takes. |
| `FXSERVER_OXMYSQL_URL` | [Database](local-mysql.md) connection. Used before `mysql_connection_string`. |

## Not custom

These work here and are also original FXServer commands: `add_unsafe_worker_permission`, `add_unsafe_child_process_permission`, `add_filesystem_permission` and the `onesync_` commands. See [Node.js permissions](guide.md#nodejs-verification).
