<#
  Builds the Android app: the Rust engine for phones, then the Flutter app around it.

    powershell -ExecutionPolicy Bypass -File scripts\build-apk.ps1

  Result: dist\Sharee-<version>.apk (Android 8 or newer, 64- and 32-bit ARM).
  Needs Flutter, Android Studio with the NDK, and the Rust targets named in
  build-android-lib.ps1.
#>
param([switch]$Emulator) # x86_64 only, left in apps\flutter\build (for the emulator)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')

if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
$jbr = 'C:\Program Files\Android\Android Studio\jbr'
if (-not $env:JAVA_HOME -and (Test-Path $jbr)) { $env:JAVA_HOME = $jbr }
$flutter = (Get-Command flutter -ErrorAction SilentlyContinue).Source
if (-not $flutter) { $flutter = Join-Path $env:LOCALAPPDATA 'flutter\bin\flutter.bat' }
if (-not (Test-Path $flutter)) { throw 'Flutter was not found' }

# Only the engines for this APK: the Gradle build packs everything in jniLibs.
$jni = Join-Path $root 'apps\flutter\android\app\src\main\jniLibs'
if (Test-Path $jni) { Remove-Item $jni -Recurse -Force }
$abi = if ($Emulator) { @('x86_64') } else { @('arm64-v8a', 'armeabi-v7a') }
& (Join-Path $PSScriptRoot 'build-android-lib.ps1') -Abi $abi

Set-Location (Join-Path $root 'apps\flutter')
$platforms = if ($Emulator) { 'android-x64' } else { 'android-arm64,android-arm' }
$ErrorActionPreference = 'Continue' # progress on stderr is not a failure
& $flutter build apk --release --target-platform $platforms
$code = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($code -ne 0) { throw 'flutter build apk failed' }

$apk = 'build\app\outputs\flutter-apk\app-release.apk'
if (-not $Emulator) {
    $version = ([regex]::Match((Get-Content pubspec.yaml -Raw), '(?m)^version:\s*([\d.]+)')).Groups[1].Value
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    $apk = Copy-Item $apk (Join-Path $dist "Sharee-$version.apk") -Force -PassThru
}
$file = Get-Item $apk
'{0}  ({1:N1} MB)' -f $file.FullName, ($file.Length / 1MB)
