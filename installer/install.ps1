<#
  Installs Sharee for the current user.

    powershell -ExecutionPolicy Bypass -File install.ps1             # install / update
    powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall  # remove

  What it does
    * copies sharee.exe (and sharee-cli.exe) to %LOCALAPPDATA%\Programs\Sharee
    * adds a Start menu shortcut
    * allows Sharee through Windows Firewall for the local network (one admin prompt)
    * starts Sharee (which registers "Send with Sharee", start-up and notifications itself)
#>
param([switch]$Uninstall)

$ErrorActionPreference = 'Stop'
$dest = Join-Path $env:LOCALAPPDATA 'Programs\Sharee'
$exe = Join-Path $dest 'sharee.exe'
$cli = Join-Path $dest 'sharee-cli.exe'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Sharee.lnk'

function Invoke-Elevated([string[]]$commands) {
    $line = ($commands -join ' & ')
    try {
        Start-Process -FilePath cmd.exe -ArgumentList "/c $line" -Verb RunAs -WindowStyle Hidden -Wait
        return $true
    } catch {
        Write-Warning "Administrator permission was declined: $($_.Exception.Message)"
        return $false
    }
}

function Stop-Sharee {
    Get-Process -Name sharee -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
}

if ($Uninstall) {
    Stop-Sharee
    Invoke-Elevated @(
        "netsh advfirewall firewall delete rule name=all program=`"$exe`"",
        "netsh advfirewall firewall delete rule name=all program=`"$cli`""
    ) | Out-Null
    Remove-Item $shortcut -ErrorAction SilentlyContinue
    foreach ($k in @('HKCU:\Software\Classes\*\shell\Sharee', 'HKCU:\Software\Classes\Directory\shell\Sharee', 'HKCU:\Software\Classes\AppUserModelId\Sharee.Desktop')) {
        Remove-Item -Path $k -Recurse -ErrorAction SilentlyContinue
    }
    Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Sharee' -ErrorAction SilentlyContinue
    Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "Sharee was removed. Your settings and history are kept in $env:APPDATA\Sharee (delete that folder to remove them too)."
    return
}

# Find the binaries next to this script (zip package) or in the cargo target folder.
$candidates = @($PSScriptRoot, (Join-Path $PSScriptRoot '..\target\release'))
$src = $candidates | Where-Object { Test-Path (Join-Path $_ 'sharee.exe') } | Select-Object -First 1
if (-not $src) { throw "sharee.exe not found. Build it first:  cargo build --release" }

Stop-Sharee
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item (Join-Path $src 'sharee.exe') $exe -Force
if (Test-Path (Join-Path $src 'sharee-cli.exe')) { Copy-Item (Join-Path $src 'sharee-cli.exe') $cli -Force }

$ws = New-Object -ComObject WScript.Shell
$lnk = $ws.CreateShortcut($shortcut)
$lnk.TargetPath = $exe
$lnk.WorkingDirectory = $dest
$lnk.Description = 'Sharee - nearby file sharing'
$lnk.Save()

Write-Host 'Allowing Sharee through Windows Firewall (local network only)...'
# The command-line tool (used for speed tests between PCs) gets the same rules.
$rules = @()
foreach ($p in @(@($exe, 'Sharee'), @($cli, 'Sharee CLI'))) {
    $rules += "netsh advfirewall firewall delete rule name=all program=`"$($p[0])`""
    $rules += "netsh advfirewall firewall add rule name=`"$($p[1]) (TCP-In)`" dir=in action=allow program=`"$($p[0])`" protocol=TCP remoteip=LocalSubnet profile=any"
    $rules += "netsh advfirewall firewall add rule name=`"$($p[1]) (UDP-In)`" dir=in action=allow program=`"$($p[0])`" protocol=UDP remoteip=LocalSubnet profile=any"
}
$ok = Invoke-Elevated $rules
if (-not $ok) { Write-Warning 'Firewall not configured. Use Settings > Security > Firewall > Fix inside Sharee later.' }

Start-Process -FilePath $exe
Write-Host "Sharee is installed in $dest and running (look for it in the system tray)."
