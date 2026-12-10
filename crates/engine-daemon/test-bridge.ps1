# Sharee engine daemon - bridge smoke test
#
# Connects to the daemon described by %APPDATA%\Sharee\bridge.json, authenticates with
# the bridge token, prints a state summary, changes a benign setting (theme) and checks
# that an updated state snapshot arrives, then restores the setting and (if this script
# started the daemon) stops it cleanly and verifies bridge.json is removed.
#
# Usage (from the repository root):
#   powershell -ExecutionPolicy Bypass -File crates\engine-daemon\test-bridge.ps1
#   powershell ... -File crates\engine-daemon\test-bridge.ps1 -Exe target\debug\sharee-engine.exe
#
# ASCII only, no admin rights needed.

param(
    [string]$Exe = "",
    [int]$TimeoutMs = 15000
)

$ErrorActionPreference = "Stop"

function Fail([string]$message) {
    Write-Host "FAIL: $message" -ForegroundColor Red
    if ($script:Client) { try { $script:Client.Close() } catch {} }
    exit 1
}

function Write-Pass([string]$message) {
    Write-Host "PASS: $message" -ForegroundColor Green
}

# ---------------------------------------------------------------- locate the daemon

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
if ([string]::IsNullOrEmpty($Exe)) {
    $Exe = Join-Path $repoRoot "target\debug\sharee-engine.exe"
}
if (-not (Test-Path -LiteralPath $Exe)) {
    Fail "daemon binary not found: $Exe (run: cargo build -p sharee-daemon)"
}
$Exe = (Resolve-Path $Exe).Path

$bridgeFile = Join-Path $env:APPDATA "Sharee\bridge.json"
$startedDaemon = $false
$daemonProcess = $null

# Reuse a running daemon if there is one; otherwise start one ourselves.
$reuse = $false
if (Test-Path -LiteralPath $bridgeFile) {
    try {
        $existing = Get-Content -LiteralPath $bridgeFile -Raw | ConvertFrom-Json
        if ($existing.pid -and (Get-Process -Id $existing.pid -ErrorAction SilentlyContinue)) {
            $reuse = $true
        }
    } catch {}
}

if (-not $reuse) {
    # Drop a stale bridge.json (left by a killed daemon) so we can clearly tell when the
    # new daemon has written its own file.
    if (Test-Path -LiteralPath $bridgeFile) {
        Remove-Item -LiteralPath $bridgeFile -Force -ErrorAction SilentlyContinue
    }
    Write-Host "Starting daemon: $Exe"
    # --no-shell-integration keeps a test run from rewriting the developer's HKCU
    # autostart/Explorer-menu entries; the daemon applies those normally otherwise.
    # SHAREE_DAEMON_DIALOG_MODE=cancel makes the native pickers report "cancelled"
    # immediately so this script can test the dialog cancellation paths unattended.
    $env:SHAREE_DAEMON_DIALOG_MODE = "cancel"
    try {
        $daemonProcess = Start-Process -FilePath $Exe -ArgumentList "--no-shell-integration" -PassThru -WindowStyle Hidden
    } finally {
        Remove-Item Env:SHAREE_DAEMON_DIALOG_MODE -ErrorAction SilentlyContinue
    }
    $startedDaemon = $true
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    while ($true) {
        if ($daemonProcess.HasExited) {
            Fail "daemon exited immediately (exit code $($daemonProcess.ExitCode))"
        }
        if (Test-Path -LiteralPath $bridgeFile) {
            try {
                $candidate = Get-Content -LiteralPath $bridgeFile -Raw | ConvertFrom-Json
                if ($candidate.port -and [int]$candidate.pid -eq $daemonProcess.Id) { break }
            } catch {}
        }
        if ([DateTime]::UtcNow -gt $deadline) { Fail "timed out waiting for the daemon to write $bridgeFile" }
        Start-Sleep -Milliseconds 100
    }
}

$info = Get-Content -LiteralPath $bridgeFile -Raw | ConvertFrom-Json
if (-not $info.port -or -not $info.token) { Fail "bridge.json is missing port/token: $(Get-Content -LiteralPath $bridgeFile -Raw)" }
Write-Host "bridge.json: pid=$($info.pid) port=$($info.port) version=$($info.version) tokenLen=$($info.token.Length)"
if ($info.token.Length -ne 32) { Fail "token is not 32 hex chars: '$($info.token)'" }

# ---------------------------------------------------------------- connect + read lines

$script:Client = New-Object System.Net.Sockets.TcpClient
$script:Client.ReceiveTimeout = $TimeoutMs
$script:Client.Connect("127.0.0.1", [int]$info.port)
$stream = $script:Client.GetStream()
$writer = New-Object System.IO.StreamWriter($stream, (New-Object System.Text.UTF8Encoding($false)))
$writer.NewLine = "`n"
$writer.AutoFlush = $true
$reader = New-Object System.IO.StreamReader($stream, (New-Object System.Text.UTF8Encoding($false)))
$script:Messages = New-Object System.Collections.ArrayList

