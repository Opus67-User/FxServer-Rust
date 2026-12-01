[CmdletBinding()]
param(
    [string]$Executable = (Join-Path $env:LOCALAPPDATA 'FxServer-Rust/fxserver-38781/FXServer.exe'),
    [string]$DataDirectory = (Join-Path $env:LOCALAPPDATA 'FxServer-Rust/server-data'),
    [ValidateRange(1, 65535)]
    [int]$Port = 30120
)

$ErrorActionPreference = 'Stop'
$executablePath = (Resolve-Path -LiteralPath $Executable).ProviderPath
$dataPath = (Resolve-Path -LiteralPath $DataDirectory).ProviderPath
$repository = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
$separator = [IO.Path]::DirectorySeparatorChar
$comparison = [StringComparison]::OrdinalIgnoreCase

if ($dataPath.Equals($repository, $comparison) -or $dataPath.StartsWith($repository + $separator, $comparison)) {
    throw 'Select a server-data directory outside the repository.'
}
if (!(Test-Path -LiteralPath $executablePath -PathType Leaf)) {
    throw 'Select the official FXServer executable.'
}
if (!(Test-Path -LiteralPath (Join-Path $dataPath 'resources/[managers]/spawnmanager/fxmanifest.lua') -PathType Leaf) -or
    !(Test-Path -LiteralPath (Join-Path $dataPath 'resources/[gamemodes]/basic-gamemode/fxmanifest.lua') -PathType Leaf)) {
    throw 'Clone citizenfx/cfx-server-data into the selected data directory.'
}

$licenseKey = $env:CFX_SERVER_LICENSE_KEY
if ([string]::IsNullOrWhiteSpace($licenseKey)) {
    $secureKey = Read-Host 'Cfx.re server license key' -AsSecureString
    $secret = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secureKey)
    try {
        $licenseKey = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($secret)
    } finally {
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($secret)
        $secureKey.Dispose()
    }
}
if ($licenseKey -notmatch '\Acfxk_[A-Za-z0-9_-]+\z') {
    throw 'The Cfx.re server license key has an invalid format.'
}

$configName = 'local-fivem-{0}.cfg' -f [Guid]::NewGuid().ToString('N')
$configPath = Join-Path $dataPath $configName
$listener = "127.0.0.1:$Port"
$config = @(
    "endpoint_add_tcp `"$listener`""
    "endpoint_add_udp `"$listener`""
    'sv_hostname "FxServer-Rust local FiveM"'
    'sv_master1 ""'
    'sv_maxclients 8'
    'sv_scriptHookAllowed 0'
    "sv_licenseKey `"$licenseKey`""
    'ensure mapmanager'
    'ensure spawnmanager'
    'ensure basic-gamemode'
    'ensure baseevents'
)

$originalKey = $env:CFX_SERVER_LICENSE_KEY
try {
    [IO.File]::WriteAllLines($configPath, $config)
    Remove-Item Env:CFX_SERVER_LICENSE_KEY -ErrorAction SilentlyContinue
    Push-Location -LiteralPath $dataPath
    try {
        Write-Host "FiveM F8 console command: connect $listener"
        & $executablePath +exec $configName
        $exitCode = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($exitCode -ne 0) {
        throw "FXServer exited with code $exitCode."
    }
} finally {
    if ($null -ne $originalKey) {
        $env:CFX_SERVER_LICENSE_KEY = $originalKey
    }
    Remove-Item -LiteralPath $configPath -ErrorAction SilentlyContinue
}
