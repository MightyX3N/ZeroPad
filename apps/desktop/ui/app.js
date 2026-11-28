// ZeroPad desktop UI. All state comes from the app backend ("state" events); this file only draws it.
'use strict'

const T = window.__TAURI__
const invoke = (cmd, args) => T.core.invoke(cmd, args)
const $ = (id) => document.getElementById(id)
const ANDROID = /Android/i.test(navigator.userAgent)
const DEVICE = ANDROID ? 'device' : 'computer'
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]))

let S = null            // latest snapshot from the backend
let view = 'playing'
let watching = false
const lastHtml = {}

const KIND = { 'steam-controller': 'Steam Controller', 'dual-sense': 'DualSense', 'dual-shock4': 'DualShock 4', xbox: 'Xbox controller', 'switch-pro': 'Switch Pro', other: 'Controller' }

function toast(text) {
  const t = $('toast')
  t.textContent = text
  t.hidden = false
  clearTimeout(toast.timer)
  toast.timer = setTimeout(() => { t.hidden = true }, 6000)
}

async function call(cmd, args) {
  try { return await invoke(cmd, args) } catch (e) { toast(String(e)); throw e }
}

function signedIn() { return S && S.auth.state === 'signed-in' }

function playedFor(since) {
  const secs = Math.max(0, Math.floor(Date.now() / 1000) - since)
  const h = Math.floor(secs / 3600), m = Math.floor((secs % 3600) / 60)
  return h > 0 ? `${h} h ${m} min` : `${m} min`
}

// Replace a view's HTML only when it really changed, keeping focus on the same control.
function paint(id, html) {
  if (lastHtml[id] === html) return false
  const el = $(id)
  const focusKey = document.activeElement && el.contains(document.activeElement) ? document.activeElement.dataset.key : null
  el.innerHTML = html
  lastHtml[id] = html
  if (focusKey) {
    const again = el.querySelector(`[data-key="${CSS.escape(focusKey)}"]`)
    if (again) again.focus()
  }
  return true
}

// ---------- views ----------
function viewSignin() {
  const a = S.auth
  if (a.state === 'waiting') {
    return `<p>Open <b>${esc(a.url)}</b> on this ${DEVICE} or another one and enter this code:</p>
      <div class="code">${esc(a.code)}</div>
      <div class="row"><button class="btn primary" data-key="open-link" data-act="open-link" data-url="${esc(a.url)}">Open ${esc(a.url.replace('https://', ''))}</button></div>
      <p class="muted small">ZeroPad continues by itself when you're done.</p>`
  }
  return `<button class="btn primary" data-key="signin" data-act="signin">Sign in with Microsoft</button>`
}

function padsList(compact) {
  const pads = S.pads.filter((p) => compact ? p.slot !== null : true)
  if (pads.length === 0) {
    return `<div class="item"><div class="grow"><div class="name">No controller found</div><div class="muted small">Connect a controller to this ${DEVICE} with USB or Bluetooth.</div></div></div>`
  }
  return pads.map((p) => `
    <li class="item ${p.ignored ? 'off' : ''}">
      <div class="slot ${p.slot === 0 ? 'p' : ''}">${p.slot === null ? '–' : 'P' + (p.slot + 1)}</div>
      <div class="grow"><div class="name">${esc(p.name)}</div>
        <div class="muted small">${esc(KIND[p.kind] || 'Controller')} · ${p.wired ? 'wired' : 'wireless'}${p.touchpads ? ` · ${p.touchpads} touchpad${p.touchpads > 1 ? 's' : ''}` : ''}${p.ignored ? ' · ' + esc(p.ignored) : ''}</div></div>
      ${p.battery !== null && p.battery !== undefined ? `<div class="muted small">${p.battery}%</div>` : ''}
    </li>`).join('')
}

