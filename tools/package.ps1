<#
  Builds an optimised release and puts a ready-to-share zip in .\dist:
    Sharee-<version>-win64.zip  =  sharee.exe, sharee-cli.exe, install.ps1, README.md, TESTING.md

    powershell -ExecutionPolicy Bypass -File tools\package.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location $root
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path

cargo build --release -p sharee -p sharee-cli
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$stage = Join-Path $root "dist\Sharee-$version-win64"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item target\release\sharee.exe, target\release\sharee-cli.exe, installer\install.ps1, README.md, TESTING.md $stage
$zip = "$stage.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
Compress-Archive -Path "$stage\*" -DestinationPath $zip
Write-Host "Created $zip"
