#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [string]$Previous,
    [ValidateRange(0,65535)][int]$Port = 0,
    [ValidateRange(1,3600)][int]$TimeoutSeconds = 600,
    [switch]$GameOnly
)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
[void][IO.Directory]::CreateDirectory($root)
$exe = Join-Path $root 'FXServer.exe'
$handler = [Net.Http.HttpClientHandler]::new()
$handler.UseProxy = $false
$handler.AllowAutoRedirect = $false
$client = [Net.Http.HttpClient]::new($handler)
$client.Timeout = [TimeSpan]::FromSeconds(1)
function Measure-Game([string]$Label, [string]$Binary) {
    $work = Join-Path $root "game-$Label"
    [void][IO.Directory]::CreateDirectory((Join-Path $work 'resources/probe'))
    $game = Join-Path $work 'game.exe'
    Copy-Item -LiteralPath $Binary -Destination $game
    Set-Content -LiteralPath (Join-Path $work 'resources/probe/fxmanifest.lua') -Value @(
        "fx_version 'cerulean'", "game 'gta5'", "server_only 'yes'"
    )
    Set-Content -LiteralPath (Join-Path $work 'server.toml') -Value @(
        'bind="127.0.0.1:0"', 'local_game=true', 'resources_dir="resources"', 'start_resources=["probe"]'
    )
    $start = [Diagnostics.ProcessStartInfo]::new($game, 'server.toml')
    $start.WorkingDirectory = $work
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardInput = $true
    $start.Environment['FXSERVER_STARTUP_PROFILE'] = '1'
    [void]$start.Environment.Remove('CFX_BENCH_LICENSE_KEY')
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($start)
    try {
        $profileLine = $null
        while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            $read = $process.StandardOutput.ReadLineAsync()
            $remaining = [Math]::Max(1.0, $TimeoutSeconds * 1000 - $watch.Elapsed.TotalMilliseconds)
            if (!$read.Wait([int]$remaining)) { break }
            $line = $read.Result
            if ($null -eq $line) { throw "$Label game exited before transport readiness" }
            if ($line -match 'Startup profile resources=1 .+') { $profileLine = $Matches[0] }
            if ($line -match 'UDP discovery listening on 127\.0\.0\.1:(\d+)') {
                $gamePort = [int]$Matches[1]
                if (!$profileLine) { throw "$Label missing single-resource startup profile" }
                $udp = [Net.Sockets.UdpClient]::new()
                try {
                    $udp.Connect([Net.IPAddress]::Loopback, $gamePort)
                    $udp.Client.ReceiveTimeout = 5000
                    $challenge = [guid]::NewGuid().ToString('N').Substring(0, 8)
                    [byte[]]$query = @(255,255,255,255) + [Text.Encoding]::ASCII.GetBytes("getinfo $challenge")
                    [void]$udp.Send($query, $query.Length)
                    $remote = [Net.IPEndPoint]::new([Net.IPAddress]::Any, 0)
                    $reply = $udp.Receive([ref]$remote)
                    $elapsed = $watch.Elapsed.TotalMilliseconds
                    if ($reply.Length -lt 4 -or [BitConverter]::ToUInt32($reply, 0) -ne [uint32]::MaxValue) {
                        throw "$Label invalid UDP reply header"
                    }
                    $text = [Text.Encoding]::ASCII.GetString($reply, 4, $reply.Length - 4)
                    if (!$text.StartsWith("infoResponse`n") -or !$text.Contains("\challenge\$challenge\")) {
                        throw "$Label invalid UDP getinfo reply"
                    }
                } finally {
                    $udp.Dispose()
                }
                "$Label $profileLine"
                "{0} isolated game launch to UDP getinfo reply {1:F2} ms" -f $Label,$elapsed
                return
            }
        }
        throw "$Label game timed out"
    } finally {
        if (!$process.HasExited) { $process.Kill($true) }
        $process.WaitForExit()
        $process.Dispose()
    }
}
function Write-SetupReport([string]$Label, [string]$LogPath) {
    $downloads = @{}
    foreach ($line in Get-Content -LiteralPath $LogPath) {
        if ($line -notmatch 'FXSERVER\s+/\s+\[(OK|FAIL|\.\.|>>)\] (.+)$') { continue }
        "$Label $line"
        $message = $Matches[2]
        if ($Matches[1] -eq '..' -and $message -match '^Download (.+)$') {
            $downloads[$Matches[1]] = @{ Bytes = $null; Retries = 0 }
        } elseif ($message -match '^(.+?)\s+(\d+) bytes' -and $downloads.ContainsKey($Matches[1])) {
            $downloads[$Matches[1]].Bytes = [long]$Matches[2]
        } elseif ($message -match '^(.+) retry (\d+)/' -and $downloads.ContainsKey($Matches[1])) {
            $downloads[$Matches[1]].Retries = [int]$Matches[2]
        }
    }
    foreach ($name in $downloads.Keys | Sort-Object) {
        $entry = $downloads[$name]
        "$Label download=$name final_offset_bytes=$($entry.Bytes ?? 'unknown') retries=$($entry.Retries)"
    }
}
function Assert-DashboardFiles([string]$Label) {
    foreach ($path in @(
        'node.exe', 'onesync-dictionary.bin', 'txRuntime/txAdmin.exe', 'txRuntime/FXServer.exe',
        'txRuntime/rust-resources/monitor/fxmanifest.lua', 'txRuntime/rust-resources/monitor/server.lua'
    )) {
        $file = [IO.FileInfo]::new((Join-Path $root $path))
        if (!$file.Exists -or $file.Length -eq 0) { throw "$Label incomplete dashboard file $path" }
    }
}
function Measure-Dashboard([string]$Label) {
    $out = Join-Path $root "$Label.log"
    $err = Join-Path $root "$Label.err"
    $runtime = Join-Path $root 'txRuntime'
    $hostPath = Join-Path $runtime 'txAdmin.exe'
    $profileMarker = Join-Path $root 'txData/setup-profile-probe.txt'
    $marker = [IO.Path]::GetFileName($root)
    if ($Label -eq 'upgrade') {
        $previousHost = (Get-FileHash -LiteralPath $hostPath).Hash
    }
    $checkPublication = $Label -eq 'fresh'
    $ok = $false
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -WindowStyle Hidden -FilePath $exe -ArgumentList '+set','txAdminPort',$Port -WorkingDirectory $root -RedirectStandardOutput $out -RedirectStandardError $err -PassThru
    try {
        while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            if ($process.HasExited) { throw "$Label exited before responding ($($process.ExitCode))" }
            if ($checkPublication -and [IO.Directory]::Exists($runtime)) {
                Assert-DashboardFiles $Label
                $checkPublication = $false
                "$Label observed a complete txRuntime before panel readiness"
            }
            try {
                $reply = $client.GetAsync("http://127.0.0.1:$Port/").GetAwaiter().GetResult()
                $ok = $reply.IsSuccessStatusCode
                $reply.Dispose()
                if ($ok) {
                    Write-Output ("{0} HTTP ready in {1:N2}s" -f $Label,$watch.Elapsed.TotalSeconds)
                    break
                }
            } catch [Net.Http.HttpRequestException], [OperationCanceledException] {}
            Start-Sleep -Milliseconds 100
        }
        if (!$ok) { throw "$Label timed out" }
    } finally {
        if (!$process.HasExited) { $process.Kill($true) }
        $process.WaitForExit()
        $process.Dispose()
        Write-SetupReport $Label $out
    }
    Assert-DashboardFiles $Label
    if ($Label -in 'previous-fresh','fresh') {
        [IO.File]::WriteAllText($profileMarker, $marker)
    } elseif ([IO.File]::ReadAllText($profileMarker) -ne $marker) {
        throw "$Label changed the txData marker"
    }
    if ($Label -eq 'upgrade' -and (Get-FileHash -LiteralPath $hostPath).Hash -ne $previousHost) {
        $backup = Join-Path $root 'txRuntime.38781/txAdmin.exe'
        if ((Get-FileHash -LiteralPath $backup).Hash -ne $previousHost) {
            throw "$Label lost the previous dashboard host"
        }
        "$Label preserved the previous dashboard host and txData marker"
    }
    Measure-Game $Label (Join-Path $root 'txRuntime/FXServer.exe')
}
try {
    if ($GameOnly) {
        if ($Previous) { Measure-Game 'previous' $Previous }
        Measure-Game 'current' $Executable
        return
    }
    if (!$Port) {
        $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
        try {
            $listener.Start()
            $Port = $listener.LocalEndpoint.Port
        } finally { $listener.Stop() }
    }
    if ([Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners().Port -contains $Port) { throw 'Choose an unused port' }
    [IO.File]::WriteAllText((Join-Path $root 'network-mode.txt'),"local")
    if ($Previous) {
        Copy-Item -LiteralPath $Previous -Destination $exe
        Measure-Dashboard 'previous-fresh'
        Measure-Dashboard 'previous-restart'
        Copy-Item -LiteralPath $Executable -Destination $exe -Force
        Measure-Dashboard 'upgrade'
        Remove-Item -LiteralPath $root -Recurse -Force
        [void][IO.Directory]::CreateDirectory($root)
        [IO.File]::WriteAllText((Join-Path $root 'network-mode.txt'),"local")
    }
    Copy-Item -LiteralPath $Executable -Destination $exe
    Measure-Dashboard 'fresh'
    Measure-Dashboard 'restart'
} finally {
    $client.Dispose()
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
