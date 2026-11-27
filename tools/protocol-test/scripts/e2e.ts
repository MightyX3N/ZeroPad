// End-to-end test: runs the real test program and page in Chrome against the mock Xbox,
// with a fake controller, and clicks through every test like a user would.
// Run: bun run test:e2e   (needs Google Chrome; CHROME_PATH to override)

import { spawn, ChildProcess } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import puppeteer, { Page } from 'puppeteer-core'

const CHROME = process.env.CHROME_PATH || '/usr/bin/google-chrome'
const ROOT = path.resolve(import.meta.dir, '..')
const OUT = path.join(ROOT, 'build', 'e2e')
fs.mkdirSync(OUT, { recursive: true })

const procs: ChildProcess[] = []
function run(cmd: string, args: string[], env: Record<string, string>, tag: string) {
    const p = spawn(cmd, args, { cwd: ROOT, env: { ...process.env, ...env } })
    p.stdout.on('data', (d) => process.stdout.write(`[${tag}] ${d}`))
    p.stderr.on('data', (d) => process.stdout.write(`[${tag}!] ${d}`))
    procs.push(p)
    return p
}
async function waitHttp(url: string, ms = 15000) {
    const end = Date.now() + ms
    while (Date.now() < end) { try { await fetch(url); return } catch { await new Promise((r) => setTimeout(r, 200)) } }
    throw new Error('timeout waiting for ' + url)
}
let failures = 0
function check(ok: boolean, what: string) { console.log((ok ? '  PASS ' : '  FAIL ') + what); if (!ok) failures++ }
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

// A fake standard-mapping controller the page sees through navigator.getGamepads().
const FAKE_PAD = `
  (() => {
    const mk = (i) => ({ id: 'ZeroPad Fake Pad ' + i + ' (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)', index: i, connected: true, mapping: 'standard', timestamp: 0,
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, touched: false, value: 0 })), axes: [0, 0, 0, 0],
      vibrationActuator: { type: 'dual-rumble', playEffect: () => Promise.resolve('complete') } })
    window.__pads = [mk(0), null, null, null]
    navigator.getGamepads = () => window.__pads
    window.__press = (pad, btn, v) => { const p = window.__pads[pad]; p.buttons[btn] = { pressed: v > 0, touched: v > 0, value: v }; p.timestamp++ }
    window.__axis = (pad, ax, v) => { window.__pads[pad].axes[ax] = v }
    window.__addPad = () => { window.__pads[1] = mk(1); window.dispatchEvent(Object.assign(new Event('gamepadconnected'), { gamepad: window.__pads[1] })) }
  })();`

async function text(page: Page, sel: string) { return page.$eval(sel, (e) => (e as HTMLElement).innerText) }
async function clickText(page: Page, label: string) {
    const ok = await page.evaluate((label) => {
        const b = Array.from(document.querySelectorAll('button')).find((x) => x.textContent?.trim() === label && !(x as HTMLButtonElement).disabled) as HTMLButtonElement | undefined
        if (b) { b.click(); return true } return false
    }, label)
    if (!ok) throw new Error('button not found or disabled: ' + label)
}
async function waitFor(page: Page, fn: string, ms = 20000) {
    try {
        await page.waitForFunction(fn, { timeout: ms, polling: 200 })
    } catch (e) {
        const diag = await page.evaluate(() => document.getElementById('log')?.textContent?.split('\n').slice(-40).join('\n')).catch(() => '')
        console.log('--- waiting failed for: ' + fn + '\n--- page log tail:\n' + diag)
        throw e
    }
}

