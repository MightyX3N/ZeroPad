"""End-to-end test of the ZeroPad desktop app, used like a real user would.

Runs the real app (tauri-driver + WebKitWebDriver, under Xvfb) against the mock Xbox, holds a
virtual controller through the app's own SDL code (ZEROPAD_TEST_PAD_PORT), and checks:
navigating with the controller, connecting, input reaching the Xbox, rumble, the game name and
picture, disconnecting, auto-connect on the next start, and layout at phone and desktop sizes.

Run from the repo root:  python3 apps/desktop/tests/e2e.py
"""
import json, os, shutil, socket, subprocess, sys, tempfile, time, urllib.request
from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.common.options import ArgOptions

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
APP = os.environ.get('ZEROPAD_APP', os.path.join(ROOT, 'target', 'debug', 'zeropad'))
OUT = os.path.join(ROOT, 'target', 'e2e')
os.makedirs(OUT, exist_ok=True)
MOCK_PORT, PAD_PORT, DRIVER_PORT = 4300, 4310, 4444
procs = []
failures = 0


def check(ok, what):
    global failures
    print(('  PASS ' if ok else '  FAIL ') + what, flush=True)
    if not ok:
        failures += 1


def start(cmd, env=None, cwd=None, log=None):
    p = subprocess.Popen(cmd, env={**os.environ, **(env or {})}, cwd=cwd, stdout=open(log, 'w') if log else subprocess.DEVNULL, stderr=subprocess.STDOUT)
    procs.append(p)
    return p


def mock_report():
    return json.load(urllib.request.urlopen(f'http://127.0.0.1:{MOCK_PORT}/mock/report'))


def pad(cmd):
    socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(cmd.encode(), ('127.0.0.1', PAD_PORT))
    time.sleep(0.05)


def press(button, hold=0.12):
    pad(f'button {button} 1'); time.sleep(hold); pad(f'button {button} 0'); time.sleep(0.15)


def wait(driver, fn, what, timeout=30):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        try:
            last = fn()
            if last:
                return last
        except Exception as e:  # element not there yet
            last = e
        time.sleep(0.2)
    driver.save_screenshot(os.path.join(OUT, 'failed.png'))
    raise AssertionError(f'timed out waiting for {what} (last: {last}); page text:\n' + driver.find_element(By.TAG_NAME, 'body').text)


def text(driver):
    return driver.execute_script('return document.body.innerText')


def pill(driver):
    return driver.execute_script("return document.getElementById('pillText').textContent")


def session(data_dir):
    env = {'DISPLAY': ':99', 'ZEROPAD_MOCK': f'http://127.0.0.1:{MOCK_PORT}', 'ZEROPAD_DATA_DIR': data_dir,
           'ZEROPAD_TEST_PAD_PORT': str(PAD_PORT), 'RUST_LOG': 'info,webrtc=warn,rtc=warn,rtc_ice=warn'}
    drv = start(['tauri-driver', '--port', str(DRIVER_PORT)], env=env, log=os.path.join(OUT, 'app.log'))
    for _ in range(50):
        try:
            socket.create_connection(('127.0.0.1', DRIVER_PORT), 0.2).close(); break
        except OSError:
            time.sleep(0.2)
    opts = ArgOptions()
    opts.set_capability('browserName', 'wry')
    opts.set_capability('tauri:options', {'application': APP})
    d = webdriver.Remote(command_executor=f'http://127.0.0.1:{DRIVER_PORT}', options=opts)
    return d, drv


def js(d, code):
    return d.execute_script(code)


def click_text(d, text_, scope='document'):
    """Clicks the visible button whose text is exactly `text_`, like a user would."""
    ok = js(d, f"const b = [...{scope}.querySelectorAll('button')].find(b => b.offsetParent && b.textContent.trim() === {json.dumps(text_)}); if (b) b.click(); return !!b")
    if not ok:
        raise AssertionError(f'no button {text_!r}; page:\n' + text(d))
    time.sleep(0.4)


