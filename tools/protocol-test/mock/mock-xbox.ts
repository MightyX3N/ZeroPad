// Mock Xbox for developing the protocol test without a real console.
//
// It imitates the parts of Microsoft's Remote Play service the test uses (console list, session
// states, SDP/ICE exchange) and answers the WebRTC connection like a console: message handshake,
// title info, server metadata and rumble. It decodes the controller packets it receives so the
// end-to-end test can check what was actually sent.
//
// Env: MOCK_PORT (default 4000), MOCK_REQUIRE_VIDEO=1 to refuse offers without video.

import http from 'node:http'
import dgram from 'node:dgram'
import { spawn } from 'node:child_process'
import { RTCPeerConnection, MediaStreamTrack, useH264, useOPUS } from 'werift'

// werift can throw from a UDP socket after a peer is closed; a real console would just carry on.
process.on('uncaughtException', (e) => console.error('mock: ignored error:', (e as any)?.message || e))

const PORT = Number(process.env.MOCK_PORT || 4000)
const REQUIRE_VIDEO = process.env.MOCK_REQUIRE_VIDEO === '1'

interface Session {
    id: string
    polls: number
    connected: boolean
    pc?: RTCPeerConnection
    sdpAnswer?: string
    iceAnswer?: string
    localCandidates: any[]
    sdpEmptyServed: boolean
    deviceOs: string
    iceEmptyServed: number
}
const sessions = new Map<string, Session>()

// MOCK_MEDIA=1: send a real game-like stream like the console does: an H.264 test picture and an
// Opus tone, made by ffmpeg as RTP and passed on to every session's video/audio track.
const mediaTracks = { video: new Set<MediaStreamTrack>(), audio: new Set<MediaStreamTrack>() }
if (process.env.MOCK_MEDIA === '1') {
    const vport = 47900 + Math.floor(Math.random() * 50), aport = vport + 60
    for (const [port, kind] of [[vport, 'video'], [aport, 'audio']] as const) {
        const sock = dgram.createSocket('udp4')
        sock.on('message', (buf) => { for (const t of mediaTracks[kind]) t.writeRtp(buf) })
        sock.bind(port, '127.0.0.1')
    }
    const ff = spawn('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-re',
        '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=30', '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000',
        '-map', '0:v', '-c:v', 'libx264', '-profile:v', 'baseline', '-preset', 'ultrafast', '-tune', 'zerolatency', '-g', '30',
        '-x264-params', 'repeat-headers=1', '-payload_type', '102', '-f', 'rtp', `rtp://127.0.0.1:${vport}?pkt_size=1200`,
        '-map', '1:a', '-c:a', 'libopus', '-ac', '2', '-b:a', '64k', '-payload_type', '111', '-f', 'rtp', `rtp://127.0.0.1:${aport}`],
        { stdio: ['ignore', 'ignore', 'inherit'] })
    process.on('exit', () => ff.kill())
    console.log('Mock media: ffmpeg test picture and tone')
}

const report = {
    sessionsStarted: 0,
    offers: [] as { hasVideo: boolean; hasAudio: boolean; accepted: boolean; videoBitrate: number; deviceOs: string }[],
    msalTokens: 0,
    channels: [] as string[],
    controlMessages: [] as any[],
    inputPackets: 0,
    gamepadFrames: 0,
    gamepadIndexes: [] as number[],
    buttonsSeen: [] as string[],
    maxLeftStickX: 0,
    maxRightStickX: 0,
    maxRightTrigger: 0,
    metadataFramesInPackets: 0,
    vibrationsSent: 0,
    deleted: 0,
}

const BUTTONS: [number, string][] = [[2, 'Nexus'], [4, 'Menu'], [8, 'View'], [16, 'A'], [32, 'B'], [64, 'X'], [128, 'Y'], [256, 'DPadUp'], [512, 'DPadDown'], [1024, 'DPadLeft'], [2048, 'DPadRight'], [4096, 'LB'], [8192, 'RB'], [16384, 'LS'], [32768, 'RS']]

