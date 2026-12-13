# Creates the plugin symlinks Flutter needs without Windows Developer Mode.
#
# Flutter's Windows tool requires symlink support to link native plugins into
# `windows/flutter/ephemeral/.plugin_symlinks`. On machines where the user cannot
# enable Developer Mode (no admin rights), *directory junctions* work instead:
# Dart reports junctions as links, so the Flutter tool accepts them.
#
# Run this after `flutter pub get` and before `flutter build/run --no-pub windows`
# (targets the Flutter app in apps\flutter by default).
param(
    [string]$ProjectRoot = (Join-Path (Split-Path -Parent $PSScriptRoot) 'apps\flutter')
)

$manifest = Join-Path $ProjectRoot '.flutter-plugins-dependencies'
if (-not (Test-Path $manifest)) {
    Write-Output "no .flutter-plugins-dependencies yet; run 'flutter pub get' first"
    exit 1
}

$json = Get-Content $manifest -Raw | ConvertFrom-Json
$windowsPlugins = $json.plugins.windows
if (-not $windowsPlugins) {
    Write-Output 'no windows plugins'
    exit 0
}

$linkDir = Join-Path $ProjectRoot 'windows\flutter\ephemeral\.plugin_symlinks'
New-Item -ItemType Directory -Force -Path $linkDir | Out-Null

foreach ($plugin in $windowsPlugins) {
    $name = $plugin.name
    # JSON paths use doubled backslashes.
    $target = ([string]$plugin.path) -replace '\\\\', '\'
    $target = $target.TrimEnd('\', '/')
    if (-not (Test-Path $target)) {
        Write-Output "MISSING $name : target not found: $target"
        exit 1
    }
    $link = Join-Path $linkDir $name

    # A correct junction/link is left alone.
    if (Test-Path $link) {
        $existing = $null
        try { $existing = (Get-Item $link -Force).Target } catch {}
        if ($existing -and ((Resolve-Path $existing -ErrorAction SilentlyContinue) -eq (Resolve-Path $target -ErrorAction SilentlyContinue))) {
            Write-Output "ok      $name"
            continue
        }
        # Wrong target: remove whatever is there (never recurse into the target).
        if ((Get-Item $link -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            (Get-Item $link -Force).Delete()
        } else {
            Remove-Item $link -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    $result = cmd /c "mklink /J `"$link`" `"$target`"" 2>&1
    if ($LASTEXITCODE -eq 0) {
        Write-Output "linked  $name -> $target"
    } else {
        Write-Output "FAILED  $name : $result"
        exit 1
    }
}
exit 0
