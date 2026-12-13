# Framework startup probes

See also the [real resource startup checks](runtime-verification.md#actual-framework-startup).

Run from the repository root in PowerShell with Python 3 and a built Rust server.

```powershell
$env:FXSERVER_RUST_BIN = (Resolve-Path target/release/fxserver-rust.exe).Path
python -B -m unittest discover -s tests -p test_framework_startup.py -v
python -B tools/framework_manifests.py -v
```

The first command after setting the executable runs three offline stacks. Without the variable the tests skip. Each stack creates a temporary resource root, strips CFX_* variables from the child environment, binds to 127.0.0.1 on port zero and sends quit on stdin. The tests require successful exit, no script load errors and one marker per expected consumer. Explicit startup order isolates the script loader from dependency resolution.

The last command independently checks seven upstream manifest SHA-256 values over HTTPS. [The manifest checker](../tools/framework_manifests.py) pins six Git revisions and the generated manifest inside the oxmysql release ZIP. It reads bytes in memory without installing or running upstream code. A changed digest requires review of both the declarations and the corresponding [original Lua probes](../tests/test_framework_startup.py).

| Reviewed manifest | Startup probe | Additional requirements seen in the manifest |
| --- | --- | --- |
| ESX es_extended 1.16.3 | Import esx_lib before the oxmysql shim and catalog bootstrap | CreateVehicleServerSetter and GetPlayerIdentifierByType native constraints |
| qb-core 1.3.0 | Load locale glob, import MySQL, call GetCoreObject from another resource | Real oxmysql provider and client UI |
| Qbox qbx_core 1.24.1 | Read qb-core provide metadata and use both shared and server imports | Server 10731+, OneSync |
| ox_lib 3.30.6 | Recursive shared and server globs, export invoked by two consumers | Server 7290+, OneSync |
| oxmysql 2.14.4 | Load lib/MySQL.lua in each consumer VM and check provider state | Server 12913+, Node 22 dist/build.js |
| ox_inventory 2.48.2 | Resolve both imports and run init.lua once on the server | Server 6116+, OneSync and built web UI |
| pma-voice 7.0.1 | Read voice_enableRadios in shared Lua before nested radio module | OneSync, JavaScript glob, Mumble clients |

On Windows on 2026-12-12 all seven digests matched and the three stacks emitted five expected markers with release executable SHA-256 `775c54bef2f284c8beaceeca39ad4688a4d5a0e236b521bbab8b385c84768ee1`. The oxmysql and esx_lib providers are Lua stand-ins. No database, JavaScript, client, voice traffic, OneSync or real framework initialization was tested. Stock FXServer 38781 comparisons remain open.
