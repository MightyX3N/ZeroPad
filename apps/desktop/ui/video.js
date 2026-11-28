// ZeroPad "Show video" (Wii U style): the game's picture and sound on this device.
// The Rust side passes the Xbox's H.264 frames and Opus packets over a channel; they are decoded
// here with WebCodecs (the device's own, usually hardware, decoders) and drawn on a canvas.
// Uses the globals from app.js (S, call, esc).
'use strict'

const V = {
  shown: false,
  decoder: null,
  codec: null,
  needKey: true,
  ctx2d: null,
  audio: null,
  adec: null,
  playAt: 0,
  frames: 0,
  audioFrames: 0,
  fps: 0,
  lastFpsAt: 0,
  lastFpsFrames: 0,
  hideTimer: null,
}
window.__zpVideo = V // for the end-to-end test

const canDecode = typeof window.VideoDecoder === 'function' && typeof window.EncodedVideoChunk === 'function'

// ---------- incoming frames ----------
const mediaChannel = new T.core.Channel()
mediaChannel.onmessage = (msg) => {
  if (!V.shown) return
  const buf = msg instanceof ArrayBuffer ? new Uint8Array(msg) : new Uint8Array(msg.buffer || msg)
  if (buf.length < 7) return
  const kind = buf[0], key = buf[1] === 1
  const ts = (buf[2] | (buf[3] << 8) | (buf[4] << 16) | (buf[5] << 24)) >>> 0
  const data = buf.subarray(6)
  if (kind === 1) onVideo(key, ts, data)
  else if (kind === 2) onAudio(ts, data)
}
invoke('video_channel', { channel: mediaChannel })

/** avc1.PPCCLL codec string from the first SPS in an Annex B access unit. */
function codecFromSps(au) {
  for (let i = 0; i + 4 < au.length; i++) {
    if (au[i] === 0 && au[i + 1] === 0 && au[i + 2] === 1 && (au[i + 3] & 0x1f) === 7) {
      const h = (n) => n.toString(16).padStart(2, '0')
      return 'avc1.' + h(au[i + 4]) + h(au[i + 5]) + h(au[i + 6])
    }
  }
  return null
}

function onVideo(key, ts, data) {
  if (!canDecode) return
  if (key) {
    const codec = codecFromSps(data)
    if (codec && codec !== V.codec) openDecoder(codec)
  }
  if (!V.decoder || V.decoder.state !== 'configured') return
  // Keep latency down: if the decoder falls behind, skip ahead to the next key frame.
  if (V.decoder.decodeQueueSize > 4 && !key) V.needKey = true
  if (V.needKey && !key) return
  V.needKey = false
  try {
    V.decoder.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: Math.round(ts / 90 * 1000), data }))
  } catch (e) {
    console.warn('video decode', e)
    V.needKey = true
  }
}

function openDecoder(codec) {
  try { if (V.decoder) V.decoder.close() } catch {}
  V.codec = codec
  V.needKey = true
  V.decoder = new VideoDecoder({
    output: (frame) => {
      const c = $('vcanvas')
      if (c.width !== frame.displayWidth || c.height !== frame.displayHeight) {
        c.width = frame.displayWidth
        c.height = frame.displayHeight
      }
      V.ctx2d = V.ctx2d || c.getContext('2d')
      V.ctx2d.drawImage(frame, 0, 0)
      frame.close()
      V.frames++
      if (V.frames === 1) message(null)
    },
    error: (e) => {
      console.warn('video decoder', e)
      V.codec = null // reopen on the next key frame
    },
  })
  V.decoder.configure({ codec, optimizeForLatency: true })
}

