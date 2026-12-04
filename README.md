# Sharee

Fast, private, offline file sharing between Windows PCs: an AirDrop-style app written
entirely in Rust.

* **Finds nearby PCs automatically.** It uses Wi-Fi/Ethernet (UDP multicast + broadcast)
  and Bluetooth LE beacons, so PCs see each other even with no shared network.
* **Picks the fastest link** and uses every one available:
  1. **Same network** (Wi-Fi or Ethernet). This is the fastest.
  2. **Wi-Fi Direct "no-router mode"**: a direct Wi-Fi link set up through a Bluetooth invite.
  3. **Bluetooth RFCOMM**: a slow last resort for text and small files.
* **Fast.** Files are split into 4 MB chunks and sent over several parallel TLS streams.
  Disk reads run ahead of the network and writes go straight to their place in the file.
  The loopback benchmark (TLS + hashing + disk on both ends) measured **≈660 MB/s** on the
  dev PC, so Wi-Fi or Ethernet speed is the limit, not Sharee.
* **Safe.**
  * Every device has its own key (protected with Windows DPAPI).
  * Connections use mutually authenticated TLS 1.3.
  * Each chunk is checked with BLAKE3.
  * A 6-digit code lets you confirm who you're talking to.
  * The receiver cleans every file path, so nothing can be written outside the save folder.
* **Resumable.** Pause, or a dropped connection, keeps the partial file, and sending again
  continues where it stopped.
* **A full Windows app.**
  * Slint UI (Fluent style, light/dark) with Nearby, Transfers, History and Settings pages.
  * Tray icon and Windows notifications with Accept/Decline buttons.
  * Explorer **Send with Sharee** menu, drag & drop, and start at sign-in.
  * Firewall check with a one-click fix, and a single instance.

## Layout

```
crates/core          engine: protocol, discovery, identity/TLS, transfers, settings, history (tested)
crates/platform-win  BLE beacons, Wi-Fi Direct group + WLAN join, Bluetooth RFCOMM, toasts,
                     firewall, autostart, Explorer menu
crates/app           sharee.exe (Slint UI in crates/app/ui/*.slint)
crates/cli           sharee-cli: serve / list / send / bench / radio diagnostics
installer/           install.ps1 (per-user install + firewall rules)
tools/package.ps1    release build + zip
```

## Build

Requirements: Rust (stable, MSVC) and Visual Studio Build Tools with the C++ workload.

```powershell
cargo test -p sharee-core          # unit + end-to-end loopback tests
cargo build --release              # target\release\sharee.exe and sharee-cli.exe
powershell -ExecutionPolicy Bypass -File tools\package.ps1   # dist\Sharee-<ver>-win64.zip
```

Install on a PC: unzip, then run `powershell -ExecutionPolicy Bypass -File install.ps1`.

## CLI quick reference

```powershell
sharee-cli info                           # name, device ID, fingerprint, port
sharee-cli serve --accept-all             # receive without the UI
sharee-cli list                           # devices on the network
sharee-cli send <device-id|name|ip:port> file1 folder2 --text "hi"
sharee-cli bench --size-mb 2048           # engine throughput on loopback
sharee-cli radio status | ble-scan | ble-beacon | wfd-host | wfd-join <token> | bt-serve | bt-send <addr> <files>
```

Use `--config <folder>` to run a second instance on the same PC.

## How a transfer works

1. The sender opens a TLS 1.3 connection.
   * Both sides present self-signed device certificates.
   * The sender checks that the receiver's certificate matches the device ID it discovered.
2. `Hello` → `Offer` (file list, sizes, optional text) → the receiver decides:
   * The **receive mode** decides who may send: Off, Trusted only, Everyone for 10 minutes, or Everyone.
   * Trusted devices are accepted automatically; anyone else gets a prompt plus a notification.
3. `Accept` lists the chunks the receiver already has (resume) or files it skips.
4. The sender opens up to N more streams and sends chunks from a shared queue.
   * Each chunk carries its BLAKE3 hash and is optionally LZ4-compressed (automatic only on Bluetooth).
   * The receiver writes into pre-allocated `.sharee-part` files.
5. `AllSent` → the receiver checks it has every chunk, renames the files into place
   (keep both / replace / skip), and replies `Complete`.

See [TESTING.md](TESTING.md) for the two-PC checklist.
