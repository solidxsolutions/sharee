param(
    [switch]$StartDaemon,
    [switch]$KeepDaemon,
    [string]$Tag = "flutter",
    [int]$WaitSeconds = 9,
    [switch]$NoCapture,
    [int]$Page = -1
)

# Runs the Flutter Sharee UI, optionally with the Rust engine daemon, and captures
# a DPI-correct screenshot of the main window into target/.
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class RunCap {
  public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
  public struct RECT { public int Left, Top, Right, Bottom; }
  public static IntPtr FindTitle(uint pid, string expected) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint wp; GetWindowThreadProcessId(h, out wp);
      if (wp == pid) {
        var sb = new StringBuilder(256); GetWindowText(h, sb, 256);
        RECT r; GetWindowRect(h, out r);
        if (sb.ToString() == expected && (r.Right - r.Left) > 500) { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
[RunCap]::SetProcessDpiAwarenessContext([IntPtr]::new(-4)) | Out-Null

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$exe = Join-Path $root 'apps\flutter\build\windows\x64\runner\Debug\sharee_ui.exe'
$daemon = Join-Path $root 'target\debug\sharee-engine.exe'

# Stop previous UI / daemon (keep daemon if requested).
Get-Process sharee_ui -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill(); $_.WaitForExit(4000) | Out-Null }
if (-not $KeepDaemon) {
    Get-Process sharee-engine -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill(); $_.WaitForExit(4000) | Out-Null }
}
# The Slint app would fight the daemon for the engine port.
Get-Process sharee -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill(); $_.WaitForExit(4000) | Out-Null }
Start-Sleep -Milliseconds 700

if ($StartDaemon -and (Test-Path $daemon)) {
    Start-Process -FilePath $daemon -WorkingDirectory $root
    Start-Sleep -Seconds 2
    $bp = Join-Path $env:APPDATA 'Sharee\bridge.json'
    for ($i = 0; $i -lt 30; $i++) {
        if (Test-Path $bp) { break }
        Start-Sleep -Milliseconds 300
    }
    if (Test-Path $bp) { Write-Output "daemon bridge: $(Get-Content $bp -Raw)" } else { Write-Output "daemon did not write bridge.json" }
}

if ($Page -ge 0) { $env:SHAREE_START_PAGE = "$Page" } else { Remove-Item Env:SHAREE_START_PAGE -ErrorAction SilentlyContinue }
Start-Process -FilePath $exe -WorkingDirectory $root
$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 100; $i++) {
    Start-Sleep -Milliseconds 400
    foreach ($p in (Get-Process sharee_ui -ErrorAction SilentlyContinue)) {
        foreach ($title in @('Sharee', 'sharee_ui')) {
            $hwnd = [RunCap]::FindTitle([uint32]$p.Id, $title)
            if ($hwnd -ne [IntPtr]::Zero) { break }
        }
        if ($hwnd -ne [IntPtr]::Zero) { break }
    }
    if ($hwnd -ne [IntPtr]::Zero) { break }
}
if ($hwnd -eq [IntPtr]::Zero) { Write-Output 'no Flutter window found'; exit 1 }
Write-Output "window: $hwnd"
Start-Sleep -Seconds $WaitSeconds

if (-not $NoCapture) {
    if ([RunCap]::IsIconic($hwnd)) { [RunCap]::ShowWindow($hwnd, 9) | Out-Null; Start-Sleep -Milliseconds 800 }
    # Fit the window comfortably on the 1920x1080 screen; Flutter re-lays out.
    [RunCap]::SetWindowPos($hwnd, [IntPtr]::new(-1), 10, 10, 1600, 900, 0x0050) | Out-Null
    Start-Sleep -Milliseconds 1200
    [RunCap]::SetForegroundWindow($hwnd) | Out-Null
    Start-Sleep -Milliseconds 800
    $r = New-Object RunCap+RECT
    [RunCap]::GetWindowRect($hwnd, [ref]$r) | Out-Null
    $w = $r.Right - $r.Left; $h = $r.Bottom - $r.Top
    $bmp = New-Object System.Drawing.Bitmap 1920, 1080
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen(0, 0, 0, 0, (New-Object System.Drawing.Size(1920, 1080)))
    $x = [Math]::Max(0, $r.Left); $y = [Math]::Max(0, $r.Top)
    $cw = [Math]::Min($w, 1920 - $x); $ch = [Math]::Min($h, 1080 - $y)
    $crop = $bmp.Clone((New-Object System.Drawing.Rectangle($x, $y, $cw, $ch)), $bmp.PixelFormat)
    $out = Join-Path $root "target\$Tag-window.png"
    $crop.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
    $crop.Dispose(); $g.Dispose(); $bmp.Dispose()
    [RunCap]::SetWindowPos($hwnd, [IntPtr]::new(-2), 0, 0, 0, 0, 0x0013) | Out-Null
    Write-Output "captured $cw x $ch -> $out ($((Get-Item $out).Length) bytes)"
}

$p = Get-Process sharee_ui -ErrorAction SilentlyContinue | Select-Object -First 1
if ($p) { Write-Output "app alive: pid=$($p.Id) title='$($p.MainWindowTitle)'" } else { Write-Output 'app NOT running' }
