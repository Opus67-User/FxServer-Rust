[CmdletBinding()]
param(
    [string]$Destination,
    [string]$DictionaryPath,
    [string]$SystemResourcesDir,
    [switch]$AssetsOnly
)

$ErrorActionPreference = 'Stop'
$repository = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
if (!$Destination) { $Destination = Join-Path $repository 'server-data' }
$destinationPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
$digest = 'e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6'
$dictionary = Join-Path $destinationPath 'onesync-dictionary.bin'
$reference = 'https://raw.githubusercontent.com/citizenfx/fivem/8cbec36a01aedf659430869cddaee6ac1c949d08/code/shared/state/dict_five_20210329.h'

function Get-ServerFileDigest([byte[]]$Bytes) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($sha.ComputeHash($Bytes)).Replace('-', '')
    } finally {
        $sha.Dispose()
    }
}

function Get-VerifiedDictionary {
    if (Test-Path -LiteralPath $dictionary -PathType Leaf) {
        $source = $dictionary
    } elseif ($DictionaryPath) {
        $source = (Resolve-Path -LiteralPath $DictionaryPath).ProviderPath
    } else {
        $source = $null
    }

    if ($source) {
        if ((Get-Item -LiteralPath $source).Length -ne 65536) {
            throw "Expected a 65536-byte OneSync dictionary at $source."
        }
        $bytes = [IO.File]::ReadAllBytes($source)
    } else {
        Write-Host "Fetching the pinned CitizenFX OneSync dictionary..."
        $header = (Invoke-WebRequest -UseBasicParsing -Uri $reference -TimeoutSec 60).Content
        if ($header -is [byte[]]) { $header = [Text.Encoding]::ASCII.GetString($header) }
        $entries = [regex]::Matches($header, '0x([0-9a-fA-F]{2})\b')
        if ($entries.Count -ne 65536) { throw 'Unexpected OneSync dictionary length.' }
        $bytes = [byte[]]::new($entries.Count)
        for ($i = 0; $i -lt $entries.Count; ++$i) {
            $bytes[$i] = [Convert]::ToByte($entries[$i].Groups[1].Value, 16)
        }
    }

    if ((Get-ServerFileDigest $bytes) -ne $digest) {
        throw 'OneSync dictionary SHA-256 mismatch. No files updated.'
    }
    return ,$bytes
}

function Install-BaseResources {
    $revision = 'bb4991a608977650e59c647961dcf39d7ea98599'
    $archiveHash = '5f1b6d1196577e1678255b98eb3701ce17acec6e11fb2730166cefebf7809b33'
    $resources = @{
        '[managers]/mapmanager' = 'fxmanifest.lua', 'mapmanager_shared.lua', 'mapmanager_client.lua', 'mapmanager_server.lua'
        '[managers]/spawnmanager' = 'fxmanifest.lua', 'spawnmanager.lua'
        '[system]/baseevents' = 'fxmanifest.lua', 'server.lua', 'deathevents.lua', 'vehiclechecker.lua'
    }
    $installed = Join-Path $destinationPath 'resources/base-resources.txt'
    $present = @($resources.Keys | Where-Object { [IO.Directory]::Exists((Join-Path $destinationPath "resources/$_")) })
    if ([IO.File]::Exists($installed) -or ($present -and [IO.File]::Exists($dictionary))) { return }
    $missing = foreach ($folder in $resources.Keys) {
        foreach ($file in $resources[$folder]) {
            $relative = "resources/$folder/$file"
            if (![IO.File]::Exists((Join-Path $destinationPath $relative))) { $relative }
        }
    }
    if (!$missing) {
        [IO.File]::WriteAllText($installed, $revision)
        return
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Path]::GetTempFileName()
    try {
        Write-Host "Fetching the pinned CitizenFX base resources..."
        $url = "https://codeload.github.com/citizenfx/cfx-server-data/zip/$revision"
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip -TimeoutSec 60
        if ((Get-ServerFileDigest ([IO.File]::ReadAllBytes($zip))) -ne $archiveHash) {
            throw 'Unexpected cfx-server-data archive SHA-256.'
        }
        $archive = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            foreach ($relative in $missing) {
                $entry = $archive.GetEntry("cfx-server-data-$revision/$relative")
                if (!$entry) { throw "Missing base resource file $relative." }
                $target = Join-Path $destinationPath $relative
                [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $target, $false)
            }
        } finally {
            $archive.Dispose()
        }
        [IO.File]::WriteAllText($installed, $revision)
    } finally {
        Remove-Item -LiteralPath $zip
    }
}

