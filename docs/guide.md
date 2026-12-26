# Local server setup

For the Windows download, follow [txAdmin](txadmin.md). For a source build, install stable Rust, Visual Studio C++ Build Tools and the Windows SDK, then run `setup.cmd` from the repository root. Start the generated server again with `server-data\run.cmd`.

## Resources

1. Put each trusted resource under `resources\[local]\NAME` with its `fxmanifest.lua`.
2. Add `ensure NAME` to the active `server.cfg` after its dependencies. Use `refresh` then `ensure NAME` for newly installed resources.
3. Check [active resources](http://127.0.0.1:30120/info.json). In FiveM press F8 and enter `connect 127.0.0.1:30120`. Use `restart NAME` to reload or `quit` to stop the server.

New servers start `spawnmanager` and `freeroam`, a small [spawn script](../resources/%5Blocal%5D/freeroam/client.lua). Setup also installs `mapmanager` and `baseevents` once for scripts that depend on them. Deleted base resources are not restored. With OneSync on, the server sends its own `rust_client` resource for server-created blips and the Fog of War camera. It has no built-in spawn, so without a spawn resource players stay on the loading screen. The former `local_builtin_resources` setting is accepted but has no effect.

For a custom profile, TOML paths are relative to the TOML file. Ordinary `exec` paths use the working directory. See [resource CFGs](txadmin.md#resource-configuration).

### Server name and logo

Cfx manages the server name, tagline, description, tags, language, banner and logo in the [Cfx Portal](https://portal.cfx.re/). In builds after Beta 13, a server with `sv_licenseKey` loads them within about half a minute of starting and checks for changes every three minutes. Portal values replace `sv_hostname`, `sv_projectName`, `sv_projectDesc`, `tags`, `locale`, `banner_detail` and the server icon. Empty Portal fields keep the values from `server.cfg`.

Cfx publishes the profile only while an original FXServer runs with the same key and for a few minutes afterwards. It [does not accept Rust servers](fxserver-38781-audit.md#server-profile-from-the-cfx-portal). For the first setup and after each change in the Portal:

1. Start the original FXServer with your key, wait until it is running and stop it.
2. Start this server within five minutes. The console shows `Loaded the server profile from the Cfx Portal`.

The server saves the profile as `cfx-profile-CODE.json` in its data folder and uses that copy on later starts. Delete the file to return to the values in `server.cfg`.

### Missing client files

When building `resource.rpf`, the server warns once per missing path and packages the remaining files. For example, `Warning: clothing skipped missing file shop.meta` means the resource can start, but the client may lack the corresponding clothing definitions. Restore the file and run `restart clothing` to include it. The original manifest stays unchanged.

The resource manifest itself is required. Invalid paths, files outside the resource, permission errors, oversized files and failed reads still prevent packaging. Server scripts and shared scripts needed by the server must still load successfully.

The Windows loopback check used eight FiveVault resources with 20 missing metadata files. Beta 8 started none of the eight. With this change, both a fresh startup and a restart using the same stream cache listed all eight in `/info.json`, reported 20 warnings and advertised 19,932 stream entries through `getConfiguration`. Each downloaded `resource.rpf` matched its advertised SHA-1. This checks packaging and delivery only. In-game clothing appearance was not tested.

### Large streaming resources

Ordinary resources can include up to 65,536 recognized stream files and 32 GiB of packed stream data per resource. Each file must fit within 64 MiB. Asset Escrow staging has separate limits. The client archive still has its own 4,096-file limit.

Leave space under the server root for `.fxserver-stream-index-v1`. Its disk use is roughly the size of the packed assets plus metadata. A rebuild also needs temporary space for the groups being replaced. The server automatically selects up to 16 workers for large packs. Subsequent launches reuse unchanged groups. No configuration change is needed.

### nginx and other proxies

The game server accepts client connections and downloads through an HTTP proxy. It uses `X-Real-IP`, or `X-Forwarded-For` when that header is missing, only from peers in `sv_proxyIPRanges`. The default is `10.0.0.0/8 127.0.0.0/8 192.168.0.0/16 172.16.0.0/12`. List only your proxy addresses, because any host in the range can report another client address and skip the HTTP rate limits.

To serve only the downloads through nginx, add this to `server.cfg` and replace the example names and addresses:

```cfg
set sv_proxyIPRanges "127.0.0.1/32"
fileserver_add ".*" "http://files.example.com/files"
```

```nginx
proxy_cache_path /var/cache/nginx/fxserver levels=1:2 keys_zone=fxserver:10m max_size=20g inactive=7d;

server {
    listen 80;
    server_name files.example.com;

    location /files/ {
        proxy_pass http://127.0.0.1:30120;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_cache fxserver;
        proxy_cache_key $uri$is_args$args;
        proxy_cache_valid 200 7d;
        proxy_cache_lock on;
    }
}
```

nginx serves a cached file without asking the game server to check the session token. Remove the `proxy_cache` lines if every download must be authorized. Clear the cache after changing a resource. Set `sv_httpFileServerProxyOnly true` to refuse direct downloads other than `resource.rpf`.

To proxy the connection endpoint as well, forward `/` with the same headers and add `proxy_buffering off`, which lets connection deferrals reach the client immediately. The game itself still needs the UDP port. Point clients to it with `set sv_endpoints "203.0.113.10:30120"`, or forward both protocols with the nginx `stream` module on a separate machine. In this example the game server is `10.0.0.5`:

```nginx
stream {
    server {
        listen 30120;
        proxy_pass 10.0.0.5:30120;
    }
    server {
        listen 30120 udp reuseport;
        proxy_pass 10.0.0.5:30120;
    }
}
```

Add the `stream` proxy's own address to `sv_proxyIPRanges`. It hides the player's address, so `ip:` identifiers and IP bans see the proxy. Do not combine a proxy with `sv_lan true` unless it sends `X-Real-IP`. Online sessions require an IPv4 client address, so do not publish an AAAA record for the connection endpoint. Run `cargo test --locked prox` for the address and session checks.

## Script runtimes

The Windows classic C# host supports live `API.GetConvar`, `GetConvarInt`, `GetConvarBool` and `GetConvarFloat` calls on the managed script thread. Rebuild the host and its companion `CitizenFX.Core.Server.dll` together. The server checks each read against the resource name, returns the fallback for private or denied names and uses the Lua numeric parsers. Text ends at the first NUL and .NET replaces malformed UTF-8. Run `cargo test --locked --bin fxserver-rust managed_ -- --include-ignored` with `FX_CLASSIC_REFERENCE` set to the stock classic reference. The attribute fixture reads settings during construction and after a delayed tick to check that changes are visible.

- **Lua** runs shared scripts before server scripts. See [CfxLua syntax and types](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/cfxlua.md).
- **Node.js** is included in the portable setup. For source builds set `node_executable` to an absolute path in `server.toml`. Optional `[node_versions]` entries map a manifest major version to an executable. Use only trusted scripts. [Modules](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/node-runtime.md) · [Yarn and webpack](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/resource-host-comparison.md#builders-and-chat) · [MySQL](local-mysql.md)
- **C#** supports a limited classic host on Windows. Set `[managed].host` and pin one reviewed assembly per resource by SHA-256. Up to 32 reviewed DLLs per resource can be pinned under `[managed.dependencies.'resource-name']` using resource-relative paths with forward slashes and unique DLL names. The host discovers public and nonpublic attributed events, commands and ticks. [Restricted reflection and callback ordering](fxserver-38781-audit.md#classic-callbacks) require rebuilding both host files. The classic host accepts network events with `[FromSource]` parameters, nested data and HTTP body and cancellation callbacks. The released vMenu.Enhanced 1.0.22 assembly still fails CLR verification. See the [managed bridge tests and remaining limitations](managed-vmenu.md) and [host build and configuration](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/mono-runtime.md#run-the-trusted-starter-on-windows).

### Qbox startup

Use the unmodified multiline loot arrays in `ox.cfg`. Load the recipe's `permissions.cfg` in the startup CFG. It grants `resource.ox_lib` access to `command.add_ace`. Keep that grant scoped to the library. See [startup ordering and differences from Windows 38781](native-compatibility.md#qbox-resource-startup).

The Windows packaged game host was checked with Node 26.14.0, OneSync on, local OxMySQL and a disposable MariaDB 13.1 schema on loopback. Use [the Qbox recipe](https://github.com/Qbox-project/txAdminRecipe/tree/0a12aa7) for the SQL imports and copy qbx_npwd's config to NPWD. Set NPWD's debug level to `debug` to see schema validation. Keep the existing server data and credentials out of the test directory.

The test loaded `ox.cfg`, then cfxlua-require 1.0.2, ox_lib 3.43.2, oxmysql 2.15.0, qbx_core 1.24.1, ox_target, ox_inventory 2.48.3, ox_fuel 1.5.4, qbx_vehicles, qbx_vehicleshop, pma-voice, loadscreen 2.2.1, screencapture 0.18.1, qbx_npwd and the NPWD 3.16.0 release. A local probe and hardcap brought the status count to 16. The permission and misc files ran after the resources.

The probe decoded both seven-row JSON lists, loaded the fuel config as text, checked polygon and rotated box membership and registered 80 restricted commands through ox_lib. All 80 grants were available after startup and all 80 unrelated-principal checks were negative. NPWD initialized its QBX bridge, called a nested Lua function returned by an export, and [validated the player schema through OxMySQL](local-mysql.md#bundled-mysql-pools). The probe exercised startup without connected players.

A separate full startup replay used the recipe's `qbox.yaml` on Windows with the same Node and MariaDB versions. Prepare an isolated data directory with all recipe resource groups, the stock 38781 system chat and all nine SQL imports in recipe order. Apply the recipe's item, image, logo and NPWD config copies. The replay used NPWD debug logging with Sentry disabled. Set a loopback bind and the disposable database URL, enable OneSync big mode, local OxMySQL and system chat, and disable the extra local spawn resources. Use the Qbox and NPWD settings and the exact `ensure` order from the recipe's server.cfg. Execute voice.cfg and ox.cfg before the resources and permissions.cfg and misc.cfg afterwards.

The release host reported 93 discovered resources and 81 distinct entries in `/info.json`, including chat and hardcap. NPWD initialized its QBX bridge and validated the database schema. Inventory loaded 303 items. There were no command errors or denied grants. The Qbox entity blacklist notice and ox_lib's warnings about five default networking convars remained visible. This checked resource startup and shutdown. It did not exercise txAdmin deployment, character admission, voice or phone gameplay.

### Lua startup

The Rust host reads manifest-declared server and shared Lua scripts as text up to 8 MiB each. Each file can use up to 8 million counted instructions during synchronous startup, with 32 million shared across the resource. If one file exhausts its allowance, later files can still start while the resource has budget left. Exhausting the resource budget fails the start. Fix the offending script and run `ensure NAME` again. The manifest and dynamic `load()` limit remains 1 MiB, the Lua memory ceiling remains 16 MiB per VM and normal runtime work retains its 1 million instruction budget. These are Rust host limits.

Run `cargo test --locked startup` to cover large shared files, glob order, runaway loops, binary rejection, runtime budgets and retry after a failed start. A separate Windows package check used `[pvp]/framework` with 22,000 translations in a 2,133,843-byte shared script and a 1,600,000-iteration sum in `src/server/systems/f5v3.lua`. A later file read the last translation and the sum `1280000800000` on both start and restart. In a separate run with the same workload and embedded OxMySQL 2.15.0, local MariaDB reads, writes, transaction commit and rollback also passed. These checks used generated scripts.

### Screencapture verification

The server uses the ordinary JavaScript worker for screencapture. It does not check the resource name, version, entry path or script digest to enable built-ins. The resource must still declare its scripts and any aliases its consumers expect. The stock bundle uses the literal event name `screencapture:captureScreen`. Check client URLs and event names when renaming resources.

Set `NODE_EXECUTABLE` to an absolute Node path and `SCREENCAPTURE_RESOURCE` to the extracted resource folder. Run `cargo test --locked --test server_administration screencapture_upload -- --ignored`. The fixture runs twice with a Lua resource depending on screenshot-basic. It loads the original 0.18.1 server script, then repeats the test under `custom_capture` with a different version string, a modified bundle at `src/main.js`, a second entry script and a local CommonJS helper. An ENet peer receives the capture event and posts 131,076 synthetic bytes as multipart data. The test checks the HTTP success status, the length and both ends of the base64 data URL received by Lua, then a 401 on token reuse. The callback frame must fit below 1 MiB after JSON encoding. The check covers server-side transport and the export alias. It does not exercise a game renderer, NPWD or live video.

### Node.js verification

Server `.js` scripts can load npm packages with `require`, `import` and `import()`. Install them in the resource folder, for example `npm install discord.js` next to `fxmanifest.lua`, and list only your own script in the manifest. The server never downloads packages itself.

The loader accepts CommonJS, ES modules, JSON and extensionless files. It follows `exports`, `imports`, `main` and `type` in `package.json`, and pnpm links that stay inside the resource. A script containing `import`, `export` or top-level `await` runs as an ES module, so its variables are not global. If top-level `await` takes longer than five seconds, the resource continues starting and the script finishes in the background. Use `import()` instead of `require` for a package that uses top-level `await`. `import.meta.filename`, `import.meta.dirname` and `createRequire` work inside the resource.

Scripts and packages share [the same built-ins](../src/scripting/node_builtins.js) with bare or `node:` names. By default a package can load `child_process`, `worker_threads`, `vm` and similar modules, but using them throws `ERR_ACCESS_DENIED`. The console then names the missing permission. Grant it in `server.cfg` with the FXServer commands:

```cfg
add_unsafe_worker_permission my-resource
add_unsafe_child_process_permission my-resource
```

The first line allows `worker_threads`. The second allows `child_process`, `cluster` and native `.node` add-ons, which packages such as `sharp`, `better-sqlite3` or `canvas` need. Either line also allows `vm`. The lines can come before or after `ensure`, but have no effect once the server has started.

A resource with the child process permission has the full rights of the server account. The resource folder no longer contains it, so use this only for code you trust. Host environment values are not passed on. On Windows, `PATH` contains only `System32`, so give the full path of other programs or set `env.PATH`. Relative paths start in the resource folder. Output from workers and child processes with inherited output goes to the server console. An inherited input is empty. As on FXServer, a child process can outlive its resource, so stop it in `onResourceStop`.

One resource can load up to 16,384 module files, 32 MiB per file and 256 MiB in total. Its JavaScript heap is limited to 512 MiB.

Run `cargo test --locked node_ -- --ignored` with `NODE_EXECUTABLE` set to verify package loading, binary data, aliases, streams, callbacks and resource restarts. On Windows with Node 26.14.0, all 140 packages tried from npm 11.21.3 and `playwright-core` loaded through both `require` and `import`. Separate resources used `chalk`, `glob`, `lru-cache`, `prettier`, `undici`, `tar`, `ssri` and `fs-extra`. `@npmcli/promise-spawn`, a minimal Node-API add-on, child processes, a forked script and workers ran with the `server.cfg` permissions.

On Windows, a drive alias or short directory name can differ from the canonical directory granted to Node.js. For an aliased resource, the standard Node worker returns the canonical path from its own `GetResourcePath` so recursive directory entries use the same parent path. The filesystem wrapper resolves either spelling against the verified root before checking each child. The Lua binding keeps its original display path. To exercise this case, set `TEMP` and `TMP` to a directory on a temporary drive alias and run `cargo test --locked -- --ignored node_builtins_are_shared node_resource_files_and_loopback` with `NODE_EXECUTABLE` set. These checks cover file reads and writes, recursive directory listings, traversal and hard links.

Use trusted scripts. The resource VM permits string compilation for bundled dependency wrappers. Its separate Node process uses zero-filled buffers, blocks string compilation in the outer host and runs with Node permissions enabled. The process facade starts with an empty environment that belongs to the resource. Worker threads, child processes, native add-ons and raw VM access require the `server.cfg` permissions. Explicit operator pins and dedicated database and network workers retain their separate checks.

### Node filesystem and network access

Ordinary JavaScript resources can now read and **modify files in their own resource directory**, including scripts, and **connect to network services and listen on ports**. Install only trusted resources. Use `path.join(GetResourcePath(GetCurrentResourceName()), 'data.json')` with `fs` or `fs/promises`. Relative paths, @ mounts and other resources' directories return ERR_ACCESS_DENIED. Writes persist across restarts. The worker checks path components before access and rejects links, multiply linked files and file descriptors it did not open. Recursive `readdir` and `opendir` first check the whole subtree synchronously, including for callback and promise calls. Large trees can delay the resource. The worker refuses traversal if it finds a link anywhere below the requested directory. Link creation and recursive watches remain unavailable. Do not rely on the JavaScript VM to isolate hostile code or change the directory tree from another process during access.

Node handles DNS, TCP, UDP, HTTP, HTTPS, HTTP/2 and TLS. The web globals include fetch, FormData and WebSocket. The script loop polls active Node I/O alongside resource timers. Network access includes local services. Use host firewall rules to control exposure. The portable Node 26 worker uses `--allow-net`. Node 22.23.4 accepts network I/O without this flag.

On Windows, the first resource that needs network access checks the configured Node executable. For an `.exe` runtime, the server saves a 32-byte SHA-256 digest of the executable contents and the flag result in `.fxserver-node-flag-v1-*` in the server root. The filename depends on the executable path. On the next server start the server reads the executable and checks the digest before reusing the result. A missing or invalid record triggers a fresh probe. The cache is optional and can be deleted while the server is stopped. A read-only server root still works. Other platforms keep the result in memory for the script thread.

Run `cargo test --locked --test server_administration node_resource_ -- --ignored` with NODE_EXECUTABLE set. For the reference run, create a disposable server directory containing data.txt with the bytes `server`, resources/other/data.txt with `other` and resources/probe/data.txt with `resource`, all without line endings. Copy [node_io.js](../tests/fixtures/node_io.js) to resources/probe/test.js. Use a cerulean GTA5 manifest with `node_version '22'` and `server_script 'test.js'`. Start probe on a fresh loopback LAN server and compare PROBE lines by key. The script writes files, including new.js. Use an empty fixture directory for each run.

All 35 behavior results matched Windows FXServer 38781 with embedded Node 22.23.4 on both standalone Node 22.23.4 and 26.14.0. The version line records the runtime separately. Checks cover path permissions, error codes, file descriptors, directory creation, binary reads and writes, callback and promise I/O, streams, DNS localhost lookup, TCP and UDP echo, HTTP and fetch. The recursive checks compare sorted paths and directory entry types from sync, callback and promise reads, sync and async directory iteration, and denial of a sibling resource. The DNS fixture binds a local UDP socket that receives two queries without answering them. Both resolver APIs reported `ETIMEOUT` with one try each. No external resolver is needed for those checks.

For the restart check, use [node_http_restart.js](../tests/fixtures/node_http_restart.js) as the probe script and set `node_test_port` to a loopback TCP listener's port. Read the first `GET /pending` request and leave it unanswered. Run `restart probe`, read the second request and verify the first connection has closed. Respond to the second with HTTP 200 and body `ok`. Stock closed the original connection with EOF. Both standalone workers passed the closure check (EOF or connection reset) and produced exactly one `http-result|ok` with no error callback. These are resource API observations. The worker's separate process permissions and recursive rejection of nested hard links are host restrictions tested independently by `node_builtins_are_shared_with_nested_commonjs_without_host_access`.

A separate HTTPS loopback check on stock and Node 26 used a temporary self-signed certificate for IP 127.0.0.1 and passed that certificate as the client's CA. Both returned the expected body. Three further checks matched on stock and Node 26. Watching data.txt before appending one byte produced a change event. A cleartext HTTP/2 server and client exchanged `h2ok` over loopback. A WebSocket client received `ok` from a local HTTP upgrade handler and closed the connection. An HTTP listener on 127.0.0.1:39149 answered before and after `restart probe`. Connecting to a freshly closed local TCP port returned ECONNREFUSED on both runs. Public Internet connectivity, all built-in APIs and complete event ordering have not been compared.

### Resource integration checks

With Node 26.14.0, start a disposable local OneSync server with loadscreen 2.2.1 and its original files. Submit a loopback LAN initConnect request and inspect the handover paths. The returned values included both image paths, the logo and fire.mp3. A separate synthetic resource with src/server/main.js and src/include/shared.lua resolved localhost to 127.0.0.1 and the IPv6 literal to family 6. GetConvarInt('onesync_enableInfinity', 0) returned 1 in on mode and 0 in legacy and off modes. The original anti-cheat scripts were unavailable. See [screencapture verification](#screencapture-verification) for the upload test.

Ordinary workers use the configured Node runtime for `stream` and `stream/promises`, including the `node:` aliases. The stream test sends 40 binary chunks through a pipeline, checks their order and verifies a failed write. The I/O fixture also checks the bytes from a resource file stream.

Ordinary server scripts and nested CommonJS modules can use the global `Buffer`, `require('buffer').Buffer` and `require('node:buffer').Buffer`. The worker supplies the runtime's Buffer implementation. Checks cover byte arrays, allocation, shared slices, concatenation, equality, string encodings and byte length. Synchronous resource exports return directly. A call that suspends while waiting for a result returns a promise to JavaScript. See [embedded OxMySQL](local-mysql.md#choosing-the-resource-name) for a database example.

Set `NODE_EXECUTABLE` to an absolute Node executable path and run `cargo test --locked --bin fxserver-rust --test resource_lifecycle --test server_administration node_ -- --ignored --test-threads=2`. On Windows all 26 tests passed with both Node 22.23.4 and 26.14.0. Concurrent exports preserved `false`, `0` and `null` and handled a rejected promise without losing later results. The database test calls Lua and JavaScript exports and exercises a test driver using both a promise and a callback. The peer received `42` and `ár`, then `43` and `ár` after restarting the provider on the same connection.

The [network fixture](../tests/fixtures/node_network) sends a sequence number and UTF-8 text through a synchronous export and a delayed promise. The server captures the sender before yielding and replies only to that player. The automated test connects two ENet peers with separate signed fixture tickets and `sv_lan false`. All four replies had the expected player ID, incremented number, text (`ár` or `víz`) and license presence, including both replies after `refresh` and `restart js_provider`.

#### Live FiveM and chat check

1. Use a disposable loopback [Windows bridge](svadhesive.md) profile with signed admission, OneSync on, the [live_spawn](../tests/fixtures/live_spawn) resource and the 38781 system chat. Set `node_executable` to the absolute Node path and `resources_useSystemChat` to `1`. Copy `chat` and `observer` from [chat_refresh](../tests/fixtures/chat_refresh) and `js_provider` and `js_probe` from [node_network](../tests/fixtures/node_network) into the profile's `resources` folder. The local `chat` stub tests whether the system resource takes precedence.
2. Ensure `chat`, `observer`, `js_provider` and `js_probe` in that order. Join with FiveM build 3889. After spawn run `jsprobe` in F8. Run `refresh`, `restart js_provider` and `restart chat` on the server. Repeat `jsprobe` without disconnecting.
3. Open the in-game chat and check for `JS probe: Pass 1` and `JS probe: Pass 2`. Send `jscheck` as ordinary chat text. The client starts a third request when it receives its own message back. Compare the client's `JSNET|reply` and server's `JSNET|ack` markers. Reconnect and run `jsprobe` before and after another `refresh`.

On 2026-12-14 one FiveM client completed two signed sessions on the Rust host with Windows 38781 components. All five reply and acknowledgement pairs matched, with sequences 1–3 for player 1 and 1–2 for player 2. Both initial results were visible in the open chat, the input displayed `jscheck`, and submitting it triggered the third exchange. All five observer lines matched [expected.txt](../tests/fixtures/chat_refresh/expected.txt). Only the automated test used simultaneous peers.

## Developer commands

| Task | Command |
| --- | --- |
| Run workspace tests | `cargo xtask test` or `cargo xtask test --release` |
| Check formatting, Clippy, tests and inventory | `cargo xtask verify` |
| Build one Windows EXE | [Prepare the bridge](svadhesive.md), then run `cargo xtask package D:\Builds\Preview` |
| Start the source checkout without resources | `cargo run --locked` |
| Start a custom profile | `cargo run --release --locked -- server.toml +exec server.cfg` |
| Verify starter data | `python -B tools/verification/check_server_setup.py server-data` |

The [verification workflow](../.github/workflows/verification.yml) runs on pushes and pull requests to `dev` and `main`. Its Windows job also runs the Python framework, portable setup and KVP tests, Node.js resources, txAdmin with a real server executable, structured trace shutdown and simulated network setup. To repeat these checks after a debug workspace test, use PowerShell 7 with a Python virtual environment and Node.js 26.14.0 on PATH.

```powershell
python -m pip install --only-binary=:all: bcrypt==5.1.0 psutil==7.2.2 rocksdict==0.3.29
$env:FXSERVER_RUST_BIN = (Resolve-Path target/debug/fxserver-rust.exe).Path
python -B -m unittest discover -s tests
$env:NODE_EXECUTABLE = (Get-Command node.exe).Source
$env:TXADMIN_TEST_BINARY = $env:FXSERVER_RUST_BIN
cargo test --workspace --locked -- --ignored --test-threads=1 node_ menu_worker_refreshes local_oxmysql --skip screencapture --skip benchmark
node --test tests/txadmin.test.mjs
node tests/structured_trace_shutdown.cjs $env:TXADMIN_TEST_BINARY
./tests/network-setup.ps1
./tests/live-fivem-pair.ps1
```

The [two-client visibility checks](fog-of-war.md#live-client-checks) require FiveM and a local game collision export. Run them separately on a disposable server. The PowerShell check above simulates the build switch that can occur before a first connection. The [live driver](../tools/live_fivem_pair.ps1) follows one explicit switch to the expected build on the same local listener and executable. It reads the new log from the beginning, including any connection records written before the listener appeared. Other exits, crashes and switches after joining still fail the test.

The ESX and QBCore character probes only run with `set fxserver_character_probe 1`. Use a disposable test database for those fixtures.

See [compatibility checks](native-compatibility.md) and [benchmarks](benchmarks.md).
