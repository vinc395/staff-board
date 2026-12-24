<#
.SYNOPSIS
  Builds everything that is handed over, into dist\

.DESCRIPTION
  1. cargo build --release          -> staff-board.exe (the window) and staff-board-cli.exe
  2. tools\build-android.js         -> dist\Staff Board.apk (phones and tablets)
  3. installer\make-notices.js      -> docs\THIRD-PARTY.txt (the open-source parts, with licences)
  4. docs\guide\make-pdf.js         -> docs\Staff-Board-User-Guide.pdf
  5. Inno Setup (ISCC.exe)          -> dist\Staff-Board-Setup-<version>.exe
  6. installer\make-source-zip.ps1  -> dist\Staff-Board-Source-<version>.zip
  The version comes from [workspace.package] in Cargo.toml. The iPhone app is built on Linux, WSL or
  a Mac: mobile\ios\README.md.

  Needs: Rust 1.90 or newer with the Visual C++ build tools, Node.js 22 or newer, Edge, the Android
  SDK with a JDK 17 or newer, and Inno Setup 6. Run from anywhere:
    powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1

.PARAMETER SkipAndroid
  Use the APK that is in dist already.
.PARAMETER SkipPdf
  Use the user guide that is there already.
#>
param([switch]$SkipAndroid, [switch]$SkipPdf)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$match = Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $match) { throw 'Could not find the version in Cargo.toml' }
$version = $match.Matches[0].Groups[1].Value
Write-Host "Building Staff Board $version" -ForegroundColor Cyan

# Cargo builds into .\target unless CARGO_TARGET_DIR is set. If linking fails with LNK1104, the path
# is too long: set CARGO_TARGET_DIR to a short folder (for example C:\staff-board-target) and try again.
if ($env:CARGO_TARGET_DIR) { $target = $env:CARGO_TARGET_DIR } else { $target = Join-Path $root 'target' }

# With Microsoft's C runtime inside the programs, so they also start on a Windows that doesn't have
# it. And without the folders of whoever builds it: the texts of errors name the source files, and
# with them the Windows account they were under.
if ($env:CARGO_HOME) { $cargoHome = $env:CARGO_HOME } else { $cargoHome = Join-Path $env:USERPROFILE '.cargo' }
$flags = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=staff-board")
$before = $env:CARGO_ENCODED_RUSTFLAGS
try {
    # The flags as Cargo wants them when a folder's name may have a space in it.
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [string][char]0x1f
    cargo build --release --locked -p staff-board --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $before
}
$exe = Join-Path $target 'x86_64-pc-windows-msvc\release\staff-board.exe'
$cli = Join-Path $target 'x86_64-pc-windows-msvc\release\staff-board-cli.exe'
foreach ($built in $exe, $cli) { if (-not (Test-Path -LiteralPath $built)) { throw "The program was not found at $built" } }

$apk = Join-Path $root 'dist\Staff Board.apk'
if (-not $SkipAndroid) {
    node (Join-Path $root 'tools\build-android.js')
    if ($LASTEXITCODE -ne 0) { throw 'Building the Android app failed' }
}

node (Join-Path $root 'installer\make-notices.js')
if ($LASTEXITCODE -ne 0) { throw 'Making the list of other people''s parts failed' }

$guide = Join-Path $root 'docs\Staff-Board-User-Guide.pdf'
if (-not $SkipPdf) {
    node (Join-Path $root 'docs\guide\make-pdf.js')
    if ($LASTEXITCODE -ne 0) { throw 'Making the user guide failed' }
}
foreach ($made in $apk, $guide) { if (-not (Test-Path -LiteralPath $made)) { throw "Missing $made" } }

$iscc = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 was not found. Install it with:  winget install JRSoftware.InnoSetup' }

& $iscc /Q "/DAppVersion=$version" "/DSourceExe=$exe" "/DSourceCli=$cli" "/DGuidePdf=$guide" "/DApk=$apk" "/DNotices=$(Join-Path $root 'docs\THIRD-PARTY.txt')" (Join-Path $root 'installer\staff-board.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }

# What is handed over beside the installer.
$handOut = @(
    @($guide, "dist\Staff-Board-User-Guide-$version.pdf"),
    @((Join-Path $root 'installer\README.txt'), 'dist\README.txt'),
    @((Join-Path $root 'LICENSE.txt'), 'dist\LICENSE.txt')
)
foreach ($copy in $handOut) {
    try { Copy-Item -LiteralPath $copy[0] -Destination (Join-Path $root $copy[1]) -Force -ErrorAction Stop }
    catch { Write-Warning "Couldn't update $($copy[1]) (is it open?). Close it and run this script again with -SkipPdf." }
}
& (Join-Path $PSScriptRoot 'make-source-zip.ps1')

Write-Host 'Done:' -ForegroundColor Green
Get-ChildItem -LiteralPath (Join-Path $root 'dist') -File | ForEach-Object { '  dist\{0}  ({1:N1} MB)' -f $_.Name, ($_.Length / 1MB) }
