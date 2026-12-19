$ErrorActionPreference = 'Stop'
$source = Get-Content -Raw -Encoding UTF8 (Join-Path $PSScriptRoot '../tools/live_fivem_pair.ps1')
$start = $source.IndexOf('function Get-LegacyClient')
. ([scriptblock]::Create($source.Substring($start, $source.IndexOf('$gameAddress = $null') - $start)))
$ExpectedGameBuild = 3889

function New-TestClientProcess([int]$Id, [datetime]$Started) {
    $process = [pscustomobject]@{
        Id = $Id
        StartTime = $Started
        HasExited = $false
        ProcessName = 'FiveM_b3889_GTAProcess'
        Path = 'C:\Game\FiveM_b3889_GTAProcess.exe'
    }
    Add-Member -InputObject $process -MemberType ScriptMethod -Name Refresh -Value {}
    return $process
}

function Get-NetTCPConnection($LocalAddress, $LocalPort, $State) {
    if ($LocalAddress -ne '127.0.0.1' -or $LocalPort -ne 29200 -or $State -ne 'Listen') {
        throw 'Unexpected listener query'
    }
    if ($owner) { [pscustomobject]@{ OwningProcess = $owner.Id } }
}

function Get-Process($Id) {
    if ($owner.Id -eq $Id) { return $owner }
}

function Assert-ProbeError([scriptblock]$Action, [string]$Expected) {
    try { & $Action } catch {
        if ($_.Exception.Message -like "*$Expected*") { return }
        throw
    }
    throw "Expected $Expected"
}

$directory = [IO.Directory]::CreateTempSubdirectory('fivem-pair-').FullName
$old = Join-Path $directory 'CitizenFX_log_old.log'
$new = Join-Path $directory 'CitizenFX_log_new.log'
$tag = '[     60110] [b3889_GTAProce]                 7612/ '
$switch = 'Switching from build 3258 to build 3889 (exe 3889)...'
try {
    $owner = New-TestClientProcess 10 ([datetime]::Now.AddMinutes(-1))
    Set-Content -LiteralPath $old -Value ($tag + 'init')
    [IO.File]::SetCreationTimeUtc($old, [datetime]::UtcNow.AddSeconds(-30))
    $client = Get-LegacyClient 29200 $directory
    $owner.HasExited = $true
    Assert-ProbeError { Update-ClientState $client } 'exited after'
    Add-Content -LiteralPath $old -Value ($tag + $switch.Replace('build 3889', 'build 3258'))
    Assert-ProbeError { Update-ClientState $client } 'unexpected game build switch'
    Add-Content -LiteralPath $old -Value ($tag + $switch)
    $owner = $null
    Update-ClientState $client
    if (!$client.Switching -or $client.PlayerId) { throw 'Expected a pending restart' }
    $owner = New-TestClientProcess 11 ([datetime]::Now)
    $path = $owner.Path
    $owner.Path = 'C:\Other\FiveM_b3889_GTAProcess.exe'
    Assert-ProbeError { Update-ClientState $client } 'matching game process'
    $owner.Path = $path
    Update-ClientState $client
    if ($client.Process.Id -ne 10) { throw 'Reused the old log' }
    Set-Content -LiteralPath $new -Value @(
        ($tag + 'Received connectOK: ServerID 2, SlotID 128, HostID 65535')
        ($tag + '[FxServer-Rust] Local player spawned at Legion Square (server ID 2)')
    )
    Update-ClientState $client
    Update-ClientState $client
    if ($client.Process.Id -ne 11 -or $client.PlayerId -ne 2 -or $client.SlotId -ne 128) {
        throw 'Missed connection records written before listener discovery'
    }
    Add-Content -LiteralPath $new -Value ($tag + $switch)
    Assert-ProbeError { Update-ClientState $client } 'unexpected game build switch'
    Add-Content -LiteralPath $new -Value ($tag + 'Process crash captured')
    Assert-ProbeError { Update-ClientState $client } 'reported a crash'
    'FiveM build switch, process identity and early connection records passed.'
} finally {
    [IO.File]::Delete($old)
    [IO.File]::Delete($new)
    [IO.Directory]::Delete($directory)
}