function decodeInput(buf: Buffer, sendVibration: (index: number) => void) {
    report.inputPackets++
    const reportType = buf.readUInt16LE(0)
    let offset = 14
    if (reportType & 1) { // metadata
        const n = buf.readUInt8(offset); offset += 1 + n * 28
        report.metadataFramesInPackets += n
    }
    if (reportType & 2) { // gamepad
        const n = buf.readUInt8(offset); offset++
        for (let i = 0; i < n; i++) {
            const index = buf.readUInt8(offset)
            const mask = buf.readUInt16LE(offset + 1)
            const lx = buf.readInt16LE(offset + 3)
            const rx = buf.readInt16LE(offset + 7)
            const rt = buf.readUInt16LE(offset + 13)
            offset += 23
            report.gamepadFrames++
            if (!report.gamepadIndexes.includes(index)) report.gamepadIndexes.push(index)
            for (const [bit, name] of BUTTONS) {
                if (mask & bit) {
                    const tag = `${name}@${index}`
                    if (!report.buttonsSeen.includes(tag)) report.buttonsSeen.push(tag)
                    if (name === 'A') sendVibration(index)
                }
            }
            report.maxLeftStickX = Math.max(report.maxLeftStickX, Math.abs(lx))
            report.maxRightTrigger = Math.max(report.maxRightTrigger, rt)
            report.maxRightStickX = Math.max(report.maxRightStickX, rx)
        }
    }
}

function vibrationPacket(index: number) {
    const b = Buffer.alloc(13)
    b.writeUInt8(128, 0)       // report type: vibration
    b.writeUInt8(0, 1)
    b.writeUInt8(0, 2)         // rumble type: four motors
    b.writeUInt8(index, 3)
    b.writeUInt8(40, 4)        // left motor %
    b.writeUInt8(30, 5)        // right motor %
    b.writeUInt8(55, 6)        // left trigger motor %
    b.writeUInt8(70, 7)        // right trigger motor %
    b.writeUInt16LE(120, 8)    // duration
    b.writeUInt16LE(0, 10)     // delay
    b.writeUInt8(0, 12)        // repeat
    return b
}

function serverMetadataPacket() {
    const b = Buffer.alloc(14)
    b.writeUInt16LE(16, 0)
    b.writeUInt32LE(1080, 2)
    b.writeUInt32LE(1920, 6)
    return b
}

