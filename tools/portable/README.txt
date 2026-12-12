FxServer-Rust • Windows x64 • 0.1.0 preview 2

Extract the entire ZIP into a new writable directory. Use one launcher at a time.
No Rust, Cargo, Visual Studio or separate Node installation is needed for this preset.
Use Windows 11 x64 with the built-in curl.exe and tar.exe.
Both launchers use portable-setup.exe and require no PowerShell scripts.

RUN.CMD
  Double-click run.cmd. Allow the first start to download the pinned FiveM
  base resources and OneSync dictionary from GitHub. Both are SHA-256 checked.
  In FiveM (GTA V Legacy build 3889), press F8 and type
  connect 127.0.0.1:30120
  Check http://127.0.0.1:30120/dynamic.json and type quit to stop.

TXADMIN.CMD
  Stop the standalone server first. Double-click txAdmin.cmd. The first run
  downloads the official Windows artifact 38781 from Cfx.re and verifies it.
  The dashboard host runs in txRuntime and starts the Rust server as its
  FXServer.exe child. No existing FXServer installation is modified.
  Open http://127.0.0.1:40120 on this PC. Use the private PIN in your console
  to create your own admin. Start the server from the panel after registration.
  Keep txData private. If you move the folder, update the server data path
  in the panel. Use a fresh directory for upgrades and back up your data.

SCOPE
  Local development only. No public listing or remote players. The panel
  integration supports child startup, heartbeat and HTTP health reporting.
  Full txAdmin player tools, bans, the in-game menu, announcements, resource
  management and stock parity are not supported. Process graphs can be
  unavailable on Windows without WMIC. No registration key is bundled.
  Extra frameworks, a database and system chat are not included.

SETTINGS
  Edit server.cfg and server.toml together when changing port 30120.
  Use resources\[local] for trusted scripts. Never expose the local listeners.
  If port 40120 or 30120 is busy, stop the other server before starting.
  If you have preview 1, extract this version into a new folder. Keep your
  old server data and back up your settings before migrating changes.
  See https://github.com/Pandatean/FxServer-Rust for source and setup guides.
