# Engine ⇄ UI bridge protocol

The Rust engine (sharee-core + sharee-platform-win) runs as a **headless daemon**
(`sharee-engine.exe`, new crate `backend/engine-daemon`). The Flutter UI connects to it
over a **loopback TCP socket** and exchanges **newline-delimited JSON** (one JSON object
per line, UTF-8, no pretty printing).

This keeps all networking/transfer/crypto/OS integration in Rust and gives the UI a
simple state-stream.

## Transport & handshake

1. Daemon binds `127.0.0.1:0` (ephemeral) and writes `%APPDATA%\Sharee\bridge.json`:

   ```json
   { "port": 47821, "token": "9f2c…", "pid": 12345, "version": "0.1.0" }
   ```

   The file is written atomically (temp + rename) and removed on clean shutdown.
   A second daemon instance must not start a second bridge: reuse the existing
   process if it is alive (the file's `pid` is running), otherwise take over.

2. UI reads the file, opens a TCP connection to `127.0.0.1:<port>`, and sends:

   ```json
   {"id":0,"cmd":"auth","token":"9f2c…"}
   ```

3. On success the daemon replies with the full state snapshot:

   ```json
   {"id":0,"ok":true,"data":{"version":"0.1.0","state":{ … }}}
   ```

   On failure `{"id":0,"ok":false,"error":"bad token"}` and closes the socket.

4. After auth the daemon pushes a full `state` snapshot on every change (debounced
   ~80 ms) plus `toast` events. Snapshots are small; the UI replaces its state wholesale.

Commands are request/response, multiplexed by numeric `id` (UI increments it).
Every response echoes the same `id`.

A later launch of `sharee-engine.exe` (for example Explorer's "Send with Sharee", once
per file) sends one line and leaves, without replacing the UI's connection:
`{"id":0,"cmd":"forward","token":"…","args":{"paths":[…],"show":true}}`

`staged` in the snapshot is null, or `{"count","label","names","size"}`.

## UI → daemon commands

`{"id":N,"cmd":"<name>","args":{…}}`

| cmd | args | effect |
|---|---|---|
| `state.snapshot` | — | reply with current state |
| `peers.add_manual` | `{"address": "192.168.1.20[:47800]"}` | add device by address |
| `peers.send_files` | `{"peer_id": "…"}` | UI already picked files; see `send_paths` |
| `peers.send_paths` | `{"peer_id":"…","paths":["C:\\a.txt"]}` | send these files/folders to a peer |
| `peers.send_text` | `{"peer_id":"…","text":"…"}` | send text |
| `staged.add` | `{"paths":["C:\a.txt"]}` | queue files until the user picks a device |
| `staged.clear` | — | forget the queued files |
| `peers.send_staged` | `{"peer_id":"…"}` | send the queued files |
| `transfers.pause` | `{"id":"…"}` | pause transfer |
| `transfers.resume` | `{"id":"…"}` | resume / retry |
| `transfers.cancel` | `{"id":"…"}` | cancel |
| `transfers.dismiss` | `{"id":"…"}` | remove finished row |
| `transfers.open` | `{"id":"…"}` | open file / reveal folder in Explorer |
| `transfers.clear_finished` | — | remove all finished rows |
| `history.open` | `{"id":"…"}` | open received file |
| `history.show` | `{"id":"…"}` | reveal in Explorer |
| `history.resend` | `{"id":"…"}` | re-send (opens UI peer pick) → same as `peers.send_paths` with stored paths; daemon replies `{"ok":true,"data":{"title":"…","paths":[…]}}` so the UI can check the dialog flow |
| `history.clear` | — | clear history |
| `incoming.respond` | `{"accept":true,"trust":false}` | answer the pending incoming request |
| `invite.respond` | `{"accept":true}` | answer the pending Wi-Fi Direct invite |
| `text.close` | — | close received-text notification state |
| `settings.set` | `{"key":"theme","value":2}` | set one setting; reply with settings + possibly `"warning"` |
| `settings.choose_save_dir` | — | daemon opens native folder picker (rfd) and returns the choice |
| `settings.open_save_dir` | — | open save folder in Explorer |
| `settings.reset` | — | reset all settings |
| `settings.open_logs` | — | open logs folder |
| `trusted.remove` | `{"id":"…"}` | forget trusted device |
| `identity.regenerate` | — | new key (daemon restarts itself or re-inits) |
| `firewall.fix` | — | run firewall repair, returns new firewall status |
| `radio.refresh` | — | re-apply radio settings now |
| `dialog.pick_files` | `{"folders":false,"multiple":true}` | daemon opens the native picker; reply `{"ok":true,"data":{"paths":["C:\\a.txt"]}}` (empty list = cancelled) |
| `dialog.pick_folder` | — | native folder picker; reply `{"ok":true,"data":{"path":"C:\\shared"}}` (`path` null = cancelled) |
| `copy_text` | `{"text":"…"}` | copy to clipboard (daemon uses arboard) |

`settings.set` keys (mirror `sharee_core::settings`):
`device_name`, `receive_mode` (int 0..3), `save_dir`, `auto_accept_trusted`, `ask_save_location`,
`open_folder_when_done`, `conflict_policy` (0 keep both, 1 replace, 2 skip), `copy_text_to_clipboard`,
`lan_enabled`, `ble_enabled`, `wifi_direct_enabled`, `bluetooth_transfer_enabled`,
`preferred_link` (0 auto, 1 lan, 2 wifi direct), `tcp_port` (int), `parallel_streams`,
`chunk_size_mib`, `compression`, `bandwidth_limit_mbs`, `require_code_for_new`,
`notifications`, `notification_sound`, `launch_at_startup`, `start_minimized`,
`close_to_tray`, `theme` (0 system, 1 light, 2 dark), `explorer_menu`, `log_level`,
`history_days`.

## Daemon → UI events

```json
{"event":"state","data":{ …snapshot… }}
{"event":"show","data":{}}     // bring the window to the front
{"event":"quit","data":{}}     // the engine is quitting: close the window
{"event":"toast","data":{"message":"Copied","error":false}}
{"event":"log","data":{"line":"…"}}          // optional, dev builds
```

### Snapshot schema (`state`)

```json
{
  "device": {"name":"Desktop-oil2f0u","id":"5d2a…","fingerprint":"5D2A 20CD …","port":47798,"version":"0.1.0"},
  "peers": [{
    "id":"…","name":"Laptop","initials":"L","status":"Ready to send","lan":true,"ble":true,
    "direct":false,"bt":false,"receiving":false,"trusted":true,"busy":false,"signal":3
  }],
  "scanning": true,
  "radio_status": "Bluetooth: on  ·  Wi-Fi Direct: supported",
  "banner": "", "banner_fix": false,
  "active_count": 1,
  "transfers": [{
    "id":"…","incoming":false,"title":"photos.zip","peer":"Laptop","link":"LAN",
    "state":"Sending","detail":"42.1 MB of 128.4 MB","progress":0.33,"indeterminate":false,
    "active":true,"done":false,"failed":false,"paused":false,"can_pause":true,"code":""
  }],
  "history": [{
    "id":"…","incoming":true,"title":"photos.zip","peer":"Laptop","when":"2 hours ago",
    "size":"128.4 MB","ok":true,"status":"Received","can_open":true,"can_resend":false
  }],
  "trusted": [{"id":"…","name":"Laptop","fingerprint":"5D2A 20CD …","added":"12/08"}],
  "settings": {
    "device_name":"Desktop-oil2f0u","receive_mode":3,"receive_detail":"Anyone on the network can send",
    "save_dir":"D:\\shared","auto_accept_trusted":true,"ask_save_location":false,
    "open_folder_when_done":false,"conflict_policy":0,"copy_text_to_clipboard":true,
    "lan_enabled":true,"ble_enabled":true,"wifi_direct_enabled":true,
    "bluetooth_transfer_enabled":false,"preferred_link":0,"tcp_port":47798,
    "parallel_streams":0,"chunk_size_mib":1,"compression":"auto","bandwidth_limit_mbs":0,
    "require_code_for_new":false,"notifications":true,"notification_sound":true,
    "launch_at_startup":true,"start_minimized":false,"close_to_tray":true,
    "theme":0,"explorer_menu":true,"log_level":"info","history_days":365,
    "firewall_status":"Allowed","firewall_ok":true
  },
  "incoming": null,
  "incoming": {
    "peer":"Laptop","initials":"L","title":"3 files (128 MB)","detail":"From Laptop",
    "names":"photos.zip, notes.txt, clip.mp4","text":"","code":"123456",
    "trusted":false,"need_code":true,"queue":"+2 more waiting"
  },
  "text": null,
  "text": {"from":"Laptop","body":"https://example.com"},
  "invite": null,
  "invite": {"peer":"Laptop"}
}
```

`incoming`, `text` and `invite` are `null` when no dialog should show.
`peers[].signal` = 0..4 bars, `-1` = unknown.

The daemon owns the OS integration: Windows notifications with Accept/Decline,
Explorer "Send with Sharee" menu points, autostart, firewall, single-instance
handling and the tray icon. The Flutter window is just another consumer
and may be closed/reopened freely while the daemon keeps running.
