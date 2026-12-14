# txAdmin

1. Put [FXServer.exe](../README.md#set-up-a-local-fivem-server-on-windows) in a private writable folder on Windows 11 x64. Double-click it and open [txAdmin](http://127.0.0.1:40120).
2. Select your server data folder. Edit that profile's `server.cfg`, then start the game. Keep both game endpoints on `127.0.0.1`.
3. Connect in FiveM with `connect 127.0.0.1:30120`. The in-game `/tx` menu requires a signed player linked to a txAdmin administrator.

First launch downloads verified Cfx components for the dashboard and [Asset Escrow](asset-escrow.md). The game runs on Rust. Keep `txRuntime` and `txData`. To upgrade, stop both processes and replace only the top-level EXE.

| Launch | Purpose |
| --- | --- |
| `FXServer.exe --setup` | Prepare files without starting the dashboard |
| `FXServer.exe +set txAdminPort 40121` | Change the dashboard port |
| `FXServer.exe +exec server.cfg` | Run standalone from the current data directory |
| `FXServer.exe --escrow` | Run standalone with licensed assets |

## Resource configuration

Use the resource name without category folders. Review permission grants before loading a CFG. The resource needs a manifest but can be stopped.

```cfg
exec @vMenu.Enhanced/config/permissions.cfg
exec @vMenu.Enhanced/config/configuration.cfg
```

A missing file usually means the resource name, path or selected profile is wrong. A managed runtime error concerns [C# execution](guide.md#script-runtimes), even if both CFGs load.

## Console

`[fxserver-rust]` identifies the server, `[resources]` marks starts and stops, and `[script:NAME]` identifies script output. Use `^7` to reset script colors. Set `NO_COLOR` before launch to disable ANSI styling.