def keys_tab(d, sub):
    js(d, "document.querySelector('#tabs button[data-view=\"keys\"]').click()")
    time.sleep(0.3)
    js(d, f"document.querySelector('[data-act=\"k-tab\"][data-v=\"{sub}\"]').click()")
    time.sleep(0.4)


def editing(d):
    return js(d, "return document.getElementById('pname').value")


def keybinds(d):
    print('Steam Controller (2026) plugged in: touchpads, stick touch, gyro')
    pad('attach Test_Steam_Controller 28de 1302 22 2 1')
    js(d, "document.querySelector('#tabs button[data-view=\"pads\"]').click()")
    wait(d, lambda: 'Test Steam Controller' in text(d), 'steam controller listed')
    keys_tab(d, 'buttons')
    click_text(d, 'P2 · Test Steam Controller')
    wait(d, lambda: editing(d) == 'Steam Controller', 'steam controller default profile')
    check('Right stick top' in text(d) and 'Left grip' in text(d) and 'R4' in text(d), 'stick-top touch, grip touch and paddles can be bound')
    pad('button 18 1')
    wait(d, lambda: js(d, "return document.querySelector('.bind[data-input=\"right-stick-touch\"]').classList.contains('on')"), 'stick touch lights up')
    check(True, 'touching the right stick top lights it up in the list')
    pad('button 18 0')
    d.save_screenshot(os.path.join(OUT, '6-keys-buttons.png'))

    print('Bind a control by pressing it: left grip → Y')
    click_text(d, 'Find a control by pressing it')
    wait(d, lambda: js(d, "return document.getElementById('picker').open"), 'find dialog')
    time.sleep(0.5)
    pad('button 21 1')
    wait(d, lambda: 'Left grip does' in js(d, "return document.getElementById('pickerTitle').textContent"), 'picker for the pressed control', timeout=5)
    pad('button 21 0')
    click_text(d, 'Y', "document.getElementById('picker')")
    wait(d, lambda: js(d, "return document.querySelector('[data-key=\"b-left-grip-touch\"]').textContent.trim()") == 'Y', 'binding shown')
    pad('button 21 1'); time.sleep(0.3); pad('button 21 0'); time.sleep(0.4)
    check('Y@1' in mock_report()['buttonsSeen'], 'gripping the left grip presses Y on the Xbox (player 2)')

    print('Touchpads: left = D-pad when pressed, with a haptic click')
    keys_tab(d, 'touchpads')
    check(js(d, "return document.querySelector('[data-key=\"mode0-d-pad\"]').getAttribute('aria-pressed')") == 'true', 'left touchpad is a D-pad by default')
    check(js(d, "return document.querySelector('[data-key=\"mode1-stick-swipe\"]').getAttribute('aria-pressed')") == 'true', 'right touchpad swipes the camera by default')
    check('Haptic strength' in text(d), 'haptics settings shown')
    js(d, "window.__flashes = 0; new MutationObserver(m => m.forEach(x => { if (x.target.classList.contains('go')) window.__flashes++ })).observe(document.getElementById('view-keys'), {subtree: true, attributes: true, attributeFilter: ['class']})")
    pad('touch 0 1 0.5 0.05')
    wait(d, lambda: js(d, "return document.querySelector('.tpad[data-tpad=\"0\"] .finger').style.display") == 'block', 'finger shown on the left touchpad')
    before = 'DPadUp@1' in mock_report()['buttonsSeen']
    check(not before, 'touching alone does not press the D-pad')
    pad('button 17 1'); time.sleep(0.4)
    check('DPadUp@1' in mock_report()['buttonsSeen'], 'pressing the top of the left touchpad = D-pad up on the Xbox')
    check(js(d, 'return window.__flashes') >= 1, 'a haptic click was played when pressing down')
    pad('button 17 0'); pad('touch 0 0 0.5 0.05')
    d.save_screenshot(os.path.join(OUT, '7-keys-touchpads.png'))

    print('Right touchpad swipe turns the camera, with ticks')
    flashes = js(d, 'return window.__flashes')
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    for i in range(40):  # a finger sliding right at about 1.5 touchpad widths per second
        sock.sendto(f'touch 1 1 {0.2 + i * 0.015:.3f} 0.5'.encode(), ('127.0.0.1', PAD_PORT))
        time.sleep(0.01)
    time.sleep(0.3)
    check(mock_report()['maxRightStickX'] > 10000, f"swiping right moves the right stick right ({mock_report()['maxRightStickX']})")
    check(js(d, 'return window.__flashes') > flashes, 'ticks played while swiping')
    flashes = js(d, 'return window.__flashes')
    for i in range(40):  # thumb resting on the pad: tiny sensor jitter only
        sock.sendto(f'touch 1 1 {0.785 + (0.0015 if i % 2 else -0.0015):.4f} 0.5'.encode(), ('127.0.0.1', PAD_PORT))
        time.sleep(0.01)
    time.sleep(0.3)
    check(js(d, 'return window.__flashes') == flashes, f"a resting thumb does not vibrate ({js(d, 'return window.__flashes') - flashes} extra)")
    check('Game dead zone fix' in text(d) and 'trackball' not in text(d), 'dead zone fix shown, no trackball')
    pad('touch 1 0 0.8 0.5')

    print('Gyro: aim with the right stick while the thumb rests on it')
    keys_tab(d, 'gyro')
    click_text(d, 'Right stick (aim)')
    check(js(d, "return document.querySelector('[data-key=\"gwhen-while-held\"]').getAttribute('aria-pressed')") == 'true', 'on while holding by default')
    check('Right stick top' in text(d), 'held control is the right stick top')
    urllib.request.urlopen(urllib.request.Request(f'http://127.0.0.1:{MOCK_PORT}/mock/reset', method='POST')).read()
    check(mock_report()['maxRightStickX'] == 0, 'mock counters reset')
    pad('gyro 0 0 0')
    pad('button 18 1')
    pad('gyro 0 -1.2 0')
    wait(d, lambda: 'Gyro is on right now' in text(d), 'gyro live indicator')
    time.sleep(0.3)
    gx = mock_report()['maxRightStickX']
    check(gx > 20000, f'turning the controller aims right on the Xbox ({gx})')
    pad('button 18 0'); pad('gyro 0 0 0')
    d.save_screenshot(os.path.join(OUT, '8-keys-gyro.png'))

    print('Gyro on/off with any button')
    click_text(d, 'Turn on/off with')
    click_text(d, 'Right stick top')
    wait(d, lambda: js(d, "return document.getElementById('picker').open"), 'control picker')
    time.sleep(0.5)
    pad('button 16 1'); time.sleep(0.1); pad('button 16 0')  # right touchpad press
    wait(d, lambda: js(d, "return document.querySelector('[data-key=\"ginput\"]').textContent.trim()") == 'Right touchpad press', 'toggle control chosen by pressing it')
    check(True, 'toggle control chosen by pressing it on the controller')

    print('Per-game profile switches in while the game runs')
    click_text(d, 'Make a copy')
    wait(d, lambda: editing(d) == 'Steam Controller copy', 'copy in use')
    click_text(d, 'Same as all games')
    click_text(d, 'Steam Controller', "document.getElementById('picker')")
    wait(d, lambda: editing(d) == 'Steam Controller', 'game profile in use while playing')
    check('In Mock Game' in text(d), 'game row shows the game name')

    print('Sticks')
    keys_tab(d, 'sticks')
    js(d, "const c = document.querySelector('[data-key=\"swap\"]'); c.click()")
    time.sleep(0.5)
    check(js(d, "return document.querySelector('[data-key=\"swap\"]').checked"), 'swap sticks saved')
    d.save_screenshot(os.path.join(OUT, '9-keys-sticks.png'))


