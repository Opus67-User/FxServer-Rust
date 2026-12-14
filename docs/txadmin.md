# txAdmin

1. Put [FXServer.exe](../README.md#set-up-a-local-fivem-server-on-windows) in a private writable folder on Windows 11 x64. Double-click it and open [txAdmin](http://127.0.0.1:40120).
2. Select your server data folder. Edit that profile's `server.cfg`, then start the game. Keep both game endpoints on `127.0.0.1`.
3. Connect in FiveM with `connect 127.0.0.1:30120`. The in-game `/tx` menu requires a signed player linked to a txAdmin administrator.

First launch installs the game files and verified Cfx components in parallel. Setup can reuse an exact SHA-256 match for Node 26 from `Program Files\nodejs`. To upgrade, stop the game and dashboard, keep `txRuntime` and `txData`, and replace only the top-level EXE.

The Rust launcher verifies txAdmin 8.1.2 and runs its original entry point on the Node 22 runtime from build 38781. The panel stays on loopback. Startup skips the unused public IP checks. Later diagnostics and HTTPS requests use normal routing. The game and [Asset Escrow](asset-escrow.md) still run in a separate Rust process.

| Launch | Purpose |
| --- | --- |
| `FXServer.exe --setup` | Prepare files without starting the dashboard |
| `FXServer.exe +set txAdminPort 40121` | Change the dashboard port |
| `FXServer.exe --txadmin-cfx` | Use the original Cfx dashboard host with the same profile and Rust game server |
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