// ---------- sound ----------
function onAudio(ts, data) {
  if (!S.settings.video_sound || typeof window.AudioDecoder !== 'function' || !V.audio) return
  if (!V.adec) {
    V.adec = new AudioDecoder({
      output: (ad) => {
        const ctx = V.audio
        const n = ad.numberOfFrames, ch = ad.numberOfChannels
        const b = ctx.createBuffer(ch, n, ad.sampleRate)
        for (let i = 0; i < ch; i++) {
          const plane = new Float32Array(n)
          ad.copyTo(plane, { planeIndex: i, format: 'f32-planar' })
          b.copyToChannel(plane, i)
        }
        ad.close()
        // Play right after what is queued, a little ahead of now; drop back to "now" if far behind
        // or too far ahead (keeps sound in step with the picture).
        const now = ctx.currentTime
        if (V.playAt < now + 0.02 || V.playAt > now + 0.25) V.playAt = now + 0.04
        const src = ctx.createBufferSource()
        src.buffer = b
        src.connect(ctx.destination)
        src.start(V.playAt)
        V.playAt += b.duration
        V.audioFrames++
      },
      error: (e) => { console.warn('audio decoder', e); V.adec = null },
    })
    V.adec.configure({ codec: 'opus', sampleRate: 48000, numberOfChannels: 2 })
  }
  try {
    V.adec.decode(new EncodedAudioChunk({ type: 'key', timestamp: Math.round(ts / 48 * 1000), data }))
  } catch (e) {
    console.warn('audio decode', e)
  }
}

// ---------- showing and hiding ----------
function message(text) {
  const m = $('vmsg')
  m.hidden = !text
  m.textContent = text || ''
}

function showControls() {
  $('vbar').classList.remove('away')
  clearTimeout(V.hideTimer)
  V.hideTimer = setTimeout(() => $('vbar').classList.add('away'), 3000)
}

async function showVideo(on) {
  if (on) {
    V.shown = true
    V.frames = 0
    V.audioFrames = 0
    V.needKey = true
    $('video').hidden = false
    showControls()
    if (!canDecode) {
      message('This device can’t show the video (its web view has no video decoder).')
    } else {
      message('Starting the video…')
      // Sound needs a tap to start on phones; this is that tap.
      try {
        V.audio = V.audio || new AudioContext({ latencyHint: 'interactive' })
        await V.audio.resume()
      } catch {}
    }
    try { await document.documentElement.requestFullscreen?.() } catch {}
    await call('show_video', { on: true })
  } else {
    V.shown = false
    $('video').hidden = true
    message(null)
    try { if (document.fullscreenElement) await document.exitFullscreen() } catch {}
    try { V.decoder && V.decoder.close() } catch {}
    try { V.adec && V.adec.close() } catch {}
    V.decoder = null
    V.adec = null
    V.codec = null
    await call('show_video', { on: false })
  }
}

$('vhide').addEventListener('click', (e) => { e.stopPropagation(); showVideo(false) })
$('video').addEventListener('click', showControls)
$('video').addEventListener('pointermove', showControls)

// Status line on the video, and follow the backend (e.g. disconnected, or getting a better stream).
setInterval(() => {
  if (!V.shown || !S) return
  const now = performance.now()
  if (now - V.lastFpsAt >= 1000) {
    V.fps = Math.round((V.frames - V.lastFpsFrames) * 1000 / (now - V.lastFpsAt))
    V.lastFpsAt = now
    V.lastFpsFrames = V.frames
  }
  const c = S.conn
  if (c.phase === 'idle') { showVideo(false); return }
  if (c.phase === 'connecting') message('Getting a better picture… (controllers are back in a few seconds)')
  else if (V.frames === 0 && canDecode) message('Starting the video…')
  const q = c.hd ? 'Good picture' : 'Small picture'
  $('vinfo').textContent = `${q} · ${V.fps} fps${c.video_kbps ? ` · ${(c.video_kbps / 1000).toFixed(1)} Mbit/s` : ''}`
}, 500)

function videoSettings() {
  const q = S.settings.video_quality
  const opts = [['low', 'Small, instant'], ['upgrade', 'Good (reconnects once)'], ['always', 'Always good']]
  return `<div class="card stack"><h2 style="margin:0">Show video</h2>
    <div class="seg" role="group">${opts.map(([v, l]) => `<button type="button" data-key="vq-${v}" data-act="vq" data-v="${v}" aria-pressed="${q === v}">${l}</button>`).join('')}</div>
    <p class="muted small" style="margin:0">${q === 'low' ? 'Shows the small stream ZeroPad already gets: no wait, but blurry.'
      : q === 'upgrade' ? 'The first time you show the video, ZeroPad reconnects with a sharp stream. Controllers pause for a few seconds.'
      : 'Connects with a sharp stream from the start, so the video shows at once. Uses about 8 Mbit/s instead of 0.5.'}</p>
    <label class="check"><input type="checkbox" data-key="vsound" data-act="vsound" ${S.settings.video_sound ? 'checked' : ''}> Game sound on this ${DEVICE}</label>
  </div>`
}
