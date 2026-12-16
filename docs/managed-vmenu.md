# Managed vMenu Enhanced probe on Windows

The installed Legacy package identifies itself as vMenu Enhanced 1.0.22. The SHA-256 hashes of the two relevant files were

| File | SHA-256 |
| --- | --- |
| vMenu.Legacy.Core.Server.net.dll | A0FC2ED0770AB25BDB1527BE7DCCBD3B9B36A88BA50547B89CC0667EB877BAB3 |
| vMenu.Enhanced.Data.dll | 9B30E1B01D95747A61DC6B4AFA429AFAB8BE21FEA5E9BEE64F15D77619E7EDCE |

For an isolated host check, set `VMENU_SERVER` to the absolute path of the trusted package's `server` directory. Run this Python snippet at the repository root on Windows with .NET Framework 4 installed. It exercises only the managed wire protocol. It bypasses Rust resource discovery and hash verification, so verify the package before running it.

```python
import os, pathlib, shutil, struct, subprocess, tempfile
server = pathlib.Path(os.environ["VMENU_SERVER"])
compiler = pathlib.Path(os.environ["SystemRoot"]) / r"Microsoft.NET\Framework64\v4.0.30319\csc.exe"
main = server / "vMenu.Legacy.Core.Server.net.dll"
image = main.read_bytes()
with tempfile.TemporaryDirectory() as work:
    base = pathlib.Path(work)
    lib = base / "lib"
    lib.mkdir()
    for file in server.glob("*.dll"):
        if file != main:
            shutil.copyfile(file, lib / file.name)
    core = base / "CitizenFX.Core.Server.dll"
    host = base / "Host.exe"
    subprocess.run([compiler, "/nologo", "/target:library", f"/out:{core}", r"tools\managed\Core.cs"], check=True)
    subprocess.run([compiler, "/nologo", f"/r:{core}", f"/out:{host}", r"tools\managed\Host.cs"], check=True)
    data = struct.pack("<i", len(image)) + image + struct.pack("<iB", -1, 1)
    result = subprocess.run([host, "vMenu.Enhanced", base], input=data, capture_output=True, timeout=10)
    print(result.stdout.decode())
```