function viewPlaying() {
  const c = S.conn
  const last = S.consoles.find((x) => x.server_id === S.settings.last_console) || S.consoles.find((x) => x.power_state === 'On') || S.consoles[0]
  let main
  if (c.phase === 'connected') {
    const p = c.playing
    const name = p ? (p.name || 'Loading game info…') : 'Xbox Home'
    const cover = p && p.image ? `<img src="${esc(p.image)}" alt="">` : esc((p && p.name ? p.name : 'X').slice(0, 1))
    main = `<div class="card grow"><div class="playing">
        <div class="cover">${cover}</div>
        <div class="info">
          <div class="eyebrow">Now playing</div>
          <h1>${esc(name)}</h1>
          <div class="stats">
            ${p ? `<div class="stat"><div class="k">Played this session</div><div class="v" data-live="played">–</div></div>` : ''}
            <div class="stat"><div class="k">Console</div><div class="v">${esc(c.console ? c.console.device_name : 'Xbox')}</div></div>
          </div>
          <div class="row"><button class="btn primary" data-key="show-video" data-act="show-video">Show video</button>
            <button class="btn" data-key="disconnect" data-act="disconnect">Disconnect</button></div>
        </div></div></div>`
  } else if (c.phase === 'connecting') {
    main = `<div class="card grow stack">
        <div class="eyebrow">Connecting</div>
        <h1>${esc(c.console ? c.console.device_name : 'Xbox')}</h1>
        <div class="row"><div class="spinner" aria-hidden="true"></div><span data-live="status">${esc(c.status)}</span></div>
        <div class="row"><button class="btn" data-key="cancel" data-act="disconnect">Cancel</button></div>
      </div>`
  } else {
    main = `<div class="card grow stack">
        <div class="eyebrow">Not connected</div>
        <h1>${last ? esc(last.device_name) : 'No Xbox yet'}</h1>
        ${c.error ? `<div class="errbox">${esc(c.error)}</div>` : ''}
        ${last ? `<p class="muted">${esc(last.console_type)} · ${esc(last.power_state)}</p>
          <div class="row"><button class="btn primary" data-key="connect-last" data-act="connect" data-id="${esc(last.server_id)}">Connect</button>
          <button class="btn" data-key="to-consoles" data-act="view" data-view="consoles">Other consoles</button></div>`
          : `<p class="muted">${S.consoles_error ? esc(S.consoles_error) : 'No consoles found on this account. Turn on remote features on your Xbox: Settings → Devices & connections → Remote features.'}</p>
          <div class="row"><button class="btn" data-key="refresh" data-act="refresh">Look again</button></div>`}
      </div>`
  }
  const side = `<aside class="side">
      <h2>Controllers</h2>
      <ul class="list">${padsList(true)}</ul>
      ${S.steamless_running ? `<div class="warnbox">SteamlessController is running. ZeroPad reads the Steam Controller itself, so you can close SteamlessController.</div>` : ''}
      ${steamTip()}
      ${c.phase === 'connected' ? `<div class="card stack"><h2 style="margin:0">Connection</h2>
        <div class="kv"><span>Status</span><span>Connected${c.connected_after_ms ? ` in ${(c.connected_after_ms / 1000).toFixed(1)} s` : ''}</span></div>
        <div class="kv"><span>Video${c.video ? '' : ' (not shown)'}</span><span data-live="video">–</span></div>
        <div class="kv"><span>Game audio</span><span data-live="audio">–</span></div></div>` : ''}
      ${videoSettings()}
    </aside>`
  return main + side
}

function viewPads() {
  return `<div class="grow stack">
      <div><h1>Controllers</h1><p class="muted">Player order is the order the controllers were connected. Unplug and reconnect a controller to move it to the end.</p></div>
      ${S.steamless_running ? `<div class="warnbox">SteamlessController is running. ZeroPad reads the Steam Controller itself and ignores the copy SteamlessController makes, so you can close it.</div>` : ''}
      ${steamTip()}
      <ul class="list">${padsList(false)}</ul>
      <p class="muted small">Works with PlayStation, Xbox, Switch, Steam and most other controllers connected to this ${DEVICE}.</p>
    </div>`
}

