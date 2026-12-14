# txAdmin

[Monitor results](resource-host-comparison.md#portable-txadmin) from the Windows 38781 runs on December 13, 2026.

## Portable Windows preview

Place Preview 13's single `FXServer.exe` in a new private writable folder
on Windows 11 x64. Double-click it for txAdmin. Setup creates editable
files alongside it and downloads verified dependencies on first use.
Keep the generated folders for future launches. Run one mode at a time.
The panel and game listeners use loopback. Keep the installation, txData
and any database configuration private. Only run trusted resources.

| Launch | Result |
| --- | --- |
| `FXServer.exe --setup` | Prepares the base files without starting a service. |
| `FXServer.exe +exec server.cfg` | Uses server.cfg and resources in the current directory. |
| `FXServer.exe` | Opens dashboard setup on http://127.0.0.1:40120. |
| `FXServer.exe +set txAdminPort 40121` | Uses a different loopback dashboard port. |

### Console channels

The interactive terminal and the txAdmin game process label each line.
The label uses a 20-character field and a stable channel color following
the Windows 38781 console layout. Long labels show their first 20 characters.

```text
[       script:garage] Ready
[           resources] Started resource garage
[     script:dispatch] Dispatch online
[       fxserver-rust] HTTP status listening on http://127.0.0.1:30120 (2 resources discovered)
```

Lua `print` and Node console messages support `^0` through `^9` colors.
Use `^7` to reset. Set the `NO_COLOR` environment variable before launching
to keep the labels without ANSI colors. Redirected standalone output,
Lua console listeners and `GetConsoleBuffer()` retain their raw messages.
The dashboard's own messages and external runtime diagnostics may use
their own formatting.

### Load configuration from a resource

In the active profile's `server.cfg`, use the resource name without its
category folders. Review the files first. These commands run with server
permissions, including any grants to `builtin.everyone`.

```cfg
exec @vMenu.Enhanced/config/permissions.cfg
exec @vMenu.Enhanced/config/configuration.cfg
```

The resource must have a discoverable manifest. Its scripts do not need
to be running. Quote the whole path if it contains spaces. Nested
`exec @resource/path` commands run in order with the usual CFG limits.
The file must stay inside the named resource. This applies to startup
CFGs and command-line `+exec`.

An isolated Windows profile with the original vMenu.Enhanced manifest
and both CFGs under `resources/[scripts]` passed 83 Lua `GetConvar` checks
and 10 `IsPrincipalAceAllowed` checks before starting the menu. Running
the menu itself still requires its managed server runtime.

### Automatic Asset Escrow

Put `sv_licenseKey` in the private CFG executed by the active txAdmin
profile. Start or restart the game in the dashboard. The managed Rust
child authenticates with Cfx before loading resources. No Escrow flag
or second launcher is needed. See [trusted Lua and key handling](asset-escrow.md#portable-release).

For a separate data folder, open a terminal there and supply the full
executable path. In PowerShell use `& "C:\FX Server\FXServer.exe" +exec server.cfg`.
The installation directory owns the runtime files. The current directory
owns the game data. With no TOML the package supplies the game, voice,
OneSync, pinned Node and monitor defaults. An existing server.toml keeps
its custom paths and limits. Explicit OneSync CFG settings take effect.
The private MySQL connection string selects the reviewed OxMySQL build.

For Ox Core 1.5.14 see the [MariaDB setup](ox-core.md).

### Single executable build and verification

Build the [Escrow bridge](asset-escrow.md#build-and-run) first and set
`CFX_ESCROW_BRIDGE` to its path. From the repository root run

```powershell
.\tools\package-windows.ps1 -SingleFile -Destination D:\Builds\Preview13
```

Distribute only the top-level `FXServer.exe`. The package subdirectory
contains build inputs. The launcher links the MSVC runtime statically.
The embedded Rust Escrow host uses the shared runtime provided with
the verified Cfx components. No separate
setup program or Rust toolchain is required on the target machine. WMIC
installation is optional via `FXServer.exe --install-wmic` for process
statistics and can require administrator approval.

### Why txAdmin downloads FXServer

The dashboard uses the official Windows build 38781 to host txAdmin 8.1.2.
On first use in a fresh installation the launcher verifies the archive,
installs it in txRuntime and renames the original executable to txAdmin.exe.
Since Preview 11, txAdmin launches the embedded shared-CRT Rust game
host as `txRuntime/FXServer.exe`. Its worker reuses the verified Cfx
components there. The dashboard and worker have separate roles.
Keep txRuntime in place to reuse the installation. A fresh installation in
another folder downloads it again. Choose `FXServer.exe +exec server.cfg` to skip the dashboard and
its Windows server archive. Both paths use the pinned base resources,
OneSync dictionary and Node 26.14.0. First use needs internet access.

The launcher verifies the stock client scripts, NUI and chat files against
a combined SHA-256 and prepares a separate txRuntime/rust-resources folder.
In a dashboard profile use `set resources_useSystemChat 1` before
`ensure chat` to select the official system chat. The monitor supplies
notification handlers and the in-game menu. Persistent ban and whitelist
enforcement are separate from menu authentication.

### In-game menu

Start through the dashboard with the in-game menu enabled. Use `/tx` or
`/txadmin` in chat, or `tx` in the FiveM console. A dashboard browser login
alone does not identify a game client. The server requires signed admission and a provider
identity linked to an admin in txAdmin. See the [ticket setup](server-audit-comparisons.md).
The default IP-only LAN session cannot open the menu.

The system monitor passes server-owned identifiers to the loopback
`/auth/self` endpoint. Only the account name and permissions reach the
client. The monitor clears access on disconnect or an admin list update.
The WebPipe bridge permits player lookup, messages, warnings, kicks, bans,
notes, whitelisting and action revocation. It constructs its own headers.

[Older release checks and platform-specific results](https://github.com/Pandatean/FxServer-Rust/blob/63d34b2a2430a656f41d016026d2d321d38b86ff/docs/txadmin.md#preview-6-verification)

## Child lifecycle probe

Run from the checkout with Node.js and a trusted, unmodified Windows FXServer
38781 monitor directory. The probe executes its JavaScript entry point, so
only use a trusted installation. The VM context is not a security boundary.

```powershell
cargo build --locked
node --test tests/txadmin.test.mjs
node tools/txadmin.mjs target/debug/fxserver-rust.exe C:/FXServer/citizen/system_resources/monitor
```

The [launcher notes](native-compatibility.md#bundled-system-resources)
describe the dedicated stock monitor process. In the probe, Node supplies
the server identity and convars to the installed 8.1.2 entry point and
records module requests without loading their targets. The three checks
cover no mode, monitor mode (dashboard core), and server mode (heap reporter).

The installed monitor's `core/index.js` supplies the child argument suffix
`+set txAdminServerMode true +exec server.cfg`, the HTTP health contract,
and the host shutdown command. The probe uses this subset directly with a
temporary TOML file for an ephemeral IPv4 loopback listener. The child
environment excludes all `CFX_*` entries. A Lua resource
reads the child's actual mode convars. The probe requires HTTP 200 without
redirection, validates the client count and optional numeric slot limit,
and checks the CFG's generation-specific hostname. It writes
`quit "host shutting down"` to stdin and waits for exit code zero before
launching again from the same directory. A 15-second deadline per child
forces cleanup on stalls and fails the run.

On 2026-12-12 with Node 26.14.0 on Windows, all three module checks and
four Node tests passed. Two launches of the existing Rust debug executable
reported zero clients and 12 slots, distinct hostnames and clean exits.
The second launch followed the first child's exit.

This is a compatibility probe. It does not change Rust startup without a
CFG, start the actual txAdmin dashboard or child resource, or test IPC,
authenticated management, heap reports, crash recovery or a live stock
server. A successful run establishes no stock end-to-end parity count.
