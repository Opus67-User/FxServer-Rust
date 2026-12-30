# Asset Escrow

Runs protected resources with your own license key.

## Portable release

1. Put the licensed resource and dependencies under the profile's `resources` folder. Keep the hidden `.fxap` and the original manifest.
2. Set `sv_licenseKey` in the private `server.cfg` or a private CFG loaded with `exec`. Never put keys in command arguments, resource files or Git.
3. Add `ensure NAME` after dependencies and start in [txAdmin](txadmin.md), or run `FXServer.exe --escrow`. On Linux choose [Online mode](linux.md#online-mode).

Look for `Cfx license authentication succeeded` and a started resource. Authentication does not prove you own the asset. If a start fails, check the account, dependencies and network access to Cfx.

Editing txAdmin files is fine. Changing other runtime files stops license authentication.

## Server scripts

A protected resource with Lua server scripts runs only when you allow it. List its exact name at the top of `server.toml`:

```toml
escrow_lua_resources = ["tuff-hud"]
```

> Its scripts run in the original Cfx runtime under the account of the server, without the Lua VM limits. Allow only resources you trust.

The scripts run in a separate process and work with the rest of the server: events, exports and callbacks in both directions, players, entities, state bags, commands, HTTP, KVP and files. Other resources stay in the server. Libraries such as `ox_lib` do not have to be listed, also when the protected resource loads one of their files with `@ox_lib/init.lua`.

- In a loop, a native call takes 0.001 to 0.004 ms, because it goes to another process. On FXServer it takes 0.0001 to 0.001 ms. The first call after a pause takes about 0.05 ms. Exports and events take about 0.02 ms, twice as long as on FXServer.
- The folder name must not contain spaces.
- JavaScript files of the resource run in the server.
- Callbacks between a protected resource and a [C# resource](csharp.md) are not supported.

The same test scripts gave the same 75 lines on FXServer 38790 and here. They are not protected. A purchased resource was not tested.

```powershell
$env:FXSERVER_ESCROW_BINARY = 'C:\Cfx\38790\fxserver-rust.exe'
$env:FX_ONESYNC_DICTIONARY = 'C:\Cfx\onesync-dictionary.bin'
python -B -m unittest tests/test_protected_scripts.py
```

The test also needs a key in `CFX_BENCH_LICENSE_KEY` and a binary with the [Cfx bridge](svadhesive.md) beside `components.json`.

## Limits

- A missing entitlement shows as a rejected package or manifest. The resource stays stopped, and the message does not say why.
- On Linux the original components load, but no real key and no protected resource was tested.
- Gameplay anti-cheat enforcement is unverified.

## Build and run

A normal Cargo build omits the bridge. See [Windows bridge build](svadhesive.md) and [Linux](linux.md#build-it).
