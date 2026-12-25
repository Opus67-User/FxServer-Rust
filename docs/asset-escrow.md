# Asset Escrow

## Portable release

1. Install the licensed resource and dependencies under the active profile's `resources` folder. Keep the hidden `.fxap` and original manifest.
2. Set `sv_licenseKey` in the profile's private `server.cfg` or a private CFG included with `exec`. Never put keys in command arguments, resource files or Git.
3. Add `ensure NAME` after dependencies. Start or restart in [txAdmin](txadmin.md). For standalone use `FXServer.exe --escrow`.

Check for `Cfx license authentication succeeded` and a successful resource start. Authentication alone does not establish entitlement. Verify the account, resource dependencies and network access to Cfx if startup fails.

The runtime check ignores `txRuntime/citizen/system_resources`, so txAdmin edits do not stop license authentication. Changes to other runtime files still do.

## Trusted Lua resources

List only trusted server and shared Lua resources by exact name at the top of the profile's `server.toml`. The Cfx worker runs under your Windows account without the Rust Lua VM's limits.

```toml
escrow_lua_resources = ["require", "ox_lib", "tuff-hud"]
```

The HUD server export and an isolated RoadPhone shared Lua probe ran locally. Callback forwarding, player synchronization and gameplay event delivery remain incomplete. [Test details](https://github.com/Pandatean/FxServer-Rust/blob/95b9fbaffd780318746934c3853217c462beef92/docs/asset-escrow.md#trusted-lua-resources)

## Build and run

Follow the [Windows bridge build](svadhesive.md). A normal Cargo build omits the bridge.

## Denied stream package

On Windows, copy the Fat Cop ped resource to a disposable profile as `fat_cop`. Keep its original manifest, .fxap and four walter stream files together. Start it with an authenticated registration that lacks the entitlement. Compare build 38781 with the Rust host built against the same artifact. Check resource state, public resource list and `IsModelInCdimage(joaat('walter'))` from a signed client without another copy of this model.

Stock reported a missing entitlement. The Rust bridge reported a rejected protected package or manifest, left the resource stopped and omitted it from info.json. The two signed client instances reported the model absent and completed ordinary client/server round trips on Rust. The Rust error does not distinguish an entitlement denial from other loading failures. This package has no protected server Lua, so it cannot exercise protected Lua player callbacks or prove Adhesive gameplay enforcement.
