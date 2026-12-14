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

## OneSync and the in-game panel

New local OneSync presets and portable installations enable Infinity (`onesync on`), extended IDs and population. Existing txAdmin profiles keep their saved mode. In an older profile select **On** in the OneSync setting and restart the game server. Check the active CFG for an explicit `set onesync_population false` if ambient population remains disabled.

The in-game panel opens the server log through WebPipe. The launcher checks 66 static assets from the pinned monitor and includes them in the client download. The client serves these files after the stock visibility and origin checks. HTML and log data go through the server using the current signed player session and the loopback txAdmin API. The bridge permits selected pages and read operations plus the existing player actions. It does not expose arbitrary dashboard routes or forward browser credentials. The first upgrade from the previous menu preserves its monitor folder in `txRuntime/monitor-before-panel`.

The default Node host uses Windows PowerShell CIM for the process tree and memory samples. The original Cfx dashboard host can still require WMIC. Both `/perf` and the dashboard's `/perf/` use the same metrics handler and credentials.

Run `cargo test --locked txadmin::menu` to check authentication, HTML, legacy script links, route filtering and session changes. For a packaged check, start a disposable profile, request `/perf/` from the game port, and check for 15 buckets each for `svMain`, `svSync` and `svNetwork`. Leave the server running for at least one minute and check the dashboard console for process or metrics errors. In an isolated Windows run with txAdmin 8.1.2 and zero players, the first data record in `txData/default/data/stats_svRuntime.json` contained 2,947 network ticks, 2,947 sync ticks, 1,006 main ticks and 26.02 MiB of game server memory. The separate Node heap field was null. The Rust monitor does not load the stock game-side V8 heap reporter.

A local Lua callback probe returned the expected byte lengths for all 66 files and rejected an invalid origin. Rendering inside FiveM and two-player moderation still need signed client verification.

## Master account passwords

The Node dashboard provides synchronous `GetPasswordHash` and `VerifyPasswordHash` calls through the Rust game host. Each call uses a short-lived process with a private stdin pipe. Passwords stay out of command arguments and logs. The host shares the Lua natives' bcrypt implementation and writes `$2a$` hashes at cost 11.

To check the bindings on Windows, set `TXADMIN_TEST_BINARY` to the absolute path of the new package's `package/escrow-host.exe` and run `node --test tests/txadmin.test.mjs`. Without that variable the real binary test is skipped.

For the packaged check, use a fresh, disposable local profile. Launch with `TXHOST_DEFAULT_ACCOUNT=LocalTest:1234567` to exercise txAdmin 8.1.2 master creation with a generated temporary password. Stop the dashboard and unset that variable. In the disposable fixture, set a known test password hash and remove the temporary flag before restarting. The local dashboard accepted the master login and password change, accepted the new password in a fresh session and rejected the old one. This check covers the account store and password routes. It excludes the external Cfx.re OAuth flow.

## Resource configuration

Use the resource name without category folders. Review permission grants before loading a CFG. The resource needs a manifest but can be stopped.

```cfg
exec @vMenu.Enhanced/config/permissions.cfg
exec @vMenu.Enhanced/config/configuration.cfg
```

A missing file usually means the resource name, path or selected profile is wrong. A managed runtime error concerns [C# execution](guide.md#script-runtimes), even if both CFGs load.

## Console

`[fxserver-rust]` identifies the server, `[resources]` marks starts and stops, and `[script:NAME]` identifies script output. Use `^7` to reset script colors. Set `NO_COLOR` before launch to disable ANSI styling.
