# svadhesive and Asset Escrow

The Rust game server does not authenticate a Cfx server license, enforce
Adhesive client checks or authorize encrypted assets. Configuring
`sv_licenseKey` in a startup CFG or command line produces a warning.
The value is discarded. The dashboard host and signed ticket checks do
not provide those services.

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

An isolated Rust loader used the canonical DLL path and searched the DLL
directory and System32. Windows returned error 1114 during initialization
on both builds, including when the probe ran beside the stock executable.
This result does not identify which initializer failed. No factory was
called. The [stock launcher](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/server/launcher/src/Server.cpp)
initializes a component graph. The [server instance](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp)
owns the startup events. No standalone Rust hosting contract was found.
No vendor binary or loader is shipped by this change.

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