function viewConsoles() {
  const c = S.conn
  const gt = S.auth.state === 'signed-in' ? S.auth.gamertag : ''
  const list = S.consoles.map((x) => {
    const active = c.console && c.console.server_id === x.server_id && c.phase !== 'idle'
    return `<li class="item ${active ? 'sel' : ''}">
      <span class="dot ${x.power_state === 'On' ? 'ok' : 'warn'}"></span>
      <div class="grow"><div class="name">${esc(x.device_name)}</div><div class="muted small">${esc(x.console_type)} · ${esc(x.power_state)}${active ? ' · ' + esc(c.phase) : ''}</div></div>
      ${active ? `<button class="btn small" data-key="dc-${esc(x.server_id)}" data-act="disconnect">Disconnect</button>`
        : `<button class="btn small ${x.power_state === 'On' ? 'primary' : ''}" data-key="c-${esc(x.server_id)}" data-act="connect" data-id="${esc(x.server_id)}">Connect</button>`}
    </li>`
  }).join('')
  return `<div class="grow stack" style="max-width: 760px">
      <h1>Your consoles</h1>
      ${S.consoles_error ? `<div class="errbox">${esc(S.consoles_error)}</div>` : ''}
      <ul class="list">${list || '<li class="item muted">No consoles found. Turn on remote features on your Xbox: Settings → Devices &amp; connections → Remote features.</li>'}</ul>
      <div class="row"><button class="btn small" data-key="refresh" data-act="refresh">Refresh</button></div>
      <label class="check"><input type="checkbox" data-key="auto" data-act="auto" ${S.settings.auto_connect ? 'checked' : ''}> Connect to the last console when ZeroPad opens</label>
      <div class="item"><div class="grow"><div class="name">${S.mock ? 'Test mode (mock Xbox)' : 'Signed in' + (gt ? ' as ' + esc(gt) : '')}</div><div class="muted small">Only one Remote Play connection per console at a time.</div></div>
        <button class="btn small" data-key="signout" data-act="signout">Sign out</button></div>
    </div>`
}

// ---------- drawing ----------
function draw() {
  if (!S) return
  const pillDot = $('pillDot'), pillText = $('pillText')
  const c = S.conn
  if (!signedIn()) {
    pillDot.className = 'dot ' + (S.auth.state === 'waiting' ? 'warn' : '')
    pillText.textContent = S.auth.state === 'waiting' ? 'Waiting for sign-in' : 'Not signed in'
  } else if (c.phase === 'connected') {
    pillDot.className = 'dot ok'
    pillText.textContent = (c.console ? c.console.device_name : 'Xbox') + ' · connected'
  } else if (c.phase === 'connecting') {
    pillDot.className = 'dot warn'
    pillText.textContent = 'Connecting…'
  } else {
    pillDot.className = 'dot'
    pillText.textContent = 'Not connected'
  }

  $('tabs').hidden = !signedIn()
  for (const v of ['signin', 'playing', 'pads', 'keys', 'consoles']) $('view-' + v).hidden = true
  const watch = signedIn() && view === 'keys'
  if (watch !== watching) { watching = watch; invoke('watch_pads', { on: watch }) }
  if (!signedIn()) {
    $('view-signin').hidden = false
    paint('signinBody', viewSignin())
    return
  }
  document.querySelectorAll('#tabs button').forEach((b) => b.setAttribute('aria-current', b.dataset.view === view ? 'page' : 'false'))
  $('view-' + view).hidden = false
  if (view === 'playing') paint('view-playing', viewPlaying())
  if (view === 'pads') paint('view-pads', viewPads())
  if (view === 'consoles') paint('view-consoles', viewConsoles())
  if (view === 'keys') { paint('view-keys', viewKeys()); applyRaw() }
  live()
}

