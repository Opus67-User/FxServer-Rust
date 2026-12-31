[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Destination,
    [Parameter(ParameterSetName='Legacy',Mandatory)][string]$RuntimeDll,
    [Parameter(ParameterSetName='Single',Mandatory)][switch]$SingleFile,
    [Parameter(ParameterSetName='Single')][switch]$Fast
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $dest) { throw 'Choose a new output directory.' }
if (!$SingleFile) {
    $crt = Get-Item -LiteralPath $RuntimeDll
    if ($crt.Name -ne 'vcruntime140.dll' -or $crt.FullName -notlike '*\x64\Microsoft.VC*.CRT\*') {
        throw 'Supply the Visual Studio Redistributable x64 vcruntime140.dll.'
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $crt.FullName
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'Microsoft Corporation') {
        throw 'The VC runtime must be Microsoft signed.'
    }
}
Push-Location -LiteralPath $root
try {
    $tag = 'v' + [IO.File]::ReadAllText("$root/src/portable/release.txt").Trim()
    if (git ls-remote --tags origin "refs/tags/$tag") {
        throw "$tag is already released. Raise src/portable/release.txt."
    }
    if (!$env:CFX_ESCROW_BRIDGE -or !(Test-Path -LiteralPath $env:CFX_ESCROW_BRIDGE -PathType Leaf)) {
        throw 'Build the Cfx bridge and set CFX_ESCROW_BRIDGE as described in docs/asset-escrow.md.'
    }
    if (!$SingleFile) {
        if ($env:FXSERVER_BUNDLE) { throw 'Unset FXSERVER_BUNDLE for a legacy build.' }
        cargo build --locked --release
        if ($LASTEXITCODE) { throw 'Release build failed.' }
    }
    $metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cargo metadata failed.' }
    $stage = Join-Path $dest 'package'
    $files = @{
        'LICENSE' = 'LICENSE'
        'tools/portable/run.cmd' = 'run.cmd'
        'tools/portable/escrow.cmd' = 'escrow.cmd'
        'vendor/cfx-event/LICENSE' = 'licenses/cfx-LICENSE'
        'vendor/cfx-event/COPYING.LIB' = 'licenses/cfx-COPYING.LIB'
        'tools/portable/txAdmin.cmd' = 'txAdmin.cmd'
        'tools/portable/README.txt' = 'README.txt'
        'tools/server-data/server.cfg' = 'server.cfg'
        'tools/server-data/server.toml' = 'server.toml'
        'tools/portable/monitor/fxmanifest.lua' = 'system_resources/monitor/fxmanifest.lua'
        'tools/portable/monitor/server.lua' = 'system_resources/monitor/server.lua'
        'resources/[local]/freeroam/fxmanifest.lua' = 'resources/[local]/freeroam/fxmanifest.lua'
        'resources/[local]/freeroam/client.lua' = 'resources/[local]/freeroam/client.lua'
    }
    foreach ($entry in $files.GetEnumerator()) {
        $path = Join-Path $stage $entry.Value
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
        [IO.File]::Copy((Join-Path $root $entry.Key), $path)
    }
    [IO.File]::AppendAllText("$stage/server.toml", [Environment]::NewLine + "start_resources = ['monitor']" + [Environment]::NewLine)
    $notices = foreach ($pkg in $metadata.packages) {
        "$($pkg.name) $($pkg.version) - $($pkg.license) $($pkg.repository)"
        $folder = Split-Path -Parent $pkg.manifest_path
        foreach ($file in Get-ChildItem -LiteralPath $folder -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|NOTICE)([-.].*)?$') {
            [IO.File]::ReadAllText($file.FullName)
        }
    }
    $notices = @($notices) + @(foreach ($script in 'eventemitter2.js', 'msgpack.js') {
        $source = [IO.File]::ReadAllText((Join-Path $root "src/scripting/node/$script"))
        $script
        $source.Substring(0, $source.IndexOf('*/') + 2)
    })
    [IO.File]::WriteAllLines("$stage/THIRD-PARTY.txt", [string[]]$notices)
    if ($SingleFile) {
        $oldBundle = $env:FXSERVER_BUNDLE
        $oldFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
        $oldLto = $env:CARGO_PROFILE_RELEASE_LTO
        $oldUnits = $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS
        try {
            if ($Fast) {
                $env:CARGO_PROFILE_RELEASE_LTO = 'off'
                $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16'
            }
            $env:FXSERVER_BUNDLE = $null
            $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $null
            cargo rustc --locked --release --bin fxserver-rust -- --cfg fxserver_escrow_host
            if ($LASTEXITCODE) { throw 'Shared CRT Escrow host build failed.' }
            [IO.File]::Copy((Join-Path $metadata.target_directory 'release/fxserver-rust.exe'), "$stage/escrow-host.exe")
            $env:FXSERVER_BUNDLE = $stage
            $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
            cargo build --locked --release --target x86_64-pc-windows-msvc --bin fxserver-rust
            if ($LASTEXITCODE) { throw 'Single executable build failed.' }
            [IO.File]::Copy((Join-Path $metadata.target_directory 'x86_64-pc-windows-msvc/release/fxserver-rust.exe'), "$dest/FXServer.exe")
            Get-FileHash -LiteralPath "$dest/FXServer.exe"
        } finally {
            $env:FXSERVER_BUNDLE = $oldBundle
            $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $oldFlags
            $env:CARGO_PROFILE_RELEASE_LTO = $oldLto
            $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = $oldUnits
        }
        return
    }
    [IO.File]::Copy($crt.FullName, "$stage/vcruntime140.dll")
    [IO.File]::Copy((Join-Path $metadata.target_directory 'release/fxserver-rust.exe'), "$stage/fxserver-rust.exe")
    [IO.File]::Copy("$stage/fxserver-rust.exe", "$stage/FXServer.exe")
    [IO.File]::Copy((Join-Path $metadata.target_directory 'release/portable-setup.exe'), "$stage/portable-setup.exe")
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, "$dest/release.zip")
    Get-FileHash -LiteralPath "$dest/release.zip"
} finally {
    Pop-Location
}
