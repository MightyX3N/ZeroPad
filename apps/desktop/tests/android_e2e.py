#!/usr/bin/env python3
"""End-to-end test of the ZeroPad Android app on an emulator, as a user would use it.

Installs the debug APK, starts it against the mock Xbox (on this computer, reached from the
emulator as 10.0.2.2), holds virtual controllers through the app's own SDL code (UDP test hook,
forwarded into the emulator), and drives the app's WebView over Chrome DevTools:

  - the app starts, the Rust core runs, sign-in (test mode) and the console list load
  - SDL works inside the Android app: a controller appears as player 1
  - controller-only navigation, A on Connect connects (WebRTC from Android)
  - buttons, sticks and triggers reach the Xbox; Now playing shows the game
  - Keybinds: a Steam Controller (2026)-shaped pad, its touch controls light up
  - no sideways scrolling, portrait and landscape; screenshots of every screen
  - Disconnect; the Android back button does not kill a session by surprise

Needs: adb with one emulator running, bun (for the mock), `pip install websocket-client`.
"""
import base64
import json
import os
import socket
import subprocess
import sys
import time
import urllib.request

import websocket

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
APK = os.environ.get('ZEROPAD_APK') or os.path.join(
    ROOT, 'apps/desktop/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk')
OUT = os.path.join(ROOT, 'target', 'android-e2e')
PKG = 'io.github.mightyx3n.zeropad'
MOCK_PORT, PAD_PORT, CDP_PORT = 4300, 4310, 9333
failures = 0


def check(ok, what):
    global failures
    print(('  PASS ' if ok else '  FAIL ') + what, flush=True)
    if not ok:
        failures += 1


def adb(*args, check_=True):
    r = subprocess.run(['adb', *args], capture_output=True, text=True, timeout=300)
    if check_ and r.returncode != 0:
        raise RuntimeError(f'adb {" ".join(args)}: {r.stderr or r.stdout}')
    return r.stdout


def mock_report():
    return json.load(urllib.request.urlopen(f'http://127.0.0.1:{MOCK_PORT}/mock/report'))


def pad(cmd):
    socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(cmd.encode(), ('127.0.0.1', PAD_PORT))
    time.sleep(0.08)


def press(button, hold=0.15):
    pad(f'button {button} 1'); time.sleep(hold); pad(f'button {button} 0'); time.sleep(0.25)


