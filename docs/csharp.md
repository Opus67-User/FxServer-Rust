# C# resources

C# server scripts run in the original Cfx Mono runtime, in a separate process. A crash there stops the C# resources and leaves the server running.

**Needs:** the original Cfx runtime.

- **Windows:** `FXServer.exe` downloads it on its first start.
- **Linux:** run `./start.sh --cfx` once.

C# code has full access to the computer. Allow each resource you trust in `server.cfg`, before its `ensure` line:

```cfg
add_unsafe_csharp_permission vMenu.Enhanced
ensure vMenu.Enhanced
```

`@other-resource/file.net.dll` loads an assembly of another resource. The resource that loads it needs the permission. `mono_rt2` assemblies are skipped, as on FXServer since 2026-06-30.

## Checked against FXServer 38781

| Area | Result |
| --- | --- |
| Exports C# to C#, C# to Lua and Lua to C# | Same |
| Events, callbacks, commands, convars, KVP, files, state bags, colshapes | Same |
| Player events, deferrals, routing buckets, entities, network events with one FiveM client | Same |
| Restart and stop of a C# resource | Same |
| Assembly of another resource, `@other/file.net.dll` | Same |
| Callbacks between C# and a script in the separate Cfx process | Same |
| vMenu.Enhanced 1.0.22, unmodified source build | Loads, its update check and network bridge work |
| Text of the error when an export throws | Different |
| Native calls and events from other threads | Run on the server thread at the next tick |

The vMenu menus were not opened in a client.

## Repeat the check

```powershell
$env:FXSERVER_CSHARP_BINARY = 'C:\Cfx\38790\fxserver-rust.exe'
python -B -m unittest tests/test_csharp.py
```

On Linux install `mono-mcs` and point the variable at `fxserver-rust` in the [Linux package](linux.md). GitHub runs this check for every change of the C# host.

On Windows the binary must be built with the [Cfx bridge](asset-escrow.md#build-from-source) and sit beside `components.json`. `tests/fixtures/csharp/stock.txt` holds the output of the original server.
