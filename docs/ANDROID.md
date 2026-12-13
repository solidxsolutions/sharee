# The Android app

One APK holds the same Rust engine and the same Flutter UI as the Windows app, so a
phone and a PC speak the same protocol and show the same screens.

```
┌─ APK ────────────────────────────────────────────────────────────────┐
│ Flutter UI (apps/flutter/lib)                                        │
│    │ loopback TCP, the same JSON bridge as on Windows                │
│    ▼                                                                 │
│ libsharee.so (crates/mobile) = sharee-core + engine-daemon's library │
│    ▲ JNI: Native.kt          │ events, JSON (platform-android)       │
│    │                         ▼                                       │
│ EngineService.kt: foreground service; radios, notifications, files   │
└──────────────────────────────────────────────────────────────────────┘
```

## Build

```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android   # once
powershell -ExecutionPolicy Bypass -File scripts\build-apk.ps1                         # dist\Sharee-<version>.apk
```

Needs Flutter and Android Studio with the NDK. The APK runs on Android 8 (API 26) and
newer. `build-apk.ps1 -Emulator` makes an x86_64 APK instead.

The APK is signed with the building computer's debug key. Android only updates an app
in place when the key is the same, so build releases on one computer, or set up a
signing key of your own in `apps/flutter/android/app/build.gradle.kts`.

## Where things are

| Piece | What it does |
|---|---|
| `crates/mobile` | JNI entry points: start/stop the engine, hand it files, report beacons |
| `crates/platform-android` | Same interface as `platform-win`; turns radio and notification calls into events for the service |
| `crates/core/src/transfer/handles.rs` | Lets an open file descriptor be sent like a file on disk |
| `android/…/EngineService.kt` | Runs the engine and its event loop; keeps the phone awake during transfers |
| `android/…/Radio.kt` | Bluetooth LE beacons, hosting and joining Wi-Fi Direct |
| `android/…/Files.kt` | Opens picked/shared documents for the engine; opens received files |
| `android/…/MainActivity.kt` | Pickers, the share sheet, permission questions |
| `android/…/ActionActivity.kt` | Notification taps; not exported, so other apps can't answer requests |

## What differs from Windows

* Received files go to **Download/Sharee**. Android doesn't let an app write just
  anywhere, so the save folder can't be changed.
* Files come in through the file picker or **Share › Sharee** in any app. They are read
  in place, without a copy, unless a cloud app only offers a stream.
* A picked folder may hold up to 7,000 files.
* No firewall, tray, Explorer menu or drag & drop.
* Joining a direct Wi-Fi link always shows Android's own confirmation, and needs
  Android 10. So does hosting one.
* Bluetooth only finds devices and sends invites, exactly as on Windows. Files never go
  over it.

## Good to know

* Some manufacturers stop background apps aggressively. If a phone isn't found while
  its screen is off, allow Sharee to run unrestricted in the phone's battery settings.
* The emulator is behind NAT, so it isn't found automatically. From the emulator, add
  the PC as `10.0.2.2:47800`; to reach the emulator, `adb forward tcp:47960 tcp:47800`
  and add `127.0.0.1:47960` on the PC.