class Page:
    """The app's WebView, over Chrome DevTools."""

    def __init__(self):
        self.ws = None
        self.n = 0

    def connect(self, timeout=90):
        end = time.time() + timeout
        last = None
        while time.time() < end:
            try:
                socks = [l.split()[-1].lstrip('@') for l in adb('shell', 'cat', '/proc/net/unix').splitlines() if 'webview_devtools_remote' in l]
                if socks:
                    adb('forward', f'tcp:{CDP_PORT}', f'localabstract:{socks[-1]}')
                    pages = json.load(urllib.request.urlopen(f'http://127.0.0.1:{CDP_PORT}/json', timeout=5))
                    pages = [p for p in pages if p.get('type') == 'page']
                    if pages:
                        self.ws = websocket.create_connection(pages[0]['webSocketDebuggerUrl'], timeout=30, suppress_origin=True)
                        return
            except Exception as e:
                last = e
            time.sleep(1)
        raise RuntimeError(f'no WebView to debug: {last}')

    def call(self, method, **params):
        self.n += 1
        self.ws.send(json.dumps({'id': self.n, 'method': method, 'params': params}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get('id') == self.n:
                if 'error' in m:
                    raise RuntimeError(m['error'])
                return m['result']

    def js(self, expr):
        r = self.call('Runtime.evaluate', expression=f'(() => {{ {expr} }})()', returnByValue=True, awaitPromise=True)
        if 'exceptionDetails' in r:
            raise RuntimeError(r['exceptionDetails'].get('exception', {}).get('description', r['exceptionDetails']))
        return r['result'].get('value')

    def text(self):
        return self.js('return document.body.innerText')

    def shot(self, name):
        data = self.call('Page.captureScreenshot', format='png')['data']
        with open(os.path.join(OUT, name), 'wb') as f:
            f.write(base64.b64decode(data))

    def click_text(self, t, scope='document'):
        ok = self.js(f"const b = [...{scope}.querySelectorAll('button')].find(b => b.offsetParent && b.textContent.trim() === {json.dumps(t)}); if (b) b.click(); return !!b")
        if not ok:
            raise AssertionError(f'no button {t!r}; page:\n' + self.text())
        time.sleep(0.5)

    def tab(self, v):
        self.js(f"document.querySelector('#tabs button[data-view=\"{v}\"]').click()")
        time.sleep(0.6)


def device_shot(name):
    """The whole phone screen (status bar included), to see the app sits clear of it."""
    png = subprocess.run(['adb', 'exec-out', 'screencap', '-p'], capture_output=True, timeout=60).stdout
    with open(os.path.join(OUT, name), 'wb') as f:
        f.write(png)


def wait(fn, what, timeout=40):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        try:
            last = fn()
            if last:
                return last
        except Exception as e:
            last = e
        time.sleep(0.3)
    raise AssertionError(f'timed out waiting for {what} (last: {last})')


def pill(p):
    return p.js("return document.getElementById('pillText').textContent")


def no_sideways(p, label):
    for v in ['playing', 'pads', 'keys', 'consoles']:
        p.tab(v)
        over = p.js('return document.documentElement.scrollWidth - window.innerWidth')
        check(over <= 0, f'{label} {v}: no sideways scrolling ({over}px)')
        p.shot(f'{label}-{v}.png')


def main():
    os.makedirs(OUT, exist_ok=True)
    mock = subprocess.Popen(['bun', 'run', 'mock/mock-xbox.ts'], cwd=os.path.join(ROOT, 'tools', 'protocol-test'),
                            env={**os.environ, 'MOCK_PORT': str(MOCK_PORT), 'MOCK_HOST': '0.0.0.0', 'MOCK_MEDIA': '1'},
                            stdout=open(os.path.join(OUT, 'mock.log'), 'w'), stderr=subprocess.STDOUT)
    logcat = None
    try:
        time.sleep(2)
        print('Install and start the app')
        adb('install', '-r', '-g', APK)
        adb('shell', 'pm', 'clear', PKG)
        # Test controller hook: host UDP → emulator.
        adb('emu', 'redir', 'add', f'udp:{PAD_PORT}:{PAD_PORT}', check_=False)
        adb('logcat', '-c', check_=False)
        logcat = subprocess.Popen(['adb', 'logcat', '-v', 'time'], stdout=open(os.path.join(OUT, 'logcat.txt'), 'w'), stderr=subprocess.STDOUT)
        adb('shell', 'am', 'start', '-W', '-n', f'{PKG}/.MainActivity',
            '--es', 'zeropad_mock', f'http://10.0.2.2:{MOCK_PORT}', '--es', 'zeropad_test_pad_port', str(PAD_PORT))
        p = Page()
        p.connect()
        size = p.js('return [window.innerWidth, window.innerHeight]')
        print('  WebView size', size)

        wait(lambda: 'Mock Xbox' in p.text() and pill(p) == 'Not connected', 'console on Now playing', timeout=90)
        check(True, 'app starts on Android, signed in (test mode), console listed')
        p.shot('0-start.png')
        device_shot('device-portrait.png')
        log = open(os.path.join(OUT, 'logcat.txt')).read()
        check('controllers unavailable' not in log, 'SDL started inside the Android app')

        print('Controller appears as player 1')
        pad('attach Test_DualSense 054c 0ce6')
        wait(lambda: 'Test DualSense' in p.text(), 'controller listed')
        check(p.js("return document.querySelector('#view-playing .slot').textContent") == 'P1', 'controller is player 1')

        print('Navigate with the controller and press A on Connect')
        for _ in range(10):
            press(12)
            if p.js('return document.activeElement && document.activeElement.dataset.act') == 'connect':
                break
        check(p.js('return document.activeElement.textContent.trim()') == 'Connect', 'D-pad moves focus to Connect')
        press(0)
        wait(lambda: 'connected' in pill(p) and 'Connecting' not in pill(p), 'connected', timeout=60)
        check(True, 'connected to the Xbox from Android after pressing A')
        wait(lambda: 'Mock Game' in p.text(), 'game name')
        check(True, 'Now playing shows the game')
        p.shot('1-connected.png')

        print('Controller input reaches the Xbox')
        before = mock_report()['gamepadFrames']
        press(0, 0.3)
        pad('axis 0 32767'); time.sleep(0.3); pad('axis 0 0')
        pad('axis 5 32767'); time.sleep(0.3); pad('axis 5 0')
        time.sleep(0.6)
        r = mock_report()
        check(r['gamepadFrames'] > before, 'frames arrive at the Xbox')
        check('A@0' in r['buttonsSeen'], 'A arrives as player 1')
        check(r['maxLeftStickX'] > 30000 and r['maxRightTrigger'] > 60000, 'stick and trigger arrive at full range')

        print('Keybinds with a Steam Controller (2026)-shaped pad')
        pad('attach Test_Steam_Controller 28de 1302 22 2 1')
        p.tab('pads')
        wait(lambda: 'Test Steam Controller' in p.text(), 'steam controller listed')
        p.tab('keys')
        p.click_text('P2 · Test Steam Controller')
        wait(lambda: p.js("return document.getElementById('pname').value") == 'Steam Controller', 'steam profile')
        pad('button 18 1')
        wait(lambda: p.js("return document.querySelector('.bind[data-input=\"right-stick-touch\"]').classList.contains('on')"), 'stick touch lights up')
        check(True, 'right stick top touch lights up in the keybind list')
        pad('button 18 0')
        p.js("document.querySelector('[data-act=\"k-tab\"][data-v=\"touchpads\"]').click()")
        time.sleep(0.5)
        pad('touch 0 1 0.5 0.1')
        wait(lambda: p.js("return document.querySelector('.tpad[data-tpad=\"0\"] .finger').style.display") == 'block', 'finger shown')
        check(True, 'touchpad finger shown live')
        pad('touch 0 0 0.5 0.1')
        p.shot('2-keys-touchpads.png')

        print('Show video: picture and sound on the phone, sharper stream, hide')
        p.tab('playing')
        sessions = mock_report()['sessionsStarted']
        p.click_text('Show video')
        check(p.js("return !document.getElementById('video').hidden"), 'video covers the screen')
        check(p.js("return typeof window.VideoDecoder === 'function' && typeof window.AudioDecoder === 'function'"), 'Android WebView has video and audio decoders')
        wait(lambda: p.js('return window.__zpVideo.frames') > 10, 'video frames decoded', timeout=60)
        check(True, 'the game picture is decoded and drawn')
        wait(lambda: 'Good picture' in p.js("return document.getElementById('vinfo').textContent"), 'good stream', timeout=60)
        r = mock_report()
        check(r['sessionsStarted'] == sessions + 1 and r['offers'][-1]['videoBitrate'] == 8000, 'reconnected once with the sharp stream')
        f0 = p.js('return window.__zpVideo.frames'); time.sleep(2)
        fps = (p.js('return window.__zpVideo.frames') - f0) / 2
        check(fps > 15, f'picture keeps coming ({fps:.0f} fps)')
        check(p.js('return window.__zpVideo.audioFrames') > 20, 'game sound decoded')
        varied = p.js("const c = document.getElementById('vcanvas'); const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; const s = new Set(); for (let i = 0; i < d.length; i += 4 * 997) s.add(d[i] >> 5 << 6 | d[i+1] >> 5 << 3 | d[i+2] >> 5); return s.size")
        check(varied > 4, f'the canvas shows a real picture ({varied} colours sampled)')
        device_shot('device-video.png')
        press(0, 0.3); time.sleep(0.5)
        check(any(b.startswith('A@') for b in mock_report()['buttonsSeen']), 'controller still plays while the video shows')
        p.js("document.getElementById('vhide').click()")
        time.sleep(1)
        check(p.js("return document.getElementById('video').hidden"), 'Hide video goes back to Now playing')

        print('Layout: portrait and landscape')
        no_sideways(p, 'portrait')
        adb('shell', 'settings', 'put', 'system', 'accelerometer_rotation', '0')
        adb('shell', 'settings', 'put', 'system', 'user_rotation', '1')
        time.sleep(3)
        w, h = p.js('return [window.innerWidth, window.innerHeight]')
        check(w > h, f'landscape ({w}x{h})')
        no_sideways(p, 'landscape')
        device_shot('device-landscape.png')
        adb('shell', 'settings', 'put', 'system', 'user_rotation', '0')
        time.sleep(3)
        check(pill(p).startswith('Connected') or 'connected' in pill(p), 'still connected after rotating')

        print('Android back button keeps the session')
        deleted_before_back = mock_report()['deleted']
        adb('shell', 'input', 'keyevent', 'KEYCODE_BACK')
        time.sleep(2)
        check(adb('shell', 'pidof', PKG, check_=False).strip() != '', 'app still running after Back')
        check(mock_report()['deleted'] == deleted_before_back, 'Xbox session still open after Back')
        adb('shell', 'am', 'start', '-W', '-n', f'{PKG}/.MainActivity')
        time.sleep(2)

        print('Disconnect')
        p2 = Page(); p2.connect()
        wait(lambda: 'connected' in pill(p2) and 'Connecting' not in pill(p2), 'still connected when reopened')
        check(True, 'reopening shows the running session')
        p2.tab('playing')
        deleted = mock_report()['deleted']
        p2.click_text('Disconnect')
        wait(lambda: pill(p2) == 'Not connected', 'disconnected')
        wait(lambda: mock_report()['deleted'] > deleted, 'session ended on the Xbox', timeout=15)
        check(True, 'Disconnect ends the session on the Xbox')
        pad('detach'); pad('detach')
    finally:
        if logcat:
            logcat.terminate()
        mock.terminate()
    log = open(os.path.join(OUT, 'logcat.txt')).read()
    check('FATAL EXCEPTION' not in log and 'panicked' not in log, 'no crash or Rust panic in the log')
    print('ALL PASSED' if failures == 0 else f'{failures} FAILED')
    sys.exit(1 if failures else 0)


if __name__ == '__main__':
    main()