def show_video(d):
    print('Show video: tap, picture and sound on this device, better stream, hide')
    js(d, "document.querySelector('#tabs button[data-view=\"playing\"]').click()")
    time.sleep(0.4)
    sessions = mock_report()['sessionsStarted']
    click_text(d, 'Show video')
    check(js(d, "return !document.getElementById('video').hidden"), 'video covers the screen')
    can = js(d, "return typeof window.VideoDecoder === 'function'")
    if can:
        wait(d, lambda: js(d, 'return window.__zpVideo.frames') > 10, 'video frames decoded', timeout=40)
        check(True, 'the game picture is decoded and drawn')
        wait(d, lambda: 'Good picture' in js(d, "return document.getElementById('vinfo').textContent"), 'good stream', timeout=40)
        check(mock_report()['sessionsStarted'] == sessions + 1 and mock_report()['offers'][-1]['videoBitrate'] == 8000, 'reconnected once with the sharp stream')
        f0 = js(d, 'return window.__zpVideo.frames'); time.sleep(1.5)
        check(js(d, 'return window.__zpVideo.frames') - f0 > 15, 'picture keeps coming on the good stream')
        d.save_screenshot(os.path.join(OUT, '11-video.png'))
        press(0, 0.3)
        time.sleep(0.5)
        check(any(b.startswith('A@') for b in mock_report()['buttonsSeen']), 'controller still plays while the video shows')
    else:
        wait(d, lambda: 'can’t show the video' in js(d, "return document.getElementById('vmsg').textContent"), 'no-decoder message')
        check(True, 'this web view has no video decoder: says so plainly (Linux WebKitGTK)')
    js(d, "document.getElementById('vhide').click()")
    time.sleep(0.8)
    check(js(d, "return document.getElementById('video').hidden"), 'Hide video goes back to Now playing')
    check('connected' in pill(d), 'still connected after hiding the video')


