// ZeroPad protocol test — local server.
//
// Signs in to Microsoft (device code: microsoft.com/link), gets the Xbox home-streaming token,
// serves the test page on http://localhost:3000 and forwards the page's Remote Play API calls
// to Microsoft's streaming service with the token attached. The WebRTC connection itself runs
// in the browser, the same way the official xbox.com/play page does it.

import http from 'node:http'
import fs from 'node:fs'
import path from 'node:path'
import { spawn } from 'node:child_process'
import { TokenStore, Msal } from 'xal-node'

// The page and its script are embedded so the compiled program is a single file.
// @ts-ignore - Bun text import
import pageHtml from './web/index.html' with { type: 'text' }
// @ts-ignore - Bun text import
import appJs from '../build/app.js' with { type: 'text' }

const PORT = Number(process.env.ZEROPAD_PORT || 3000)
const MOCK = process.env.ZEROPAD_MOCK || ''          // e.g. http://127.0.0.1:4000 (developer test only)
const DATA_DIR = process.env.ZEROPAD_DATA_DIR || process.cwd()
const TOKEN_FILE = path.join(DATA_DIR, 'zeropad-signin.json')
const RESULTS_FILE = path.join(DATA_DIR, 'zeropad-test-results.txt')

type AuthState = 'starting' | 'signed-out' | 'waiting' | 'signed-in' | 'error'

const auth = {
    state: 'starting' as AuthState,
    code: '',
    url: '',
    error: '',
    gamertag: '',
    baseUri: '',        // e.g. https://uks.core.gssv-play-prodxhome.xboxlive.com
    gsToken: '',
    gsExpires: 0,
}

const tokenStore = new TokenStore()
tokenStore.load(TOKEN_FILE, true)
const msal = new Msal(tokenStore)

function log(...args: any[]) {
    const t = new Date().toISOString().substring(11, 19)
    console.log(`[${t}]`, ...args)
}

async function loadStreamingToken(): Promise<void> {
    if (MOCK) {
        auth.state = 'signed-in'
        auth.gamertag = 'Mock player'
        auth.baseUri = MOCK
        auth.gsToken = 'mock-token'
        auth.gsExpires = Date.now() + 3600_000
        return
    }
    const tokens: any = await msal.getStreamingTokens()
    const home = tokens.xHomeToken
    if (!home || !home.data || !home.data.gsToken) {
        throw new Error('This Microsoft account did not get a Remote Play token.')
    }
    auth.gsToken = home.data.gsToken
    auth.baseUri = home.getDefaultRegion().baseUri
    auth.gsExpires = Date.now() + Math.max(60, home.getSecondsValid() - 60) * 1000
    try {
        const gssv: any = await (msal as any).getGssvToken()
        auth.gamertag = gssv?.data?.DisplayClaims?.xui?.[0]?.gtg || ''
    } catch { /* gamertag is only cosmetic */ }
    auth.state = 'signed-in'
    log('Signed in' + (auth.gamertag ? ' as ' + auth.gamertag : '') + '. Remote Play service:', auth.baseUri)
}

async function ensureToken(): Promise<void> {
    if (auth.state !== 'signed-in') throw new Error('Not signed in')
    if (Date.now() > auth.gsExpires) await loadStreamingToken()
}

async function startup() {
    if (MOCK) {
        await loadStreamingToken()
        log('MOCK MODE — talking to', MOCK)
        return
    }
    if (tokenStore.getAuthenticationMethod() === 'msal') {
        try {
            await loadStreamingToken()
            return
        } catch (e: any) {
            log('Saved sign-in did not work, please sign in again:', e?.message || e)
        }
    }
    auth.state = 'signed-out'
}

async function startSignIn() {
    if (auth.state === 'waiting') return
    auth.error = ''
    try {
        const details: any = await msal.doDeviceCodeAuth()
        auth.code = details.user_code
        auth.url = details.verification_uri || 'https://www.microsoft.com/link'
        auth.state = 'waiting'
        log('Sign in: open', auth.url, 'and enter the code', auth.code)
        msal.doPollForDeviceCodeAuth(details.device_code, details.expires_in * 1000).then(async () => {
            log('Microsoft sign-in done, getting the Remote Play token…')
            try {
                await loadStreamingToken()
            } catch (e: any) {
                auth.state = 'error'
                auth.error = String(e?.message || e)
                log('Could not get the Remote Play token:', auth.error)
            }
        }).catch((e: any) => {
            auth.state = 'signed-out'
            auth.error = 'The code expired. Press Sign in again.'
            log('Sign-in failed:', e?.message || e)
        })
    } catch (e: any) {
        auth.state = 'error'
        auth.error = 'Could not reach Microsoft sign-in: ' + String(e?.message || e)
        log(auth.error)
    }
}

function signOut() {
    try { fs.writeFileSync(TOKEN_FILE, '{}') } catch { /* ignore */ }
    tokenStore.load(TOKEN_FILE, true)
    Object.assign(auth, { state: 'signed-out', code: '', url: '', error: '', gamertag: '', baseUri: '', gsToken: '', gsExpires: 0 })
    log('Signed out.')
}

function readBody(req: http.IncomingMessage): Promise<string> {
    return new Promise((resolve, reject) => {
        let data = ''
        req.on('data', (c) => { data += c })
        req.on('end', () => resolve(data))
        req.on('error', reject)
    })
}

function send(res: http.ServerResponse, status: number, body: string | object, type = 'application/json') {
    const text = typeof body === 'string' ? body : JSON.stringify(body)
    res.writeHead(status, { 'Content-Type': type, 'Cache-Control': 'no-store' })
    res.end(text)
}

