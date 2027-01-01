# Asset Escrow

Runs protected resources with your own license key.

## Portable release

1. Put the licensed resource and dependencies under the profile's `resources` folder. Keep the hidden `.fxap` and the original manifest.
2. Set `sv_licenseKey` in the private `server.cfg` or a private CFG loaded with `exec`. Never put keys in command arguments, resource files or Git.
3. Add `ensure NAME` after dependencies and start in [txAdmin](txadmin.md), or run `FXServer.exe --escrow`. On [Linux](linux.md) run `./start.sh --escrow`.

Look for `Cfx license authentication succeeded` and a started resource. Authentication does not prove you own the asset. If a start fails, check the account, dependencies and network access to Cfx.

Editing txAdmin files is fine. Changing other runtime files stops license authentication.

## Server scripts

A protected resource with Lua server scripts runs only when you allow it. List its exact name at the top of `server.toml`:

```toml
escrow_lua_resources = ["tuff-hud"]
```

> Its scripts run in the original Cfx runtime under your user account, without the Lua VM limits. Allow only resources you trust.

The scripts run in a separate process and work with the rest of the server: events, exports and callbacks in both directions, players, entities, state bags, commands, HTTP, KVP and files. Other resources stay in the server. Libraries such as `ox_lib` do not have to be listed, also when the protected resource loads one of their files with `@ox_lib/init.lua`.

- In a loop, a native call takes 0.001 to 0.004 ms, because it goes to another process. On FXServer it takes 0.0001 to 0.001 ms. The first call after a pause takes about 0.05 ms. Exports and events take about 0.02 ms, twice as long as on FXServer.
- The folder name must not contain spaces.
- JavaScript files of the resource run in the server.

The same test scripts gave the same 75 lines on FXServer 38790 and here. Callbacks between such a script and a [C# resource](csharp.md) gave the same 10 lines on FXServer 38781 and here. The test scripts are not protected. A purchased resource was not tested.

```powershell
$env:FXSERVER_ESCROW_BINARY = 'C:\Cfx\38790\fxserver-rust.exe'
$env:FX_ONESYNC_DICTIONARY = 'C:\Cfx\onesync-dictionary.bin'
python -B -m unittest tests/test_protected_scripts.py
```

The test also needs a key in `CFX_BENCH_LICENSE_KEY` and a binary with the [Cfx bridge](#build-from-source) beside `components.json`.

## Limits

- A missing entitlement shows as a rejected package or manifest. The resource stays stopped, and the message does not say why.
- `file_set` packages are prepared as on FXServer, but no client has downloaded one from a protected resource yet.
- Gameplay anti-cheat enforcement is unverified.

## Build from source

A normal Cargo build leaves out the bridge to the Cfx components. To build it you need Rust x64 MSVC, Visual Studio C++ Build Tools, the Windows SDK, Git, Python 3.12+ with `six`, and one unmodified Windows artifact (38781 or 38790) outside `resources`. Keep its `components.json`, DLLs and `citizen` folder together.

```powershell
$artifact = 'C:\Cfx\38790'
python -B tools/packaging/build_escrow.py $artifact
Copy-Item target\release\fxserver-rust.exe $artifact
```

Start it in the private server data folder:

```powershell
C:\Cfx\38790\fxserver-rust.exe --cfx-escrow +exec server.cfg
```

`--cfx-components` and `--cfx-init` only load the components and do not unlock assets.

**One EXE:** run the builder with `--bridge-only`, set `CFX_ESCROW_BRIDGE` to the DLL path it prints, then run `cargo xtask package D:\Builds\Preview` with a new folder. Give away only the top-level EXE.
