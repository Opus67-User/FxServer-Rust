$ErrorActionPreference = 'Stop'
$system = [Environment]::GetFolderPath('System')
$destination = Join-Path $system 'wbem'
$executable = Join-Path $destination 'WMIC.exe'
if ([IO.File]::Exists($executable)) {
    exit 0
}

$stage = [IO.Path]::GetFullPath((Join-Path $system ('fxrust-wmic-' + [Guid]::NewGuid().ToString('N'))))
if (!$stage.StartsWith($system + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Invalid WMIC installation directory'
}

[void][IO.Directory]::CreateDirectory($stage)
try {
    $archive = Join-Path $stage 'wmic_dlc.zip'
    Copy-Item -LiteralPath $sourceArchive -Destination $archive
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expectedHash) {
        throw 'WMIC archive SHA-256 mismatch'
    }
    & (Join-Path $system 'tar.exe') -xf $archive -C $stage
    if ($LASTEXITCODE -ne 0) {
        throw 'WMIC archive extraction failed'
    }

    $source = Join-Path $stage 'wmic_dlc\src'
    Get-ChildItem -LiteralPath $source | Where-Object Name -ne 'WMIC.exe' | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $destination -Recurse -Force
    }
    foreach ($alias in 'cli.mof', 'cliegaliases.mof') {
        & (Join-Path $destination 'mofcomp.exe') (Join-Path $destination $alias)
        if ($LASTEXITCODE -ne 0) {
            throw "WMIC alias registration failed for $alias"
        }
    }

    [IO.File]::Move((Join-Path $source 'WMIC.exe'), $executable)
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}
