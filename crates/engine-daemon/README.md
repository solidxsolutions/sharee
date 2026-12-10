# sharee-daemon - headless engine + JSON bridge

The new Sharee engine process. It owns everything the old Slint app owned except the
window: the transfer engine (`sharee-core`), LAN/BLE/Wi-Fi Direct radios
(`sharee-platform-win`), toasts, firewall/autostart/Explorer integration. The Flutter UI
connects over a loopback TCP socket and exchanges newline-delimited JSON.

Protocol: [`docs/ENGINE_BRIDGE_PROTOCOL.md`](../../docs/ENGINE_BRIDGE_PROTOCOL.md).

* package: `sharee-daemon`, binary: `sharee-engine`
* state directory (same as the old app): `%APPDATA%\Sharee`
* bridge descriptor: `%APPDATA%\Sharee\bridge.json`

## Layout

| file | contents |
|---|---|
| `src/main.rs` | headless startup: args, single instance, logging, `Engine::start`, shell integration, Ctrl+C / clean shutdown, port-conflict exit code 2 |
| `src/app.rs` | the daemon's controller: engine/radio/toast event handling, platform actions, settings side effects (ported from the old Slint app's controller) |
| `src/state.rs` | the state model and the full snapshot JSON (peers, transfers, history, trusted, settings, incoming/text/invite, banner, radio status, device info) |
| `src/bridge.rs` | TCP bridge: `bridge.json`, auth handshake, per-command dispatch, ~80 ms debounced `state` pushes plus `toast` events |
| `src/dialogs.rs` | rfd native pickers (off the async runtime, COM initialised) and the arboard clipboard |
| `src/tests.rs` | unit tests for the pure state/settings JSON mapping |
| `test-bridge.ps1` | end-to-end smoke test for the bridge |

## Build & run

```powershell
cargo build -p sharee-daemon
target\debug\sharee-engine.exe
```

The daemon is a console app (so Ctrl+C works and logs are visible). It writes
`bridge.json`, keeps running headless, and cleans the file up on exit.

Useful flags:

* `--no-shell-integration` - do not rewrite the HKCU Run / Explorer-menu entries at
  startup (the test script uses this; `settings.set` still applies its side effects).
* `--restart-after <pid>` - wait for another process to exit before starting (used by
  the old app's self-restart; kept for compatibility).

Exit codes: `0` clean shutdown or another daemon is already running, `1` unexpected
startup error, `2` the engine's TCP port range is taken (the old Slint app is probably
running - the daemon refuses to steal an ephemeral port and silently run a second engine
next to it).

Single instance: if `bridge.json` names a PID that is still alive, the new process
prints a message and exits `0` instead of starting a second bridge. A stale file (dead
PID) is removed and replaced.

## Test the bridge

```powershell
powershell -ExecutionPolicy Bypass -File crates\engine-daemon\test-bridge.ps1
```

The script starts `target\debug\sharee-engine.exe` itself when no daemon is running (and
stops it cleanly at the end), or reuses a running daemon and only disconnects. It:

1. reads `bridge.json`, connects, sends `{"id":0,"cmd":"auth","token":"..."}`,
2. validates the auth reply and the snapshot schema, and prints a state summary,
3. sends `settings.set` (`theme`), checks the reply and that a new `state` snapshot is
   pushed with the new value, checks `state.snapshot`, checks unknown commands are
   rejected, then restores the original theme,
4. when it started the daemon itself (with `SHAREE_DAEMON_DIALOG_MODE=cancel`, a test
   hook that makes the pickers report a cancel immediately), checks the cancelled paths
   of `dialog.pick_files`, `dialog.pick_folder` and `settings.choose_save_dir`,
5. disconnects; in start mode also sends `daemon.quit`, waits for exit code 0 and
   checks that `bridge.json` was removed.

Verified output (abridged):

