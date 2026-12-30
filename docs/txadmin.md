# txAdmin

1. Put [FXServer.exe](../README.md#quick-start) in a private writable folder and double-click it (Windows 10 or 11 x64).
2. Open [txAdmin](http://127.0.0.1:40120). Deploy a recipe or select an existing server data folder, then start the server.
3. In FiveM enter `connect 127.0.0.1:30120`. The `/tx` menu needs a signed player linked to a txAdmin admin.

- The launcher installs runtime dependencies. It leaves existing server files alone.
- **Upgrade:** stop the game and dashboard, keep `txRuntime` and `txData`, replace only `FXServer.exe`.
- On `tar.exe: LZMA codec is unsupported`, replace the EXE with a [current dev build](guide.md#developer-commands).

| Launch | Purpose |
| --- | --- |
| `FXServer.exe --network-setup` | Choose the network mode again, then exit |
| `FXServer.exe --setup` | Install standalone starter files only |
| `FXServer.exe +set txAdminPort 40121` | Change the dashboard port |
| `FXServer.exe --txadmin-cfx` | Original Cfx dashboard host with the Rust game server |
| `FXServer.exe +exec server.cfg` | Standalone from the current data folder |
| `FXServer.exe --escrow` | Standalone with [licensed assets](asset-escrow.md) |

## Edit the bundled txAdmin

| Change | Folder in `txRuntime` |
| --- | --- |
| Web panel and dashboard core | `citizen/system_resources/monitor` |
| In-game menu and server scripts | `rust-resources/monitor` |

- Edits survive restarts. After the start the game server prints `Warning: Monitor resource was edited!` with the changed folders. Files that txAdmin saves itself in `monitor/.runtime`, such as the server icon, do not count. `set sv_monitorEditWarning false` in `server.cfg` turns it off.
- Deleting `rust-resources` reinstalls it from the `citizen` copy.
- After a runtime upgrade, old edits remain only in the backup folder.

## Portable setup progress and recovery

In a terminal the setup shows one line that updates in place. When the output goes to a file or another program, it writes every step and its time.

The launcher pins the [build 38790 archive](https://cfx-downloads.akamaized.net/prod/01a260ac-f333-769c-9376-ad0c8e680179/server.7z), SHA-256 `871075af90455c0ac78ae1af7b77e68c49d58f57616d52270c2e0c7ea9ab5406`, with txAdmin 8.1.3 and its Node 22 runtime.

**Upgrading from 38781**

1. Stop both processes, back up the installation and leave room for both versions.
2. Start the new EXE. Old folders are renamed to `txRuntime.38781` and `escrowRuntime.38781`.
3. If a backup with that name exists, setup stops. Move it away and retry.

- Custom files inside the old runtime stay in the backup. Keep custom resources in your profile.
- Keep the `txData` backup if you may roll back.
- A failed setup leaves the existing dashboard and profile in place. Failed publishing is rolled back where possible.
- Downloads get three attempts and resume when the server allows it. Closing the launcher discards partial files.
- Node.js is checked against a pinned SHA-256. A mismatch stops setup and leaves the file.

Check the installer with `cargo test --locked --bin portable-setup`.

## Network setup

The first launch asks for `y` (Online) or `n` (Local), then about port forwarding and remote txAdmin. The choice is saved in `network-mode.txt` beside the EXE. Stop the server before changing it. For unattended setup, create the file first:

| Value | Game TCP and UDP | txAdmin TCP |
| --- | --- | --- |
| `local` | `127.0.0.1:30120` | `127.0.0.1:40120` |
| `online` | `0.0.0.0:30120` | `127.0.0.1:40120` |
| `online-txadmin` | `0.0.0.0:30120` | `0.0.0.0:40120` |

- Online and Local switch IPv4 loopback and wildcard endpoints at startup. CFG files are not rewritten.
- Remote players need a valid `sv_licenseKey` in the private CFG. They connect to the server's real address, never `0.0.0.0`.
- The launcher asks before adding UPnP mappings and Windows Firewall rules. It leaves conflicting mappings alone.
- For another panel port use `--network-setup +set txAdminPort 40121` and launch with the same port. Set other game ports up manually.

> Remote txAdmin uses unencrypted HTTP. Keep it private or use a VPN.

Internet reachability cannot be checked locally. Test from another network. Switching to Local keeps router mappings and the `FxServer-Rust-PORT-PROTOCOL` firewall rules; remove them yourself.

### LAN discovery

Online mode on Windows announces `<computer>._cfx._udp.local` with the game port. Local mode, loopback and IPv6 listeners are skipped. To turn it off:

```cfg
sv_registerMulticastDns false
```

Restart the game server after changing it. To verify, browse `_cfx._udp.local` from a second PC on the subnet.

## Ban and whitelist checks

When txAdmin enables `txAdmin-checkPlayerJoin`, the server asks the local panel before resource `playerConnecting` handlers run. Both must allow the player.

- A missing panel, timeout (two seconds), invalid reply or denial blocks the join.
- The check needs a non-IP identifier. If there is only an IP, check signed admission and `sv_lan`.

## OneSync and the in-game panel

- New local and portable installs use `onesync on` with extended IDs and population. Older txAdmin profiles keep their mode: select **On** and restart.
- If there is no ambient population, look for `set onesync_population false`.
- Portable profiles without `server.toml` default to `sv_stateBagStrictMode true` and `sv_protectServerEntities true`. CFG settings win. Check resources that write state bags from the client.
- The panel serves selected pages, player actions and allowlist actions. The live console works in game too: reading needs the txAdmin permission `console.view`, commands need `console.write`. Other dashboard routes are blocked in game.
- The first upgrade keeps the previous menu in `txRuntime/monitor-before-panel`, and the previous `menu.lua` as `txRuntime/menu-before-*.lua`. An edited `menu.lua` is not replaced; put your changes into the new one to get the live console fix.
- The menu pages were tested in a browser. Rendering inside FiveM is unverified.
- The default Node host samples processes with PowerShell CIM. The Cfx dashboard host may need WMIC.

Check the bridge with `cargo test --locked txadmin::menu`.

## Master account passwords

The Rust host provides `GetPasswordHash` and `VerifyPasswordHash` (bcrypt, `$2a$`, cost 11). Passwords never appear in command arguments or logs. Cfx.re OAuth is not covered by the tests.

## Resource configuration

Use the resource name without category folders, and review permissions before loading a CFG.

```cfg
exec @vMenu.Enhanced/config/permissions.cfg
exec @vMenu.Enhanced/config/configuration.cfg
```

- `#` or `//` at a token boundary, outside quotes, starts a comment.
- A missing file usually means a wrong resource name, path or profile.
- A C# startup error is a [C# problem](guide.md#script-runtimes), even if the CFGs load.
- `web_baseUrl` may be empty until registration finishes. Set it only if a reachable host already serves those routes.

## Console

`[fxserver-rust]` is the server, `[resources]` marks starts and stops, `[script:NAME]` is script output. `^7` resets colors. Set `NO_COLOR` to disable colors.

Selecting text in a Windows console window pauses every program that writes to it. This froze txAdmin (`txAdmin was frozen`, `monitor request failed: Timeout`) and can stop the game server too. The server therefore turns off selection by dragging. Copy text from the txAdmin live console. **Mark** in the window menu works too: the server keeps running, and the window shows the waiting lines when you press Esc. After a long pause, one line says how many were left out.

## Public server list

On in Online mode, see [the guide](guide.md#public-server-list). It needs Online mode, a non-loopback TCP listener and a valid `sv_licenseKey`. Local mode sends no listing, and custom masters are ignored when a license is active.
