# Builds the Flutter Windows app without needing Windows Developer Mode.
#
# 1. `flutter pub get` (writes .flutter-plugins-dependencies when there are plugins)
# 2. creates directory junctions for native plugins (see fix-plugin-links.ps1)
# 3. `flutter build windows`
#
# Usage (from the repo root): powershell -ExecutionPolicy Bypass -File scripts\build-ui.ps1 [-Release]
param(
    [switch]$Release,
    [switch]$SkipPubGet
)

$ErrorActionPreference = 'Stop'
$root = Join-Path (Split-Path -Parent $PSScriptRoot) 'apps\flutter'
$flutter = Join-Path $env:LOCALAPPDATA 'flutter\bin\flutter.bat'
if (-not (Test-Path $flutter)) {
    throw "Flutter SDK not found at $flutter"
}
$env:PATH = "$(Join-Path $env:LOCALAPPDATA 'flutter\bin');$env:PATH"

Set-Location $root

if (-not $SkipPubGet) {
    Write-Host "==> flutter pub get"
    # A missing-symlink failure here is expected on non-admin machines; deps are
    # still resolved. We verify the manifest below.
    & $flutter pub get 2>&1 | Out-Host
    # Flutter 3.50 writes package_config.json to the app root; older versions
    # keep it in .dart_tool.
    if (-not (Test-Path (Join-Path $root 'package_config.json')) -and
        -not (Test-Path (Join-Path $root '.dart_tool\package_config.json'))) {
        throw "pub get failed"
    }
}

if (Test-Path (Join-Path $root '.flutter-plugins-dependencies')) {
    Write-Host "==> plugin junctions"
    & powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'fix-plugin-links.ps1')
    if ($LASTEXITCODE -ne 0) { throw "fix-plugin-links.ps1 failed" }
}

$mode = if ($Release) { '--release' } else { '--debug' }
Write-Host "==> flutter build windows $mode --no-pub"
& $flutter build windows $mode --no-pub 2>&1 | Out-Host
if ($LASTEXITCODE -ne 0) { throw "flutter build failed" }

$exe = if ($Release) {
    Join-Path $root 'build\windows\x64\runner\Release\sharee_ui.exe'
} else {
    Join-Path $root 'build\windows\x64\runner\Debug\sharee_ui.exe'
}
Write-Host "==> built: $exe ($((Get-Item $exe).Length) bytes)"
