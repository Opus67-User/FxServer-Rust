#Requires -Version 7.2
using namespace System.Reflection
using namespace System.Reflection.Metadata
using namespace System.Reflection.PortableExecutable

param(
    [Parameter(Mandatory)][string]$Resource,
    [Parameter(Mandatory)][string]$Script,
    [Parameter(Mandatory)][ValidateSet('classic', 'v2')][string]$Runtime
)

$ErrorActionPreference = 'Stop'
$root = Get-Item -LiteralPath $Resource
if (!$root.PSIsContainer -or $root.PSProvider.Name -ne 'FileSystem') {
    throw 'Expected a resource directory'
}
$parts = $Script -split '[/\x5c]'
if (!$parts[-1].EndsWith('.net.dll', [StringComparison]::Ordinal) -or $parts[-1].Length -le 8) {
    throw 'Expected a named .net.dll script'
}
$path = $root.FullName
foreach ($part in $parts) {
    if (!$part -or $part -match '[:\x00]' -or $part.EndsWith('.') -or $part.EndsWith(' ')) {
        throw 'Invalid resource path component'
    }
    $path = [IO.Path]::Combine($path, $part)
    if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Links in script paths are unsupported'
    }
}

$stream = [IO.File]::OpenRead($path)
try {
    if ($stream.Length -gt 32MB) { throw 'Script exceeds the 32 MiB inspection limit' }
    $image = [PEReader]::new($stream, [PEStreamOptions]::LeaveOpen)
    try {
        if (!$image.HasMetadata -or !($image.PEHeaders.CorHeader.Flags -band [CorFlags]::ILOnly)) {
            throw 'Expected managed IL'
        }
        $metadata = [PEReaderExtensions]::GetMetadataReader($image)
        if (!$metadata.IsAssembly) { throw 'Expected an assembly' }
        $entries = foreach ($handle in $metadata.TypeDefinitions) {
            $type = $metadata.GetTypeDefinition($handle)
            if ($type.BaseType.Kind -ne [HandleKind]::TypeReference -or
                ($type.Attributes -band [TypeAttributes]::Abstract) -or
                $type.GetGenericParameters().Count -ne 0) { continue }

            $base = $metadata.GetTypeReference([TypeReferenceHandle]$type.BaseType)
            if ($metadata.GetString($base.Namespace) -cne 'CitizenFX.Core' -or
                $metadata.GetString($base.Name) -cne 'BaseScript' -or
                $base.ResolutionScope.Kind -ne [HandleKind]::AssemblyReference) { continue }

            $reference = $metadata.GetAssemblyReference([AssemblyReferenceHandle]$base.ResolutionScope)
            $identity = "$($metadata.GetString($reference.Name)) $($reference.Version)"
            $expected = if ($Runtime -eq 'classic') {
                'CitizenFX.Core.Server 0.0.0.0', 'CitizenFX.Core 0.0.0.0'
            } else {
                'CitizenFX.Core 2.0.0.0'
            }
            if ($identity -cnotin $expected) { throw "Unexpected $Runtime BaseScript reference $identity" }
            $name = $metadata.GetString($type.Name)
            $namespace = $metadata.GetString($type.Namespace)
            if ($namespace) { $name = "$namespace.$name" }
            "$Runtime $name ($identity)"
        }
        if (!$entries) { throw 'No direct concrete BaseScript subclass found' }
        $entries
    } catch [BadImageFormatException] {
        throw "Invalid managed image for $Script"
    } finally {
        $image.Dispose()
    }
} finally {
    $stream.Dispose()
}
