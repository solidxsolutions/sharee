# Testing Sharee on two PCs

Things a single PC can't test: Bluetooth discovery, Wi-Fi Direct, Bluetooth transfers,
and real network speed. Use this checklist with two Windows PCs ("A" sends, "B" receives).

## 0. Setup (both PCs)

1. Copy the `Sharee-<version>-win64` folder (from `tools\package.ps1`) to each PC.
2. Run `powershell -ExecutionPolicy Bypass -File install.ps1` and accept the admin prompt (firewall rules).
3. Sharee opens. **Settings › This device** shows the name and ID.
4. Check the radios: `"%LOCALAPPDATA%\Programs\Sharee\sharee-cli.exe" radio status`
   - Note the **BT address**, whether **Wi-Fi Direct** is available, and the **Firewall** status.

> Windows 11 24H2 and later: Wi-Fi Direct "no-router mode" may need
> **Settings › Privacy & security › Location › Let desktop apps access your location** = On
> on the PC that joins.

## 1. Same network (Wi-Fi or Ethernet) — the fast path

| # | Do this | Expect |
|---|---------|--------|
| 1.1 | Both PCs on the same Wi-Fi, Sharee open | Each PC appears on the other's **Nearby** page within ~3 s, with a **LAN** badge |
| 1.2 | On A: click B → pick a 1–5 GB file | B shows an Accept/Decline dialog **and** a Windows notification, with the same 6-digit code A shows under Transfers |
| 1.3 | Accept on B | Progress + speed on both; file lands in B's Downloads; identical size |
| 1.4 | Repeat with a folder of 1,000+ small files | All files arrive, folder structure intact |
| 1.5 | Send text (card → **Text**) | B shows the text and it's on B's clipboard |
| 1.6 | During a big transfer press **Pause** on A, then **▶** | B keeps the partial file; resume continues (does not restart from 0) |
| 1.7 | Cancel on B mid-transfer | A shows "Cancelled by receiver"; no `.sharee-part` file left on B |
| 1.8 | Tick **Always accept from this device**, send again | No prompt the second time |
| 1.9 | B: **Visible to › Receiving off** | B disappears from A within ~12 s; sending by IP is declined |
| 1.10 | Ethernet cable between the PCs (or both wired to one router) | Note MB/s; should be close to the link speed |

Record speeds: `sharee-cli send <B-device-id> <bigfile>` prints the average.

### Measure speed against what the network can actually carry

Wi-Fi's quoted link rate is not what TCP gets, so first measure the real network,
then Sharee on the same pair (Sharee's tray app must be closed on B for step 2;
the CLI shows CPU and memory for each transfer):

| # | On B | On A | Expect |
|---|------|------|--------|
| S.1 | `sharee-cli netbench serve` | `sharee-cli netbench <B-ip>` | MB/s for 1, 2, 4 and 8 streams: the best one is the network's real ceiling |
| S.2 | `sharee-cli serve --accept-all` | `sharee-cli send <B-id> <folder>` | Average MB/s at least 85–95% of S.1's best (when disks and CPU keep up) |
| S.3 | — | `sharee-cli gen $HOME\sharee-test --files 3000 --total-mb 9000`, then repeat S.2 with it | Fresh files are slower the first time only if antivirus is the limit |

## 2. No shared network — Bluetooth discovery + Wi-Fi Direct

| # | Do this | Expect |
|---|---------|--------|
| 2.1 | Put the PCs on *different* Wi-Fi networks (or B on none, Wi-Fi still on) | B still shows on A with a **Direct** or **Nearby** badge and a signal meter (BLE) |
| 2.2 | Radio-only check: on B `sharee-cli radio ble-beacon`, on A `sharee-cli radio ble-scan` | A lists B's ID, name and RSSI |
| 2.3 | On A click B → pick a file | A shows "Setting up a direct Wi-Fi link…"; B shows "<A> wants to connect" |
| 2.4 | Click **Connect** on B | B joins `DIRECT-SH-…`, the normal Accept dialog follows, the transfer runs |
| 2.5 | Wait ~1 min after it finishes | B reconnects to its normal Wi-Fi by itself |
| 2.6 | Manual spike if 2.3/2.4 fail: A `sharee-cli radio wfd-host`, B `sharee-cli radio wfd-join <token> <file>` | Tells whether Windows can host/join the group on this hardware |

## 3. Bluetooth transfer (last resort)

| # | Do this | Expect |
|---|---------|--------|
| 3.1 | Turn **Wi-Fi off** on both, Bluetooth on | Peers still appear (BLE) with a **BT** badge |
| 3.2 | Send a small file or text | Works, slowly (≈100–250 KB/s). Windows may ask to pair the first time |
| 3.3 | Radio-only check: B `sharee-cli radio bt-serve`, A `sharee-cli radio bt-send <B's BT address> <file>` | File arrives |

## 4. Windows integration

| # | Do this | Expect |
|---|---------|--------|
| 4.1 | Right-click a file in Explorer › **Show more options › Send with Sharee** | Sharee opens with "Ready to send …" — click a device |
| 4.2 | Select 5 files, same menu | All 5 are staged together |
| 4.3 | Drag files onto the Sharee window | Staged, then click a device |
| 4.4 | Close the window | Sharee keeps running in the tray and still receives |
| 4.5 | Tray icon › switch "Receiving off" / "Everyone" | Settings page reflects it |
| 4.6 | Sign out and in | Sharee starts minimized in the tray (if "Start when I sign in" is on) |
| 4.7 | Settings › Theme Dark/Light/System | Whole window switches |
| 4.8 | Firewall: on a PC where you pressed *Cancel* on the Windows firewall prompt | Sharee shows a yellow banner; **Fix** asks for admin once and the banner goes away |

## 5. Security checks

* Codes on both screens must match before you accept from an unknown PC
  (turn on **Settings › Security › Confirm the code** to enforce it).
* Settings › Security › **Reset identity** on A → B no longer auto-accepts A (new device).
* Automated tests (`cargo test`) already cover: wrong identity refused, path traversal
  (`..\`, `C:\`, `CON`, `file:stream`) never escaping the save folder, resume, decline, receiving-off.

When something fails, attach `%APPDATA%\Sharee\logs\sharee.log.*` from both PCs
(Settings › History & advanced › Log detail = Debug for more detail).