async function handleOffer(s: Session, offerSdp: string) {
    const hasVideo = /^m=video/m.test(offerSdp)
    const hasAudio = /^m=audio/m.test(offerSdp)
    const accepted = !(REQUIRE_VIDEO && !hasVideo)
    const videoPart = offerSdp.split(/^m=/m).find((p) => p.startsWith('video')) || ''
    const videoBitrate = Number((videoPart.match(/^b=AS:(\d+)\r?$/m) || [])[1] || 0)
    report.offers.push({ hasVideo, hasAudio, accepted, videoBitrate, deviceOs: s.deviceOs })
    if (!accepted) {
        s.sdpAnswer = 'REFUSED'
        return
    }

    // Like the console: H.264 video, Opus audio.
    const pc = new RTCPeerConnection({ iceServers: [], codecs: { video: [useH264()], audio: [useOPUS()] } })
    s.pc = pc
    pc.onIceCandidate.subscribe((c) => { if (c) s.localCandidates.push(c.toJSON()) })

    let vibrationsThisSession = 0
    pc.onDataChannel.subscribe((ch) => {
        report.channels.push(ch.label)
        ch.onMessage.subscribe((msg) => {
            const buf = typeof msg === 'string' ? Buffer.from(msg) : Buffer.from(msg as any)
            if (ch.label === 'message') {
                const data = JSON.parse(buf.toString())
                if (data.type === 'Handshake') {
                    ch.send(JSON.stringify({ type: 'HandshakeAck', version: 'messageV1', id: data.id, cv: '0' }))
                    setTimeout(() => ch.send(JSON.stringify({
                        type: 'Message', target: '/streaming/properties/titleinfo', id: 'title-1', cv: '',
                        content: JSON.stringify({ titleid: '0x4B6C7E0A', name: 'Mock Game' }),
                    })), 300)
                }
            } else if (ch.label === 'control') {
                try { report.controlMessages.push(JSON.parse(buf.toString())) } catch { report.controlMessages.push(buf.toString()) }
            } else if (ch.label === 'input') {
                if (report.inputPackets === 0) setTimeout(() => ch.send(serverMetadataPacket()), 100)
                decodeInput(buf, (index) => {
                    if (vibrationsThisSession < 3) { vibrationsThisSession++; report.vibrationsSent++; ch.send(vibrationPacket(index)) }
                })
            }
        })
    })

    await pc.setRemoteDescription({ type: 'offer', sdp: offerSdp })
    // Answer audio and video (when offered) with a track, like a console sending game audio/video.
    for (const t of pc.getTransceivers()) {
        if (t.kind === 'audio' || t.kind === 'video') {
            t.setDirection(t.kind === 'audio' ? 'sendrecv' : 'sendonly')
            const track = new MediaStreamTrack({ kind: t.kind })
            await t.sender.replaceTrack(track)
            mediaTracks[t.kind as 'audio' | 'video'].add(track)
            pc.connectionStateChange.subscribe((st) => { if (st === 'closed' || st === 'failed') mediaTracks[t.kind as 'audio' | 'video'].delete(track) })
        }
    }
    const answer = await pc.createAnswer()
    // The real Series X answers a=setup:passive (it is the DTLS server); do the same.
    if (process.env.MOCK_DTLS_ACTIVE !== '1') answer.sdp = answer.sdp.replace(/a=setup:active/g, 'a=setup:passive')
    await pc.setLocalDescription(answer)
    s.sdpAnswer = JSON.stringify({ chat: 1, control: 3, input: 9, message: 1, sdp: pc.localDescription!.sdp, sdpType: 'answer', status: 'success' })
}

function json(res: http.ServerResponse, status: number, body?: any) {
    if (body === undefined) { res.writeHead(status); res.end(); return }
    res.writeHead(status, { 'Content-Type': 'application/json' })
    res.end(JSON.stringify(body))
}

function readBody(req: http.IncomingMessage): Promise<string> {
    return new Promise((resolve) => { let d = ''; req.on('data', (c) => d += c); req.on('end', () => resolve(d)) })
}

