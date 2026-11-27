# ZeroPad

Use any controller on your Xbox — PlayStation, Steam Controller (2015 and 2026), Switch Pro and more.
ZeroPad connects through Xbox Remote Play with the video kept at the lowest quality (~0.5 Mbit/s)
and never shown, so it works like a plain controller connection.

Status: early test builds. See [Releases](https://github.com/MightyX3N/ZeroPad/releases).

## What works now (step 2)

- Sign in with a code at microsoft.com/link, list your consoles, connect, auto-connect on start.
- Controllers on this computer become Xbox players 1–4 in the order they were connected
  (read with SDL3, including the Steam Controller 2026 without Steam).
- Rumble from the game goes back to the controller.
- Now playing: game name, picture and time played.
- Copies of a Steam Controller made by SteamlessController are ignored, so one controller = one player.
- The app can be used with a controller (D-pad + A/B) while not connected.

## Layout

| Path | What |
| --- | --- |
| `crates/zeropad-core` | Xbox sign-in, Remote Play session (WebRTC), controller input protocol |
| `crates/zeropad-pads` | Controllers via SDL3, keybind engine |
| `crates/zeropad-cli` | `zeropad-cli signin / consoles / connect` |
| `apps/desktop` | Desktop app (Tauri) for Windows, macOS and Linux |
| `tools/protocol-test` | Step 1 test program and the mock Xbox used by all tests |

## Tests

```
cargo test -p zeropad-core -p zeropad-pads          # protocol + controllers (SDL virtual pads)
python3 apps/desktop/tests/e2e.py                   # the real app against the mock Xbox
(cd tools/protocol-test && bun run test:e2e)        # protocol test program
```

The protocol follows [xbox-xcloud-player](https://github.com/unknownskl/xbox-xcloud-player) and
[xal-node](https://github.com/unknownskl/xal-node) by Jim Kroon (MIT), confirmed on a real Xbox Series X.