def keybinds_not_connected(d, data_dir):
    print('Keybinds without a game: the usual profile is back')
    keys_tab(d, 'buttons')
    wait(d, lambda: editing(d) == 'Steam Controller copy', 'profile for all games after disconnect')
    store = json.load(open(os.path.join(data_dir, 'profiles.json')))
    games = list(store['by_game'].values())
    check(len(games) == 1 and games[0]['name'] == 'Mock Game' and games[0]['by_kind'].get('steam-controller') == 'Steam Controller', 'per-game choice saved')
    sc = next(p for p in store['profiles'] if p['name'] == 'Steam Controller')
    check(sc['buttons'].get('left-grip-touch') == 'Y' and sc['gyro']['output'] == 'right-stick' and sc['swap_sticks'], 'edits saved to the profile')
    check(sc['gyro']['activation'] == {'when': 'toggle', 'input': 'touchpad2-click'}, 'gyro toggle saved')

    print('Rename')
    el = d.find_element(By.ID, 'pname')
    el.clear(); el.send_keys('My Steam')
    click_text(d, 'Rename')
    wait(d, lambda: editing(d) == 'My Steam', 'renamed')
    check(json.load(open(os.path.join(data_dir, 'profiles.json')))['by_kind']['steam-controller'] == 'My Steam', 'controller type follows the rename')

    print('Bind with the controller only: open the picker, move with the stick, press A')
    js(d, "document.querySelector('[data-key=\"b-right-paddle1\"]').click()")
    wait(d, lambda: js(d, "return document.getElementById('picker').open"), 'binding picker')
    time.sleep(0.5)
    pad('axis 0 -32767'); time.sleep(0.15); pad('axis 0 0'); time.sleep(0.2)
    focused = js(d, 'return document.activeElement.textContent.trim()')
    check(focused == 'D-pad right', f'stick moves focus in the picker ({focused!r})')
    press(0)
    wait(d, lambda: js(d, "return document.querySelector('[data-key=\"b-right-paddle1\"]').textContent.trim()") == 'D-pad right', 'bound with A')
    check(True, 'R4 bound to D-pad right with the controller alone')

    print('Steam running tip')
    steam_dir = tempfile.mkdtemp(prefix='fake-steam-')
    shutil.copy('/bin/sleep', os.path.join(steam_dir, 'steam'))
    fake = start([os.path.join(steam_dir, 'steam'), '60'])
    wait(d, lambda: 'Steam is running' in text(d), 'steam tip', timeout=10)
    check(True, 'tip shown while Steam runs')
    d.save_screenshot(os.path.join(OUT, '10-steam-tip.png'))
    fake.terminate(); fake.wait()
    wait(d, lambda: 'Steam is running' not in text(d), 'tip gone', timeout=10)


