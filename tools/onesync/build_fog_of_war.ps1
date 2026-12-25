[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$CodeWalker,
    [string]$Game,
    [string]$YbnDirectory,
    [string]$ServerExe,
    [switch]$PropsOnly,
    [Parameter(Mandatory)][string]$ServerRoot
)

$ErrorActionPreference = 'Stop'
if (!$Game -and !$YbnDirectory) { throw 'Supply -Game, -YbnDirectory or both.' }
if ($PropsOnly -and !$Game) { throw 'Supply -Game with -PropsOnly.' }
$references = foreach ($name in 'SharpDX.dll', 'SharpDX.Mathematics.dll', 'CodeWalker.Core.dll') {
    $file = (Resolve-Path -LiteralPath (Join-Path $CodeWalker $name)).ProviderPath
    [void][Reflection.Assembly]::LoadFrom($file)
    $file
}
if ($PSVersionTable.PSEdition -eq 'Desktop') {
    $references += 'netstandard.dll', 'System.dll', 'System.Core.dll'
} else {
    $references += 'mscorlib.dll', 'netstandard.dll', 'System.Collections.dll', 'System.Console.dll'
}
$sources = 'CollisionExport.cs', 'PropExport.cs' | ForEach-Object { Join-Path $PSScriptRoot $_ }
Add-Type -Path $sources -ReferencedAssemblies $references
if ($Game) { $Game = (Resolve-Path -LiteralPath $Game).ProviderPath }
if ($YbnDirectory) { $YbnDirectory = (Resolve-Path -LiteralPath $YbnDirectory).ProviderPath }
$root = (Resolve-Path -LiteralPath $ServerRoot).ProviderPath
if ($Game) {
    $props = Join-Path $root 'fog-of-war-props.bin'
    [PropExport]::Build($Game, $props)
    Write-Output "Saved the prop collision library to $props"
}
if ($PropsOnly) { return }
$outputPath = Join-Path $root 'fog-of-war.bin'
if (!$ServerExe) {
    [CollisionExport]::Build($Game, $YbnDirectory, $outputPath)
    return
}

$executable = (Resolve-Path -LiteralPath $ServerExe).ProviderPath
$id = [Guid]::NewGuid().ToString('N')
$raw = "$outputPath.$id.raw.tmp"
$packed = "$outputPath.$id.packed.tmp"
try {
    [CollisionExport]::Build($Game, $YbnDirectory, $raw)
    & $executable --pack-fog-of-war $raw $packed
    if ($LASTEXITCODE -ne 0) { throw "Collision packing failed with exit code $LASTEXITCODE." }
    if ([IO.File]::Exists($outputPath)) {
        [IO.File]::Replace($packed, $outputPath, [NullString]::Value)
    } else {
        [IO.File]::Move($packed, $outputPath)
    }
    Write-Output "Saved the packed collision map to $outputPath"
} finally {
    foreach ($path in $raw, $packed) {
        if ([IO.File]::Exists($path)) { Remove-Item -LiteralPath $path }
    }
}
