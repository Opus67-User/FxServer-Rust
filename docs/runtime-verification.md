# Runtime checks on Windows, 2026-12-12

The main release binary used the code in `a08574d71`. Its SHA-256 was
`b6c0cf41fe5400bcdf5c83be6c7ab3736403964918b5f101434cf1db9b956c47`.
The [Node branch](https://github.com/Pandatean/FxServer-Rust/commit/56d1ebf1bf1fed173b1a5d7e5c04b47711314f10)
was tested separately. The [live OneSync comparison](onesync-scope.md#live-comparison-on-2026-12-12)
uses the same main binary.

## Host execution

Compile the [C# starter](mono-runtime.md) against each reference. The
classic and v2 references from the installed 38435 server matched the
corresponding files in the [pinned 38781 artifact](native-compatibility.md)
by SHA-256. For v2 use `v2/ref/CitizenFX.Core.dll` and add
`mono_rt2 'yes'` to the manifest. Check for the constructor output
`managed-start` independently of the resource status.

| Runtime | Classic DLL | v2 DLL | Local JS startup | CommonJS path import |
| --- | --- | --- | --- | --- |
| FXServer 38781 | Constructor ran | Loader skipped the DLL after the 2026-06-30 cutoff | Ran | Returned example |
| FXServer 38435 | Constructor ran | Untested | Ran | Returned example |
| Rust main | Started without marker | Started without marker | Started without marker | No JS host |
| Node branch, host disabled | Stopped | Stopped | Stopped | Untested |
| Node branch, Node 26.14.0 enabled | Untested | Untested | Ran | Stopped with require undefined |

Stock 38781 still reported the resource started after the v2 loader
skipped the assembly. For Rust use a loopback listener on port zero.
Start a resource named `subject` with the DLL or JS script, then a Lua
observer that prints `GetResourceState('subject')`. Test the first JS
statement by itself, then test the module import separately. Stock ran
both statements in order. Supply an absolute `node_executable` path
for enabled Node runs.

```js
console.log('JS-MARKER', GetCurrentResourceName())
console.log('MODULE-MARKER', require('path').basename('folder/example'))
```

The [Node lifecycle test](https://github.com/Pandatean/FxServer-Rust/blob/56d1ebf1bf1fed173b1a5d7e5c04b47711314f10/docs/node-runtime.md)
passed in release mode, including restart, stop, tick failure and timeout.

## Actual framework startup

All seven targets returned `started` to an independent Lua observer on
main. Two of seven initial export probes passed. Script loading failures
can leave a partly initialized resource in that state.

| Target | Load errors in target | First export check | Other observations |
| --- | ---: | --- | --- |
| es_extended | 17 | getSharedObject returned a table | GetPlayerFromId was absent on a second launch. esx_lib had five additional load errors. |
| qb-core | 7 | GetCoreObject returned a table without Functions | Missing joaat and unsupported backtick literals and compound assignment |
| qbx_core | 14 | Missing GetPlayersData | ox_lib failed. Compound assignment in modules/lib.lua also failed. |
| ox_lib | 10 | Missing hasLoaded | debug.getinfo unavailable at resource/init.lua line 12 |
| ox_inventory | 2 | Missing Items | Missing ox_lib hasLoaded and backtick syntax error at init.lua line 116 |
| oxmysql | 0 | Missing isReady | No running JavaScript provider or database query |
| pma-voice | 0 | getPlayersInRadioChannel(9999) returned a table | No JS mute command. No radio audio test in this run. |

Use the [pinned sources](../tools/framework_manifests.py) for ESX
(including esx_lib), QBCore, Qbox and pma-voice. Include the compiled
assets from [ox_lib](https://github.com/overextended/ox_lib/releases/download/v3.30.6/ox_lib.zip),
[ox_inventory](https://github.com/overextended/ox_inventory/releases/download/v2.48.2/ox_inventory.zip)
and [oxmysql](https://github.com/overextended/oxmysql/releases/download/v2.14.4/oxmysql.zip).
All seven manifest digests matched. Use one temporary directory per
target, port zero on loopback, local game and OneSync enabled, population
disabled, the reference dictionary, no CFX environment variables, and
`inventory:versioncheck` set to false. Only use trusted resources.

Start oxmysql before qb-core. Start oxmysql and esx_lib before es_extended.
Start oxmysql and ox_lib before qbx_core or ox_inventory. The other
three targets had no extra providers. Count the server's
`could not load script` lines by resource, excluding dependencies.
No database or player sessions were connected during the framework tests.

### Repeat after startup

Copy the [observer](../tests/fixtures/framework_exports/) to the temporary
resources directory. Set `audit_framework` to the exact target name, start
`framework_exports` last and wait for `FRAMEWORK|done` before issuing
`quit`. Capture output continuously or redirect it to a file. For example,
use these entries in a test configuration with the settings above.

```toml
start_resources = ["oxmysql", "qb-core", "framework_exports"]

[convars]
audit_framework = "qb-core"
"inventory:versioncheck" = "false"
```

The observer checks the target export immediately and after a 2,000 ms
Lua wait. It reports `pass` when the expected shape or readiness check
succeeds, `false` on a failed condition and `error` when the call raises.
The final marker means both samples are complete, even on failure.

All [nine runs](observations/2026-12-12/framework-exports.txt) completed.
On main the same two of seven first checks passed at both samples.
The additional ESX function check returned false twice. On the Node
branch both tested resources stayed stopped. This short interval cannot
establish eventual database readiness.

With the Node host enabled, pma-voice stopped at `server/mute.js:4`
because `RegisterCommand` was undefined. oxmysql stopped before JS
execution because its 1,749,105-byte `dist/build.js` exceeds the
1,048,576-byte per-file limit. Both failures precede database access.