$configureChat = $false
if ($SystemResourcesDir) {
    $systemRoot = (Resolve-Path -LiteralPath $SystemResourcesDir).ProviderPath
    foreach ($asset in 'fxmanifest.lua', 'cl_chat.lua', 'sv_chat.lua', 'dist/ui.html', 'dist/index.css', 'dist/chat.js') {
        $path = Join-Path $systemRoot "chat/$asset"
        if (![IO.File]::Exists($path)) { throw "Missing system chat file $path." }
    }
    if ([IO.File]::Exists((Join-Path $destinationPath 'server.cfg')) -or
        [IO.File]::Exists((Join-Path $destinationPath 'server.toml'))) {
        Write-Warning 'Preserving existing configuration. Configure system_resources_dir and ensure chat manually.'
    } else {
        $configureChat = $true
    }
}

$bytes = Get-VerifiedDictionary
if ($AssetsOnly) {
    Install-BaseResources
    if (![IO.File]::Exists($dictionary)) { [IO.File]::WriteAllBytes($dictionary, $bytes) }
    return
}
Push-Location -LiteralPath $repository
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the Rust server.' }
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate the Cargo build directory.' }
    $binary = Join-Path $metadata.target_directory 'release\fxserver-rust.exe'
    if (!(Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Missing $binary." }

    Install-BaseResources
    $files = 'server.toml', 'server.cfg', 'run.cmd'
    if (![IO.File]::Exists((Join-Path $destinationPath 'server.cfg'))) {
        $freeroam = 'resources\[local]\freeroam'
        [void][IO.Directory]::CreateDirectory((Join-Path $destinationPath $freeroam))
        $files = @("$freeroam\fxmanifest.lua", "$freeroam\client.lua") + $files
    }
    $installed = Join-Path $destinationPath 'fxserver-rust.exe'
    $staged = Join-Path $destinationPath ([IO.Path]::GetRandomFileName())
    try {
        [IO.File]::Copy($binary, $staged)
        if ([IO.File]::Exists($installed)) {
            [IO.File]::Replace($staged, $installed, [NullString]::Value)
        } else {
            [IO.File]::Move($staged, $installed)
        }
    } finally {
        if ([IO.File]::Exists($staged)) { Remove-Item -LiteralPath $staged }
    }
    if (![IO.File]::Exists($dictionary)) { [IO.File]::WriteAllBytes($dictionary, $bytes) }
    foreach ($file in $files) {
        $target = Join-Path $destinationPath $file
        if (![IO.File]::Exists($target)) {
            $base = if ($file.StartsWith('resources\')) { $repository } else { Join-Path $PSScriptRoot 'server-data' }
            $template = Join-Path $base $file
            if ($configureChat -and $file -eq 'server.toml') {
                $path = $systemRoot.Replace('\', '/')
                [IO.File]::WriteAllText($target, [IO.File]::ReadAllText($template) + "`nsystem_resources_dir = `"$path`"`n")
            } elseif ($configureChat -and $file -eq 'server.cfg') {
                $cfg = [IO.File]::ReadAllText($template).Replace('set resources_useSystemChat 0', 'set resources_useSystemChat 1')
                [IO.File]::WriteAllText($target, $cfg.Replace('ensure freeroam', "ensure chat`nensure freeroam"))
            } else {
                [IO.File]::Copy($template, $target)
            }
        }
    }
    Write-Host "Ready. Start with $(Join-Path $destinationPath 'run.cmd')"
} finally {
    Pop-Location
}
