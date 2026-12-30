# Local server setup

For the Windows download, follow [txAdmin](txadmin.md).

**From source:** install stable Rust, Visual Studio C++ Build Tools and the Windows SDK. Run `setup.cmd` in the repository root. Start the server later with `server-data\run.cmd`.

## Resources

1. Put each trusted resource in `resources\[local]\NAME` with its `fxmanifest.lua`.
2. Add `ensure NAME` to `server.cfg`, after its dependencies. For a new resource on a running server, run `refresh` then `ensure NAME`.
3. Check [active resources](http://127.0.0.1:30120/info.json). In FiveM press F8 and enter `connect 127.0.0.1:30120`.

Use `restart NAME` to reload and `quit` to stop the server.

- New servers start `spawnmanager` and the small `freeroam` spawn script. Without a spawn resource, players stay on the loading screen.
- Setup installs `mapmanager` and `baseevents` once. Deleted base resources are not restored.
- With OneSync on, the server sends its own `rust_client` resource for server-created blips and the Fog of War camera.
- In a custom profile, TOML paths are relative to the TOML file. `exec` paths use the working directory. See [resource CFGs](txadmin.md#resource-configuration).

### Server name and logo

Set the name, tagline, description, tags, language, banner and logo in the [Cfx Portal](https://portal.cfx.re/). Beta 14 and later load them when `sv_licenseKey` is set. Restart the server after a Portal change.

- The console shows `Loaded the server profile from the Cfx Portal`, usually within a minute of the first start.
- This works in txAdmin and with `FXServer.exe --escrow`. A plain `+exec server.cfg` start ignores the license key.
- Portal values replace `sv_hostname`, `sv_projectName`, `sv_projectDesc`, `tags`, `locale`, `banner_detail` and the server icon. Empty Portal fields keep the `server.cfg` values.
- Cfx only hands out the profile of an original FXServer. If it has none, the server runs the installed original in the background for up to five minutes, on a private loopback port, then stops it ([details](native-compatibility.md#server-profile-from-the-cfx-portal)).
- Cfx shows this background start as a private server with your slot count for a few minutes. No setting of the original turns that off. It does not change your own server or block players from joining by address.
- The profile is saved as `cfx-profile-CODE.json` in the data folder and shown at once on later starts. Delete the file to return to `server.cfg` values.
- A profile loaded in the last ten minutes is used again without the background start. To see a Portal change sooner, delete the file and restart.

### Too many license checks

After many restarts in a short time, Cfx refuses license checks for a while (HTTP 429). The server then recovers without your help:

- If its own check is refused, it waits one minute, then 2, 4, 8 and at most 15 minutes between checks, and starts once Cfx accepts the key. The console shows the pause.
- `cfx-retry.json` in the data folder keeps the pause, so a restart does not check early. It holds no key. The server deletes it after a successful check.
- If only the check for the Portal profile is refused, the server runs with the saved profile or `server.cfg` and loads the profile later with the same pauses.

### Public server list

In Online mode (`FXServer.exe --network-setup`) with a license key, the server asks Cfx every three minutes to list it, like FXServer. Local mode never does. To stay off the list in Online mode, add this to `server.cfg`:

```cfg
sv_master1 ""
```

Cfx checks the server over the internet, so forward TCP and UDP port 30120 to this PC. The console shows what Cfx answers:

| Message | Meaning |
| --- | --- |
| `Listed publicly: https://cfx.re/join/CODE` | The server is in the list. |
| `sv_master1 is empty, so this server does not ask ...` | `server.cfg` has `sv_master1 ""`. Remove the line and restart the server. |
| `Cfx could not check this server: ...` | Cfx could not reach it. Check the port forwarding and the firewall. |
| `Cfx refused this server in the public list: ...` | Cfx does not accept it. Its page then shows `127.0.0.1:4242` as address, a placeholder of Cfx. |
| `Cfx does not show this server in the public list` | No entry after ten minutes. |
| `Cfx does not list this server yet. The private entry ...` | The page at Cfx still shows the original FXServer, marked as private. Your own server has no entry. Check the port forwarding. |

Cfx has [refused Rust servers](native-compatibility.md#public-server-list) so far, even with a heartbeat that differs from the original only in the program name. This server gives its real name, `FxServer-Rust`, and does not pretend to be FXServer. Only Cfx can change that. Players can still join by address.

Your server may show up for a few minutes after a start even when Cfx refuses it. That entry belongs to the original FXServer that runs in the background to load the [name and logo](#server-name-and-logo).

### Missing client files

A missing client file gives one warning, and the rest of the resource is still packaged. Restore the file and run `restart NAME`.

Packaging still fails for a missing manifest, invalid paths, files outside the resource, permission errors, oversized or unreadable files. Required server and shared scripts must load.

### Large streaming resources

| Limit per resource | Value |
| --- | --- |
| Recognized stream files | 65,536 |
| Stream data | 32 GiB |
| One file | 64 MiB |
| Client archive files | 4,096 |

Asset Escrow staging has separate limits.

Stream files are sent straight from their folder, like in FXServer. The first start reads every file once for its checksum and saves the result in `.fxserver-stream-index-v1` in the server root. Later starts only list the folders and read changed files. After an update from Beta 30 or older, the first start replaces the large copies in that folder with small lists.

After the start, the server makes a hard link for each stream file in the `.links` folders inside `.fxserver-stream-index-v1`, like the `stream_cache` folders of FXServer. They take no extra space, although Explorer counts them and a copy of the folder contains full files. You can delete them while the server is stopped. They need a drive with hard links (NTFS), and both folders must be on it.

If you delete a stream file while its resource runs, or replace it with a new file (as Git and many FTP programs do), all players keep getting the old one until `restart NAME`, like in FXServer. The space of the old file is free again after that restart.

If a program writes into the existing file instead, the old contents are gone. The server notices it at the next download and reads the changed files in the background. Players who join from then on get the new ones, and connected players need `restart NAME`.

While the server is running, `start`, `ensure` and `restart` from the console or txAdmin package resources with a `stream` folder in the background. The server keeps running, and a category starts one resource at a time. Later resource commands wait their turn. For a resource with JavaScript server files, the new Node.js process starts in the background while the old one still runs. Console lines wait for it, so their order stays the same.

When the server starts, the Node.js processes of all configured resources start side by side, and the stream folders and Lua files of the next resources are read ahead. Scripts still run in the configured order. A file that changes before the turn of its resource is read again.

`StartResource` and script calls to `ExecuteCommand` for a single resource still finish before they return. So that a large resource does not freeze the server there, the stream files of all stopped resources are read in the background after the server starts and after `refresh`. Protected resources, and resources with JavaScript or C# server files, are also packaged while they start.

### nginx and other proxies

The server reads `X-Real-IP` (or `X-Forwarded-For`) only from peers in `sv_proxyIPRanges`. The default is `10.0.0.0/8 127.0.0.0/8 192.168.0.0/16 172.16.0.0/12`.

> List only your proxy addresses. Any host in the range can fake a client address and skip HTTP rate limits.

To serve only downloads through nginx:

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

- Cached files skip the session token check. Remove the `proxy_cache` lines if every download must be authorized.
- Clear the cache after changing a resource.
- `set sv_httpFileServerProxyOnly true` refuses direct downloads other than `resource.rpf`.

To proxy connections too, forward `/` with the same headers and add `proxy_buffering off`. The game still needs UDP: set `set sv_endpoints "203.0.113.10:30120"`, or on a separate machine forward both protocols:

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

- Add the `stream` proxy address to `sv_proxyIPRanges`. It hides player addresses, so `ip:` identifiers and IP bans see the proxy.
- Do not combine a proxy with `sv_lan true` unless it sends `X-Real-IP`.
- Online sessions need IPv4. Do not publish an AAAA record.

## Script runtimes

| Runtime | Setup |
| --- | --- |
| Lua | Shared scripts run before server scripts. |
| Node.js | Included in the portable setup. From source, set `node_executable` to an absolute path in `server.toml`. Optional `[node_versions]` maps a manifest major version to an executable. |
| C# | Windows only. Add `add_unsafe_csharp_permission RESOURCE` to `server.cfg`. See [C# resources](csharp.md). |

Use only trusted scripts.

### ESX startup

1. Import `legacy.sql` from the [ESX Legacy release](https://github.com/esx-framework/esx_core/releases/tag/1.16.4) into a new `utf8mb4` schema and set up [MySQL](local-mysql.md).
2. Enable OneSync and add ESX grants for `add_ace`, `add_principal`, `remove_principal` and `stop`.
3. Ensure `chat`, `spawnmanager`, `oxmysql`, `esx_lib`, `es_extended`, then `[core]`.

The first start runs database migrations, so it is slower. Set `FXSERVER_STARTUP_PROFILE=1` to see resource stage timings. Startup was checked on Windows with ESX Legacy 1.16.4, OxMySQL 2.15.0, Node 26.15.0 and MariaDB 13.1.2, without players.

### Qbox startup

- Keep the multiline loot arrays in `ox.cfg` as shipped.
- Load the recipe's `permissions.cfg` at startup. It grants `resource.ox_lib` access to `command.add_ace`. Keep that grant on the library only.
- Follow the [Qbox recipe](https://github.com/Qbox-project/txAdminRecipe/tree/0a12aa7) for SQL imports, `ensure` order and config copies.

Startup was checked on Windows with Node 26.14.0, OneSync, OxMySQL and MariaDB 13.1. No players joined, so gameplay is unverified. See [differences](native-compatibility.md#qbox-resource-startup).

### Lua limits

| Limit | Value |
| --- | --- |
| Server or shared script file | 8 MiB |
| Manifest | 1 MiB |
| Event, export, JSON or `load()` text | 64 MiB |
| Event sent to a client | 32 MiB |
| Event sent by a client | 384 KiB, latent 8 MiB |
| State bag value | 8 MiB |
| Keys in one state bag | 4,096 |
| Memory per resource | 4 GiB |
| Memory of a manifest | 16 MiB |
| Instructions of a manifest | 1 million |

These are Rust host limits. Scripts may run as long as they need. If one never returns, the [watchdog](custom-commands.md) names the resource after 45 seconds and stops the server after 5 minutes. During startup, each resource and each stream file that was read restarts this time.

### Hitch warnings

`server thread hitch warning` means that the server loop stood still for more than 150 ms, like in FXServer. When one script took most of that time, the warning names it:

```text
server thread hitch warning: timer interval of 301 milliseconds (resource "garage", callback "event:garage:open" took 299 ms)
```

The callback is an event, `tick` for threads and timers, `start` for a resource that starts, or `command or handler`. Such a warning can only be fixed in that resource. Without a name, the time went to the server itself or to many small callbacks. Many programs that keep the computer busy can also cause it.

### Node.js verification

Scripts can use npm packages with `require`, `import` and `import()`. Run `npm install PACKAGE` next to `fxmanifest.lua` and list only your own script. The server never downloads packages.

- CommonJS, ES modules, JSON and in-resource pnpm links work. A script with `import`, `export` or top-level `await` runs as an ES module.
- Top-level `await` over five seconds lets the resource continue starting.
- Workers, child processes, `vm` and native add-ons throw `ERR_ACCESS_DENIED` without permission:

```cfg
add_unsafe_worker_permission my-resource
add_unsafe_child_process_permission my-resource
```

The first allows `worker_threads`. The second allows `child_process`, `cluster` and `.node` add-ons. Either allows `vm`. Set them before the server has started.

> A resource with child process permission has the full rights of the server account.

- On Windows its `PATH` is only `System32`. Stop child processes in `onResourceStop`.
- Limits: 16,384 module files, 32 MiB each, 256 MiB total, 512 MiB heap.

**Files and network**

- Scripts can read and write only their own resource folder. Use `path.join(GetResourcePath(GetCurrentResourceName()), 'data.json')`.
- Relative paths, `@` mounts, other resources and links return `ERR_ACCESS_DENIED`.
- Network access is open, including local services. Restrict it with the host firewall.
- The Node executable check is cached in `.fxserver-node-flag-v1-*` in the server root. It is safe to delete while stopped.

### Screencapture

Screencapture runs as ordinary JavaScript. Keep the scripts and aliases its consumers expect. After renaming the resource, check client URLs and the `screencapture:captureScreen` event name.

## Import FXServer KVP data

Stop both servers and work on a copy of the stock RocksDB folder. The tool needs the Python package `rocksdict`.

```powershell
python -B tools/import_stock_kvp.py PATH_TO_STOCK_COPY PATH_TO_RUST_DB\KVS_NAME
```

The destination is the Rust `db/<sv_kvsName>` directory.

## Developer commands

| Task | Command |
| --- | --- |
| Run workspace tests | `cargo xtask test` or `cargo xtask test --release` |
| Format, Clippy, tests and inventory | `cargo xtask verify` |
| Build one Windows EXE | [Prepare the bridge](svadhesive.md), then `cargo xtask package D:\Builds\Preview` |
| Start the source checkout without resources | `cargo run --locked` |
| Start a custom profile | `cargo run --release --locked -- server.toml +exec server.cfg` |
| Check starter data | `python -B tools/verification/check_server_setup.py server-data` |

CI runs [verification.yml](../.github/workflows/verification.yml) on `dev` and `main`. See also [compatibility](native-compatibility.md) and [benchmarks](benchmarks.md).
