// ZeroPad protocol test — the page.
// Runs three Remote Play sessions (no video / hidden video / shown video), sends the PC's
// controller to the Xbox and records what happens, so the open questions in the plan get
// real answers from a real console.

import xCloudPlayer, { VideoMode } from './player/player'
import ApiClient, { Console } from './player/apiclient'
import Gamepad from './player/input/gamepad'

// ---------- small helpers ----------
const $ = (id: string) => document.getElementById(id) as HTMLElement
function esc(s: any) { return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c] as string)) }
const logLines: string[] = []
function log(...args: any[]) {
    const t = new Date().toISOString().substring(11, 23)
    const line = `[${t}] ` + args.map((a) => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')
    logLines.push(line)
    if (logLines.length > 800) logLines.shift()
    const el = $('log'); if (el) el.textContent = logLines.join('\n')
    console.log(line)
}
function sleep(ms: number) { return new Promise((r) => setTimeout(r, ms)) }

const api = new ApiClient({ host: window.location.origin })
// Reports itself as a phone, which makes the Xbox pick its smallest stream (720p), for Test D.
const apiLow = new ApiClient({ host: window.location.origin, force_1080p: false })
const LOW_VIDEO_KBPS = 500

// ---------- 1. sign in ----------
let signedIn = false
let gamertag = ''
async function refreshAuth() {
    let s: any
    try { s = await (await fetch('/api/auth/status')).json() } catch { s = { state: 'error', error: 'The test program is not running. Start it again.' } }
    const body = $('signinBody')
    const dot = $('authDot'), pill = $('authPillText')
    const wasSignedIn = signedIn
    signedIn = s.state === 'signed-in'
    gamertag = s.gamertag || ''
    $('n1').classList.toggle('done', signedIn)
    dot.className = 'dot ' + (signedIn ? 'ok' : s.state === 'error' ? 'bad' : 'warn')
    if (s.state === 'signed-in') {
        pill.textContent = 'Signed in' + (gamertag ? ' as ' + gamertag : '') + (s.mock ? ' (mock)' : '')
        body.innerHTML = `<div class="row"><span>Signed in${gamertag ? ' as <b>' + esc(gamertag) + '</b>' : ''}.</span><button type="button" id="signOutBtn">Sign out</button></div>`
        $('signOutBtn').onclick = async () => { await fetch('/api/auth/signout', { method: 'POST' }); refreshAuth() }
    } else if (s.state === 'waiting') {
        pill.textContent = 'Waiting for sign-in'
        body.innerHTML = `<div>Open <a href="${esc(s.url)}" target="_blank" rel="noopener">${esc(s.url)}</a> (on this PC or your phone) and enter this code:</div>
            <div class="code">${esc(s.code)}</div><div class="muted">This page continues by itself when you're done.</div>`
    } else if (s.state === 'starting') {
        pill.textContent = 'Starting…'
        body.textContent = 'Checking saved sign-in…'
    } else {
        pill.textContent = 'Not signed in'
        body.innerHTML = `${s.error ? '<div class="warnbox">' + esc(s.error) + '</div>' : ''}<button type="button" class="primary" id="signInBtn">Sign in with Microsoft</button>`
        $('signInBtn').onclick = async () => { $('signInBtn').setAttribute('disabled', ''); await fetch('/api/auth/start', { method: 'POST' }); refreshAuth() }
    }
    if (signedIn && !wasSignedIn) loadConsoles()
    if (!signedIn) { $('consoleBody').textContent = 'Sign in first.'; $('consoleBody').className = 'muted' }
    setTimeout(refreshAuth, signedIn ? 10000 : 1500)
}

// ---------- 2. consoles ----------
let consoles: Console[] = []
let selectedConsole = ''
async function loadConsoles() {
    const body = $('consoleBody')
    body.className = ''
    body.textContent = 'Looking for your consoles…'
    try {
        const r: any = await api.getConsoles()
        consoles = r.results || []
        log('Consoles:', consoles.map((c) => `${c.deviceName} (${c.consoleType}, ${c.powerState})`).join(', ') || 'none')
    } catch (e: any) {
        log('Could not load consoles', e)
        body.innerHTML = `<div class="warnbox">Could not load your consoles.</div><button type="button" id="reloadConsoles">Try again</button>`
        $('reloadConsoles').onclick = loadConsoles
        return
    }
    if (!selectedConsole && consoles.length > 0) {
        selectedConsole = (consoles.find((c) => c.powerState === 'On') || consoles[0]).serverId
    }
    renderConsoles()
}
function renderConsoles() {
    const body = $('consoleBody')
    if (consoles.length === 0) {
        body.innerHTML = `<div class="warnbox">No consoles found on this account. Check remote features are on, then try again.</div><button type="button" id="reloadConsoles">Try again</button>`
        $('reloadConsoles').onclick = loadConsoles
        $('n2').classList.remove('done')
        return
    }
    body.innerHTML = `<ul class="list">${consoles.map((c) => `
        <li class="item ${c.serverId === selectedConsole ? 'sel' : ''}">
          <span class="dot ${c.powerState === 'On' ? 'ok' : 'warn'}"></span>
          <div class="grow"><b>${esc(c.deviceName)}</b><div class="muted">${esc(c.consoleType)} · ${esc(c.powerState)}</div></div>
          <button type="button" data-id="${esc(c.serverId)}" ${c.serverId === selectedConsole ? 'aria-pressed="true" disabled' : ''}>${c.serverId === selectedConsole ? 'Selected' : 'Use this one'}</button>
        </li>`).join('')}</ul>
        <div class="row" style="margin-top: 10px"><button type="button" id="reloadConsoles">Refresh</button></div>`
    body.querySelectorAll('button[data-id]').forEach((b) => (b as HTMLElement).onclick = () => { selectedConsole = (b as HTMLElement).dataset.id || ''; renderConsoles() })
    $('reloadConsoles').onclick = loadConsoles
    $('n2').classList.toggle('done', !!selectedConsole)
    renderTests()
}

// ---------- 3. controllers on this PC ----------
const BTN_NAMES = ['A', 'B', 'X', 'Y', 'LB', 'RB', 'LT', 'RT', 'View', 'Menu', 'LS', 'RS', '↑', '↓', '←', '→', 'Home']
function renderPads() {
    const pads = Array.from(navigator.getGamepads ? navigator.getGamepads() : []).filter(Boolean) as globalThis.Gamepad[]
    const list = $('padList')
    $('n3').classList.toggle('done', pads.length > 0)
    if (pads.length === 0) {
        if (!list.dataset.empty) { list.innerHTML = '<li class="muted">No controller yet. Press any button on it.</li>'; list.dataset.empty = '1' }
    } else {
        delete list.dataset.empty
        list.innerHTML = pads.map((p) => `
          <li class="item"><div class="grow"><b>${esc(p.id.replace(/\(.*?Vendor.*?\)/, '').trim() || 'Controller')}</b>
            <div class="muted">Browser slot ${p.index} · ${p.mapping === 'standard' ? 'standard layout' : '<span style="color: var(--warn)">non-standard layout — use Edge or Chrome</span>'}</div>
            <div class="btns" style="margin-top: 8px">${BTN_NAMES.map((n, i) => `<span class="b ${p.buttons[i] && p.buttons[i].value > 0.1 ? 'on' : ''}">${n}</span>`).join('')}</div></div></li>`).join('')
    }
    requestAnimationFrame(renderPads)
}
const isFirefox = /Firefox\//.test(navigator.userAgent)
function browserCheck() {
    if (!isFirefox) return
    const html = `<div class="warnbox">This is Firefox. Firefox reads controllers differently and hides this PC's network address, so the test only works in <b>Edge</b> or Chrome.
        <div class="row" style="margin-top: 10px"><button type="button" class="primary" data-open-edge>Open this test in Edge</button></div></div>`
    $('browserWarn').innerHTML = html
    $('runWarn').innerHTML = html
    document.querySelectorAll('[data-open-edge]').forEach((b) => (b as HTMLElement).onclick = () => fetch('/api/open-edge', { method: 'POST' }))
}


// ---------- Remote Play exchange helpers ----------
function sdpOfferBody(sdp: string) {
    return {
        messageType: 'offer', sdp, requestId: '1',
        configuration: {
            chatConfiguration: { bytesPerSample: 2, expectedClipDurationMs: 20, format: { codec: 'opus', container: 'webm' }, numChannels: 1, sampleFrequencyHz: 24000 },
            chat: { minVersion: 1, maxVersion: 1 }, control: { minVersion: 1, maxVersion: 3 }, input: { minVersion: 1, maxVersion: 9 },
            message: { minVersion: 1, maxVersion: 1 }, reliableinput: { minVersion: 9, maxVersion: 9 }, unreliableinput: { minVersion: 9, maxVersion: 9 },
        },
    }
}

// POST to /sdp or /ice, then poll GET until the Xbox has answered. The service answers
// 204 (not ready), or 200 with exchangeResponse (a JSON string) and/or errorDetails.
// An answer with neither yet is treated as "not ready" for a few tries.
async function exchange(stream: any, what: '/sdp' | '/ice', body: string, label: string, client: ApiClient): Promise<{ parsed: any; raw: string }> {
    const path = stream.getSessionPath() + what
    const post = await fetch(path, { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-MS-Device-Info': client.getDeviceInfo() }, body })
    log(`POST ${what} → ${post.status}`)
    if (!post.ok) throw new Error(`Sending the ${label} failed (${post.status}): ` + (await post.text()).substring(0, 300))
    const deadline = Date.now() + 20_000
    let emptyAnswers = 0
    while (Date.now() < deadline) {
        if (running?.stopped) throw new Error('Stopped')
        const r = await fetch(path, { headers: { 'X-MS-Device-Info': client.getDeviceInfo() } })
        const text = r.status === 204 ? '' : await r.text()
        if (r.status === 204) { await sleep(500); continue }
        log(`GET ${what} → ${r.status}: ${text.substring(0, 1500)}`)
        if (!r.ok) throw new Error(`The Xbox service answered the ${label} with an error (${r.status}): ` + text.substring(0, 300))
        let json: any = null
        try { json = JSON.parse(text) } catch { /* not JSON */ }
        if (json && typeof json.exchangeResponse === 'string') {
            let parsed: any = null
            try { parsed = JSON.parse(json.exchangeResponse) } catch { /* keep raw */ }
            return { parsed, raw: text }
        }
        const hasError = json && json.errorDetails && (json.errorDetails.code || json.errorDetails.message)
        if (hasError || ++emptyAnswers >= 6) return { parsed: null, raw: text }
        await sleep(500)
    }
    throw new Error(`The Xbox did not answer the ${label} within 20 seconds.`)
}

function waitIceGathering(pc: RTCPeerConnection, ms: number) {
    return new Promise<void>((resolve) => {
        if (pc.iceGatheringState === 'complete') return resolve()
        const done = () => { if (pc.iceGatheringState === 'complete') { pc.removeEventListener('icegatheringstatechange', done); resolve() } }
        pc.addEventListener('icegatheringstatechange', done)
        setTimeout(resolve, ms)
    })
}

function summariseCandidates(list: string[]) {
    const counts: Record<string, number> = {}
    for (const c of list) {
        if (!c || c.includes('end-of-candidates')) continue
        const type = (c.match(/ typ (\w+)/) || [])[1] || '?'
        const addr = c.split(' ')[4] || ''
        const kind = addr.endsWith('.local') ? 'hidden(.local)' : addr.includes(':') ? 'ipv6' : 'ipv4'
        const k = `${type}/${kind}`
        counts[k] = (counts[k] || 0) + 1
    }
    return Object.entries(counts).map(([k, n]) => `${n}× ${k}`).join(', ')
}

// ---------- 4. tests ----------
interface TestResult {
    mode: VideoMode
    startedAt: string
    steps: string[]
    sessionState: string
    sessionError: string
    sdpStatus: string
    channelVersions: string
    connection: string
    timeToConnectMs: number
    audioTrack: boolean
    videoTrack: boolean
    videoKbps: number
    audioKbps: number
    rttMs: number
    serverVideo: string
    handshake: boolean
    inputOpen: boolean
    framesSent: number
    rumbleCount: number
    rumbleMaxMain: number
    rumbleMaxTrigger: number
    titleInfo: string
    error: string
    rawSdpAnswer: string
    rawIceAnswer: string
    localCandidates: string
    remoteCandidates: string
    answers: { reacted?: string; coop?: string; slot?: string; secondPad?: string }
}
const TESTS: { mode: VideoMode; title: string; desc: string }[] = [
    { mode: 'none', title: 'Test A — no video at all', desc: 'Asks the Xbox for a session without any video. The key test.' },
    { mode: 'hidden', title: 'Test B — video received, not shown', desc: 'The fallback: video arrives but is never decoded or shown.' },
    { mode: 'shown', title: 'Test C — normal, with video', desc: 'Like the official app. Used to compare against A and B.' },
    { mode: 'low', title: 'Test D — lowest-quality video, not shown', desc: 'Like B, but asks for the smallest video (720p, ' + LOW_VIDEO_KBPS + ' kbit/s). Checks how cheap the fallback can be.' },
]
const results: Partial<Record<VideoMode, TestResult>> = {}
let running: { mode: VideoMode; player?: xCloudPlayer; stream?: any; timers: any[]; pads: Gamepad[]; res: TestResult; stopped: boolean } | null = null

function renderTests() {
    const ready = signedIn && !!selectedConsole && !isFirefox
    $('testCards').innerHTML = TESTS.map((t) => {
        const r = results[t.mode]
        const status = running?.mode === t.mode ? 'running…' : r ? (r.handshake && !r.error ? '✓ done' : '✗ failed') : ''
        return `<div class="test"><b>${t.title}</b><span class="muted">${t.desc}</span>
            ${status ? `<span class="muted">${status}</span>` : ''}
            <button type="button" class="${r ? '' : 'primary'}" data-mode="${t.mode}" ${!ready || running ? 'disabled' : ''}>${r ? 'Run again' : 'Start'}</button></div>`
    }).join('')
    $('testCards').querySelectorAll('button[data-mode]').forEach((b) => (b as HTMLElement).onclick = () => startTest((b as HTMLElement).dataset.mode as VideoMode))
    $('n4').classList.toggle('done', Object.keys(results).length === TESTS.length)
}

function newResult(mode: VideoMode): TestResult {
    return {
        mode, startedAt: new Date().toISOString(), steps: [], sessionState: '', sessionError: '', sdpStatus: '', channelVersions: '',
        connection: 'not started', timeToConnectMs: 0, audioTrack: false, videoTrack: false, videoKbps: 0, audioKbps: 0, rttMs: 0,
        serverVideo: '', handshake: false, inputOpen: false, framesSent: 0, rumbleCount: 0, rumbleMaxMain: 0, rumbleMaxTrigger: 0,
        titleInfo: '', error: '', rawSdpAnswer: '', rawIceAnswer: '', localCandidates: '', remoteCandidates: '', answers: {},
    }
}

function step(text: string) {
    if (!running) return
    running.res.steps.push(text)
    log('[' + running.mode + '] ' + text)
    renderRun()
}

async function startTest(mode: VideoMode) {
    if (running) return
    const res = newResult(mode)
    running = { mode, timers: [], pads: [], res, stopped: false }
    results[mode] = res
    renderTests()
    $('streamHolder').classList.toggle('show', mode === 'shown')
    $('streamHolder').innerHTML = ''
    const t0 = Date.now()
    renderRun()

    try {
        step('Asking the Xbox for a Remote Play session…')
        const client = mode === 'low' ? apiLow : api
        const stream: any = await client.startStream('home', selectedConsole)
        running.stream = stream
        step('Session created: ' + stream.getSessionId())

        // Poll the session state ourselves so a failure shows its reason.
        let msalSent = false
        let state = ''
        let badPolls = 0
        const deadline = Date.now() + 90_000
        while (!running.stopped) {
            let s: any
            try { s = await client.get(stream.getSessionPath() + '/state') } catch (e) { s = { state: 'unknown' } }
            if (!s || typeof s.state !== 'string') {
                // An error answer instead of a state, e.g. the session ended or the service is unreachable.
                badPolls++
                if (badPolls >= 5) throw new Error('Lost contact with the Xbox session: ' + JSON.stringify(s).substring(0, 300))
                await sleep(700)
                continue
            }
            badPolls = 0
            if (s.state !== state) {
                state = s.state
                res.sessionState = state
                step('Session state: ' + state)
            }
            if (state === 'ReadyToConnect' && !msalSent) {
                msalSent = true
                const lpt = await (await fetch('/api/msal')).text()
                await stream.sendMSALAuth(lpt)
                step('Sent console sign-in token')
            }
            if (state === 'Provisioned') break
            if (state === 'Failed' || state === 'Error') {
                res.sessionError = JSON.stringify(s.errorDetails || s)
                throw new Error('The session failed: ' + res.sessionError)
            }
            if (Date.now() > deadline) throw new Error('The Xbox did not get ready within 90 seconds. Is it on, with remote features enabled?')
            await sleep(700)
        }
        if (running.stopped) return

        running.timers.push(setInterval(() => { stream.sendKeepalive().catch(() => {}) }, 30_000))

        step('Setting up the connection (' + ({ none: 'offering NO video', hidden: 'video received but not shown', low: 'lowest-quality video, not shown', shown: 'video shown' } as Record<VideoMode, string>)[mode] + ')…')
        const player = new xCloudPlayer('streamHolder', { video_mode: mode, keyframe_interval: mode === 'shown' ? 5 : 0, video_bitrate: mode === 'low' ? LOW_VIDEO_KBPS : 0 })
        running.player = player

        player.onTrackReceived = (kind) => {
            if (kind === 'audio') res.audioTrack = true
            if (kind === 'video') res.videoTrack = true
            step('Receiving ' + kind + (kind === 'video' && (mode === 'hidden' || mode === 'low') ? ' (not decoded)' : ''))
        }
        player.onHandshake = () => {
            res.handshake = true
            step('Xbox answered the handshake')
            // Plug in player 1 shortly after the control channel is authorised.
            setTimeout(() => attachPad(0), 600)
        }
        player.onTitleInfo = (content) => {
            res.titleInfo = content
            step('Xbox reported what is running: ' + content.substring(0, 160))
        }
        player._channels.input.onOpened = () => { res.inputOpen = true; step('Input channel open') }
        player._channels.input.onServerMetadata = (w, h) => { res.serverVideo = w + '×' + h; renderRun() }
        player._channels.input.onVibration = (r) => {
            res.rumbleCount++
            res.rumbleMaxMain = Math.max(res.rumbleMaxMain, r.leftMotorPercent, r.rightMotorPercent)
            res.rumbleMaxTrigger = Math.max(res.rumbleMaxTrigger, r.leftTriggerMotorPercent, r.rightTriggerMotorPercent)
            renderRun()
        }
        player.onConnectionStateChange((s) => {
            res.connection = s
            if (s === 'connected' && !res.timeToConnectMs) res.timeToConnectMs = Date.now() - t0
            step('Connection: ' + s)
        })

        const offer = await player.createOffer()
        const sdpExchange = await exchange(stream, '/sdp', JSON.stringify(sdpOfferBody(offer.sdp || '')), 'connection offer', client)
        res.rawSdpAnswer = sdpExchange.raw
        const answer = sdpExchange.parsed || {}
        res.sdpStatus = String(answer.status ?? (sdpExchange.parsed ? 'unknown' : 'no answer'))
        res.channelVersions = ['chat', 'control', 'input', 'message'].map((k) => `${k} ${answer[k] ?? '-'}`).join(', ')
        step('Xbox answered the offer: ' + res.sdpStatus + (answer.sdp ? '' : ' (no answer SDP)'))
        if (!answer.sdp) {
            throw new Error('The Xbox did not accept the connection offer' + (mode === 'none' ? ' without video' : '') + '. It answered: ' + sdpExchange.raw.substring(0, 400))
        }
        player.setRemoteOffer(answer.sdp)

        // Wait until the browser has found its network addresses (max 3 s), then send them.
        await waitIceGathering(player._peerConnection, 3000)
        const local = player.getIceCandidates()
        res.localCandidates = summariseCandidates(local.map((c) => c.candidate))
        step('This PC\'s network candidates: ' + (res.localCandidates || 'none'))
        const candidates = local.map((c) => JSON.stringify({ candidate: c.candidate, sdpMid: c.sdpMid, sdpMLineIndex: c.sdpMLineIndex, usernameFragment: c.usernameFragment }))
        const iceExchange = await exchange(stream, '/ice', JSON.stringify({ candidates }), 'network details', client)
        res.rawIceAnswer = iceExchange.raw
        if (!Array.isArray(iceExchange.parsed)) {
            throw new Error('The Xbox did not send its network details back. It answered: ' + iceExchange.raw.substring(0, 400))
        }
        res.remoteCandidates = summariseCandidates(iceExchange.parsed.map((c: any) => c.candidate))
        step('Xbox network candidates: ' + (res.remoteCandidates || 'none'))
        player.setRemoteIceCandidates(iceExchange.parsed)
        step('Network details exchanged, connecting…')

        // Stats once a second: latency and how much video/audio data arrives.
        let last: { v: number; a: number; t: number } | null = null
        running.timers.push(setInterval(async () => {
            if (!running?.player) return
            res.framesSent = player._channels.input.framesSent
            let st: RTCStatsReport
            try { st = await player._peerConnection.getStats() } catch (e) { log('stats failed', String(e)); renderRun(); return }
            let v = 0, a = 0
            st.forEach((r: any) => {
                if (r.type === 'inbound-rtp' && r.kind === 'video') v += r.bytesReceived || 0
                if (r.type === 'inbound-rtp' && r.kind === 'audio') a += r.bytesReceived || 0
                if (r.type === 'candidate-pair' && r.nominated && r.currentRoundTripTime !== undefined) res.rttMs = Math.round(r.currentRoundTripTime * 1000)
            })
            const now = Date.now()
            if (last) {
                const secs = (now - last.t) / 1000
                res.videoKbps = Math.round(((v - last.v) * 8) / 1000 / secs)
                res.audioKbps = Math.round(((a - last.a) * 8) / 1000 / secs)
            }
            last = { v, a, t: now }
            res.framesSent = player._channels.input.framesSent
            renderRun()
        }, 1000))
    } catch (e: any) {
        res.error = e?.message || String(e)
        step('✗ ' + res.error)
        res.connection = res.connection === 'connected' ? res.connection : 'failed'
        renderRun()
    }
}

function attachPad(slot: number) {
    if (!running?.player) return
    const pad = new Gamepad(slot, { enable_keyboard: false, gamepad_force_capture: true })
    pad.attach(running.player)
    running.pads[slot] = pad
    const id = pad.getPhysicalGamepadId()
    step(`Plugged in ZeroPad controller as slot ${slot + 1}` + (id >= 0 ? ` (browser controller ${id})` : ' (no controller on this PC yet — press a button on it)'))
}

async function stopTest() {
    if (!running) return
    const r = running
    r.stopped = true
    r.timers.forEach((t) => clearInterval(t))
    try { r.player?.destroy() } catch { /* already closed */ }
    try { await r.stream?.stop() } catch { /* already closed */ }
    log('[' + r.mode + '] stopped')
    running = null
    $('streamHolder').classList.remove('show')
    $('streamHolder').innerHTML = ''
    renderRun(r.res)
    renderTests()
    renderResults()
}

function yn(key: keyof TestResult['answers'], label: string, opts: string[]) {
    const res = running?.res
    const val = res?.answers[key]
    return `<div><div style="margin-bottom: 6px">${label}</div><div class="row">${opts.map((o) => `<button type="button" data-q="${key}" data-v="${esc(o)}" aria-pressed="${val === o}">${esc(o)}</button>`).join('')}</div></div>`
}

let runKey = ''
function renderRun(finished?: TestResult) {
    const res = running?.res || finished
    const panel = $('runPanel')
    if (!res) { panel.innerHTML = ''; runKey = ''; return }
    const t = TESTS.find((x) => x.mode === res.mode)!
    const showQ = !!running && (res.handshake || res.connection === 'connected')
    const key = [res.startedAt, running ? 'run' : 'done', showQ, !!running?.pads[1]].join('|')

    // Rebuild the layout only when something structural changes, so buttons are never
    // replaced under the mouse while the numbers update every second.
    if (key !== runKey) {
        runKey = key
        panel.innerHTML = `
          <div class="item" style="margin-top: 16px; flex-direction: column; align-items: stretch">
            <div class="row" style="justify-content: space-between"><b>${t.title}${running ? '' : ' — finished'}</b>
              ${running ? '<button type="button" id="stopBtn">Stop this test</button>' : ''}</div>
            <div id="runError"></div>
            <table id="runTable"></table>
            ${showQ ? `
            <div class="q">
              <div class="muted">Press buttons and move the sticks, and watch your TV. To test rumble, play a bit of a game that rumbles (racing games use trigger rumble).</div>
              ${yn('reacted', 'Did the Xbox react to the controller on this PC?', ['Yes', 'No'])}
              ${yn('coop', 'Turn on a normal Xbox controller too. Did both controllers work at the same time?', ['Yes', 'No', "Didn't try"])}
              ${yn('slot', 'Which player was the controller on this PC?', ['Player 1', 'Player 2', 'Player 3', 'Player 4', 'Not sure'])}
              <div><div style="margin-bottom: 6px">Optional: with a second controller on this PC, add it as another player.</div>
                <div class="row"><button type="button" id="addPad2" ${running?.pads[1] ? 'disabled' : ''}>Add second controller</button></div></div>
              ${running?.pads[1] ? yn('secondPad', 'Did the second controller work as its own player?', ['Yes', 'No']) : ''}
            </div>` : ''}
            <details style="margin-top: 10px"><summary>Steps</summary><pre id="runSteps"></pre></details>
          </div>`
        const sb = document.getElementById('stopBtn'); if (sb) sb.onclick = stopTest
        const ap = document.getElementById('addPad2'); if (ap) ap.onclick = () => { attachPad(1); renderRun() }
        panel.querySelectorAll('button[data-q]').forEach((b) => (b as HTMLElement).onclick = () => {
            if (!running) return
            const el = b as HTMLElement
            ;(running.res.answers as any)[el.dataset.q as string] = el.dataset.v
            panel.querySelectorAll(`button[data-q="${el.dataset.q}"]`).forEach((o) => o.setAttribute('aria-pressed', String(o === el)))
            renderResults()
        })
    }

    const ok = (b: boolean) => b ? '<span style="color: var(--accent)">yes</span>' : '<span class="muted">no</span>'
    $('runTable').innerHTML = `
          <tr><td>Connection</td><td>${esc(res.connection)}${res.timeToConnectMs ? ` (in ${(res.timeToConnectMs / 1000).toFixed(1)} s)` : ''}</td></tr>
          <tr><td>Xbox accepted the offer</td><td>${esc(res.sdpStatus || '…')}</td></tr>
          <tr><td>Video arriving</td><td>${ok(res.videoTrack)}${res.videoKbps ? ` · ${res.videoKbps} kbit/s` : ''}</td></tr>
          <tr><td>Audio arriving</td><td>${ok(res.audioTrack)}${res.audioKbps ? ` · ${res.audioKbps} kbit/s` : ''}</td></tr>
          <tr><td>Input channel open</td><td>${ok(res.inputOpen)} · ${res.framesSent} controller updates sent</td></tr>
          <tr><td>Network round trip</td><td>${res.rttMs ? res.rttMs + ' ms' : '…'}</td></tr>
          <tr><td>Rumble from Xbox</td><td>${res.rumbleCount} reports · motors up to ${Math.round(res.rumbleMaxMain * 100)}% · triggers up to ${Math.round(res.rumbleMaxTrigger * 100)}%</td></tr>
          <tr><td>Running on Xbox</td><td>${esc(res.titleInfo ? res.titleInfo.substring(0, 120) : '…')}</td></tr>`
    $('runSteps').textContent = res.steps.join('\n')
    $('runError').innerHTML = res.error ? `<div class="warnbox" style="margin: 10px 0 0">${esc(res.error)}</div>` : ''
}

// ---------- 5. results ----------
function resultsText(): string {
    const lines: string[] = ['ZeroPad protocol test results', 'Date: ' + new Date().toString(), 'Browser: ' + navigator.userAgent,
        'Controllers on PC: ' + (Array.from(navigator.getGamepads ? navigator.getGamepads() : []).filter(Boolean) as any[]).map((p) => p.id + ' [' + p.mapping + ']').join('; '),
        'Console: ' + (consoles.find((c) => c.serverId === selectedConsole)?.consoleType || '?'), '']
    for (const t of TESTS) {
        const r = results[t.mode]
        lines.push('== ' + t.title + ' ==')
        if (!r) { lines.push('not run', ''); continue }
        lines.push(
            'connection: ' + r.connection + (r.timeToConnectMs ? ` (${(r.timeToConnectMs / 1000).toFixed(1)} s)` : ''),
            'session state: ' + r.sessionState + (r.sessionError ? ' / error: ' + r.sessionError : ''),
            'offer accepted: ' + r.sdpStatus + ' / channels: ' + r.channelVersions,
            'video track: ' + r.videoTrack + ' (' + r.videoKbps + ' kbit/s), audio track: ' + r.audioTrack + ' (' + r.audioKbps + ' kbit/s)',
            'server video size: ' + (r.serverVideo || '-'),
            'handshake: ' + r.handshake + ', input open: ' + r.inputOpen + ', controller updates sent: ' + r.framesSent,
            'round trip: ' + r.rttMs + ' ms',
            'rumble: ' + r.rumbleCount + ' reports, motors max ' + Math.round(r.rumbleMaxMain * 100) + '%, triggers max ' + Math.round(r.rumbleMaxTrigger * 100) + '%',
            'title info: ' + (r.titleInfo || '-'),
            'error: ' + (r.error || '-'),
            'PC candidates: ' + (r.localCandidates || '-') + ' / Xbox candidates: ' + (r.remoteCandidates || '-'),
            'raw offer answer: ' + (r.rawSdpAnswer ? r.rawSdpAnswer.substring(0, 600) : '-'),
            'raw network answer: ' + (r.rawIceAnswer ? r.rawIceAnswer.substring(0, 600) : '-'),
            'answers: Xbox reacted=' + (r.answers.reacted || '?') + ', co-op with Xbox controller=' + (r.answers.coop || '?') + ', slot=' + (r.answers.slot || '?') + ', second PC controller=' + (r.answers.secondPad || '-'),
            'steps:', ...r.steps.map((s) => '  ' + s), '')
    }
    lines.push('== technical log (last 200 lines) ==', ...logLines.slice(-200))
    return lines.join('\n')
}
function renderResults() {
    $('resultsText').textContent = Object.keys(results).length ? resultsText().split('== technical log')[0] : 'No tests run yet.'
    $('n5').classList.toggle('done', Object.keys(results).length === TESTS.length)
}
$('saveBtn').onclick = async () => {
    try {
        const r = await (await fetch('/api/results', { method: 'POST', body: resultsText() })).json()
        $('saveMsg').textContent = 'Saved to ' + r.saved
    } catch { $('saveMsg').textContent = 'Could not save. Use Copy instead.' }
}
$('copyBtn').onclick = async () => {
    try { await navigator.clipboard.writeText(resultsText()); $('saveMsg').textContent = 'Copied.' } catch { $('saveMsg').textContent = 'Copy failed — select the text above instead.' }
}

// End the Xbox session if the page is closed mid-test.
window.addEventListener('pagehide', () => {
    const s = running?.stream
    if (s) { try { fetch(s.getSessionPath(), { method: 'DELETE', keepalive: true }) } catch { /* ignore */ } }
})

// Expose a little state for the developer end-to-end test.
;(window as any).__zeropad = { results, get running() { return running }, stopTest, attachPad }

browserCheck()
refreshAuth()
renderTests()
renderPads()