// Forward /v5/... and /v6/... to the Remote Play service.
async function proxy(req: http.IncomingMessage, res: http.ServerResponse, urlPath: string) {
    try {
        await ensureToken()
    } catch (e: any) {
        return send(res, 401, { error: 'not-signed-in' })
    }
    const body = req.method === 'GET' || req.method === 'DELETE' ? undefined : await readBody(req)
    const headers: Record<string, string> = {
        'Accept': 'application/json',
        'Content-Type': 'application/json',
        'X-Gssv-Client': 'XboxComBrowser',
        'Authorization': 'Bearer ' + auth.gsToken,
    }
    const deviceInfo = req.headers['x-ms-device-info']
    if (typeof deviceInfo === 'string') headers['X-MS-Device-Info'] = deviceInfo

    try {
        const upstream = await fetch(auth.baseUri + urlPath, { method: req.method, headers, body })
        const text = await upstream.text()
        const quiet = urlPath.endsWith('/state') || ((urlPath.endsWith('/sdp') || urlPath.endsWith('/ice')) && upstream.status === 204)
        if (!quiet) {
            const showBody = req.method === 'GET' && (urlPath.endsWith('/sdp') || urlPath.endsWith('/ice'))
            log(req.method, urlPath, '→', upstream.status, showBody ? text.substring(0, 300) : (upstream.ok ? '' : text.substring(0, 300)))
        }
        res.writeHead(upstream.status, { 'Content-Type': upstream.headers.get('content-type') || 'application/json', 'Cache-Control': 'no-store' })
        res.end(text)
    } catch (e: any) {
        log('Request to the Remote Play service failed:', urlPath, e?.message || e)
        send(res, 502, { error: 'upstream-failed', message: String(e?.message || e) })
    }
}

const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://localhost')
    const p = url.pathname

    try {
        if (req.method === 'GET' && (p === '/' || p === '/index.html')) return send(res, 200, pageHtml, 'text/html; charset=utf-8')
        if (req.method === 'GET' && p === '/app.js') return send(res, 200, appJs, 'text/javascript; charset=utf-8')

        if (p === '/api/auth/status') return send(res, 200, { state: auth.state, code: auth.code, url: auth.url, error: auth.error, gamertag: auth.gamertag, mock: !!MOCK })
        if (p === '/api/auth/start' && req.method === 'POST') { await startSignIn(); return send(res, 200, { state: auth.state, code: auth.code, url: auth.url, error: auth.error }) }
        if (p === '/api/auth/signout' && req.method === 'POST') { signOut(); return send(res, 200, { state: auth.state }) }

        if (p === '/api/msal') {
            // One-time user token the console asks for before it accepts the stream.
            if (MOCK) return send(res, 200, 'mock-lpt', 'text/plain')
            try {
                await ensureToken()
                const t: any = await msal.getMsalToken()
                return send(res, 200, t.data.lpt, 'text/plain')
            } catch (e: any) {
                log('Could not get the console sign-in token:', e?.message || e)
                return send(res, 500, { error: 'msal-failed' })
            }
        }

        if (p === '/api/results' && req.method === 'POST') {
            const text = await readBody(req)
            fs.writeFileSync(RESULTS_FILE, text)
            log('Results saved to', RESULTS_FILE)
            return send(res, 200, { saved: RESULTS_FILE })
        }

        if (p === '/api/open-edge' && req.method === 'POST') {
            openBrowser(`http://localhost:${PORT}`, true)
            return send(res, 200, { ok: true })
        }

        if (p === '/api/log' && req.method === 'POST') {
            const text = await readBody(req)
            log('[page]', text.substring(0, 500))
            return send(res, 200, { ok: true })
        }

        if (p.startsWith('/v5/') || p.startsWith('/v6/')) return proxy(req, res, p + url.search)

        send(res, 404, { error: 'not-found' })
    } catch (e: any) {
        log('Error handling', p, e?.message || e)
        send(res, 500, { error: String(e?.message || e) })
    }
})

function openBrowser(target: string, edge = true) {
    if (process.env.ZEROPAD_NO_BROWSER) return
    try {
        // Edge is on every Windows 10/11 PC and reads controllers correctly, so prefer it.
        if (process.platform === 'win32') spawn('cmd', ['/c', 'start', '', ...(edge ? ['msedge'] : []), target], { detached: true, stdio: 'ignore' }).unref()
        else if (process.platform === 'darwin') spawn('open', [target], { detached: true, stdio: 'ignore' }).unref()
        else spawn('xdg-open', [target], { detached: true, stdio: 'ignore' }).unref()
    } catch { /* the user can open it by hand */ }
}

// When started by double-click on Windows the window closes on exit, so keep it open on errors.
function holdAndExit(code: number) {
    if (process.platform === 'win32' && process.stdin.isTTY) {
        console.log('\nPress Enter to close.')
        process.stdin.once('data', () => process.exit(code))
    } else {
        process.exit(code)
    }
}
process.on('uncaughtException', (e) => { log('Unexpected error:', (e as any)?.stack || e) })

server.on('error', (e: any) => {
    if (e?.code === 'EADDRINUSE') {
        log(`Port ${PORT} is already in use. Is the test already running? Open http://localhost:${PORT}`)
    } else {
        log('Server error:', e?.message || e)
    }
    holdAndExit(1)
})

server.listen(PORT, '127.0.0.1', async () => {
    console.log('')
    console.log('  ZeroPad protocol test')
    console.log(`  Open http://localhost:${PORT} in Edge or Chrome (opening it in Edge for you now).`)
    console.log('  Keep this window open while testing. Close it to stop.')
    console.log('')
    await startup()
    openBrowser(`http://localhost:${PORT}`)
})
