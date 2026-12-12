#Requires -Version 7.2
param(
    [Parameter(Mandatory)][string]$Library,
    [string]$Compiler = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
)

$ErrorActionPreference = 'Stop'
$inspect = Join-Path $PSScriptRoot '../tools/inspect_managed.ps1'
$fixture = Join-Path $PSScriptRoot 'fixtures/mono_starter'
$temp = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString()))

function Build-Assembly($source, $reference, $destination) {
    & $Compiler /nologo /target:library "/r:$reference" "/out:$destination" $source
    if ($LASTEXITCODE) { throw "Compilation failed for $source" }
}

function Assert-Rejection($file, $runtime, $reason) {
    try {
        & $inspect $temp.FullName $file $runtime
    } catch {
        if ($_.Exception.Message -notlike "*$reason*") { throw }
        return
    }
    throw "Accepted $file for $runtime"
}

try {
    $source = Join-Path $fixture 'Starter.cs'
    $classic = Join-Path $Library 'ref/CitizenFX.Core.Server.dll'
    $v2 = Join-Path $Library 'v2/ref/CitizenFX.Core.dll'
    $scriptName = 'Starter.net.dll'
    Copy-Item -LiteralPath (Join-Path $fixture 'fxmanifest.lua') -Destination $temp.FullName
    $assembly = Join-Path $temp.FullName $scriptName
    Build-Assembly $source $classic $assembly
    if ((& $inspect $temp.FullName $scriptName classic) -cne 'classic Starter (CitizenFX.Core.Server 0.0.0.0)') {
        throw 'Unexpected classic entry point'
    }
    Assert-Rejection $scriptName v2 'Unexpected v2 BaseScript reference'

    Build-Assembly $source $v2 $assembly
    if ((& $inspect $temp.FullName $scriptName v2) -cne 'v2 Starter (CitizenFX.Core 2.0.0.0)') {
        throw 'Unexpected v2 entry point'
    }
    Assert-Rejection $scriptName classic 'Unexpected classic BaseScript reference'
    Assert-Rejection '../Starter.net.dll' classic 'Invalid resource path'
    Assert-Rejection '..\Starter.net.dll' classic 'Invalid resource path'
    Assert-Rejection 'Starter.dll' classic 'Expected a named'

    $other = Join-Path $temp.FullName 'Other.cs'
    Set-Content -LiteralPath $other -Value 'public class Other {}'
    Build-Assembly $other $classic $assembly
    Assert-Rejection $scriptName classic 'No direct concrete BaseScript'
    Set-Content -LiteralPath $assembly -Value 'invalid image'
    Assert-Rejection $scriptName classic 'Expected managed IL'
    'Passed 2 assembly inspections and 7 rejection checks'
} finally {
    Remove-Item -LiteralPath $temp.FullName -Recurse -Force
}
