<#
.SYNOPSIS
  Packs the source code into dist\Staff-Board-Source-<version>.zip.

.DESCRIPTION
  Leaves out what is built (target, dist), any boards (*.db, data folders), keys (also the one the
  Android app is signed with) and local tool settings, so the zip is safe to hand over.
  Run from anywhere:
    powershell -ExecutionPolicy Bypass -File installer\make-source-zip.ps1
#>
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path.TrimEnd('\')

$match = Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $match) { throw 'Could not find the version in Cargo.toml' }
$version = $match.Matches[0].Groups[1].Value

$skipDirs = @('target', 'dist', 'data', '.git', 'node_modules', '.vs', '.idea', '.claude', 'signing', '.gradle', '.kotlin', '.build', 'xtool')
$skipFiles = @('*.db', '*.db-wal', '*.db-shm', '*.key', '*.p8', '*.jks', '*.keystore', '*.pem', '*.pfx', '*.pdb', '*.log', '*.jsonl', 'main-copy.json', 'office.json', 'ai.json', 'authority.json', 'local.properties', 'Thumbs.db')

$files = Get-ChildItem -LiteralPath $root -Recurse -File -Force | Where-Object {
    $relative = $_.FullName.Substring($root.Length + 1)
    $parts = $relative.Split('\')
    $dirs = $parts[0..($parts.Length - 2)]
    $name = $_.Name
    ($parts.Length -eq 1 -or -not ($dirs | Where-Object { $skipDirs -contains $_ })) -and
        -not ($skipFiles | Where-Object { $name -like $_ })
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$out = Join-Path $dist "Staff-Board-Source-$version.zip"
if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out }

$zip = [System.IO.Compression.ZipFile]::Open($out, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($f in $files) {
        $entry = "staff-board-source-$version/" + $f.FullName.Substring($root.Length + 1).Replace('\', '/')
        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $entry, [System.IO.Compression.CompressionLevel]::Optimal)
    }
} finally {
    $zip.Dispose()
}
'{0} files -> {1} ({2:N1} MB)' -f @($files).Count, $out, ((Get-Item -LiteralPath $out).Length / 1MB)
