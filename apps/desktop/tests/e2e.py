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


def main():
    start(['Xvfb', ':99', '-screen', '0', '1400x1000x24'])
    time.sleep(0.5)
    start(['openbox'], env={'DISPLAY': ':99'})  # a window manager, so closing the window works like on a desktop
    start(['bun', 'run', 'mock/mock-xbox.ts'], env={'MOCK_PORT': str(MOCK_PORT)}, cwd=os.path.join(ROOT, 'tools', 'protocol-test'), log=os.path.join(OUT, 'mock.log'))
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

        print('Layout at phone size')
        d.set_window_size(390, 844)
        time.sleep(0.5)
        for v in ['playing', 'pads', 'consoles']:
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

        print('Unplugging the controller')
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
        subprocess.run(['wmctrl', '-c', 'ZeroPad'], env={**os.environ, 'DISPLAY': ':99'})
        time.sleep(2.5)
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
