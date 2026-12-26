# txAdmin

1. Put [FXServer.exe](../README.md#quick-start) in a private writable folder. The dev launcher targets Windows 10 and 11 x64. Double-click it and open [txAdmin](http://127.0.0.1:40120).
2. Use the txAdmin setup wizard to deploy a recipe or select an existing server data folder. Start the server from txAdmin.
3. Connect in FiveM with `connect 127.0.0.1:30120`. The in-game `/tx` menu requires a signed player linked to a txAdmin administrator.

The default launcher installs runtime dependencies and license notices. txAdmin manages the profile, `server.cfg` and resources. The launcher leaves existing server files alone. Standalone commands and `--setup` still install the starter files and skip starter resources you have deleted. Setup can reuse an exact SHA-256 match for Node 26 from `Program Files\nodejs`. To upgrade, stop the game and dashboard, keep `txRuntime` and `txData`, and replace only the top-level EXE.

If an older launcher reports `tar.exe: LZMA codec is unsupported`, replace the top-level EXE with a [current dev build](guide.md#developer-commands) and run it again. The launcher downloads files over HTTPS using its built-in libcurl, verifies the SHA-256 of the official build 38790 `server.7z` and extracts it in Rust for both txAdmin and Escrow. It installs the runtime only after extraction succeeds. The console setup uses Windows PowerShell. The standalone base resources and optional WMIC installer use .NET for ZIP extraction.

The Rust launcher verifies txAdmin 8.1.3 and runs its original entry point on the Node 22 runtime from build 38790. The private panel stays on loopback. A temporary Node module loader hook replaces the single startup public IP lookup in the verified core with its unavailable result. This avoids five staggered probes while preserving the database, HTTP and administrator readiness checks. Later diagnostics, public dashboards and HTTPS requests use normal routing. The game and [Asset Escrow](asset-escrow.md) still run in a separate Rust process.

### Edit the bundled txAdmin

You can change txAdmin's files. Startup continues and prints a warning that begins `WARNING: Monitor resource was edited!`.

| Change | Edit in `txRuntime` |
| --- | --- |
| Web panel and dashboard core | `citizen/system_resources/monitor` |
| In-game menu and server scripts loaded by the Rust game server | `rust-resources/monitor` |

Edits survive restarts. Deleting `rust-resources` reinstalls it from the `citizen` copy. Upgrading to another runtime version keeps your old files only in the backup folder. If you change one of the lines used by the startup optimizations below, txAdmin runs your code without that optimization. On Windows a disposable 38790 profile started with an edited panel stylesheet, `resource/sv_main.lua` and `core/index.js`, and served the edited stylesheet.

For private startup the same hook also batches gzip compression of the panel's static files. The original scan selects and reads the files in order with the existing limits. Up to four gzip operations then run at once with the monitor's own compressor. The cache becomes available only after all operations succeed within the time budget. The hook checks each replacement site for exactly one match, leaves the verified files untouched and unregisters after loading. The [Windows restart comparison](benchmarks.md#private-panel-cache-on-windows) checks all 69 responses with and without gzip.

| Launch | Purpose |
| --- | --- |
| `FXServer.exe --network-setup` | Repeat network selection, then exit |
| `FXServer.exe --setup` | Install standalone starter files without starting the dashboard |
| `FXServer.exe +set txAdminPort 40121` | Change the dashboard port |
| `FXServer.exe --txadmin-cfx` | Use the original Cfx dashboard host with the same profile and Rust game server |
| `FXServer.exe +exec server.cfg` | Run standalone from the current data directory |
| `FXServer.exe --escrow` | Run standalone with licensed assets |

## Portable setup progress and recovery

The [Cfx.re version feed](https://changelogs-live.fivem.net/api/changelog/versions/win32/server) listed 38790 with txAdmin 8.1.3 as the latest Windows Legacy build on December 17, 2026. Its recommended channel still listed 38435 with 8.1.2. The dev launcher pins the [38790 archive](https://cfx-downloads.akamaized.net/prod/01a260ac-f333-769c-9376-ad0c8e680179/server.7z) at SHA-256 `871075af90455c0ac78ae1af7b77e68c49d58f57616d52270c2e0c7ea9ab5406`. The 155 monitor files matched the official [8.1.3 release](https://github.com/citizenfx/txAdmin/releases/tag/v8.1.3). The two solid archive blocks can extract concurrently on a multicore host after verification.

For the upgrade, stop both processes and back up your installation. Leave room for both versions. The launcher recognizes the previous dashboard by its 38781 host hash and standalone Escrow by its 38781 server instance DLL hash. Setup stages the replacement in the same parent directory. When ready, it renames the corresponding old directory to `txRuntime.38781` or `escrowRuntime.38781`. It stops on an existing backup and attempts to restore the previous directory if publishing fails. Move a conflicting backup somewhere safe before retrying. Each runtime upgrades when used. Custom files inside the old runtime remain in the backup and are not loaded by the new runtime. Keep custom resources in your profile. Keep the saved `txData` backup if you plan to roll back.

On a fresh installation or upgrade, the [installer](../src/portable/setup.rs) prepares the dashboard resources and game executable in the staging directory as soon as the archive and txAdmin host pass verification. The Node.js and dictionary transfers can still be running. Setup waits for both tasks to succeed before moving the runtime into place. A preparation or transfer failure leaves the existing dashboard and profile in place. A repeat launch on the current version checks the installed host before repairing dependencies and again before preparing the dashboard.

The console identifies each component. During a transfer it reports bytes received, MiB/s and elapsed time. The percentage appears only when the total is known. Verification and Cfx archive extraction report processed bytes even for short operations. Transfer errors identify the component and the HTTP and curl status codes without printing the download address, query string or ETag.

The launcher makes up to three attempts during one setup run. After an interrupted transfer it requests the remaining bytes only with a strong ETag. A partial response must match the ETag, start at the expected offset, end at the last byte and have a consistent length. A full response to a range request replaces the staged data immediately. A mismatched partial response triggers a fresh request. Closing the launcher discards incomplete staging files. The next launch validates completed installations and can reuse a verified runtime archive.

For Node.js, setup verifies the staged local copy or download against the pinned SHA-256 before publishing it. It does not hash it a second time after installation. An existing portable executable is checked on every launch. A mismatch stops setup and leaves the existing file intact.

Run `cargo test --locked --bin portable-setup -- --nocapture` to reproduce the checks. Loopback fixtures disconnect halfway through a six-byte transfer, resume it, replace it with a shorter full response and change the ETag during a partial response. Tests reject a corrupt prefix, check that errors omit a synthetic signed query, exercise local copy and HTTP fallback with fixture digests, restart without fetching and reject a modified executable. The fixtures do not require a live account, a production Node download or a Windows elevation prompt.

## Network setup

The single-file Windows build asks in the console on first launch. Enter `y` for Online or `n` for Local with a single keypress. Online setup asks separately about port forwarding and remote txAdmin access. The launcher saves the choice in `network-mode.txt` beside the executable. Stop the server and dashboard before changing the choice. For unattended setup, pre-create the file with one of these values.

| Value | Game TCP and UDP | txAdmin TCP |
| --- | --- | --- |
| `local` | `127.0.0.1:30120` | `127.0.0.1:40120` |
| `online` | `0.0.0.0:30120` | `127.0.0.1:40120` |
| `online-txadmin` | `0.0.0.0:30120` | `0.0.0.0:40120` |

Online converts existing IPv4 loopback game endpoints to wildcard listeners at startup. Local converts wildcard endpoints back to loopback. Existing CFG files are preserved. Use the default Node dashboard for independent bindings. The optional original Cfx dashboard host can require matching CFG and dashboard interfaces.

Use a valid `sv_licenseKey` in the active private CFG for signed remote admission through the packaged txAdmin host. Players connect to the server's reachable address. For example, on a LAN use `connect 192.168.1.50:30120` if that is the host address. Never use `0.0.0.0` as a destination. Public directory registration is a separate feature.

Online setup checks the router's [UPnP mappings](https://learn.microsoft.com/en-us/windows/win32/api/natupnp/nf-natupnp-istaticportmappingcollection-add) for game port 30120 and the selected dashboard port. Use `FXServer.exe --network-setup +set txAdminPort 40121` to repeat setup for a custom panel port and pass the same port when launching. Configure nonstandard game ports manually. Remote txAdmin access is optional. Its default HTTP listener is unencrypted. Keep it private or use a secure remote access path such as a VPN.

The launcher asks before adding missing mappings and [Windows Firewall rules](https://learn.microsoft.com/en-us/powershell/module/netsecurity/new-netfirewallrule). It leaves conflicting mappings alone. If UPnP is unavailable it can only configure the firewall. The checks cannot establish internet reachability through another router, carrier NAT or an upstream firewall. Test from another network. Switching back to Local only changes listeners. Remove unwanted persistent router mappings and firewall rules named `FxServer-Rust-PORT-PROTOCOL` separately.

Run `powershell.exe -NoProfile -NonInteractive -File tests/network-setup.ps1` for simulated decisions. The packaged test used a disposable profile on ports 32178 and 42178. Local bound both to loopback. Online accepted HTTP, TLS and UDP getinfo on the host's non-loopback IPv4 address while the panel stayed private. The audit ticket fixture obtained a session and resource configuration. An unsigned request was rejected. This check did not use an external player or modify a real gateway or firewall.

### LAN discovery

On Windows, Online mode advertises the game on the local network by default. Windows publishes the computer name as `<computer>._cfx._udp.local` with the first bound TCP game port, including a custom port. This follows the service format of [FXServer 38781](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-net/src/TcpListenManager.cpp#L107-L219). The Rust host waits for game transport startup and uses the actual bound port when the requested port is zero. It skips Local mode, loopback and IPv6 listeners. The dashboard and the private Escrow worker do not advertise a game.

To disable the announcement, add `sv_registerMulticastDns false` to the active `server.cfg` and restart the game server. The setting is read once at startup. Discovery uses [Windows DNS-SD](https://learn.microsoft.com/en-us/windows/win32/api/windns/nf-windns-dnsserviceregister) for the lifetime of the game process. If the API is unavailable or registration fails, direct connections remain available. Discovery leaves the firewall, port forwarding and Cfx directory settings unchanged.

Run `cargo test --locked --bin fxserver-rust server::mdns -- --include-ignored` on Windows. The tests check the service name, port, request lifetime and mode selection. The opt-in test registered a synthetic service with an ephemeral port on the Windows loopback interface and received a successful callback. A separate resolve attempt on that interface returned Windows error 10051.

The packaged game host also passed same-machine checks with a temporary profile. Local kept the default setting. Online used `sv_registerMulticastDns false` and Online with remote txAdmin used `set SV_REGISTERMULTICASTDNS 0`. In all three cases Lua read the expected value, `/info.json` omitted the setting and UDP `getinfo` returned the requested challenge and server name. The Online checks used the host's non-loopback IPv4 address.

To verify LAN visibility, browse for `_cfx._udp.local` on a second machine on the same subnet, check the advertised port against the first TCP game endpoint and repeat with discovery disabled after the previous record expires.

## Ban and whitelist checks

When txAdmin enables `txAdmin-checkPlayerJoin`, the Rust game host asks the local panel's `/player/checkJoin` route for a decision using the verified player identifiers and name. The host requires a non-IP identifier. With only an IP address, check the signed admission setup and `sv_lan`. A missing panel connection, timeout, invalid response or denial stops admission. A positive response still requires the resource's `playerConnecting` handlers and any deferred card to finish successfully.

The Rust host checks before dispatching the resource handlers. This keeps the panel decision separate from the framework's card even if the framework expects a custom monitor patch. The resource may still print its own patch warning. Both the join check and the monitor player list receive the hardware tokens from signed admission. The list is empty for tickets without hardware claims. Client-supplied form fields cannot override it. The host makes one request with a two-second timeout. The stock 38781 Lua monitor retries and runs its own deferral.

Run `cargo test --locked txadmin_and_framework_must_both_allow_a_signed_join` for a loopback panel fixture with a signed test ticket. For the Windows check, run txAdmin 8.1.3 with a disposable local profile, the packaged game host and `tests/fixtures/admission_card`. Use the test server ID and public key from the signed admission test with the linked ticket in `tests/fixtures/audit-ticket.json`. With ban checks on and the panel whitelist disabled, accepting the resource card admitted the test identity and declining it rejected the connection. In separate `adminOnly` and `approvedLicense` profiles the panel rejected the identity before any card appeared. These HTTP checks used a test resource and a test identity. See the signed test below for moderation after admission.

## OneSync and the in-game panel

New local OneSync presets and portable installations enable Infinity (`onesync on`), extended IDs and population. Existing txAdmin profiles keep their saved mode. In an older profile select **On** in the OneSync setting and restart the game server. Check the active CFG for an explicit `set onesync_population false` if ambient population remains disabled.

Portable profiles without a `server.toml` default to `sv_stateBagStrictMode true` and `sv_protectServerEntities true`. Explicit CFG settings take precedence. Check resources that depend on client-side state bag writes before deploying.

The in-game panel opens the server log through WebPipe. The launcher checks 66 static assets from the pinned monitor and includes them in the client download. The client serves these files after the stock visibility and origin checks. HTML and log data go through the server using the current signed player session and the loopback txAdmin API. The bridge permits selected pages and read operations, the existing player actions and the five allowlist actions. It does not expose arbitrary dashboard routes or forward browser credentials. The first upgrade from the previous menu preserves its monitor folder in `txRuntime/monitor-before-panel`.

The game version of `/server/server-log?refresh12345678` in 8.1.2 references the module and stylesheet under `nui://monitor/panel/`. Legacy pages use `nui://monitor/web/public/`. Both prefixes must resolve through `https://monitor/WebPipe/` because the portable resource stores the files under `nui/dashboard/`. Check the first HTML response as well as the nested log when diagnosing an empty tab.

In a disposable profile the downloaded monitor archive contained byte-identical copies of both entry files. A separate Chromium test used the captured page, simulated admin data and a placeholder log. With the rewritten URLs the dashboard rendered and requested `/WebPipe/legacy/serverLog`. This check excludes a connected FiveM client.

The default Node host uses Windows PowerShell CIM for the process tree and memory samples. The original Cfx dashboard host can still require WMIC. Both `/perf` and the dashboard's `/perf/` use the same metrics handler and credentials.

Run `cargo test --locked txadmin::menu` to check authentication, HTML, legacy script links, route filtering and session changes. For a packaged check, start a disposable profile, request `/perf/` from the game port, and check for 15 buckets each for `svMain`, `svSync` and `svNetwork`. Leave the server running for at least one minute and check the dashboard console for process or metrics errors. In an isolated Windows run with txAdmin 8.1.2 and zero players, the first data record in `txData/default/data/stats_svRuntime.json` contained 2,947 network ticks, 2,947 sync ticks, 1,006 main ticks and 26.02 MiB of game server memory. The separate Node heap field was null. The Rust monitor does not load the stock game-side V8 heap reporter.

A local Lua callback probe returned the expected byte lengths for all 66 files and rejected an invalid origin. Rendering inside FiveM still needs visual verification.

### Live status in the panel

Before this fix the bridge rejected the panel's `/socket.io/` requests. The header showed `unconfigured`, the server log stayed on its loading bars and the dashboard failed on its performance chart. The bridge now forwards live updates for the status, dashboard and server log, and accepts the chart path with a trailing slash. The live console remains blocked in the game.

On December 25, 2026 the original txAdmin 8.1.3 menu ran in a browser against a disposable txAdmin 8.1.3 profile through a proxy with the same route rules. The server name, live server log, dashboard chart and ten other pages loaded. The test proxy also refused two allowlist requests because the old page sends them as `//whitelist/...`. The server bridge already removes the extra slash, and `rejects_lan_only_identities_and_non_menu_routes` now covers both paths. A connected FiveM client was not tested.

The allowlist page can approve or deny a request, deny all requests, and add or remove an approval. txAdmin checks the `players.whitelist` permission for each action. On December 25, 2026 HTTP requests with the bridge's headers ran against a disposable txAdmin 8.1.3 profile. All five actions changed the stored list for a master admin. An admin with only `players.kick` was refused in both cases tested, adding an approval and denying all requests.

When the admin list changes, each pending menu request gets one 403 reply. Run `python -B tests/menu_admins_updated_probe.py target/debug/fxserver-rust.exe`, which expects four replies for normal and latent delivery. Setup replaces the previous bundled `menu.lua` and keeps it as `txRuntime/menu-before-live-status.lua`.

### Signed moderation and restart

Use a disposable local txAdmin 8.1.3 profile, the packaged Windows 38790 bridge and a test admin linked to the signed client. Start [txadmin_signed](../tests/fixtures/txadmin_signed) alongside the monitor, connect a FiveM build 3889 client, then start a second instance with `-cl2` and connect it too. Inspect only the counts in the test output. Issue a test warning to the first slot from the dashboard, schedule a temporary restart for two minutes later and check the player's history after the game process returns.

Two sessions on one account joined as slots 1 and 2. Both reported six tokens in Lua and six entries on the panel, and both received positive admin authentication. Only slot 1 acknowledged receipt of the warning event. Both clients received announcements at 120 and 60 seconds. The shutdown event preceded both disconnects and the next ready message. The warning remained in the panel history and the disposable player database after restart. The two slots shared a license and thus the same history. This does not establish independent account isolation or visual menu rendering. The live run measured the player list. The subsequent join-check change was verified by the payload and loopback tests.

## Master account passwords

The Node dashboard provides synchronous `GetPasswordHash` and `VerifyPasswordHash` calls through the Rust game host. Each call uses a short-lived process with a private stdin pipe. Passwords stay out of command arguments and logs. The host shares the Lua natives' bcrypt implementation and writes `$2a$` hashes at cost 11.

To check the bindings on Windows, set `TXADMIN_TEST_BINARY` to the absolute path of the new package's `package/escrow-host.exe` and run `node --test tests/txadmin.test.mjs`. Without that variable the real binary test is skipped.

For the packaged check, use a fresh, disposable local profile. Launch with `TXHOST_DEFAULT_ACCOUNT=LocalTest:1234567` to exercise txAdmin 8.1.3 master creation with a generated temporary password. Stop the dashboard and unset that variable. In the disposable fixture, set a known test password hash and remove the temporary flag before restarting. The local dashboard accepted the master login and password change, accepted the new password in a fresh session and rejected the old one. This check covers the account store and password routes. It excludes the external Cfx.re OAuth flow.

## Resource configuration

At a token boundary outside quoted text, `#` or `//` starts a line comment. A semicolon inside that comment will not run another command. Put a comment marker before standalone notes such as `# visszaallitas:`.

Resources can read `web_baseUrl` before public registration finishes. A registration response fills a missing or empty value and preserves an explicitly configured hostname. The licensed package does not automatically register a public web address. A loader that needs the public hostname should wait for `_cfx_internal:nucleusConnected` where registration is available, or use its fallback. Only set `web_baseUrl` manually when a real reachable host already serves the required routes.

Use the resource name without category folders. Review permission grants before loading a CFG. The resource needs a manifest but can be stopped.

```cfg
exec @vMenu.Enhanced/config/permissions.cfg
exec @vMenu.Enhanced/config/configuration.cfg
```

A missing file usually means the resource name, path or selected profile is wrong. A managed runtime error concerns [C# execution](guide.md#script-runtimes), even if both CFGs load.

## Console

`[fxserver-rust]` identifies the server, `[resources]` marks starts and stops, and `[script:NAME]` identifies script output. Use `^7` to reset script colors. Set `NO_COLOR` before launch to disable ANSI styling.

## Windows setup checks

For offline archive checks set `CFX_RUNTIME_ARCHIVE` to the official 38790 `server.7z` and `CFX_PREVIOUS_ARCHIVE` to the [38781 archive](https://cfx-downloads.akamaized.net/prod/01a23106-605f-79a2-9698-d124285a9e03/server.7z). Run `cargo test --release --locked --bin portable-setup verified_ -- --ignored --nocapture`. The tests cover a new dashboard, a 38781 dashboard, a standalone Escrow fixture with the old instance DLL, backup retention and a second run without the cached archive. The upgrade test modifies a staged menu asset, checks that the old installation and profile survive rejection, then retries with the original archive. These checks do not execute Windows DLLs.

Run `cargo test --locked --bin portable-setup` to check a solid LZMA2/BCJ archive, a mismatched digest and a ZIP with square brackets in its paths. To check the packaged EXE, start it in a fresh directory, select Local and request the dashboard twice, restarting between requests. Test `--setup` in a separate directory.

On Windows 11 x64 with Windows PowerShell 5.1, the packaged launcher installed the dashboard with an empty tool search path. All 513 files matched the sizes and available CRCs from build 38781, including the renamed `txAdmin.exe`. Both launches returned HTTP 200. The second launch kept the installed runtime and a test file in `txData`. Neither created a root `server.cfg` or `resources` directory. Standalone setup installed the starter files.

The launcher and game host imports were checked against the [Windows 10 SDK 19041 import libraries](https://www.nuget.org/packages/Microsoft.Windows.SDK.CPP.x64/10.0.19041.5), the VC runtimes in the artifact and the [ProcessPrng requirements](https://learn.microsoft.com/en-us/windows/win32/seccng/processprng). A launch on Windows 10 itself remains unverified.

## Optional licensed directory registration

In online mode with a non-loopback primary TCP listener, the licensed host accepts an explicit startup master such as `set sv_master1 "https://servers-frontend.fivem.net/api/serverlist/ingress"`. Listing requires a provider-issued `CFX_LISTING_TOKEN` in the host environment. With `sv_licenseKey`, the server registers with the tokens from its license and [loads the Portal profile](guide.md#server-name-and-logo), also in Local mode. Without one, registration requires `CFX_LICENSE_KEY_TOKEN` and `CFX_NUCLEUS_TOKEN`. These values are separate from the server registration key. Keep them out of CFG files and scripts. The licensed host ignores custom HTTP and UDP masters and reads the destination before starting scripts. Local mode sends no listing.

The destination test uses synthetic credentials and the callback test uses a loopback provider. A licensed registration returned a join code. Cfx [rejected the server](fxserver-38781-audit.md#server-profile-from-the-cfx-portal) in its directory. Relay access remains unverified.