```
Starting daemon: E:\Github Repos\sharee\target\debug\sharee-engine.exe
bridge.json: pid=6900 port=62373 version=0.1.0 tokenLen=32
PASS: auth accepted (token + version 0.1.0)

State snapshot:
  device        : Desktop-oil2f0u (id 5d2a20cdad1e1817, port 47798, v0.1.0)
  fingerprint   : 5D2A 20CD AD1E 1817 FDEE 7723 EDFB 9D1F
  peers         : 0  (trusted 1, transferring 0)
  transfers     : 0
  history       : 0
  radio_status  : Bluetooth: On ...  Wi-Fi Direct: supported ...
  firewall      : Unknown (ok=True)
  settings      : theme=1 receive_mode=3 save_dir=D:\shared
  incoming      : none
PASS: full state snapshot received over the bridge

settings.set theme: 1 -> 2
PASS: settings.set reply echoes the new theme
PASS: updated state snapshot pushed (theme=2)
PASS: state.snapshot returns the current state
PASS: unknown command rejected with ok=false
PASS: dialog.pick_files cancelled path returns { paths: [] }
PASS: dialog.pick_folder cancelled path returns { path: null }
PASS: settings.choose_save_dir cancelled path returns { path: null }
PASS: theme restored to 1
PASS: daemon stopped cleanly and removed bridge.json

ALL BRIDGE TESTS PASSED
```

Unit tests: `cargo test -p sharee-daemon` (9 tests, pure JSON mapping only).

## Protocol notes / deviations

Implemented: every command in the protocol table, the full snapshot schema, auth,
snapshot replays, the unknown-command error, and a 32-hex-character token.

Deliberate differences worth knowing:

* Extra command `daemon.quit` (`{"id":N,"cmd":"daemon.quit"}`) - cleanly stops the
  daemon (replies `{"ok":true,"data":{"stopping":true}}` first). Used by the test script;
  the Flutter UI does not need it.
* `state.snapshot` replies `{"ok":true,"data":<snapshot>}`; the auth reply wraps it as
  `{"ok":true,"data":{"version":"0.1.0","state":<snapshot>}}` exactly as specified.
* `settings.set` replies `{"ok":true,"data":{"settings":{...},"warning":<string|null>}}`
  and immediately schedules a full state snapshot (debounced ~80 ms).
* `identity.regenerate` calls the engine API used by the old app
  (`Engine::regenerate_identity`) and reports `{"ok":true,"data":{"restart_required":true}}`.
  The new key takes effect on the next daemon start; the daemon does not restart itself.
* `history.resend` only returns `{"title","paths"}` (existing paths) as specified - the UI
  opens its peer picker and then calls `peers.send_paths`. It never sends by itself.
* `transfers.resume` mirrors the old app: for outgoing paused/failed transfers it starts a
  fresh send from the stored source paths to the same device; incoming transfers return
  `ok:false` (the sender resumes those).
* `peers.send_files` sends `args.paths` when given, otherwise opens the native file picker
  (the UI contract's `pickAndSendFiles`); `args.folders:true` picks a folder. Cancelling
  replies `{"sent":false,"paths":[]}`.
* `settings.choose_save_dir` applies the picked folder (like the old app) and replies
  `{"path":...}` (`null` when cancelled).
* `copy_text` uses arboard (added as a Windows-only dependency).
* Snapshot text separators are ASCII (`" - "`) instead of the old UI's typographic
  separators; strings that come from `sharee-core` (e.g. `radio_status`, transfer state
  labels) keep their original Unicode.
* `settings.launch_at_startup` in the snapshot mirrors the settings file (the old Slint UI
  displayed the actual registry value instead).

## Known gaps

* No tray icon and no "show window" behaviour: the daemon is headless. Windows toast
  buttons still work for Accept/Decline/invite; a "show" toast action can only open a
  folder, not a window (the UI reconnects on its own whenever it is open).
* The Explorer "Send with Sharee" menu entries are registered/unregistered for
  `sharee-engine.exe` (same setting as the old app), but the bridge has no "stage these
  files" event yet, so launching the daemon with files does not forward them to the UI.
  A future protocol addition (`--send` -> event) is needed.
* `dialog.pick_files` / `dialog.pick_folder` open real native dialogs. The automated
  script exercises the cancelled paths through the `SHAREE_DAEMON_DIALOG_MODE=cancel`
  test hook; picking real files needs a human (and the Flutter UI).
* The `SHAREE_DAEMON_DIALOG_MODE=cancel` environment variable is a test/CI hook: it makes
  every native picker report a cancel immediately. It is not meant for normal use and
  the Flutter app should never set it.
* `identity.regenerate` does not restart the daemon itself (see above).
* `{"event":"log"}` dev log streaming is not implemented (optional in the protocol).
* Firewall `fix` needs the usual single UAC prompt; the script does not call it.
