# svadhesive and Asset Escrow

The Rust game server does not authenticate a Cfx server license, enforce
Adhesive client checks or authorize encrypted assets. Configuring
`sv_licenseKey` in a startup CFG or command line produces a warning.
The value is discarded. The dashboard host and signed ticket checks do
not provide those services.

## Opt-in Rust component loader

On Windows x64 MSVC, extract an original 38781 or 38790 Windows Legacy
archive into a trusted local directory outside the resources tree. Keep
it read-only for server resources and other users. Run the Rust executable
from your server-data folder. Pass the directory containing `components.json`
as the first option.

```powershell
& 'C:\Rust\fxserver-rust.exe' --cfx-components 'C:\Artifacts\38790' +exec server.cfg
```

This experimental mode loads native code into the Rust process. It never
launches the stock game server. It verifies the original component list
and 99 top-level DLLs before loading any of them. The digest covers sorted
lowercase filenames, each followed by a zero byte and the binary SHA-256
of that file. Keep builds separate. Modified or incomplete sets stop
startup. The default Rust launch does not need these files.

The loader reads the embedded Windows manifests as data, resolves providers
by category and minimum version, and orders the automatic dependencies of
`svadhesive` before their consumers. The [public loader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/ComponentLoader.cpp)
and [Windows manifest reader](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/DllGameComponent.Win32.cpp)
are the reference. Rust loads CoreRT first and invokes each selected DLL's
public factory once. Executable DLLs and opaque factory objects are retained
for process lifetime. There is no hot reload or C++ shutdown bridge.

**Construction is the last verified step.** Both builds returned 18 non-null
objects from 29 manifests. The live Rust process had CoreRT, the server
implementation, Lua scripting and svadhesive mapped while serving HTTP.
The plain fixture started. The authorized protected ped remained stopped.
The Rust resource registry does not implement the Cfx server instance or
its configuration and resource events.

A separate disposable development probe exercised the public C++ lifecycle.
On both builds the last recorded initialization step was `conhost:server`
before the probe exited with Windows status `0xc0000005`. This does not
identify the failing module. The server does not run that initialization
sequence. No Cfx license value is passed to the component factories.

To repeat the opt-in test from the checkout, set `CFX_COMPONENT_DIR` to
one extracted artifact directory and run
`cargo test --locked --test component_loader -- --ignored`. Repeat with
`--release` before the test separator. The default tests exercise invalid
component sets and the dependency resolver without vendor binaries.

## Windows x64 checks on 2026-12-13

The reference was Windows 38781. The [FiveM Legacy Windows download](https://docs.fivem.net/docs/server-download/?platform=legacy&os=windows)
also offered 38790 on the Latest channel. Both archives contained a signed
`svadhesive.dll`, listed in `components.json`. Both DLLs exported only
`CreateComponent`. Their dependencies included the server implementation,
instance, resource, network and scripting libraries.

| SHA-256 | 38781 | 38790 |
| --- | --- | --- |
| server.7z | `f135fd055d1fc1a430a5278378591a0499030c527fdf190beef688da78b94624` | `871075af90455c0ac78ae1af7b77e68c49d58f57616d52270c2e0c7ea9ab5406` |
| svadhesive.dll | `99291089ff95008ae0fa7d836b29677ed92aa6fe15cb3248ddd0917c09f43380` | `88d14ab7124fdaeb39dbee71d91c09985cde71e5b2c1773ca9102d40b07ad7ab` |

The initial single-DLL probe used the canonical DLL path and searched the DLL
directory and System32. Windows returned error 1114 during initialization
on both builds, including when the probe ran beside the stock executable.
This result does not identify which initializer failed. No factory was
called. The [stock launcher](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/server/launcher/src/Server.cpp)
initializes a component graph. The [server instance](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp)
owns the startup events. No standalone Rust hosting contract was found.
Loading CoreRT first resolved error 1114 in the subsequent Rust probe.
No vendor binary is included in this repository.

## Resource startup comparison

Use separate temporary server-data directories and loopback endpoints.
Use a private temporary CFG with an authorized key for stock only.
For Rust, use a synthetic value. Compare startup messages and active
resources in `info.json`. Keep keys and licensed assets outside the repo.

| Resource | 38781 | 38790 | Rust |
| --- | --- | --- | --- |
| Plain script with `dependency '/assetpacks'` | Started | Started | Started |
| Invalid test marker with that dependency | Rejected | Rejected | Rejected |
| Invalid test marker without that dependency | Rejected | Rejected | Rejected |
| Authorized protected ped with that dependency | Started | Started | Rejected |

Both stock servers reported license authentication success and loaded
the module. The missing-key control on 38781 reported a license error.
The three matching resource outcomes only cover startup. Rust refuses
all root `.fxap` markers before starting scripts or building client
packages. It also skips cross-resource startup script imports from marked
resources, including potentially unprotected scripts. No in-game ped
rendering, unentitled account or anti-cheat enforcement was tested.

Run `cargo test --locked plain_assetpacks_start` and
`cargo test --locked license_settings_warn` for the local regressions.
See the official [Asset Escrow](https://docs.fivem.net/docs/server-manual/asset-escrow/)
and [server security](https://docs.fivem.net/docs/developers/server-security/)
documentation for the remaining service requirements.