function Send-Json($object) {
    $writer.WriteLine(($object | ConvertTo-Json -Compress -Depth 20))
}

function Read-Json {
    try { $line = $reader.ReadLine() } catch { Fail "read timed out waiting for a bridge line" }
    if ($null -eq $line) { Fail "daemon closed the bridge connection" }
    return ($line | ConvertFrom-Json)
}

# Reads events until the response with the wanted id arrives. Returns the response and
# keeps every state/toast event seen on the way in $script:Messages.
function Wait-ForResponse([int]$id) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    while ($true) {
        if ([DateTime]::UtcNow -gt $deadline) { Fail "timed out waiting for response id=$id" }
        $msg = Read-Json
        if ($null -ne $msg.event) {
            [void]$script:Messages.Add($msg)
            continue
        }
        if ($null -eq $msg.id) { continue }
        if ([int]$msg.id -eq $id) { return $msg }
        [void]$script:Messages.Add($msg)
    }
}

function Find-State([scriptblock]$predicate) {
    foreach ($m in $script:Messages) {
        if ($m.event -eq "state" -and (& $predicate $m.data)) { return $m.data }
    }
    return $null
}

# Wait for a state event matching the predicate.
function Wait-ForState([scriptblock]$predicate) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    $state = Find-State $predicate
    while ($null -eq $state -and [DateTime]::UtcNow -le $deadline) {
        $msg = Read-Json
        if ($null -ne $msg.event) {
            [void]$script:Messages.Add($msg)
            if ($msg.event -eq "state" -and (& $predicate $msg.data)) { return $msg.data }
        } else {
            [void]$script:Messages.Add($msg)
        }
    }
    return $state
}

# ---------------------------------------------------------------- auth + snapshot

Send-Json @{ id = 0; cmd = "auth"; token = $info.token }
$auth = Read-Json
if ($null -eq $auth.id -or [int]$auth.id -ne 0) { Fail "first response is not the auth reply: $($auth | ConvertTo-Json -Compress -Depth 10)" }
if (-not $auth.ok) { Fail "auth failed: $($auth.error)" }
if ($auth.data.version -ne $info.version) { Fail "auth version mismatch: $($auth.data.version) vs $($info.version)" }
$state = $auth.data.state
if ($null -eq $state) { Fail "auth reply has no state snapshot" }
Write-Pass "auth accepted (token + version $($auth.data.version))"

# Validate the snapshot schema bits the Flutter UI relies on.
foreach ($key in @("device", "peers", "scanning", "radio_status", "banner", "banner_fix",
                   "active_count", "transfers", "history", "trusted", "settings",
                   "incoming", "text", "invite")) {
    if ($null -eq $state.PSObject.Properties[$key]) { Fail "snapshot is missing key '$key'" }
}
foreach ($key in @("name", "id", "fingerprint", "port", "version")) {
    if ($null -eq $state.device.PSObject.Properties[$key]) { Fail "snapshot.device is missing '$key'" }
}
foreach ($key in @("device_name", "receive_mode", "receive_detail", "save_dir", "theme",
                   "notifications", "firewall_status", "firewall_ok", "log_level")) {
    if ($null -eq $state.settings.PSObject.Properties[$key]) { Fail "snapshot.settings is missing '$key'" }
}

Write-Host ""
Write-Host "State snapshot:"
Write-Host ("  device        : {0} (id {1}, port {2}, v{3})" -f $state.device.name, $state.device.id, $state.device.port, $state.device.version)
Write-Host ("  fingerprint   : {0}" -f $state.device.fingerprint)
Write-Host ("  peers         : {0}  (trusted {1}, transferring {2})" -f @($state.peers).Count, @($state.trusted).Count, $state.active_count)
Write-Host ("  transfers     : {0}" -f @($state.transfers).Count)
Write-Host ("  history       : {0}" -f @($state.history).Count)
Write-Host ("  radio_status  : {0}" -f $state.radio_status)
Write-Host ("  firewall      : {0} (ok={1})" -f $state.settings.firewall_status, $state.settings.firewall_ok)
Write-Host ("  settings      : theme={0} receive_mode={1} save_dir={2}" -f $state.settings.theme, $state.settings.receive_mode, $state.settings.save_dir)
Write-Host ("  incoming      : {0}" -f $(if ($null -eq $state.incoming) { "none" } else { $state.incoming.peer }))
Write-Pass "full state snapshot received over the bridge"

# ---------------------------------------------------------------- settings.set round-trip

$oldTheme = [int]$state.settings.theme
$newTheme = if ($oldTheme -eq 2) { 1 } else { 2 }
Write-Host ""
Write-Host "settings.set theme: $oldTheme -> $newTheme"

Send-Json @{ id = 1; cmd = "settings.set"; args = @{ key = "theme"; value = $newTheme } }
$setReply = Wait-ForResponse 1
if (-not $setReply.ok) { Fail "settings.set failed: $($setReply.error)" }
if ([int]$setReply.data.settings.theme -ne $newTheme) {
    Fail "settings.set reply theme is $($setReply.data.settings.theme), expected $newTheme"
}
Write-Pass "settings.set reply echoes the new theme"

