# ZeroPad

Use any controller on your Xbox — PlayStation, Steam Controller, Switch Pro and more — with keybinds,
touchpads, gyro and controller extras. ZeroPad connects through Xbox Remote Play with the video kept
at the lowest quality and never shown, so it works like a plain controller connection.

Status: early development.

- `tools/protocol-test` — step 1: a test program that checks how the Xbox behaves. Results so far:
  sessions without video are refused; the lowest-quality hidden video (~0.5 Mbit/s) works with
  controller input, rumble and game info.
