# ZeroPad protocol test (step 1)

A small program that connects to your Xbox over Remote Play and checks the things ZeroPad depends on:

- **Test A:** does the Xbox accept a session with **no video at all**?
- **Test B:** the fallback — video arrives but is never decoded or shown.
- **Test C:** a normal session with video, to compare against.

For each test it records whether the controller on your PC reaches the Xbox, whether rumble and
trigger rumble come back, the network round trip, how much video/audio data arrives, and what game
the Xbox reports. It also asks you a few yes/no questions (did the Xbox react, did a normal Xbox
controller work at the same time, which player were you).

## How to run it

1. Turn on your Xbox and make sure **Settings → Devices & connections → Remote features** is on.
2. Connect your controller to the PC (USB or Bluetooth).
3. Unzip and start `ZeroPad-ProtocolTest.exe`. Windows may warn that the program is unknown —
   choose *More info → Run anyway*. A window opens and your browser opens `http://localhost:3000`.
   Use **Edge or Chrome** (Firefox maps many controllers differently).
4. Press **Sign in with Microsoft**, go to microsoft.com/link and enter the code shown. Use the
   account that is signed in on the Xbox.
5. Pick your Xbox, then run Test A, B and C. Watch the TV while you press buttons, answer the
   questions, then press **Stop this test**.
6. Press **Save results**. The file `zeropad-test-results.txt` is saved next to the program.
   Send it over (or press **Copy results** and paste it).

Keep the black program window open while testing; close it to stop.

Your sign-in is saved in `zeropad-signin.json` next to the program so you don't have to sign in
again. Delete that file (or press *Sign out*) to remove it.

## For developers

```
bun install
bun run start        # build the page and run the program
bun run test:e2e     # full test in headless Chrome against the mock Xbox with a fake controller
bun run dist         # single-file builds for Windows, Linux and macOS in dist/
```

`ZEROPAD_MOCK=http://127.0.0.1:4000` points the program at the mock Xbox (`bun run mock`) instead
of Microsoft. `ZEROPAD_PORT`, `ZEROPAD_DATA_DIR` and `ZEROPAD_NO_BROWSER` are also read.

What the test changes compared with the original player (see `src/web/player`):

- `video_mode` option: `none` leaves video out of the WebRTC offer, `hidden` receives it but never
  attaches it to an element, `shown` is the normal behaviour.
- Controller updates are sent every 16 ms on their own. The original only sends them together with
  rendered video frames, which never happens without video.
- Hooks for rumble, server metadata, title info and the handshake so the page can report them.