const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://x')
    const p = url.pathname
    if (req.headers.authorization !== 'Bearer mock-token' && /^\/v\d/.test(p)) return json(res, 401, { error: 'bad token' })

    if (p === '/mock/report') return json(res, 200, report)
    // Xbox Live title hub (game name and picture), as used by the ZeroPad app.
    const th = p.match(/^\/users\/xuid\((\d+)\)\/titles\/titleid\((\d+)\)\/decoration\/image$/)
    if (th && req.headers.authorization?.startsWith('XBL3.0 x=')) {
        report.titleLookups = (report.titleLookups || 0) + 1
        return json(res, 200, { xuid: th[1], titles: [{ titleId: th[2], name: 'Mock Game', displayImage: 'data:image/svg+xml;base64,' + Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="300" height="400"><rect width="300" height="400" fill="#335"/><text x="150" y="210" font-size="40" text-anchor="middle" fill="#fff">Mock</text></svg>').toString('base64') }] })
    }
    if (p === '/mock/reset') { for (const k of Object.keys(report)) (report as any)[k] = Array.isArray((report as any)[k]) ? [] : 0; return json(res, 200, {}) }

    if (p === '/v6/servers/home') {
        return json(res, 200, { totalItems: 1, continuationToken: null, results: [{ deviceName: 'Mock Xbox', serverId: 'F4000000MOCK0001', powerState: 'On', consoleType: 'XboxSeriesX', playPath: '', outOfHomeWarning: false, wirelessWarning: false, isDevKit: false }] })
    }
    if (p === '/v5/sessions/home/play' && req.method === 'POST') {
        const id = 'MOCK-' + Math.random().toString(16).slice(2, 10).toUpperCase()
        sessions.set(id, { id, polls: 0, connected: false, localCandidates: [], sdpEmptyServed: false, iceEmptyServed: 0, deviceOs: (() => { try { return JSON.parse(String(req.headers['x-ms-device-info'])).dev.os.name } catch { return '?' } })() })
        report.sessionsStarted++
        return json(res, 200, { sessionId: id, sessionPath: 'v5/sessions/home/' + id, state: 'Provisioning' })
    }
    const m = p.match(/^\/v5\/sessions\/home\/([^/]+)(\/(state|connect|sdp|ice|keepalive))?$/)
    if (m) {
        const s = sessions.get(m[1])
        if (!s) return json(res, 404, { code: 'SessionNotFound' })
        const action = m[3]
        if (!action && req.method === 'DELETE') { report.deleted++; s.pc?.close(); sessions.delete(s.id); return json(res, 200, {}) }
        if (action === 'state') {
            s.polls++
            const state = s.polls < 2 ? 'Provisioning' : !s.connected ? 'ReadyToConnect' : 'Provisioned'
            return json(res, 200, { state })
        }
        if (action === 'connect') { report.msalTokens++; s.connected = true; return json(res, 200, {}) }
        if (action === 'keepalive') return json(res, 200, { alive: true })
        if (action === 'sdp' && req.method === 'POST') {
            const body = JSON.parse(await readBody(req))
            handleOffer(s, body.sdp).catch((e) => { console.error('mock offer failed', e); s.sdpAnswer = JSON.stringify({ status: 'failed', error: String(e) }) })
            return json(res, 202, {})
        }
        if (action === 'sdp') {
            if (!s.sdpAnswer) return json(res, 204)
            // Like the real service, answers can come back empty before the real one, or with only errorDetails.
            if (!s.sdpEmptyServed) { s.sdpEmptyServed = true; return json(res, 200, { exchangeResponse: null, errorDetails: null }) }
            if (s.sdpAnswer === 'REFUSED') return json(res, 200, { exchangeResponse: null, errorDetails: { code: 'NoVideo', message: 'mock requires video' } })
            return json(res, 200, { exchangeResponse: s.sdpAnswer, errorDetails: null })
        }
        if (action === 'ice' && req.method === 'POST') {
            const body = JSON.parse(await readBody(req))
            for (const c of body.candidates || []) {
                const cand = JSON.parse(c)
                try { await s.pc?.addIceCandidate(cand) } catch (e) { console.error('mock addIceCandidate', e) }
            }
            // Give werift a moment to gather, then answer with its candidates in the Xbox's "a=candidate:" form.
            setTimeout(() => {
                const list = s.localCandidates.map((c) => ({ candidate: 'a=' + c.candidate, sdpMid: c.sdpMid, sdpMLineIndex: c.sdpMLineIndex }))
                list.push({ candidate: 'a=end-of-candidates', sdpMid: '0', sdpMLineIndex: 0 })
                s.iceAnswer = JSON.stringify(list)
            }, 500)
            return json(res, 202, {})
        }
        if (action === 'ice') {
            if (!s.iceAnswer) return json(res, 204)
            if (s.iceEmptyServed < 2) { s.iceEmptyServed++; return json(res, 200, { exchangeResponse: null, errorDetails: null }) }
            return json(res, 200, { exchangeResponse: s.iceAnswer })
        }
    }
    json(res, 404, { error: 'mock: not found ' + p })
})

const HOST = process.env.MOCK_HOST || '127.0.0.1' // 0.0.0.0 lets an Android emulator reach it
server.listen(PORT, HOST, () => console.log('Mock Xbox listening on http://' + HOST + ':' + PORT + (REQUIRE_VIDEO ? ' (refuses offers without video)' : '')))
