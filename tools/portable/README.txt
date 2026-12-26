FxServer-Rust • Windows x64 • 0.1.0 preview 8

Extract the entire ZIP into a new writable directory. Use one launcher at a time.
No Rust, Cargo, Visual Studio or separate Node installation is needed for this preset.
The launcher targets Windows 10 and 11 x64 and includes the 7z decoder.
The launchers use portable-setup.exe. The optional WMIC installer uses the
built-in Windows PowerShell.

RUN.CMD
  Double-click run.cmd. Allow the first start to download the pinned FiveM
  base resources, OneSync dictionary and Node 26.14.0. All downloads are
  SHA-256 checked. The standalone command is FXServer.exe +exec server.cfg.
  To use an existing server-data directory, open a terminal there and run
  "C:\path to release\FXServer.exe" +exec server.cfg from that directory.
  The starter server.cfg runs spawnmanager and freeroam, a small spawn script
  in resources\[local]. mapmanager and baseevents are installed for scripts
  that depend on them. Deleted base resources are not installed again.
  In FiveM (GTA V Legacy build 3889), press F8 and type
  connect 127.0.0.1:30120
  Check http://127.0.0.1:30120/dynamic.json and type quit to stop.

ESCROW.CMD
  Copy your licensed client resource including its hidden .fxap to
  resources\[local]. Add ensure "your resource name" to server.cfg and
  supply sv_licenseKey there or use the CFX_BENCH_LICENSE_KEY environment
  variable. Keep your key private. Double-click escrow.cmd.
  First launch downloads the official 38790 archive, verifies SHA-256 and
  installs the DLLs and data in escrowRuntime. The game and worker run on
  Rust. Use a signed FiveM client on loopback. Trusted Lua resources require
  escrow_lua_resources in TOML. This launcher runs separately from txAdmin.
  https://github.com/Opus67-User/FxServer-Rust/blob/main/docs/asset-escrow.md

TXADMIN.CMD
  Stop the standalone server first. Double-click txAdmin.cmd or FXServer.exe.
  Use FXServer.exe +set txAdminPort 40121 to choose another port. First use
  downloads the official Windows artifact 38790 from Cfx.re and verifies it.
  The dashboard host runs in txRuntime and starts the Rust server as its
  FXServer.exe child. No existing FXServer installation is modified.
  On first launch choose Local or Online. In Online mode the setup checks
  game port 30120 (TCP/UDP) and asks separately about remote txAdmin (TCP).
  Use portable-setup.exe network-setup to change the saved network mode.
  The Node dashboard uses Windows PowerShell CIM for process statistics.
  Open http://127.0.0.1:40120 on this PC. Use the private PIN in your console
  to create your own admin. Start the server from the panel after registration.
  Keep txData private. If you move the folder, update the server data path
  in the panel. Use a fresh directory for upgrades and back up your data.

EXTERNAL SERVER DATA
  Select the directory containing server.cfg and resources in txAdmin,
  or launch from that directory with +exec. Only run trusted resources.
  In dashboard mode, set resources_useSystemChat 1 and ensure chat to use
  the official system chat from the verified dashboard installation.
  Use 127.0.0.1 for both endpoint_add_tcp and endpoint_add_udp.
  Without server.toml the portable host supplies OneSync, voice and monitor.
  For SQL use the reviewed OxMySQL 2.14.4 release and a local test schema.
  For ESX with ox_lib 3.43.2 keep the original dist folder and db.sql.
  Keep the original cfxlua-require and ox_lib folder names under resources.
  Use ensure ox_lib to start both. Keep only one copy of the dependency.
  Back up ox_lib/ox.db and its sidecar files before changing resources.
  For Ox Core 1.5.14 use MariaDB 11.4+ with the original install.sql,
  OxMySQL 2.14.4 and ox_lib 3.36.4. Use only a disposable local schema.
  Ox Core uses a shared LAN development identity. Use one client at a time.
  See docs/local-mysql.md and docs/txadmin.md on GitHub for setup and limits.

SCOPE
  Online connections require signed admission. Public listing is unverified. The panel
  supports child controls, resource reports and controls, HTTP and trace
  heartbeats, roster updates, announcement events and kicking players.
  The authenticated in-game menu, persistent bans and
  full stock parity are still open. No registration key, extra frameworks
  or database server are bundled.

SETTINGS
  Edit server.cfg and server.toml together when changing port 30120.
  Use resources\[local] for trusted scripts. Keep txAdmin private unless needed.
  If port 40120 or 30120 is busy, stop the other server before starting.
  If upgrading, extract this version into a new folder. Keep your
  old server data and back up your settings before migrating changes.
  See https://github.com/Opus67-User/FxServer-Rust for source and setup guides.
