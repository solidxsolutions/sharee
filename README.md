# Sharee

Fast, private, offline file sharing between Windows PCs and Android phones: an AirDrop-style
app with a Rust engine and a Flutter UI. No internet, no account, no cloud.

## Features

* **Finds nearby PCs automatically** over Wi-Fi/Ethernet (UDP multicast + broadcast) and
  Bluetooth LE beacons, so PCs see each other even without a shared network.
* **Sends only over fast links:**
  1. **Same network** (Ethernet or Wi-Fi). When a PC is reachable on several networks,
     the fastest path is chosen (wired beats Wi-Fi's quoted rate).
  2. **Wi-Fi Direct "no-router mode"**: a direct Wi-Fi link, set up through a Bluetooth
     invite, when the PCs share no network. It is also tried first for transfers of
     1 GB or more when both PCs are on Wi-Fi (traffic through an access point crosses
     the air twice), with the shared network as fallback. The receiver answers a single
     prompt: accepting the direct link also accepts the files.

  Bluetooth only finds devices and sends the Wi-Fi Direct invite. **Files never travel
  over Bluetooth.**
* **Fast.** 8 parallel TLS streams, deep read-ahead, parallel disk writers and no
  per-file round trips. On a simulated gigabit link Sharee reaches 95–100% of raw TCP
  throughput, and folders with thousands of files transfer up to 12× faster than the
  first version. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
* **Safe.**
  * Every device has its own key, protected with Windows DPAPI.
  * Connections use mutually authenticated TLS 1.3 (AES-GCM).
  * Every chunk is verified with BLAKE3.
  * A 6-digit code lets you confirm who you're talking to.
  * File paths are sanitised, so nothing is written outside the save folder.
* **Resilient.** If one of the parallel connections drops, the others carry on and the
  lost pieces are sent again automatically. Pause, a lost link or even an app restart
  keeps what arrived; sending again continues where it stopped.
* **A complete Windows app.**
  * Liquid-Glass Flutter UI (light/dark) with Nearby, Transfers, History and Settings
    pages, driven by a headless engine daemon.
  * Windows notifications with Accept/Decline buttons.
  * Explorer **Send with Sharee** menu, drag & drop, and start at sign-in.
  * Firewall check with a one-click fix.

* **An Android app** with the same engine and screens: the share sheet, notifications
  with Accept/Decline, and receiving in the background. See [docs/ANDROID.md](docs/ANDROID.md).

## Install

Run **`Sharee-Setup-<version>.exe`** (from `dist\`) on each PC. It:

* installs for the current user in `%LOCALAPPDATA%\Programs\Sharee` (no admin rights
  needed, except one prompt to allow Sharee through the firewall on the local network);
* adds a Start menu shortcut and an entry in **Settings › Apps**, from which it can be
  uninstalled;
* starts the engine daemon and the Sharee window (a Start menu shortcut runs the UI;
  the daemon keeps running headless with notifications and the Explorer menu).

Running a newer setup over an existing install updates it and keeps settings and history.

| Option | Effect |
|---|---|
| `/S` | Silent install (or silent uninstall with `--uninstall`) |
| `--uninstall` | Remove Sharee (the installed `Uninstall Sharee.exe` does the same) |
| `--no-firewall` | Leave Windows Firewall unchanged (no admin prompt) |

**Android 8 or newer:** copy `Sharee-<version>.apk` (from `dist\`) to the phone, open
it, and allow installing from that app. Received files go to Download/Sharee.

Windows 11 24H2 and later: Wi-Fi Direct may need **Settings › Privacy & security ›
Location › Let desktop apps access your location** on the PC that joins.

## Build from source

Requirements: Rust (stable, MSVC toolchain), Visual Studio Build Tools with the C++
workload, and — for the modern UI — Flutter 3.50+ (Dart).

```powershell
cargo test --workspace                                    # unit + end-to-end tests
cargo build --release                                     # target\release\sharee-engine.exe, sharee-cli.exe
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1   # dist\Sharee-Setup-<version>.exe
powershell -ExecutionPolicy Bypass -File scriptsuild-apk.ps1         # dist\Sharee-<version>.apk
```

### Modern Flutter UI

The primary UI is a Flutter app (`frontend/`) that renders the Liquid-Glass interface
(a soft aurora background and translucent panels) and drives the engine through the
headless `sharee-engine` daemon over a loopback JSON bridge — see
[docs/FLUTTER_UI.md](docs/FLUTTER_UI.md) and
[docs/ENGINE_BRIDGE_PROTOCOL.md](docs/ENGINE_BRIDGE_PROTOCOL.md).

```powershell
cargo build -p sharee-daemon                              # target\debug\sharee-engine.exe
cd frontend
powershell -ExecutionPolicy Bypass -File ..\scripts\build-ui.ps1   # build\windows\x64\runner\Debug\sharee_ui.exe
```

The UI also starts without the daemon (demo mode), and reconnects automatically when the
daemon comes up.

## Project layout

```
Cargo.toml              workspace (shared dependency versions, release profile)
assets/                 app icon (generated by backend/engine-daemon/build.rs)
frontend/               Liquid-Glass Flutter UI (Dart): one codebase, two targets
  lib/                  shared UI code (pages, dialogs, bridge client)
  windows/              the desktop app target (sharee_ui.exe)
  android/              the mobile app target (Sharee.apk)
backend/
  core/                 sharee-core: engine — discovery, identity/TLS, protocol,
                        transfers, settings, history, trust store
    src/transfer/       sender, receiver, chunking, resume bitmaps, path sanitising
    tests/              end-to-end transfers between two engines on 127.0.0.1
  platform-win/         Windows pieces: BLE beacons, Wi-Fi Direct + WLAN join,
                        notifications, firewall, autostart, Explorer menu
  platform-android/     the same for Android, carried out by the app's Kotlin service
  engine-daemon/        engine + JSON UI bridge: sharee-engine.exe, and a library
  mobile/               the engine as libsharee.so for the Android app
  cli/                  sharee-cli.exe — headless send/receive and radio diagnostics
  setup/                Sharee-Setup.exe — single-file installer/uninstaller
                        (embeds the engine, the CLI and the Flutter UI)
docs/
  FLUTTER_UI.md         Flutter UI architecture, design system, build & dev hooks
  UI_CONTRACT.md        component/API contract between the UI layers
  VERIFY.md             independent verification report for the Flutter UI
  ANDROID.md            the Android app: how it is put together, limits
  ENGINE_BRIDGE_PROTOCOL.md  engine ⇄ UI wire protocol
  TESTING.md            two-PC test checklist
  PERFORMANCE.md        profiling results and before/after measurements
scripts/
  build-installer.ps1   release build → dist\Sharee-Setup-<version>.exe
  build-apk.ps1         Android release build → dist\Sharee-<version>.apk
  build-android-lib.ps1 only the engine for Android
  build-ui.ps1          Flutter Windows build (pub get + plugin links + build)
  fix-plugin-links.ps1  plugin junctions for machines without Developer Mode
  test-bridge.ps1       end-to-end smoke test of the daemon bridge
  run-flutter.ps1       run the UI (with engine) and capture a screenshot
dist/                   build output (not in git)
```

## Command line

`sharee-cli` is installed next to the app. Each transfer reports speed, CPU and memory.

```powershell
sharee-cli info                     # name, device ID, fingerprint, port, network interfaces
sharee-cli serve --accept-all       # receive without the UI (close the app first)
sharee-cli list                     # devices on the network
sharee-cli send <device-id|name|ip:port> file1 folder2 --text "hi"
sharee-cli radio status | ble-scan | ble-beacon | wfd-host | wfd-join <token> [files]
```

Use `--config <folder>` to run a second instance on the same PC.

## How a transfer works

1. **Connect.** The sender opens a TLS 1.3 connection. Both sides present self-signed
   device certificates, and the sender checks that the receiver's certificate matches
   the device it picked.
2. **Offer.** `Hello` → `Offer` (file list, sizes, optional text). The receive mode
   (Off, Trusted only, Everyone for 10 minutes, Everyone) decides who may send. Trusted
   devices are accepted automatically; anyone else gets a prompt and a notification.
3. **Accept** lists chunks the receiver already has (resume) and files it skips.
4. **Send.** Data streams with no per-chunk or per-file round trips:
   * A read-ahead stage opens and reads up to 32 files/chunks at once. Opening a file
     on Windows waits for the antivirus scan, so many must be in flight. Memory is
     capped (32–96 MB), and each 1 MiB chunk is hashed with BLAKE3.
   * Transfers up to 4 MB go over the control connection (no extra handshakes).
     Larger ones open about one TLS stream per 8 MB, up to 8 (Wi-Fi Direct starts at 4
     and grows while that helps). Streams pull ready chunks; a chunk's header and data
     go out in one write. Small files are single chunks sent back to back.
   * A broken stream is replaced and the others keep going.
   * The sender samples chunks for LZ4 compression and keeps the compressed
     payload only when it saves over 10%. TLS 1.3 AES-GCM always encrypts.
5. **Receive.** Each stream reads continuously and hands chunks to 16 disk-writer jobs.
   They verify the hash, write into `.sharee-part` files and rename each file into
   place (keep both / replace / skip) as soon as it is complete. When the disk falls
   behind, the streams stop reading and TCP slows the sender down.
6. **Finish.** `AllSent` → the receiver confirms every chunk arrived and replies
   `Complete`. If pieces were lost with a broken stream, it replies `Need` with
   exactly what is missing, the sender sends those and says `AllSent` again (up to
   3 rounds).

**Reliability details**

* One task owns each control connection and hands over whole frames, so nothing can
  interrupt a frame halfway through.
* Every payload read stops at once when the transfer is cancelled. A data stream that
  delivers no bytes for 45 s is treated as dead; senders ping idle streams every 10 s.
* **Protocol version 2** added `Need`, `InviteRef` and pings, and both sides announce
  their version in `Hello`. With an older peer, a broken stream ends the transfer as
  *Paused* (partial data kept), and sending again resumes with only what's missing.
* Accepting a Wi-Fi Direct invite approves only the offer that carries that invite's
  token (`InviteRef`), once, within 3 minutes. The approval is withdrawn if joining
  fails. Trusted devices skip the prompt only when "auto-accept trusted devices" is on.
  Invites the receive mode would refuse anyway are ignored.

## Documentation

* [docs/TESTING.md](docs/TESTING.md) — checklist for testing on two PCs
* [docs/PERFORMANCE.md](docs/PERFORMANCE.md) — what was slow, what changed, measurements

## License

MIT
