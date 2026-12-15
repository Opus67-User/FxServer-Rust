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

The host requested `gamename` (`CONVAR s Z2FtZW5hbWU=`), received the absent-value response, returned `TICK`, then reported `ERROR VerificationException` on tick one. An isolated diagnostic build printing the base exception located this at `vMenu.Enhanced.Data.Permissions.PermissionCategoryAttribute.set_Prefix`. The [upstream attribute](https://github.com/TomGrobbe/vMenu/blob/f601fd39d7853c875a7b15f727ba1086cab599b6/src/Shared/vMenu.Enhanced.Data/Permissions/PermissionCategoryAttribute.cs) declares init-only setters. Both backing fields have the CLR InitOnly flag. The restricted .NET Framework verifier rejects the setter's write outside a constructor.

Staged dependencies and the two staged runtime files receive path discovery for assembly name inspection. The host retains IL verification and denies file reads. Set `FX_CLASSIC_REFERENCE` to the stock classic `citizen\clr2\lib\mono\4.5\ref\CitizenFX.Core.Server.dll` and run `cargo test --locked managed_resource_lifecycle -- --ignored` to check the restricted domain, dependency loading, local exports, empty player queries, global integer state, events and lifecycle. No connected client, network parity or successful menu initialization is implied.

## Isolated source build

The original distribution still fails verification. To separate that issue from missing bindings, use a throwaway checkout of tag `enhanced-v1.0.22` at commit `f601fd39d7853c875a7b15f727ba1086cab599b6`. In this checkout only, replace `get; init;` with `get; set;` in C# sources under `src/Legacy/Server` and `src/Shared` (19 files). This changes the mutability contract. No automatic rewriting is performed by the host. With SDK 10.0.302, the following command succeeded with zero warnings and errors.

```sh
dotnet build src/Legacy/Server/vMenu.Legacy.Core.Server/vMenu.Legacy.Core.Server.csproj -f net462 -c Release
```

Changing only the two setters on PermissionCategoryAttribute moved the failure to StaffOnlyAttribute.set_Cascades. Changing that setter too moved it to PermissionNode.set_Name. With all 19 files changed, the next missing method was LoadResourceFile. The host now supports reads within the current unprotected resource through the existing canonical resource file reader. It returns UTF-8 text up to 1 MiB and returns null for missing or denied files. The lifecycle test checks a valid read and rejects a different owner, traversal to server.toml and a missing file.

The isolated diagnostic host with the four configuration files supplied from the local installation registered 83 convar listeners. The next verification failure was `MainThreadHop.Awaiter.UnsafeOnCompleted` while initializing the webhook tick. Changing only the interface in `src/Shared/vMenu.Enhanced.Data/Ticks/MainThreadHop.cs` from `ICriticalNotifyCompletion` to `INotifyCompletion` in the same disposable checkout and rebuilding advanced the diagnostic probe to `API.SetHttpHandler(InputArgument)`. The restricted runtime does not implement that method. This source experiment does not make the released DLL compatible.

The Rust startup test used the original manifest, JavaScript, configuration JSON and 21 server DLLs in a temporary resource directory. Both runs bound to loopback port zero, with the original main DLL and 20 dependencies pinned individually in the first run and the rebuilt set pinned separately in the second. The first run logged `VerificationException` on a managed tick and stopped the resource. The rebuilt set reported `MissingMethodException` and also stopped the resource. The server continued running in both cases. This test did not use a game client.

## Reproducing the host checks

Use a trusted Windows 38781 classic reference. Set `FX_CLASSIC_REFERENCE` to the absolute path of the reference assembly, `NODE_EXECUTABLE` to Node with the permission model and `--allow-net` support, and `VMENU_SERVER` to the original package's server directory. Run from the repository root in PowerShell.

```powershell
cargo test --locked --bin fxserver-rust managed_ -- --include-ignored
cargo test --locked --test server_administration managed_vmenu_bridge_handshake -- --ignored
node tests/vmenu_bridge.cjs "$env:VMENU_SERVER/net_bridge.js"
```

The first command builds the classic host and fixtures and tests a restricted command from the console, delayed events, script time, profiler calls outside a recording, local exports, scoped file reads, empty player queries, scalar global state reads and writes, removal, and a convar callback that unregisters itself. The test checks that denied convars cannot be republished. The Rust host sends change names to managed listeners at tick time. Cross-resource managed exports, complex state values and client-side effects remain unverified.

The second command uses a fixture C# assembly compiled against the stock reference and the original JavaScript. It checks that an event emitted from the constructor returns to the same managed host through the Rust resource lifecycle. The third command probes a full key exchange, sender filtering, a local HTTP GET and WebSocket open, echo and close. These tests use no external endpoint and do not test TLS or an in-game menu.

## Network configuration

The exact Legacy 1.0.22 manifest pair uses the default `node_executable` for the network worker. The operator must explicitly pin the reviewed script to grant network access. The worker starts with a cleared environment except for the Windows system root. Managed dependencies are staged separately by SHA-256. Use a fresh private configuration and verify the DLLs before adding them to the trust list.

```toml
[node_module_sha256]
'vMenu.Enhanced' = '6887daeaaf269603e8dc9ee6989458f3642d75bd9f6f49476807d60eaed81840'
```

Only events from the same managed resource reach its network worker. The host excludes outgoing NetBridge requests from delivery to other managed scripts. Managed replies have a 64 KiB batch limit, with up to 256 KiB queued in JavaScript. The bridge polls every 50 ms while idle.