The host requested `gamename` (`CONVAR s Z2FtZW5hbWU=`), received the absent-value response, returned `TICK`, then reported `ERROR VerificationException in vMenu.Enhanced.Data.Permissions.PermissionCategoryAttribute.set_Prefix` on tick one. Tick verification failures include the declaring type and method when their names pass the length and character checks. The host omits exception text and file paths. The [upstream attribute](https://github.com/TomGrobbe/vMenu/blob/f601fd39d7853c875a7b15f727ba1086cab599b6/src/Shared/vMenu.Enhanced.Data/Permissions/PermissionCategoryAttribute.cs) declares init-only setters. Both backing fields have the CLR InitOnly flag. The restricted .NET Framework verifier rejects the setter's write outside a constructor.

Staged dependencies and the two staged runtime files receive path discovery for assembly name inspection. The host retains IL verification and denies file reads. Set `FX_CLASSIC_REFERENCE` to the stock classic `citizen\clr2\lib\mono\4.5\ref\CitizenFX.Core.Server.dll` and run `cargo test --locked managed_resource_lifecycle -- --ignored` to check the restricted domain, dependency loading, local exports, empty player queries, global integer state, events and lifecycle. No connected client, network parity or successful menu initialization is implied.

## Isolated source build

The original distribution still fails verification. To separate that issue from missing bindings, use a throwaway checkout of tag `enhanced-v1.0.22` at commit `f601fd39d7853c875a7b15f727ba1086cab599b6`. In this checkout only, replace `get; init;` with `get; set;` in C# sources under `src/Legacy/Server` and `src/Shared` (19 files). This changes the mutability contract. No automatic rewriting is performed by the host. With SDK 10.0.302, the following command succeeded with zero warnings and errors.

```sh
dotnet build src/Legacy/Server/vMenu.Legacy.Core.Server/vMenu.Legacy.Core.Server.csproj -f net462 -c Release
```

Changing only the two setters on PermissionCategoryAttribute moved the failure to StaffOnlyAttribute.set_Cascades. Changing that setter too moved it to PermissionNode.set_Name. With all 19 files changed, the next missing method was LoadResourceFile. The host now supports reads within the current unprotected resource through the existing canonical resource file reader. It returns UTF-8 text up to 1 MiB and returns null for missing or denied files. The lifecycle test checks a valid read and rejects a different owner, traversal to server.toml and a missing file.

The isolated diagnostic host with the four configuration files supplied from the local installation registered 83 convar listeners. The next verification failure was `MainThreadHop.Awaiter.UnsafeOnCompleted` while initializing the webhook tick. Changing only the interface in `src/Shared/vMenu.Enhanced.Data/Ticks/MainThreadHop.cs` from `ICriticalNotifyCompletion` to `INotifyCompletion` in the same disposable checkout and rebuilding advanced the diagnostic probe to `API.SetHttpHandler(InputArgument)`. The host now implements that method. After HTTP registration, KVP access, command dispatch and resource writes were added, the isolated diagnostic build reached a MethodAccessException in a Newtonsoft.Json list constructor generated by DynamicClass. This source experiment does not make the released DLL compatible.

The Rust startup test used the original manifest, JavaScript, configuration JSON and 21 server DLLs in a temporary resource directory. Both runs bound to loopback port zero, with the original main DLL and 20 dependencies pinned individually in the first run and the rebuilt set pinned separately in the second. The first run logged `VerificationException` on a managed tick and stopped the resource. The rebuilt set reported `MethodAccessException` and also stopped the resource. During concurrent release compilation the rebuilt set sometimes reached the one-second tick deadline first. The server continued running in both cases. This test did not use a game client.

## Reproducing the host checks

Use a trusted Windows 38781 classic reference. Set `FX_CLASSIC_REFERENCE` to the absolute path of the reference assembly, `NODE_EXECUTABLE` to Node with the permission model and `--allow-net` support, and `VMENU_SERVER` to the original package's server directory. Run from the repository root in PowerShell.

```powershell
cargo test --locked --bin fxserver-rust managed_ -- --include-ignored
cargo test --locked --test server_administration managed_vmenu_bridge_handshake -- --ignored
node tests/vmenu_bridge.cjs "$env:VMENU_SERVER/net_bridge.js"
```

The first command builds the classic host and fixtures and tests a restricted command from the console, delayed events, script time, profiler calls outside a recording, local exports, scoped file reads, empty player queries, scalar global state reads and writes, removal, and a convar callback that unregisters itself. The test checks that denied convars cannot be republished. The Rust host sends change names to managed listeners at tick time. Cross-resource managed exports and client-side effects remain unverified.

The first command also checks the event codec against nested lists and string-keyed maps, nil, UTF-8 strings with embedded NULs, int64, floating-point values and binary data. It rejects malformed or truncated input, MessagePack extensions and payloads beyond the depth, collection or frame limits. The lifecycle fixture removes its tick, awaits an external task, then calls `await Delay(0)`. It checks that execution resumes on the script thread and that the host returns to sleep. An external task alone does not move its continuation onto the script thread.

The second command uses the original JavaScript and a fixture assembly compiled against the stock reference. The fixture completes a key exchange, checks resource-scoped file access and KVP operations, and executes a command with the resource's permissions. It verifies the manifest script count, index lookup and missing entries. The HTTP probe checks GET headers, path and query, both text and binary POST callbacks with an embedded NUL, rejection of a 50 KiB POST with HTTP 413, and cancellation of an incomplete upload. The third command probes a full key exchange, sender filtering, a local HTTP GET and WebSocket open, echo and close. All network probes use loopback.

For the OneSync big mode variation, set `FX_ONESYNC_DICTIONARY` to an absolute path to the build 38781 dictionary and run the second command again. Both variations used one scripted LAN ENet peer. The peer received a targeted event and sent a nested payload with a forged source argument. The reply used the connection's player ID in both `[FromSource] Player` and `[FromSource] string` handlers. The event passed through a state bag and retained null, empty list, empty map, nested values and embedded NUL. The fixture then removed the key. It used global state with OneSync disabled and player state with OneSync enabled. The latter also checked routing bucket changes from 0 to 7 and back. The test read player information, granted and removed membership in an ACE group, and checked that the player's access changed while the group's own access remained granted.

A delayed exception in a network event handler was reported without stopping the resource. Local-only C# and Lua handlers sharing the event name did not receive client packets. The actual join triggered one managed `playerJoining` callback. A forged join and a forged private handshake reply were ignored. The fixture repeated the handshake, HTTP POST and source check after a resource restart. No game client or external endpoint was used. TLS, client UI and stock server parity remain unverified.

### Callback scope and limits

Managed network subscriptions require a first parameter marked `[FromSource]` of type `Player` or `string`. Player strings use `net:<id>`. The source comes from the server event route separately from the MessagePack arguments. The managed route does not mark a same-named Lua event as network-safe. It excludes the private vMenu bridge namespace. Inbound payloads are limited to 24 KiB before and after conversion, 64 arguments, 16 nested levels and 4,096 elements per collection. A managed call to Rust still has a 16,384 UTF-16 code unit limit including framing. KVP operations, file writes, ACE queries, player detail and routing calls, and resource metadata queries use the resource VM after startup. They cannot run in an assembly constructor.

A request's `setDataHandler` receives the complete body once, as UTF-8 text or a byte array in `binary` mode. `setCancelHandler` handles interrupted requests. Body delivery allows up to 49,134 bytes after reserving space for the request ID and base64 framing within the 64 KiB batch. Larger bodies receive HTTP 413, and a saturated queue returns HTTP 503. At most 64 replies may be pending. The server expires requests after 30 seconds. Responses support `writeHead` and a text `send`. Incremental streaming, connection deferrals and live latent event timing remain open.

### Released package check

The December 2026 Windows rerun used the original manifest, JSON configuration, pinned JavaScript, the main DLL and 20 individually pinned dependencies in a temporary Rust profile listening on loopback port zero. The first tick failed with `VerificationException`. The resource stopped and the server continued running until a clean quit. The direct host diagnostic again identified `PermissionCategoryAttribute.set_Prefix`. Neither the package nor CLR verification was changed. The restricted domain also rejected custom `SynchronizationContext` and `TaskScheduler` subclasses in isolated probes. The explicit `Delay(0)` hop above is the tested scheduling path. The released package's main-thread awaiter and menu actions remain unverified.

## Network configuration

The exact Legacy 1.0.22 manifest pair uses the default `node_executable` for the network worker. The operator must explicitly pin the reviewed script to grant network access. The worker starts with a cleared environment except for the Windows system root. Managed dependencies are staged separately by SHA-256. Use a fresh private configuration and verify the DLLs before adding them to the trust list.

```toml
[node_module_sha256]
'vMenu.Enhanced' = '6887daeaaf269603e8dc9ee6989458f3642d75bd9f6f49476807d60eaed81840'
```

Only events from the same managed resource reach its network worker. The host excludes outgoing NetBridge requests from delivery to other managed scripts. Managed replies have a 64 KiB batch limit, with up to 256 KiB queued in JavaScript. The bridge polls every 50 ms while idle.
