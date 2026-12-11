<#
  Builds an optimised release and puts the installer in .\dist:
    Sharee-Setup-<version>.exe  (contains sharee-engine.exe, sharee-cli.exe and the
    Flutter UI — sharee_ui.exe + DLLs + data — compressed)

    powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 [-SkipFlutter]

  Run the setup file on any Windows 10/11 PC: it installs for the current user,
  adds a Start menu shortcut, firewall rules and an entry in Settings > Apps
  (to uninstall). "Sharee-Setup-<version>.exe /S" installs silently.

  -SkipFlutter reuses the Flutter release build in
  flutter_app\build\windows\x64\runner\Release if it is already there.
#>
param(
    [switch]$SkipFlutter
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location $root
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

# The Flutter UI first: the installer build embeds its output folder.
$uiDir = Join-Path $root 'flutter_app\build\windows\x64\runner\Release\sharee_ui.exe'
if (-not $SkipFlutter -or -not (Test-Path $uiDir)) {
    & powershell -ExecutionPolicy Bypass -File (Join-Path $root 'flutter_app\tool\build.ps1') -Release
    if ($LASTEXITCODE -ne 0) { throw 'flutter build failed' }
}

cargo build --release -p sharee-daemon -p sharee-cli
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
# The installer embeds the binaries and the Flutter build just built.
$env:SHAREE_PAYLOAD_DIR = Join-Path $root 'target\release'
cargo build --release -p sharee-setup
if ($LASTEXITCODE -ne 0) { throw 'installer build failed' }

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'
Remove-Item (Join-Path $dist "Sharee-Setup-*.exe") -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$out = Join-Path $dist "Sharee-Setup-$version.exe"
Copy-Item target\release\sharee-setup.exe $out
Write-Host ("Created {0} ({1:N1} MB)" -f $out, ((Get-Item $out).Length / 1MB))
