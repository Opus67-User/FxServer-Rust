[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$CodeWalker,
    [string]$Game,
    [string]$YbnDirectory,
    [Parameter(Mandatory)][string]$ServerRoot
)

$ErrorActionPreference = 'Stop'
if (!$Game -and !$YbnDirectory) { throw 'Supply -Game, -YbnDirectory or both.' }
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
Add-Type -Path (Join-Path $PSScriptRoot 'CollisionExport.cs') -ReferencedAssemblies $references
if ($Game) { $Game = (Resolve-Path -LiteralPath $Game).ProviderPath }
if ($YbnDirectory) { $YbnDirectory = (Resolve-Path -LiteralPath $YbnDirectory).ProviderPath }
$outputPath = Join-Path (Resolve-Path -LiteralPath $ServerRoot).ProviderPath 'fog-of-war.bin'
[CollisionExport]::Build($Game, $YbnDirectory, $outputPath)
