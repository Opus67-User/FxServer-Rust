$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$runtime = Join-Path $root 'txRuntime'
$monitor = Join-Path $runtime 'txAdmin.exe'
$child = Join-Path $runtime 'FXServer.exe'
$binary = Join-Path $root 'fxserver-rust.exe'
$archiveHash = 'F135FD055D1FC1A430A5278378591A0499030C527FDF190BEEF688DA78B94624'
$url = 'https://runtime.fivem.net/artifacts/fivem/build_server_windows/master/38781-8cbec36a01aedf659430869cddaee6ac1c949d08/server.7z'

function Get-PortableDigest([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
    } finally {
        $sha.Dispose()
        $stream.Dispose()
    }
}

if (![IO.File]::Exists($monitor)) {
    if (Test-Path -LiteralPath $runtime) { throw 'Incomplete txRuntime directory. Rename it before retrying.' }
    $archive = [IO.Path]::GetTempFileName()
    $stage = Join-Path $root ([IO.Path]::GetRandomFileName())
    try {
        Write-Host 'Downloading the official Windows artifact for txAdmin 8.1.2...'
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $archive -TimeoutSec 300
        if ((Get-PortableDigest $archive) -ne $archiveHash) { throw 'Unexpected txAdmin archive digest.' }
        [void][IO.Directory]::CreateDirectory($stage)
        & "$env:SystemRoot\System32\tar.exe" -xf $archive -C $stage
        if ($LASTEXITCODE) { throw 'Could not extract the official artifact. Use a current Windows tar.exe with 7z support.' }
        [IO.File]::Move((Join-Path $stage 'FXServer.exe'), (Join-Path $stage 'txAdmin.exe'))
        [IO.Directory]::Move($stage, $runtime)
    } finally {
        Remove-Item -LiteralPath $archive
    }
}
if ((Get-PortableDigest $monitor) -ne '6FEF8C145DFC190DBD5E7EC1D6C87921D45763AFEC8830276B69F98EA2AB0172') {
    throw 'Unexpected txAdmin host executable. Rename txRuntime to reinstall.'
}
if (![IO.File]::Exists($child) -or (Get-PortableDigest $child) -ne (Get-PortableDigest $binary)) {
    [IO.File]::Copy($binary, $child, $true)
}
$env:TXHOST_DATA_PATH = Join-Path $root 'txData'
$env:TXHOST_INTERFACE = '127.0.0.1'
$env:TXHOST_TXA_PORT = '40120'
$profilePath = Join-Path $env:TXHOST_DATA_PATH 'default'
$config = Join-Path $profilePath 'config.json'
if (![IO.File]::Exists($config)) {
    [void][IO.Directory]::CreateDirectory($profilePath)
    $settings = @{
        version = 2
        server = @{ dataPath = $root; autoStart = $true; onesync = 'legacy' }
        general = @{ serverName = 'FxServer-Rust' }
        gameFeatures = @{ menuEnabled = $false }
    }
    [IO.File]::WriteAllText($config, ($settings | ConvertTo-Json -Depth 4))
}
Write-Host 'Open http://127.0.0.1:40120 and complete first-time admin setup.'
Set-Location -LiteralPath $runtime
& $monitor
exit $LASTEXITCODE