async function runOne(page: Page, mode: 'none' | 'hidden' | 'low' | 'shown', expectFail = false) {
    await page.evaluate((m) => (document.querySelector(`button[data-mode="${m}"]`) as HTMLButtonElement).click(), mode)
    if (expectFail) {
        await waitFor(page, `document.getElementById('runPanel').innerText.includes('did not accept')`)
        const shown = await page.$eval('#runError', (e) => (e as HTMLElement).innerText)
        check(shown.includes('did not accept'), `test ${mode}: refusal shown to the user in a visible message`)
        await clickText(page, 'Stop this test')
        await waitFor(page, `!window.__zeropad.running`)
        await page.screenshot({ path: path.join(OUT, 'refused.png'), fullPage: true })
        return
    }
    await waitFor(page, `window.__zeropad.running && window.__zeropad.running.res.handshake && window.__zeropad.running.res.inputOpen`)
    await waitFor(page, `window.__zeropad.running.res.connection === 'connected'`)
    const cardRunning = await page.$eval(`button[data-mode="${mode}"]`, (e) => (e.parentElement as HTMLElement).innerText)
    check(cardRunning.includes('running…') && !cardRunning.includes('failed'), `test ${mode}: its card says running, not failed`)
    // Press A, move the stick, pull RT — like a user testing the controller.
    await sleep(800)
    await page.evaluate(() => { (window as any).__press(0, 0, 1); (window as any).__axis(0, 0, 0.9); (window as any).__press(0, 7, 0.8) })
    await sleep(400)
    await page.evaluate(() => { (window as any).__press(0, 0, 0); (window as any).__axis(0, 0, 0); (window as any).__press(0, 7, 0) })
    await waitFor(page, `window.__zeropad.running.res.rumbleCount > 0`)
    await waitFor(page, `window.__zeropad.running.res.framesSent > 10`) // stats tick after the network exchange
    const panel = await text(page, '#runPanel')
    check(/Rumble from Xbox\s+\d+ reports/.test(panel) && /triggers up to 70%/.test(panel), `test ${mode}: rumble incl. trigger rumble shown`)
    check(panel.includes('Mock Game'), `test ${mode}: running game shown`)
    check(/Video arriving\s+(yes|no)/.test(panel), `test ${mode}: video row present`)
    const res = await page.evaluate(() => (window as any).__zeropad.running.res)
    check(mode === 'none' ? !res.videoTrack : res.videoTrack, `test ${mode}: video track ${mode === 'none' ? 'absent' : 'received'}`)
    check(res.audioTrack, `test ${mode}: audio track received`)
    check(res.framesSent > 10, `test ${mode}: controller updates sent (${res.framesSent})`)
    const holder = await page.$eval('#streamHolder', (e) => ({ shown: e.classList.contains('show'), video: !!e.querySelector('video') }))
    check(mode === 'shown' ? holder.shown && holder.video : !holder.shown && !holder.video, `test ${mode}: video element ${mode === 'shown' ? 'shown' : 'not created'}`)

    // Answer the questions by clicking, like the user.
    await page.evaluate(() => (document.querySelector('button[data-q="reacted"][data-v="Yes"]') as HTMLButtonElement).click())
    await page.evaluate(() => (document.querySelector('button[data-q="slot"][data-v="Player 2"]') as HTMLButtonElement).click())
    if (mode === 'shown') {
        await page.evaluate(() => (window as any).__addPad())
        await clickText(page, 'Add second controller')
        await sleep(300)
        await page.evaluate(() => { (window as any).__press(1, 1, 1) })
        await sleep(400)
        await page.evaluate(() => { (window as any).__press(1, 1, 0) })
        await page.evaluate(() => (document.querySelector('button[data-q="secondPad"][data-v="Yes"]') as HTMLButtonElement).click())
    }
    const pressed = await page.$eval('button[data-q="reacted"][data-v="Yes"]', (e) => e.getAttribute('aria-pressed'))
    check(pressed === 'true', `test ${mode}: answer button stays pressed after stats updates`)
    await page.screenshot({ path: path.join(OUT, `run-${mode}.png`), fullPage: true })
    await clickText(page, 'Stop this test')
    await waitFor(page, `!window.__zeropad.running`)
    const cardAfter = await page.$eval(`button[data-mode="${mode}"]`, (e) => (e.parentElement as HTMLElement).innerText)
    check(cardAfter.includes('✓ done'), `test ${mode}: card says done after stopping`)
}

