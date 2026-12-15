[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [string]$Previous,
    [int]$Port = 40183,
    [int]$TimeoutSeconds = 600
)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
[void][IO.Directory]::CreateDirectory($root)
$exe = Join-Path $root 'FXServer.exe'
$client = [Net.Http.HttpClient]::new()
$client.Timeout = [TimeSpan]::FromSeconds(1)
function Measure-Dashboard([string]$Label) {
    $out = Join-Path $root "$Label.log"
    $err = Join-Path $root "$Label.err"
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $exe -ArgumentList '+set','txAdminPort',$Port -WorkingDirectory $root -RedirectStandardOutput $out -RedirectStandardError $err -PassThru
    try {
        while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            if ($process.HasExited) { throw "$Label exited before responding ($($process.ExitCode))" }
            try {
                $reply = $client.GetAsync("http://127.0.0.1:$Port/").GetAwaiter().GetResult()
                $ok = $reply.IsSuccessStatusCode
                $reply.Dispose()
                if ($ok) {
                    Write-Output ("{0} HTTP ready in {1:N2}s" -f $Label,$watch.Elapsed.TotalSeconds)
                    return
                }
            } catch [Net.Http.HttpRequestException], [OperationCanceledException] {}
            Start-Sleep -Milliseconds 100
        }
        throw "$Label timed out"
    } finally {
        if (!$process.HasExited) { $process.Kill($true) }
        $process.WaitForExit()
        Get-Content -LiteralPath $out | Where-Object { $_ -match 'FXSERVER\s+/\s+\[(OK|FAIL|\.\.|>>)\]' }
        $process.Dispose()
    }
}
try {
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
