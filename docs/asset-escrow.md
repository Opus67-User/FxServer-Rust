# Asset Escrow

Runs protected resources with your own license key.

## Portable release

1. Put the licensed resource and dependencies under the profile's `resources` folder. Keep the hidden `.fxap` and the original manifest.
2. Set `sv_licenseKey` in the private `server.cfg` or a private CFG loaded with `exec`. Never put keys in command arguments, resource files or Git.
3. Add `ensure NAME` after dependencies and start in [txAdmin](txadmin.md), or run `FXServer.exe --escrow`.

Look for `Cfx license authentication succeeded` and a started resource. Authentication does not prove you own the asset. If a start fails, check the account, dependencies and network access to Cfx.

Editing txAdmin files is fine. Changing other runtime files stops license authentication.

## Trusted Lua resources

List trusted server and shared Lua resources by exact name at the top of `server.toml`:

```toml
escrow_lua_resources = ["require", "ox_lib", "tuff-hud"]
```

> The Cfx worker runs under your Windows account without the Lua VM limits.

Callback forwarding, player synchronization and gameplay event delivery are incomplete.

## Limits

- A missing entitlement shows as a rejected package or manifest. The resource stays stopped, and the message does not say why.
- Gameplay anti-cheat enforcement is unverified.

## Build and run

A normal Cargo build omits the bridge. See [Windows bridge build](svadhesive.md).
