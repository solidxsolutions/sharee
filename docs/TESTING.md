# Testing Sharee on two PCs

Things a single PC can't test: Bluetooth discovery, Wi-Fi Direct,
and real network speed. Use this checklist with two Windows PCs ("A" sends, "B" receives).

## 0. Setup (both PCs)

1. Copy `dist\Sharee-Setup-<version>.exe` (from `scriptsuild-installer.ps1`) to each PC.
2. Run it, click **OK**, and accept the admin prompt (firewall rules for the local network).
3. Sharee starts in the tray. **Settings › This device** shows the name and ID.
4. Check the radios and networks:
   `& "$env:LOCALAPPDATA\Programs\Sharee\sharee-cli.exe" radio status` and `... info`
   - Note whether **Wi-Fi Direct** is available, the **Firewall** status, and the
     network interfaces with their link speeds.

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

### Measure speed, CPU and memory

The CLI prints average speed, CPU time and peak memory after each transfer. Close the
Sharee app on B first (it holds the port), then:

| # | On B | On A | Expect |
|---|------|------|--------|
| S.1 | `sharee-cli serve --accept-all` | `sharee-cli send <B-id> <one large file>` | Close to the network's real speed (Wi-Fi delivers well below its quoted link rate) |
| S.2 | same | `sharee-cli send <B-id> <folder with thousands of files>` | Similar MB/s for files of a few MB; tiny files are limited by Windows file creation (~1,000–2,500 files/s) |
| S.3 | same, both PCs on Ethernet **and** Wi-Fi | `sharee-cli info` on A, then S.1 | The transfer uses the wired path (check the speed) |
| S.4 | same | Start a large send, then unplug/replug B's network cable for a few seconds (or toggle Wi-Fi) | Speed dips, the transfer continues or resumes; a single dropped stream never fails it |
| S.5 | Both PCs on the same Wi-Fi (no cable), Sharee app open | Send ≥ 1 GB from A | A says "Both PCs are on Wi-Fi — using a faster direct link"; compare MB/s with a send under 1 GB (stays on Wi-Fi) |

## 2. No shared network — Bluetooth discovery + Wi-Fi Direct

| # | Do this | Expect |
|---|---------|--------|
| 2.1 | Put the PCs on *different* Wi-Fi networks (or B on none, Wi-Fi still on) | B still shows on A with a **Direct** or **Nearby** badge and a signal meter (BLE) |
| 2.2 | Radio-only check: on B `sharee-cli radio ble-beacon`, on A `sharee-cli radio ble-scan` | A lists B's ID, name and RSSI |
| 2.3 | On A click B → pick a file | A shows "Setting up a direct Wi-Fi link…"; B shows "<A> wants to send you files" |
| 2.4 | Click **Accept** on B | B joins `DIRECT-SH-…` and the transfer starts — no second prompt |
| 2.5 | Wait ~1 min after it finishes | B reconnects to its normal Wi-Fi by itself |
| 2.6 | Manual spike if 2.3/2.4 fail: A `sharee-cli radio wfd-host`, B `sharee-cli radio wfd-join <token> <file>` | Tells whether Windows can host/join the group on this hardware |

## 3. Files never go over Bluetooth

| # | Do this | Expect |
|---|---------|--------|
| 3.1 | Turn **Wi-Fi off** on both, Bluetooth on | Peers may still appear (BLE), but sending says the device can't be reached over Wi-Fi — nothing is sent over Bluetooth |
| 3.2 | Settings › Connectivity | No "Bluetooth transfers" switch and no "Bluetooth only" option |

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
| 4.8 | Firewall: on a PC where you pressed *No* on the setup's admin prompt | Sharee shows a yellow banner; **Fix** asks for admin once and the banner goes away |

## 5. Security checks

* Codes on both screens must match before you accept from an unknown PC
  (turn on **Settings › Security › Confirm the code** to enforce it).
* Settings › Security › **Reset identity** on A → B no longer auto-accepts A (new device).
* Automated tests (`cargo test --workspace`) already cover: wrong identity refused, path
  traversal (`..\`, `C:\`, `CON`, `file:stream`) never escaping the save folder, pause and
  resume (also after a restart), receiver cancel leaving nothing behind, decline,
  receiving-off, and Bluetooth never being chosen for transfers.

When something fails, attach `%APPDATA%\Sharee\logs\sharee.log.*` from both PCs
(Settings › History & advanced › Log detail = Debug for more detail).

## 6. Install and uninstall

| # | Do this | Expect |
|---|---------|--------|
| 6.1 | Run the setup again over an installed copy | "Update Sharee" prompt; settings, trusted devices and history kept |
| 6.2 | **Settings › Apps › Sharee › Uninstall** | Sharee closes; program folder, shortcut, Explorer menu, start-up entry and firewall rules are removed; `%APPDATA%\Sharee` (settings) stays |