// Values that change every second are written in place, without redrawing.
function live() {
  if (!S) return
  const c = S.conn
  const set = (k, v) => document.querySelectorAll(`[data-live="${k}"]`).forEach((e) => { if (e.textContent !== v) e.textContent = v })
  set('status', c.status)
  set('video', c.video_kbps ? `${(c.video_kbps / 1000).toFixed(2)} Mbit/s` : '–')
  set('audio', c.audio_kbps ? `${c.audio_kbps} kbit/s` : '–')
  if (c.playing) set('played', playedFor(c.playing.since))
}
setInterval(live, 1000)

// ---------- actions ----------
document.addEventListener('click', async (ev) => {
  const t = ev.target.closest('[data-act], #tabs button')
  if (!t) return
  if (t.parentElement && t.parentElement.id === 'tabs') { view = t.dataset.view; draw(); return }
  const act = t.dataset.act
  if (act && act.startsWith('k-')) { await keysAction(act, t); return }
  if (act === 'signin') { t.disabled = true; try { await call('sign_in') } finally { t.disabled = false } }
  if (act === 'open-link') call('open_link', { url: t.dataset.url })
  if (act === 'connect') { view = 'playing'; await call('connect', { serverId: t.dataset.id }); draw() }
  if (act === 'disconnect') await call('disconnect')
  if (act === 'show-video') await showVideo(true)
  if (act === 'vq') await call('set_video_settings', { quality: t.dataset.v })
  if (act === 'refresh') { t.disabled = true; try { await call('refresh_consoles') } finally { t.disabled = false } }
  if (act === 'signout') await call('sign_out')
  if (act === 'view') { view = t.dataset.view; draw() }
})
document.addEventListener('change', (ev) => {
  if (ev.target.dataset.act === 'vsound') call('set_video_settings', { sound: ev.target.checked })
  if (ev.target.dataset.act === 'auto') call('set_auto_connect', { on: ev.target.checked })
})

// Controller navigation (only while not connected; then the controller plays on the Xbox).
// Moves through controls in their normal order, like Tab / Shift+Tab.
function focusables() {
  // With the picker open, only its buttons; otherwise the page.
  const root = $('picker').open ? $('picker') : document
  return Array.from(root.querySelectorAll('button, input, a[href]')).filter((e) => !e.disabled && e.offsetParent !== null && (root !== document || !$('picker').contains(e)))
}
function move(dir) {
  const list = focusables()
  if (list.length === 0) return
  const i = list.indexOf(document.activeElement)
  const next = i < 0 ? (dir > 0 ? 0 : list.length - 1) : Math.min(list.length - 1, Math.max(0, i + dir))
  list[next].focus()
  list[next].scrollIntoView({ block: 'nearest' })
}
T.event.listen('nav', (e) => {
  const n = e.payload
  // While waiting for "press it on the controller", the press is the answer, not navigation.
  if ((picker && picker.capture) || Date.now() < navBlockUntil) return
  const a = document.activeElement
  // Left / right change a focused slider.
  if (a && a.type === 'range' && (n === 'left' || n === 'right')) {
    if (n === 'left') a.stepDown(); else a.stepUp()
    a.dispatchEvent(new Event('input', { bubbles: true }))
    a.dispatchEvent(new Event('change', { bubbles: true }))
    return
  }
  if (n === 'up' || n === 'left') move(-1)
  else if (n === 'down' || n === 'right') move(1)
  else if (n === 'ok' && a && a !== document.body) a.click()
  else if (n === 'back') { if ($('picker').open) closePicker(); else { view = 'playing'; draw() } }
})

T.event.listen('state', (e) => { S = e.payload; draw() })
T.event.listen('toast', (e) => toast(e.payload))
invoke('get_state').then((s) => { S = s; draw() })
