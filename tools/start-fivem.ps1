[CmdletBinding()]
param(
    [string]$Config = (Join-Path $PSScriptRoot '../server.local-game.toml')
)

$ErrorActionPreference = 'Stop'
$configPath = (Resolve-Path -LiteralPath $Config).ProviderPath
$repository = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath

Push-Location -LiteralPath $repository
try {
    cargo run --release --locked -- $configPath
    if ($LASTEXITCODE -ne 0) {
        throw "FxServer-Rust exited with code $LASTEXITCODE."
    }
} finally {
    Pop-Location
}
