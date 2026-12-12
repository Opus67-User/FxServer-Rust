# txAdmin

## Portable Windows preview

Preview 2 replaces the PowerShell launch scripts with a Rust executable.
If preview 1 fails with `UnauthorizedAccess` while loading `setup-server.ps1`,
extract the new ZIP into a separate directory and use the new launchers.
Keep existing resources and configuration backed up. No execution policy
change is needed. The bootstrap uses the Windows copies of curl.exe and
tar.exe, checks the pinned downloads and keeps existing resource files.
The source build and packaging commands below are for maintainers.

The Windows regression test ran both releases with the process environment
`PSExecutionPolicyPreference=Restricted`. Preview 1 returned
`UnauthorizedAccess`. Preview 2 started twice from an extracted path with
spaces and reused the installed files on restart. The dashboard returned
HTTP 200 and host status reported ONLINE with 32 slots. A separate copy
preserved an edited spawnmanager script and rejected a corrupt dictionary
without overwriting it. The ZIP contains no PowerShell scripts.

Extract the entire release into a new writable directory. Run either
`run.cmd` for direct play or `txAdmin.cmd` for the dashboard. The latter
downloads the pinned stock Windows 38781 artifact once and checks its SHA-256
before extraction. Its unmodified host launches as `txRuntime/txAdmin.exe`.
The managed child at `txRuntime/FXServer.exe` is a copy of the Rust executable.
The host runs locally on [port 40120](http://127.0.0.1:40120). Use the PIN
from the console to create the first administrator, then start the server.
Keep the generated `txData` directory private. See the [launcher guide](../tools/portable/README.txt).

In child mode, the server reads the working directory's `server.toml` before
applying the command line and CFG. It preserves empty arguments and excludes
the intercom token from script convars. The server-only monitor starts from
TOML and sends a structured heartbeat every three seconds on descriptor 3.
The panel validates HTTP health separately. The monitor reports joins and
drops with numeric session IDs, names and empty identifier and hardware
token lists. Player administration, bans,
resource controls, in-game menus and HTTP intercom are not implemented.
Windows without WMIC can report unavailable process statistics.

To package from a clean checkout, run PowerShell 7 with the MSVC Rust
toolchain and the x64 Visual Studio runtime redistributable installed.
Set `$crt` to the full path of the signed x64 Microsoft.VC143.CRT
vcruntime140.dll in the Visual Studio Redist directory.

```powershell
./tools/package-windows.ps1 -Destination "$env:TEMP/fx-build" -RuntimeDll $crt
```

For the December 12, 2026 Windows check, the extracted package started twice
from a path containing spaces using a free game port. The second launch
reused the downloaded data. With the original port settings and downloaded
assets, `python -B tools/check_server_setup.py PATH` checked Freeroam, status,
UDP discovery, 32 synthetic pending admissions, refusal of the 33rd and six
resource archive hashes. These are not 32 game clients.
The txAdmin 8.1.2 run used a disposable test administrator through the host's
environment configuration. Its authenticated host status reported ONLINE
with 32 slots. The dashboard returned HTTP 200 and the child binary matched
the extracted executable. Neither test credentials nor the downloaded
official artifact are packaged. A GTA V Legacy 3889 client mounted all six
client resources and started spawnmanager. Both the authenticated panel
status and the Rust status endpoint reported one player and returned to
zero after client shutdown and peer timeout. The same Rust child stayed
online beyond the 45-second boot timeout.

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
