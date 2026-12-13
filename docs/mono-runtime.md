# Classic managed resource startup

[Managed results](resource-host-comparison.md#classic-managed-execution) from the Windows 38781 runs on December 13, 2026.

The [starter](../tests/fixtures/mono_starter) declares one server script.
Its constructor writes `managed-start` through the
`CitizenFX.Core.Debug` type. The offline check never invokes the constructor.
An optional Windows .NET Framework child process runs the constructor using
a small compatibility assembly that provides BaseScript and Debug.WriteLine(string).
The stock reference assembly is used only at compile time.

## Reproduce on Windows

Use PowerShell 7.2 or newer and the .NET Framework 4 compiler. Set the
library path to the installed FXServer Mono directory. Run from the repository root.

```powershell
$lib = 'C:\FXServer\citizen\clr2\lib\mono\4.5'
./tests/test_managed.ps1 -Library $lib
```

The test builds in a temporary directory. To keep the classic starter for
a launch comparison, compile a copy outside your live resources.

```powershell
$resource = New-Item -ItemType Directory -Path ./target/mono_starter -Force
Copy-Item tests/fixtures/mono_starter/fxmanifest.lua $resource.FullName
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:library "/r:$lib\ref\CitizenFX.Core.Server.dll" "/out:$resource\Starter.net.dll" .\tests\fixtures\mono_starter\Starter.cs
./tools/inspect_managed.ps1 -Resource $resource.FullName -Script Starter.net.dll -Runtime classic
```

## Evidence and limits

PowerShell 7.6.9 and Framework64 v4.0.30319 csc produced these results with
the local Windows server reference assemblies on 2026-12-12.

| Reference | Detected direct subclass and assembly reference |
| --- | --- |
| `ref/CitizenFX.Core.Server.dll` | `classic Starter (CitizenFX.Core.Server 0.0.0.0)` |
| `v2/ref/CitizenFX.Core.dll` | `v2 Starter (CitizenFX.Core 2.0.0.0)` |

Seven rejections passed. They covered both crossed runtime selections,
two parent traversal paths, a missing `.net` suffix, an unrelated managed
library and a malformed image.

The [pinned v2 handler](https://github.com/citizenfx/fivem/blob/8cbec36a01aedf659430869cddaee6ac1c949d08/code/components/citizen-scripting-mono-v2/src/MonoScriptRuntime.cpp#L248-L300)
requires `mono_rt2` metadata and skips loading after its 2026-06-30
preview deadline. The starter manifest targets classic. The v2 test only
checks compilation and metadata. See [later startup results](runtime-verification.md#host-execution) for the stock comparison.

Use a trusted, stationary resource directory. The tool takes the relative
script name explicitly, rejects links beneath the root and limits inspection
to 32 MiB. PEReader reads metadata without loading executable resource code.
The check matches the name and version on a direct, concrete, non-generic
BaseScript subclass. It cannot certify untrusted files, verify signatures,
resolve dependencies or prove constructibility. See the execution tests below for the supported subset.

## Run the trusted starter on Windows

Run this test from the repository root with the same library path used above.

```powershell
$env:FX_CLASSIC_REFERENCE = "$lib\ref\CitizenFX.Core.Server.dll"
cargo test --locked -j2 --bin fxserver-rust managed_ -- --include-ignored --nocapture
```

Both tests passed locally on 2026-12-12 with build 38781's classic reference.
The test checked the exact constructor output, started and restarted the
resource (one `managed-start` each), stopped it, rejected a replaced DLL and
observed SecurityException on a file read in a separate approved test assembly.
The default configuration rejected explicit and globbed managed resources.
A manifest declaring `mono_rt2` also failed in that revision. The enabled host now skips the approved v2 image after validation, as observed on 38781.

To opt in manually, build the host in a trusted directory outside resource
trees. Protect this directory and the server configuration from script writes.
Use only reviewed assemblies and pin each exact build by resource name.

```powershell
$csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$bin = New-Item -ItemType Directory -Path ./target/classic-host -Force
& $csc /nologo /target:library "/out:$bin\CitizenFX.Core.Server.dll" .\tools\managed\Core.cs
& $csc /nologo "/r:$bin\CitizenFX.Core.Server.dll" "/out:$bin\Host.exe" .\tools\managed\Host.cs
(Get-FileHash "$resource\Starter.net.dll" -Algorithm SHA256).Hash
```

Set the host path and hash in the server TOML. Place the compiled starter
and manifest in the resource directory named `mono_starter`.

```toml
[managed]
host = 'C:\absolute\path\to\classic-host\Host.exe'
assemblies = { mono_starter = 'REPLACE_WITH_64_HEX_DIGITS' }
```

Rust checks and sends the same bytes over stdin. One local assembly of up
to 1 MiB is supported per resource. The child inherits only SystemRoot and
runs the resource in an execution-only AppDomain. A five-second startup
deadline bounds the handshake. Stop kills and reaps the child. These controls
assume trusted code. They provide no OS sandbox or ongoing CPU and memory
quotas. Never approve untrusted code.

## Classic Tick and Delay

Rebuild both the compatibility assembly and the host using the commands
above. For the [tick fixture](../tests/fixtures/mono_tick), compile
`TickProbe.cs` against the same stock classic reference as the starter,
name it `TickProbe.net.dll`, and pin that DLL under `mono_tick`.
Use the identical resource DLL on FXServer 38781. The test schedules an
async handler with a 50 ms delay, checks that the handler never overlaps
itself and removes it on the second invocation. The constructor and both
tick markers matched. See the [runtime checks](runtime-verification.md#resource-runtime-comparisons-on-2026-12-12).

While handlers or timers remain, the Rust server sends one tick request at
a time and polls replies on subsequent server ticks. It stops the resource
if a request remains unanswered for one second. Delays resume on a later
managed tick after their elapsed time. This is a cooperative subset.
The [cross-resource probe](resource-host-comparison.md#classic-managed-execution)
also covers a background task without a Tick handler, its cleanup, a
round trip between two classic hosts and two additional native results.
Exact cadence under other workloads, arbitrary background tasks and the
general CitizenFX event and native APIs remain open.
