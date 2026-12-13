<#
  Compiles the Rust engine for Android and puts libsharee.so where the Flutter app's
  Gradle build picks it up (apps\flutter\android\app\src\main\jniLibs).

    powershell -ExecutionPolicy Bypass -File scripts\build-android-lib.ps1 [-Debug] [-Abi arm64-v8a]

  Needs the Android NDK (Android Studio > SDK Manager > NDK) and, once:
    rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
#>
param(
    [switch]$Debug,
    [string[]]$Abi = @('arm64-v8a', 'armeabi-v7a', 'x86_64')
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location $root
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
$ndk = Get-ChildItem (Join-Path $sdk 'ndk') -Directory -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Name } | Select-Object -Last 1
if (-not $ndk) { throw "No Android NDK found in $sdk\ndk" }
$bin = Join-Path $ndk.FullName 'toolchains\llvm\prebuilt\windows-x86_64\bin'

# Android ABI -> Rust target and the NDK's compiler prefix (API 26 = Android 8).
$targets = @{
    'arm64-v8a'   = @('aarch64-linux-android', 'aarch64-linux-android26')
    'armeabi-v7a' = @('armv7-linux-androideabi', 'armv7a-linux-androideabi26')
    'x86_64'      = @('x86_64-linux-android', 'x86_64-linux-android26')
}
$mode = if ($Debug) { 'debug' } else { 'release' }

foreach ($a in $Abi) {
    $triple, $clang = $targets[$a]
    $compiler = Join-Path $bin "$clang-clang.cmd"
    $key = $triple.Replace('-', '_')
    Set-Item "env:CC_$key" $compiler
    Set-Item "env:AR_$key" (Join-Path $bin 'llvm-ar.exe')
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_LINKER" $compiler
    # 16 KB pages: required by newer phones.
    Set-Item "env:CARGO_TARGET_$($key.ToUpper())_RUSTFLAGS" '-C link-arg=-Wl,-z,max-page-size=16384'

    Write-Host "==> $a ($triple, $mode)"
    $cargoArgs = @('build', '-p', 'sharee-mobile', '--target', $triple)
    if (-not $Debug) { $cargoArgs += '--release' }
    # cargo reports progress on stderr, which must not count as a failure.
    $ErrorActionPreference = 'Continue'
    & cargo @cargoArgs
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -ne 0) { throw "cargo build failed for $triple" }

    $out = Join-Path $root "apps\flutter\android\app\src\main\jniLibs\$a"
    New-Item -ItemType Directory -Force $out | Out-Null
    Copy-Item "target\$triple\$mode\libsharee.so" $out -Force
}
