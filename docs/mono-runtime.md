# Managed resource preflight

The [starter](../tests/fixtures/mono_starter) declares one server script.
Its constructor writes `managed-start` through the
`CitizenFX.Core.Debug` type. The offline check never invokes the constructor.
The Rust server still has no managed execution host.

## Reproduce on Windows

Use PowerShell 7.2 or newer and the .NET Framework 4 compiler. Set the
library path to the installed FXServer Mono directory. Run from the repository root.

```powershell
$lib = 'C:\FXServer\citizen\clr2\lib\mono\4.5'
./tests/test_managed.ps1 -Library $lib
```

The test builds in a temporary directory. To keep the classic starter for
a future launch comparison, compile a copy outside your live resources.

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
resolve dependencies or prove constructibility. Manifest selection, host
startup, ticks, events, native calls and lifecycle cleanup remain open.
