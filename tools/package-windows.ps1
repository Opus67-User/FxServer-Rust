[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Destination,
    [Parameter(Mandatory)][string]$RuntimeDll
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $dest) { throw 'Choose a new output directory.' }
$crt = Get-Item -LiteralPath $RuntimeDll
if ($crt.Name -ne 'vcruntime140.dll' -or $crt.FullName -notlike '*\x64\Microsoft.VC*.CRT\*') {
    throw 'Supply the Visual Studio Redistributable x64 vcruntime140.dll.'
}
$signature = Get-AuthenticodeSignature -LiteralPath $crt.FullName
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'Microsoft Corporation') {
    throw 'The VC runtime must be Microsoft signed.'
}
Push-Location -LiteralPath $root
try {
    if (!$env:CFX_ESCROW_BRIDGE -or !(Test-Path -LiteralPath $env:CFX_ESCROW_BRIDGE -PathType Leaf)) {
        throw 'Build the Cfx bridge and set CFX_ESCROW_BRIDGE as described in docs/asset-escrow.md.'
    }
    cargo build --locked --release
    if ($LASTEXITCODE) { throw 'Release build failed.' }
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
        'resources/[local]/example/fxmanifest.lua' = 'resources/[local]/example/fxmanifest.lua'
        'resources/[local]/example/server.lua' = 'resources/[local]/example/server.lua'
    }
    foreach ($entry in $files.GetEnumerator()) {
        $path = Join-Path $stage $entry.Value
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
        [IO.File]::Copy((Join-Path $root $entry.Key), $path)
    }
    [IO.File]::AppendAllText("$stage/server.toml", [Environment]::NewLine + "start_resources = ['monitor']" + [Environment]::NewLine)
    [IO.File]::Copy($crt.FullName, "$stage/vcruntime140.dll")
    [IO.File]::Copy((Join-Path $metadata.target_directory 'release/fxserver-rust.exe'), "$stage/fxserver-rust.exe")
    [IO.File]::Copy("$stage/fxserver-rust.exe", "$stage/FXServer.exe")
    [IO.File]::Copy((Join-Path $metadata.target_directory 'release/portable-setup.exe'), "$stage/portable-setup.exe")
    $notices = foreach ($pkg in $metadata.packages) {
        "$($pkg.name) $($pkg.version) - $($pkg.license) $($pkg.repository)"
        $folder = Split-Path -Parent $pkg.manifest_path
        foreach ($file in Get-ChildItem -LiteralPath $folder -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|NOTICE)([-.].*)?$') {
            [IO.File]::ReadAllText($file.FullName)
        }
    }
    [IO.File]::WriteAllLines("$stage/THIRD-PARTY.txt", [string[]]$notices)
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, "$dest/release.zip")
    Get-FileHash -LiteralPath "$dest/release.zip"
} finally {
    Pop-Location
}