def main():
    start(['Xvfb', ':99', '-screen', '0', '1400x1000x24'])
    time.sleep(0.5)
    start(['openbox'], env={'DISPLAY': ':99'})  # a window manager, so closing the window works like on a desktop
    start(['bun', 'run', 'mock/mock-xbox.ts'], env={'MOCK_PORT': str(MOCK_PORT), 'MOCK_MEDIA': '1'}, cwd=os.path.join(ROOT, 'tools', 'protocol-test'), log=os.path.join(OUT, 'mock.log'))
    time.sleep(2)
    data_dir = tempfile.mkdtemp(prefix='zeropad-e2e-')
    # First start: auto-connect off, so the user connects by hand.
    json.dump({'auto_connect': False}, open(os.path.join(data_dir, 'settings.json'), 'w'))

    d, drv = session(data_dir)
    try:
        d.set_window_size(1280, 860)
        print('Start, signed in (test mode), console listed')
        wait(d, lambda: 'Mock Xbox' in text(d) and pill(d) == 'Not connected', 'console on Now playing')
        d.save_screenshot(os.path.join(OUT, '0-start.png'))
        check('Connect' in text(d), 'Connect button shown')

        print('Controller appears as player 1')
        pad('attach Test_DualSense 054c 0ce6')
        wait(d, lambda: 'Test DualSense' in text(d), 'controller listed')
        slot = d.execute_script("return document.querySelector('#view-playing .slot').textContent")
        check(slot == 'P1', f'controller is player 1 ({slot})')
        d.save_screenshot(os.path.join(OUT, '1-not-connected.png'))

        print('Navigate with the controller and press A on Connect')
        for _ in range(8):
            press(12)  # D-pad down
            if d.execute_script('return document.activeElement && document.activeElement.dataset.act') == 'connect':
                break
        focused = d.execute_script('return document.activeElement.textContent.trim()')
        check(focused == 'Connect', f'D-pad moves focus to Connect ({focused!r})')
        press(0)  # A
        wait(d, lambda: 'connected' in pill(d) and 'Connecting' not in pill(d), 'connected', timeout=45)
        check(True, 'connected after pressing A on the controller')

        print('Now playing')
        wait(d, lambda: 'Mock Game' in text(d), 'game name from title service')
        img = d.find_element(By.CSS_SELECTOR, '.cover img').get_attribute('src')
        check(img.startswith('data:image/svg+xml'), 'game picture shown')
        wait(d, lambda: 'min' in d.execute_script("return document.querySelector('[data-live=played]').textContent"), 'played time')
        wait(d, lambda: 'Connected in' in text(d), 'connection details')
        d.save_screenshot(os.path.join(OUT, '2-connected.png'))

        print('Controller input reaches the Xbox')
        before = mock_report()['gamepadFrames']
        press(0, 0.3)          # A
        pad('axis 0 32767'); time.sleep(0.3); pad('axis 0 0')
        pad('axis 5 32767'); time.sleep(0.3); pad('axis 5 0')
        time.sleep(0.5)
        r = mock_report()
        check(r['gamepadFrames'] > before, 'frames arrive at the Xbox')
        check('A@0' in r['buttonsSeen'], 'A arrives as player 1')
        check(r['maxLeftStickX'] > 30000 and r['maxRightTrigger'] > 60000, 'stick and trigger arrive at full range')
        check(r['vibrationsSent'] >= 1, 'Xbox sent rumble (delivered to the controller)')
        check(r['offers'][-1]['videoBitrate'] == 500 and r['offers'][-1]['deviceOs'] == 'android', 'smallest video asked for')
        check(d.execute_script("return [...document.querySelectorAll('button')].filter(b => b.offsetParent && b.textContent.trim() === 'Connect').length") == 0, 'no Connect button while connected')

        print('While connected, the controller does not move around the app')
        d.execute_script('document.activeElement && document.activeElement.blur()')
        press(12); press(12)
        check(d.execute_script('return document.activeElement === document.body'), 'D-pad goes to the Xbox, not the app')

        print('Controllers and Consoles screens')
        d.find_element(By.CSS_SELECTOR, '#tabs button[data-view="pads"]').click()
        wait(d, lambda: 'Player order' in text(d) and 'Test DualSense' in text(d), 'controllers screen')
        check('DualSense' in text(d), 'controller type shown')
        d.save_screenshot(os.path.join(OUT, '3-controllers.png'))
        d.find_element(By.CSS_SELECTOR, '#tabs button[data-view="consoles"]').click()
        wait(d, lambda: 'Your consoles' in text(d), 'consoles screen')
        check('connected' in text(d) and 'Disconnect' in text(d), 'active console marked')
        d.save_screenshot(os.path.join(OUT, '4-consoles.png'))

        keybinds(d)
        show_video(d)

        print('Layout at phone size')
        d.set_window_size(390, 844)
        time.sleep(0.5)
        for v in ['playing', 'pads', 'keys', 'consoles']:
            d.execute_script(f'document.querySelector(\'#tabs button[data-view="{v}"]\').click()')
            time.sleep(0.3)
            over = d.execute_script('return document.documentElement.scrollWidth - window.innerWidth')
            check(over <= 0, f'{v}: no sideways scrolling at phone width ({over}px)')
            d.save_screenshot(os.path.join(OUT, f'5-phone-{v}.png'))
        d.set_window_size(1280, 860)

        print('Disconnect')
        d.execute_script('document.querySelector(\'#tabs button[data-view="consoles"]\').click()')
        time.sleep(0.3)
        d.execute_script("[...document.querySelectorAll('button')].find(b => b.offsetParent && b.textContent.trim() === 'Disconnect').click()")
        wait(d, lambda: pill(d) == 'Not connected', 'disconnected')
        time.sleep(0.5)
        check(mock_report()['deleted'] >= 1, 'session closed on the Xbox')

        keybinds_not_connected(d, data_dir)

        print('Unplugging the controllers')
        pad('detach')
        pad('detach')
        d.execute_script('document.querySelector(\'#tabs button[data-view="playing"]\').click()')
        wait(d, lambda: 'No controller found' in text(d), 'controller removed from list')

        print('Turn auto-connect on')
        d.execute_script('document.querySelector(\'#tabs button[data-view="consoles"]\').click()')
        time.sleep(0.3)
        d.execute_script("const b = document.querySelector('input[data-act=auto]'); if (!b.checked) b.click()")
        time.sleep(0.5)
        saved = json.load(open(os.path.join(data_dir, 'settings.json')))
        check(saved.get('auto_connect') is True and saved.get('last_console') == 'F4000000MOCK0001', 'settings saved')
    finally:
        try:
            d.quit()
        except Exception:
            pass
        drv.terminate(); drv.wait()
        time.sleep(1)

    print('Next start connects by itself')
    sessions_before = mock_report()['sessionsStarted']
    d, drv = session(data_dir)
    try:
        wait(d, lambda: 'connected' in pill(d) and 'Connecting' not in pill(d), 'auto-connected', timeout=45)
        check(mock_report()['sessionsStarted'] == sessions_before + 1, 'auto-connect started one session')
        deleted_before = mock_report()['deleted']
        # Close the window like a user (the window manager's close button).
        # (Retried while the window manager hasn't picked the window up yet.)
        end = time.time() + 10
        while time.time() < end and mock_report()['deleted'] != deleted_before + 1:
            r = subprocess.run(['wmctrl', '-c', 'ZeroPad'], env={**os.environ, 'DISPLAY': ':99'}, capture_output=True)
            if r.returncode == 0:
                for _ in range(15):
                    if mock_report()['deleted'] == deleted_before + 1:
                        break
                    time.sleep(0.2)
            else:
                time.sleep(0.5)
        check(mock_report()['deleted'] == deleted_before + 1, 'closing the window ends the session on the Xbox')
    finally:
        try:
            d.quit()
        except Exception:
            pass
        drv.terminate(); drv.wait()
        time.sleep(1.5)

    print('\nALL PASSED' if failures == 0 else f'\n{failures} FAILED')
    return failures


if __name__ == '__main__':
    code = 1
    try:
        code = main()
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(5)
            except Exception:
                p.kill()
    sys.exit(1 if code else 0)