$updated = Wait-ForState { param($s) [int]$s.settings.theme -eq $newTheme }
if ($null -eq $updated) { Fail "no state event with theme=$newTheme after settings.set" }
Write-Pass "updated state snapshot pushed (theme=$newTheme)"

# Also check state.snapshot returns the same value.
Send-Json @{ id = 2; cmd = "state.snapshot" }
$snapReply = Wait-ForResponse 2
if (-not $snapReply.ok) { Fail "state.snapshot failed: $($snapReply.error)" }
if ([int]$snapReply.data.settings.theme -ne $newTheme) { Fail "state.snapshot did not reflect the new theme" }
Write-Pass "state.snapshot returns the current state"

# Unknown commands must be rejected, not ignored or fatal.
Send-Json @{ id = 3; cmd = "no.such_command" }
$unknown = Wait-ForResponse 3
if ($unknown.ok -or [string]::IsNullOrEmpty($unknown.error)) { Fail "unknown command was not rejected: $($unknown | ConvertTo-Json -Compress)" }
Write-Pass "unknown command rejected with ok=false"

# Native-dialog commands: only testable unattended when this script started the daemon
# with SHAREE_DAEMON_DIALOG_MODE=cancel (a running daemon was started by someone else).
if ($startedDaemon) {
    Send-Json @{ id = 10; cmd = "dialog.pick_files"; args = @{ folders = $false; multiple = $true } }
    $pickFiles = Wait-ForResponse 10
    if (-not $pickFiles.ok) { Fail "dialog.pick_files failed: $($pickFiles.error)" }
    if (@($pickFiles.data.paths).Count -ne 0) { Fail "cancelled dialog.pick_files must return an empty paths list" }
    Write-Pass "dialog.pick_files cancelled path returns { paths: [] }"

    Send-Json @{ id = 11; cmd = "dialog.pick_folder" }
    $pickFolder = Wait-ForResponse 11
    if (-not $pickFolder.ok) { Fail "dialog.pick_folder failed: $($pickFolder.error)" }
    if ($null -ne $pickFolder.data.path) { Fail "cancelled dialog.pick_folder must return path=null" }
    Write-Pass "dialog.pick_folder cancelled path returns { path: null }"

    Send-Json @{ id = 12; cmd = "settings.choose_save_dir" }
    $choose = Wait-ForResponse 12
    if (-not $choose.ok) { Fail "settings.choose_save_dir failed: $($choose.error)" }
    if ($null -ne $choose.data.path) { Fail "cancelled settings.choose_save_dir must return path=null" }
    Write-Pass "settings.choose_save_dir cancelled path returns { path: null }"
} else {
    Write-Host "Skipping native-dialog command checks (daemon was started outside this script)."
}

# Restore the original theme.
Send-Json @{ id = 4; cmd = "settings.set"; args = @{ key = "theme"; value = $oldTheme } }
$restore = Wait-ForResponse 4
if (-not $restore.ok -or [int]$restore.data.settings.theme -ne $oldTheme) { Fail "could not restore theme $oldTheme" }
$restored = Wait-ForState { param($s) [int]$s.settings.theme -eq $oldTheme }
if ($null -eq $restored) { Fail "restored theme snapshot did not arrive" }
Write-Pass "theme restored to $oldTheme"

# ---------------------------------------------------------------- clean stop

if ($startedDaemon) {
    Send-Json @{ id = 5; cmd = "daemon.quit" }
    $quit = Wait-ForResponse 5
    if (-not $quit.ok) { Fail "daemon.quit failed: $($quit.error)" }
    try { $reader.Dispose() } catch {}
    try { $writer.Dispose() } catch {}
    try { $script:Client.Close() } catch {}

    if (-not $daemonProcess.WaitForExit($TimeoutMs)) {
        try { $daemonProcess.Kill() } catch {}
        Fail "daemon did not exit after daemon.quit"
    }
    if ($daemonProcess.ExitCode -ne 0) { Fail "daemon exited with code $($daemonProcess.ExitCode)" }
    $deadline = [DateTime]::UtcNow.AddMilliseconds(5000)
    while ((Test-Path -LiteralPath $bridgeFile) -and [DateTime]::UtcNow -le $deadline) { Start-Sleep -Milliseconds 100 }
    if (Test-Path -LiteralPath $bridgeFile) { Fail "bridge.json was not removed on clean exit" }
    Write-Pass "daemon stopped cleanly and removed bridge.json"
} else {
    try { $reader.Dispose() } catch {}
    try { $writer.Dispose() } catch {}
    try { $script:Client.Close() } catch {}
    Write-Host "Daemon was already running; left it running and just disconnected the test client."
    Write-Pass "client disconnected from the running daemon"
}

Write-Host ""
Write-Host "ALL BRIDGE TESTS PASSED" -ForegroundColor Green
exit 0