async function main() {
    const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'zeropad-e2e-'))
    run('bun', ['run', 'mock/mock-xbox.ts'], { MOCK_PORT: '4100' }, 'mock')
    const APP_BIN = process.env.E2E_APP_BIN   // test a compiled build instead of the source
    run(APP_BIN || 'bun', APP_BIN ? [] : ['run', 'src/server.ts'], { ZEROPAD_PORT: '3999', ZEROPAD_MOCK: 'http://127.0.0.1:4100', ZEROPAD_NO_BROWSER: '1', ZEROPAD_DATA_DIR: dataDir }, 'app')
    await waitHttp('http://127.0.0.1:4100/mock/report')
    await waitHttp('http://127.0.0.1:3999/api/auth/status')

    const browser = await puppeteer.launch({
        executablePath: CHROME, headless: true,
        args: ['--no-sandbox', '--disable-features=WebRtcHideLocalIpsWithMdns', '--autoplay-policy=no-user-gesture-required'],
    })
    try {
        const page = await browser.newPage()
        const errors: string[] = []
        page.on('pageerror', (e) => errors.push(String(e)))
        await page.evaluateOnNewDocument(FAKE_PAD)
        await page.setViewport({ width: 1280, height: 900 })
        await page.goto('http://localhost:3999/', { waitUntil: 'load' })

        console.log('Sign-in and console list')
        await waitFor(page, `document.getElementById('authPillText').innerText.startsWith('Signed in')`)
        await waitFor(page, `document.getElementById('consoleBody').innerText.includes('Mock Xbox')`)
        check(true, 'signed in and console listed')
        await waitFor(page, `document.getElementById('padList').innerText.includes('ZeroPad Fake Pad')`)
        await page.evaluate(() => (window as any).__press(0, 0, 1)); await sleep(100)
        const padOn = await page.$eval('#padList .b.on', (e) => e.textContent).catch(() => '')
        await page.evaluate(() => (window as any).__press(0, 0, 0))
        check(padOn === 'A', 'controller shown with live button state')
        await page.screenshot({ path: path.join(OUT, 'start.png'), fullPage: true })

        for (const mode of ['none', 'hidden', 'shown', 'low'] as const) {
            console.log('Test ' + mode)
            await runOne(page, mode)
        }

        console.log('Mock Xbox report')
        const rep: any = await (await fetch('http://127.0.0.1:4100/mock/report')).json()
        check(rep.sessionsStarted === 4 && rep.msalTokens === 4, 'four sessions started, console sign-in sent each time')
        check(rep.offers.length === 4 && rep.offers[0].hasVideo === false && rep.offers[1].hasVideo && rep.offers[2].hasVideo && rep.offers[3].hasVideo, 'test A offered no video; B, C and D offered video')
        check(rep.offers[3].videoBitrate === 500 && rep.offers[1].videoBitrate === 0, 'test D asked for 500 kbit/s video; B asked for no limit')
        check(rep.offers[3].deviceOs === 'android' && rep.offers[1].deviceOs === 'windows', 'test D reported a phone (smallest stream); B reported Windows')
        check(rep.offers.every((o: any) => o.hasAudio), 'every offer asked for audio')
        check(rep.buttonsSeen.includes('A@0'), 'Xbox received A from player 1')
        check(rep.buttonsSeen.includes('B@1'), 'Xbox received B from the second controller (player 2 slot)')
        check(rep.maxLeftStickX > 20000 && rep.maxRightTrigger > 40000, 'stick and trigger values arrived')
        check(rep.gamepadIndexes.includes(0) && rep.gamepadIndexes.includes(1), 'both controller slots used')
        check(rep.controlMessages.some((m: any) => m.message === 'authorizationRequest'), 'control channel authorised')
        check(rep.controlMessages.some((m: any) => m.message === 'gamepadChanged' && m.gamepadIndex === 1 && m.wasAdded), 'second controller announced to Xbox')
        check(rep.deleted === 4, 'every session closed when the test was stopped')
        fs.writeFileSync(path.join(OUT, 'mock-report.json'), JSON.stringify(rep, null, 2))

        console.log('Xbox service unreachable')
        // Kill the mock: starting a test must fail with a clear message instead of hanging.
        procs[0].kill(); await sleep(500)
        await page.evaluate(() => (document.querySelector('button[data-mode="none"]') as HTMLButtonElement).click())
        await waitFor(page, `document.getElementById('runError') && document.getElementById('runError').innerText.length > 0`)
        const err = await page.$eval('#runError', (e) => (e as HTMLElement).innerText)
        check(/refused to start a session/.test(err), 'unreachable service gives a clear error: ' + err.substring(0, 80))
        await clickText(page, 'Stop this test')
        await waitFor(page, `!window.__zeropad.running`)

        console.log('Results')
        await clickText(page, 'Save results')
        await waitFor(page, `document.getElementById('saveMsg').innerText.startsWith('Saved')`)
        const saved = fs.readFileSync(path.join(dataDir, 'zeropad-test-results.txt'), 'utf8')
        check(/PC candidates: \d+× host/.test(saved) && /Xbox candidates: \d+× host/.test(saved), 'network candidates recorded')
        check(saved.includes('Test A') && saved.includes('Xbox reacted=Yes') && saved.includes('second PC controller=Yes'), 'results file saved with answers')
        fs.writeFileSync(path.join(OUT, 'results.txt'), saved)

        await page.setViewport({ width: 390, height: 844 })
        await sleep(300)
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth)
        check(!overflow, 'no sideways scrolling at phone width')
        await page.screenshot({ path: path.join(OUT, 'phone.png'), fullPage: true })
        await page.setViewport({ width: 1280, height: 900 })

        check(errors.length === 0, 'no page errors' + (errors.length ? ': ' + errors.join(' | ') : ''))
        await page.close()
    } finally {
        await browser.close()
        procs.forEach((p) => p.kill())
    }

    // A console that refuses offers without video: test A must say so clearly.
    console.log('Console that refuses no-video offers')
    run('bun', ['run', 'mock/mock-xbox.ts'], { MOCK_PORT: '4101', MOCK_REQUIRE_VIDEO: '1' }, 'mock2')
    run(process.env.E2E_APP_BIN || 'bun', process.env.E2E_APP_BIN ? [] : ['run', 'src/server.ts'], { ZEROPAD_PORT: '3998', ZEROPAD_MOCK: 'http://127.0.0.1:4101', ZEROPAD_NO_BROWSER: '1', ZEROPAD_DATA_DIR: dataDir }, 'app2')
    await waitHttp('http://127.0.0.1:4101/mock/report')
    await waitHttp('http://127.0.0.1:3998/api/auth/status')
    const b2 = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ['--no-sandbox', '--disable-features=WebRtcHideLocalIpsWithMdns'] })
    try {
        const page = await b2.newPage()
        await page.evaluateOnNewDocument(FAKE_PAD)
        await page.goto('http://localhost:3998/')
        await waitFor(page, `document.getElementById('consoleBody').innerText.includes('Mock Xbox')`)
        await runOne(page, 'none', true)
        await runOne(page, 'hidden')
        const saved = await page.evaluate(() => document.getElementById('resultsText')!.innerText)
        check(/Test A[\s\S]*offer accepted: no answer/.test(saved) && saved.includes('mock requires video'), 'refused offer and the Xbox reason recorded in results')

        console.log('Firefox')
        const ff = await b2.newPage()
        await ff.setUserAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:161.0) Gecko/20100101 Firefox/161.0')
        await ff.goto('http://localhost:3998/')
        await waitFor(ff, `document.getElementById('consoleBody').innerText.includes('Mock Xbox')`)
        const ffState = await ff.evaluate(() => ({
            disabled: Array.from(document.querySelectorAll('button[data-mode]')).every((b) => (b as HTMLButtonElement).disabled),
            edge: !!document.querySelector('#runWarn [data-open-edge]'),
        }))
        check(ffState.disabled && ffState.edge, 'Firefox: tests blocked with an Open in Edge button')
    } finally {
        await b2.close()
        procs.forEach((p) => p.kill())
    }

    console.log(failures === 0 ? '\nALL PASSED' : `\n${failures} FAILED`)
    process.exit(failures === 0 ? 0 : 1)
}

main().catch((e) => { console.error(e); procs.forEach((p) => p.kill()); process.exit(1) })
