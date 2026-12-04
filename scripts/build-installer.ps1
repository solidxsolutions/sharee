<#
  Builds an optimised release and puts ONE file in .\dist:
    Sharee-Setup-<version>.exe  (contains sharee.exe and sharee-cli.exe, compressed)

    powershell -ExecutionPolicy Bypass -File scriptsuild-installer.ps1

  Run the setup file on any Windows 10/11 PC: it installs for the current user,
  adds a Start menu shortcut, firewall rules and an entry in Settings > Apps
  (to uninstall). "Sharee-Setup-<version>.exe /S" installs silently.
#>
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location $root
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path

cargo build --release -p sharee -p sharee-cli
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
# The installer embeds the binaries just built.
$env:SHAREE_PAYLOAD_DIR = Join-Path $root 'target\release'
cargo build --release -p sharee-setup
if ($LASTEXITCODE -ne 0) { throw 'installer build failed' }

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'
Remove-Item $dist -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$out = Join-Path $dist "Sharee-Setup-$version.exe"
Copy-Item target\release\sharee-setup.exe $out
Write-Host ("Created {0} ({1:N1} MB)" -f $out, ((Get-Item $out).Length / 1MB))
