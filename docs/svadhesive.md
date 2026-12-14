# svadhesive and Asset Escrow

Use [local Asset Escrow](asset-escrow.md) for the optional Windows
`--cfx-escrow` build. It authenticates through the original Cfx
components and serves licensed client assets to signed FiveM clients
on the Rust game server. Gameplay anti-cheat enforcement is unverified.

The default server and the two passive loader modes below discard the
registration key with a warning and reject protected resources. The
dashboard host and ticket checks alone cannot authorize an asset.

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

In this factory-only mode both builds returned 18 non-null
objects from 29 manifests. The live Rust process had CoreRT, the server
implementation, Lua scripting and svadhesive mapped while serving HTTP.
The plain fixture started. The authorized protected ped remained stopped.
The Rust resource registry is separate from the Cfx native instance.

## Initializing the native graph on Windows

For the full set of **automatic component initializers**, put the compiled
`fxserver-rust.exe` next to `CoreRT.dll` in a clean, trusted extraction.
Leave the original directory layout intact. Run from the Rust server-data
directory using the shared MSVC runtime.

```powershell
& 'C:\Artifacts\38790\fxserver-rust.exe' --cfx-init server.toml +exec server.cfg
```

Keep the component flag first. Both explicit component modes go directly
to the Rust game host, even if the Rust executable has the portable
`FXServer.exe` name. They skip portable setup, automatic dashboard launch
and portable profile defaults. Pass `server.toml` explicitly before
`+exec` to apply both files. Normal portable launches without a component
flag retain their dashboard behavior.

Neither mode needs the stock executable. Both check that the manifest
declares exactly one manual `citizen:server:main` component before running
native code. After initialization, the C++ bridge reads the CoreRT instance
count. Rust refuses to continue if this component is missing, duplicated
or has any instances. This check covers the manual entry point at startup.
The host also leaves the populated native server creation event untouched.

CoreRT resolves paths from the process executable. The Rust host checks
the top-level files and the original `citizen/clr2` subtree before running
native code. The subtree digest uses the same algorithm with slash-separated
paths relative to the extraction root. A missing Mono directory otherwise
terminates the process during startup. The remaining files in the extraction
are trusted inputs. Keep the directory out of resource write paths. Use
only test configuration without secrets. Native components can see process
arguments. This mode restricts DLL resolution to the application directory
and System32 and keeps the verified files locked during the run.

The original isolated probe called component factories and then their
initializers directly. Its last marker was `conhost:server` before
`0xc0000005` on both builds. That marker alone cannot identify the faulting
module. The new path uses the CoreRT singleton and its own initialization,
instance ownership and enumeration order. The MSVC bridge uses the
[public component declarations](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/citicore/ComponentLoader.h)
and the exports of the two pinned builds. CoreRT sets the command line on
construction. Rust checks every automatic instance against the manifest
set and requires every call to return true. A duplicate, failed or missing
initializer stops startup. Both builds completed 27 calls including
`svadhesive`, served Rust HTTP requests and exited normally on `quit`.
No native game loop was run.

## Rust server creation

The Rust host dispatches its own one-shot `OnServerCreate` before binding
endpoints or starting scripts. As in the public [event implementation](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/shared/EventCore.h),
the lower order runs first and handlers at the same order keep registration
order. A handler error stops dispatch and aborts Rust startup.

The order 0 handler creates the configured Rust game sessions, voice and
OneSync state. At order 50, `--cfx-init` uses the executable's `citizen`
directory unless the startup configuration sets `citizen_dir`. Relative
overrides resolve against the Rust server data root. The host creates
`cache/files` there and checks both directories before continuing.
Existing cache contents are preserved. An explicit `system_resources_dir`
has priority over the installed `citizen/system_resources`. Initial
discovery and `refresh` share the selected directory. Factory-only
and default launches retain their original resource paths.

Each Rust script runtime finishes its initial configuration after
processing the startup command list. Repeated `ensure` commands during
configuration keep a running resource alive. After configuration,
`ensure` restarts it. The opt-in integration test exercises both phases,
refreshes the catalog and checks that a protected fixture stays stopped.

The Rust dispatcher calls Rust handlers only. The DLLs subscribe to the
separate C++ event on [ServerInstanceBase](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-instance/include/ServerInstanceBase.h).
The public [licensing component](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/include/ServerLicensingComponent.h)
stores credentials and tokens. It exposes no operation for authenticating
a license, checking a connected client or authorizing a protected resource.
The native resource manager also subscribes to the native game server's
tick. Dispatching the complete native event would construct that game
server. No native event callbacks have been removed or replaced.

## C++ bridge for native OnServerCreate

The Windows `--cfx-init` host now subscribes to the exported
`fx::ServerInstanceBase::OnServerCreate` object after CoreRT finishes
initialization. The [C++ bridge](../src/components/server_create.cpp)
uses the pinned [Cfx event header](../vendor/cfx-event/README.md).
The callback reports a notification to Rust. It returns normally so the
event continues to other listeners. The Rust host retains the DLL and
disconnects its own registration on shutdown. Factory-only mode does
not subscribe.

| Windows build | Rust listener registration ID | Notifications during Rust startup and shutdown |
| --- | ---: | ---: |
| 38781 | 44 | 0 |
| 38790 | 45 | 0 |

These are zero-based registration IDs, not client or entitlement counts.
In a separate measurement, temporary observer registrations immediately
before and after each automatic initializer showed 20 new registrations
during `citizen:server:impl` on 38781 and 21 on 38790. Three more were
registered during `svadhesive` initialization on each build. These deltas
do not establish the purpose of an individual callback.

To repeat the delivery control in an x64 MSVC developer shell, run
`python -B tools/component_event_probe.py C:\Artifacts\38781` and repeat
with 38790. The probe checks the two DLL hashes and copies only CoreRT
and citizen-server-instance into a temporary directory. Mixed versions
are rejected. In that separate process the event must be empty and the
game implementation and svadhesive must be absent. The test uses only
its own listeners and a null payload. It registers a C++ listener and
the Rust observer at order 0, then another C++ listener at 50.
Both builds produced the following results on the exported event.

| Test condition | Event result | Listeners reached, in order |
| --- | --- | --- |
| Stop at −1 | false | Stop |
| Stop at 1 | false | First, Rust, stop |
| No stop | true | First, Rust, last |
| All disconnected | true | None |

Returning false ends the entire dispatch. The [event loop](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/client/shared/EventCore.h#L395)
offers no way to skip one listener and resume with the next. These orders
are test inputs. The probe makes no assumption about svadhesive's listener
priorities. The production bridge never emits a synthetic event.

The subscription is one-way. Calling the populated event would require
a valid native server instance and would also execute the native game
server creation handler. The public event API has no service-only dispatch.
The host leaves both the native callbacks and the protected asset intact.
The registration ID returned by `Connect` is used for disconnection.
It supplies neither a callable function nor a component identity. The
three observed registrations do not establish three independent APIs
for licensing, anti-cheat and escrow.

### Can the host omit the game implementation?

With `CFX_COMPONENT_DIR` set to each original Windows directory, run
`cargo test --locked svadhesive_requires_server_impl_without_server_main -- --ignored`.
This test reads the verified manifests as data. Both 38781 and 38790
omit the manual `citizen:server:main` from the automatic plan but declare
`citizen:server:impl` as a direct dependency of `svadhesive`. Removing the
implementation from the in-memory catalog breaks dependency resolution.
The files on disk stay intact.

The [implementation's order 0 listener](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L1357)
calls [NewGameServer](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp#L1226)
unconditionally when reached. An empty main-instance count alone cannot
exclude this in-process object. Supplying a custom instance like the
[upstream test fixture](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/tests/server/ServerInstance.cpp)
would still use the same static event. The [resource listener at 50](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp#L842)
uses the game server's tick directly. The [monitor](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-monitor/src/MonitorInstance.cpp#L265)
sets up its own resource manager without dispatching this event.
Neither path provides a separate service activation API.

**Passive initialization only.** An isolated probe also created the
manual `citizen:server:main` component with empty arguments on both builds.
The Rust host deliberately stops before that step. In the stock
[server instance](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-main/src/ServerInstance.cpp),
`Run` fires `OnServerCreate` and schedules configuration. That event installs
both the [resource manager](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/ServerResources.cpp)
and the [native game server](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-server-impl/src/GameServer.cpp).
This probe found no standalone entitlement API. The separate
[resource worker](asset-escrow.md#resource-worker) uses the Cfx resource
lifecycle for the decision.
The plain resource ran with `--cfx-init`. The two invalid fixtures and
the protected ped stayed out of `info.json`. The Rust startup guard stopped
these resources before any provider entitlement request.

On 2026-12-13 both debug and release builds passed 403 standard tests
each with 63 ignored. The manifest test and both opt-in launch tests
passed separately for each build and profile.
For each of those four combinations the live Rust process returned HTTP
200 for `info.json` with the plain script active and exited with code 0.
The isolated runtime directory contained only one executable, the Rust
host. Windows reported its PID on both loopback TCP and UDP endpoints.
CoreRT reported zero `citizen:server:main` instances after initialization.
The native event observer received zero notifications through shutdown.
The script checked that the synthetic license value was invisible to Lua,
`citizen_dir` was present and the installed chat resource was stopped.
The first debug smoke comparison after adding the Rust creation event
counted 105 resources with automatic discovery and 101 without it.
The extra four were chat, monitor, webpack and yarn. With the same
`system_resources_dir` explicitly selected in the baseline, all 69 Lua
fixture lines matched in order for each artifact. Both comparisons used
the Rust executable. A relative `set citizen_dir runtime` in the startup
CFG selected a separate fixture directory on both builds, including after
`refresh`. Neither the main stock executable nor a real license key was
used for these checks.

To repeat both opt-in launch tests from the checkout, set `CFX_COMPONENT_DIR` to
one extracted artifact directory and run
`cargo test --locked --test component_loader -- --ignored`. Repeat with
`--release` before the test separator. The initialization test copies the
Rust executable, component set and Mono files into a temporary directory.
The default tests exercise invalid component sets, the dependency resolver,
event ordering and cache handling without vendor binaries.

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

This baseline uses Rust without `--cfx-escrow`. See the
[licensed run](asset-escrow.md#preview-8-client-asset-results) for the opt-in results.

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
The three matching resource outcomes only cover startup. Default Rust refuses
all root `.fxap` markers before starting scripts or building client
packages. It also skips cross-resource startup script imports from marked
resources, including potentially unprotected scripts. No in-game ped
rendering, unentitled account or anti-cheat enforcement was tested.

Run `cargo test --locked plain_assetpacks_start` and
`cargo test --locked license_settings_warn` for the local regressions.
See the official [Asset Escrow](https://docs.fivem.net/docs/server-manual/asset-escrow/)
and [server security](https://docs.fivem.net/docs/developers/server-security/)
documentation for the remaining service requirements.
