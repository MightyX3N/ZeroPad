// ZeroPad keybind editor: profiles per controller type and per game, buttons, touchpads, gyro, sticks.
// Uses the globals from app.js (S, esc, call, paint, draw, toast).
'use strict'

const XBOX = [
  ['A', 'A'], ['B', 'B'], ['X', 'X'], ['Y', 'Y'], ['LeftBumper', 'LB'], ['RightBumper', 'RB'], ['LeftTrigger', 'LT'], ['RightTrigger', 'RT'],
  ['View', 'View'], ['Menu', 'Menu'], ['Xbox', 'Xbox button'], ['LeftStick', 'Left stick click'], ['RightStick', 'Right stick click'],
  ['DPadUp', 'D-pad up'], ['DPadDown', 'D-pad down'], ['DPadLeft', 'D-pad left'], ['DPadRight', 'D-pad right'], ['Nothing', 'Nothing'],
]
const XNAME = Object.fromEntries(XBOX)
const DEFAULT_BIND = {
  south: 'A', east: 'B', west: 'X', north: 'Y', back: 'View', guide: 'Xbox', start: 'Menu', 'left-stick': 'LeftStick', 'right-stick': 'RightStick',
  'left-shoulder': 'LeftBumper', 'right-shoulder': 'RightBumper', 'd-pad-up': 'DPadUp', 'd-pad-down': 'DPadDown', 'd-pad-left': 'DPadLeft', 'd-pad-right': 'DPadRight',
}
const ALL_INPUTS = ['south', 'east', 'west', 'north', 'back', 'guide', 'start', 'left-stick', 'right-stick', 'left-shoulder', 'right-shoulder',
  'd-pad-up', 'd-pad-down', 'd-pad-left', 'd-pad-right', 'misc1', 'left-paddle1', 'right-paddle1', 'left-paddle2', 'right-paddle2',
  'touchpad1-click', 'touchpad2-click', 'touchpad1-touch', 'touchpad2-touch', 'left-stick-touch', 'right-stick-touch', 'left-grip-touch',
  'right-grip-touch', 'left-trigger-pull', 'right-trigger-pull']
const BASIC = ALL_INPUTS.slice(0, 15).concat(['left-trigger-pull', 'right-trigger-pull'])
// What a controller type has, for editing a profile with no such controller connected.
const KIND_INPUTS = {
  'steam-controller': ALL_INPUTS,
  'dual-sense': BASIC.concat(['misc1', 'touchpad1-click', 'touchpad1-touch']),
  'dual-shock4': BASIC.concat(['touchpad1-click', 'touchpad1-touch']),
  xbox: BASIC.concat(['misc1', 'left-paddle1', 'right-paddle1', 'left-paddle2', 'right-paddle2']),
  'switch-pro': BASIC.concat(['misc1']),
  other: BASIC.concat(['misc1', 'left-paddle1', 'right-paddle1', 'left-paddle2', 'right-paddle2']),
}
const KIND_TOUCHPADS = { 'steam-controller': 2, 'dual-sense': 1, 'dual-shock4': 1 }

function inputName(i, kind) {
  const ps = kind === 'dual-sense' || kind === 'dual-shock4'
  const sw = kind === 'switch-pro'
  const st = kind === 'steam-controller'
  const face = ps ? { south: 'Cross', east: 'Circle', west: 'Square', north: 'Triangle' }
    : sw ? { south: 'B', east: 'A', west: 'Y', north: 'X' } : { south: 'A', east: 'B', west: 'X', north: 'Y' }
  const pos = { south: 'bottom', east: 'right', west: 'left', north: 'top' }
  if (face[i]) return [face[i], `Face button, ${pos[i]}`]
  const one = st ? ['Left touchpad', 'Right touchpad'] : ['Touchpad', 'Touchpad 2']
  const n = {
    back: [ps ? (kind === 'dual-sense' ? 'Create' : 'Share') : sw ? 'Minus (−)' : 'View', ''],
    start: [ps ? 'Options' : sw ? 'Plus (+)' : 'Menu', ''],
    guide: [ps ? 'PS button' : sw ? 'Home' : st ? 'Steam button' : 'Guide button', ''],
    'left-stick': ['Left stick click', ''], 'right-stick': ['Right stick click', ''],
    'left-shoulder': [ps ? 'L1' : sw ? 'L' : 'Left bumper', ''], 'right-shoulder': [ps ? 'R1' : sw ? 'R' : 'Right bumper', ''],
    'd-pad-up': ['D-pad up', ''], 'd-pad-down': ['D-pad down', ''], 'd-pad-left': ['D-pad left', ''], 'd-pad-right': ['D-pad right', ''],
    misc1: [st ? 'Quick access (…)' : ps ? 'Mic button' : sw ? 'Capture' : 'Share', ''],
    'left-paddle1': [st ? 'L4' : 'Left paddle 1', 'Back button, left upper'], 'right-paddle1': [st ? 'R4' : 'Right paddle 1', 'Back button, right upper'],
    'left-paddle2': [st ? 'L5' : 'Left paddle 2', 'Back button, left lower'], 'right-paddle2': [st ? 'R5' : 'Right paddle 2', 'Back button, right lower'],
    'touchpad1-click': [one[0] + ' press', 'Pressing it down'], 'touchpad2-click': [one[1] + ' press', 'Pressing it down'],
    'touchpad1-touch': [one[0] + ' touch', 'A finger on it'], 'touchpad2-touch': [one[1] + ' touch', 'A finger on it'],
    'left-stick-touch': ['Left stick top', 'Thumb resting on the stick'], 'right-stick-touch': ['Right stick top', 'Thumb resting on the stick'],
    'left-grip-touch': ['Left grip', 'Hand on the back grip'], 'right-grip-touch': ['Right grip', 'Hand on the back grip'],
    'left-trigger-pull': [(ps ? 'L2' : sw ? 'ZL' : 'Left trigger') + ' pulled fully', ''],
    'right-trigger-pull': [(ps ? 'R2' : sw ? 'ZR' : 'Right trigger') + ' pulled fully', ''],
  }[i]
  return n || [i, '']
}

const MODES = [
  ['off', 'Off'], ['stick-swipe', 'Camera (swipe)'], ['stick-position', 'Stick (position)'], ['d-pad', 'D-pad'], ['four-buttons', '4 buttons'], ['two-buttons', '2 buttons'],
]
const MODE_HELP = {
  off: 'The touchpad does nothing. Its press and touch can still be bound under Buttons.',
  'stick-swipe': 'The camera follows your finger like a laptop touchpad: the faster you swipe, the faster it turns, and it stops when your finger stops.',
  'stick-position': 'Where your finger is, is where the stick is. The middle is the stick at rest; it reaches full a little before the edge.',
  'd-pad': 'The top, bottom, left and right of the touchpad are the D-pad.',
  'four-buttons': 'The top, bottom, left and right of the touchpad are four buttons you choose.',
  'two-buttons': 'The left and right halves of the touchpad are two buttons you choose.',
}

let K = { padId: null, kind: null, tab: 'buttons', raw: {}, prevPressed: {} }
let navBlockUntil = 0
let picker = null // { options, onPick, capture, opened, padId }

function kindLabel(k) { return KIND[k] || 'Controller' }
function title() { return S.conn.phase === 'connected' && S.conn.playing ? S.conn.playing : null }

function keysTarget() {
  const pads = S.pads.filter((p) => !p.ignored)
  let pad = pads.find((p) => p.id === K.padId)
  if (!pad && K.padId === null && pads.length) pad = pads.slice().sort((a, b) => (a.slot ?? 9) - (b.slot ?? 9))[0]
  if (pad) { K.padId = pad.id; K.kind = pad.kind }
  if (!K.kind) K.kind = 'xbox'
  return { pads, pad: pad || null, kind: pad ? pad.kind : K.kind }
}

function resolveName(kind) {
  const t = title()
  const g = t && S.profiles.by_game[t.title_id]
  return (g && g.by_kind[kind]) || S.profiles.by_kind[kind]
}
function currentProfile(kind) {
  const name = resolveName(kind)
  return S.profiles.profiles.find((p) => p.name === name) || S.profiles.profiles[0]
}

function seg(key, options, current, act, extra = '') {
  return `<div class="seg" role="group">${options.map(([v, l]) => `<button type="button" data-key="${esc(key + '-' + v)}" data-act="${act}" data-v="${esc(v)}" ${extra} aria-pressed="${String(v) === String(current)}">${esc(l)}</button>`).join('')}</div>`
}
function check(key, act, on, label, extra = '') {
  return `<label class="check"><input type="checkbox" data-key="${esc(key)}" data-act="${act}" ${extra} ${on ? 'checked' : ''}> ${esc(label)}</label>`
}
function range(key, act, v, min, max, step, shown, extra = '') {
  return `<input type="range" data-key="${esc(key)}" data-act="${act}" ${extra} min="${min}" max="${max}" step="${step}" value="${v}" aria-label="${esc(key)}"><span class="val" data-val="${esc(key)}">${esc(shown)}</span>`
}

function viewKeys() {
  const { pads, pad, kind } = keysTarget()
  const prof = currentProfile(kind)
  const t = title()
  const inputs = pad ? pad.inputs : KIND_INPUTS[kind] || BASIC
  const touchpads = pad ? Math.min(2, pad.touchpads) : (KIND_TOUCHPADS[kind] || 0)
  const gyro = pad ? pad.gyro : kind === 'steam-controller' || kind === 'dual-sense' || kind === 'dual-shock4' || kind === 'switch-pro'
  const haptics = pad ? pad.haptics : kind === 'steam-controller'
  const gameChoice = t && S.profiles.by_game[t.title_id] ? S.profiles.by_game[t.title_id].by_kind[kind] : null

  const chooser = pads.length
    ? seg('pad', pads.map((p) => [p.id, (p.slot !== null ? `P${p.slot + 1} · ` : '') + p.name]), pad && pad.id, 'k-pad')
    : seg('kind', Object.keys(KIND).map((k) => [k, KIND[k]]), kind, 'k-kind')

  let body = ''
  if (K.tab === 'buttons') {
    body = `<p class="muted small">Press a control on the controller to see it light up. Choose what it does on the Xbox.</p>
      <div class="row"><button class="btn small" data-key="find" data-act="k-find" ${pad ? '' : 'disabled'}>Find a control by pressing it</button></div>
      <div class="binds">${inputs.map((i) => {
        const [n, sub] = inputName(i, kind)
        const b = prof.buttons[i] || DEFAULT_BIND[i] || 'Nothing'
        return `<div class="bind" data-input="${esc(i)}"><div class="in"><div>${esc(n)}</div>${sub ? `<div class="sub">${esc(sub)}</div>` : ''}</div>
          <button class="btn small ${b === 'Nothing' ? 'none' : ''}" data-key="b-${esc(i)}" data-act="k-bind" data-input="${esc(i)}">${esc(XNAME[b] || b)}</button></div>`
      }).join('')}</div>`
  } else if (K.tab === 'touchpads') {
    if (!touchpads) body = `<p class="muted">This controller has no touchpad.</p>`
    else {
      body = `<div class="pads2">${[0, 1].slice(0, touchpads).map((n) => {
        const c = prof.touchpads[n]
        const name = touchpads === 2 ? (n === 0 ? 'Left touchpad' : 'Right touchpad') : 'Touchpad'
        const dirs = c.mode === 'four-buttons' ? [['up', 'Top'], ['down', 'Bottom'], ['left', 'Left'], ['right', 'Right']]
          : c.mode === 'two-buttons' ? [['left', 'Left half'], ['right', 'Right half']] : []
        return `<div class="card stack">
          <div class="row" style="justify-content:space-between"><h2 style="margin:0">${name}</h2></div>
          <div class="row" style="align-items:flex-start;gap:20px">
            <div class="tpad" data-tpad="${n}"><div class="flash"></div><div class="finger"></div></div>
            <p class="muted small" style="flex:1 1 160px;margin:0">${esc(MODE_HELP[c.mode])}</p>
          </div>
          ${seg('mode' + n, MODES, c.mode, 'k-tp', `data-pad="${n}" data-f="mode"`)}
          ${c.mode.startsWith('stick') ? `
            <div class="field"><span class="lbl">Moves</span><div class="ctl">${seg('stick' + n, [['left', 'Left stick'], ['right', 'Right stick']], c.stick, 'k-tp', `data-pad="${n}" data-f="stick"`)}</div></div>
            <div class="field"><span class="lbl">Sensitivity</span><div class="ctl">${range('tsens' + n, 'k-tp-range', c.sensitivity, 0.2, 3, 0.1, c.sensitivity.toFixed(1) + '×', `data-pad="${n}" data-f="sensitivity"`)}</div></div>
            <div class="field"><span class="lbl">Game dead zone fix</span><div class="ctl">${range('tadz' + n, 'k-tp-range', c.anti_deadzone, 0, 0.6, 0.01, Math.round(c.anti_deadzone * 100) + '%', `data-pad="${n}" data-f="anti_deadzone"`)}</div></div>
            <p class="muted small" style="margin:0">Games ignore small stick movements. This makes small finger movements count. Raise it if small movements do nothing; lower it if the camera jumps.</p>
            ${c.mode === 'stick-swipe' ? check('trk' + n, 'k-tp-check', c.trackball, 'Keep turning after a quick swipe, then slow down (trackball)', `data-pad="${n}" data-f="trackball"`) : ''}` : ''}
          ${['d-pad', 'four-buttons', 'two-buttons'].includes(c.mode) ? check('req' + n, 'k-tp-check', c.require_click, 'Only when pressed down (touching alone does nothing)', `data-pad="${n}" data-f="require_click"`) : ''}
          ${dirs.map(([d, l]) => `<div class="field"><span class="lbl">${l}</span><div class="ctl"><button class="btn small" data-key="tb${n}${d}" data-act="k-tp-bind" data-pad="${n}" data-f="${d}">${esc(XNAME[c[d]] || c[d])}</button></div></div>`).join('')}
          ${haptics ? check('hap' + n, 'k-tp-check', c.haptics, 'Haptics: feel a click when pressing, ticks when moving', `data-pad="${n}" data-f="haptics"`) : ''}
        </div>`
      }).join('')}</div>
      ${haptics ? `<div class="card stack"><h2 style="margin:0">Haptic strength</h2>
        <div class="field"><span class="lbl">Strength</span><div class="ctl">${range('gain', 'k-gain', prof.haptic_gain_db, -12, 6, 1, gainText(prof.haptic_gain_db))}
        <button class="btn small" data-key="testhap" data-act="k-testhap" ${pad ? '' : 'disabled'}>Feel it</button></div></div>
        <p class="muted small">Like Steam: the touchpads click when you press them down, and tick while your finger moves, so you can feel the difference between a tap and a press.</p></div>`
        : (touchpads ? `<p class="muted small">Touchpad haptics are only on the Steam Controller.</p>` : '')}`
    }
  } else if (K.tab === 'gyro') {
    const g = prof.gyro
    const w = g.activation.when
    const inp = g.activation.input || 'right-stick-touch'
    body = !gyro ? `<p class="muted">This controller has no gyro.</p>` : `<div class="card stack" style="max-width:820px">
      <div class="field"><span class="lbl">Gyro moves</span><div class="ctl">${seg('gout', [['off', 'Nothing (off)'], ['right-stick', 'Right stick (aim)'], ['left-stick', 'Left stick']], g.output, 'k-gyro', 'data-f="output"')}</div></div>
      ${g.output === 'off' ? '' : `
      <div class="field"><span class="lbl">When</span><div class="ctl">${seg('gwhen', [['always', 'Always'], ['while-held', 'While holding'], ['off-while-held', 'Except while holding'], ['toggle', 'Turn on/off with']], w, 'k-gwhen')}</div></div>
      ${w === 'always' ? '' : `<div class="field"><span class="lbl">${w === 'toggle' ? 'Button that turns it on/off' : 'Control'}</span><div class="ctl">
        <button class="btn small" data-key="ginput" data-act="k-ginput">${esc(inputName(inp, kind)[0])}</button>
        <span class="muted small">Any button or touch, e.g. thumb on the right stick top.</span></div></div>`}
      <div class="field"><span class="lbl">Sensitivity</span><div class="ctl">${range('gsens', 'k-gyro-range', g.sensitivity, 0.1, 3, 0.05, g.sensitivity.toFixed(2), 'data-f="sensitivity"')}</div></div>
      <div class="field"><span class="lbl">Game dead zone fix</span><div class="ctl">${range('gadz', 'k-gyro-range', g.anti_deadzone, 0, 0.4, 0.01, Math.round(g.anti_deadzone * 100) + '%', 'data-f="anti_deadzone"')}</div></div>
      <p class="muted small" style="margin:0">Games ignore small stick movements. This lifts small gyro movements past that, so slow aiming still moves. Raise it if small movements do nothing; lower it if aim drifts.</p>
      <div class="row">${check('ginvx', 'k-gyro-check', g.invert_x, 'Invert left/right', 'data-f="invert_x"')}${check('ginvy', 'k-gyro-check', g.invert_y, 'Invert up/down', 'data-f="invert_y"')}</div>
      <div class="livetag" data-gyrolive><span class="dot"></span><span>Gyro is off right now</span></div>`}
    </div>`
  } else {
    body = `<div class="card stack" style="max-width:820px">
      <div class="field"><span class="lbl">Dead zone</span><div class="ctl">${range('dz', 'k-stick-range', prof.deadzone, 0, 0.4, 0.01, Math.round(prof.deadzone * 100) + '%', 'data-f="deadzone"')}</div></div>
      <p class="muted small" style="margin:0">How far a stick must move before it counts. Raise it if a worn stick drifts.</p>
      ${check('invl', 'k-stick-check', prof.invert_left_y, 'Invert left stick up/down', 'data-f="invert_left_y"')}
      ${check('invr', 'k-stick-check', prof.invert_right_y, 'Invert right stick up/down', 'data-f="invert_right_y"')}
      ${check('swap', 'k-stick-check', prof.swap_sticks, 'Swap left and right sticks', 'data-f="swap_sticks"')}
    </div>`
  }

  const others = S.profiles.profiles.filter((p) => p.name !== prof.name)
  return `<div class="grow stack">
    <div><h1>Keybinds</h1><p class="muted">Each controller type has its own profile, and a game can have its own too: it switches in by itself when that game is running.</p></div>
    ${steamTip()}
    <div class="card stack">
      <div class="field"><span class="lbl">${pads.length ? 'Controller' : 'Controller type'}</span><div class="ctl">${chooser}</div></div>
      <div class="field"><span class="lbl">${esc(kindLabel(kind))} profile</span><div class="ctl">
        <button class="btn small" data-key="pick-kind" data-act="k-assign" data-game="0">${esc(S.profiles.by_kind[kind] || 'Default')}</button>
        <span class="muted small">for all games</span></div></div>
      ${t ? `<div class="field"><span class="lbl">In ${esc(t.name || 'this game')}</span><div class="ctl">
        <button class="btn small" data-key="pick-game" data-act="k-assign" data-game="1">${esc(gameChoice || 'Same as all games')}</button></div></div>` : ''}
      <div class="field"><span class="lbl">Editing</span><div class="ctl">
        <input type="text" data-key="pname" id="pname" value="${esc(prof.name)}" aria-label="Profile name" maxlength="40">
        <button class="btn small" data-key="rename" data-act="k-rename">Rename</button>
        <button class="btn small" data-key="copy" data-act="k-copy">Make a copy</button>
        <button class="btn small" data-key="del" data-act="k-delete" ${S.profiles.profiles.length > 1 ? '' : 'disabled'}>Delete</button></div></div>
      ${others.length === 0 ? '' : ''}
    </div>
    <nav class="subtabs" aria-label="Keybind sections">${[['buttons', 'Buttons'], ['touchpads', 'Touchpads'], ['gyro', 'Gyro'], ['sticks', 'Sticks']].map(([v, l]) =>
      `<button type="button" data-key="st-${v}" data-act="k-tab" data-v="${v}" aria-current="${K.tab === v ? 'page' : 'false'}">${l}</button>`).join('')}</nav>
    ${body}
  </div>`
}

function gainText(db) { return (db > 0 ? '+' : '') + db + ' dB' }

function steamTip() {
  return S.steam_running ? `<div class="warnbox">Steam is running. Steam can take over controllers with its own desktop layout (for example the right stick or touchpads moving the mouse), which gets in the way. Close Steam while you play with ZeroPad.</div>` : ''
}

// ---------- live state from the controller ----------
function applyRaw() {
  const r = K.raw[K.padId]
  const pressed = new Set(r ? r.pressed : [])
  document.querySelectorAll('#view-keys .bind').forEach((e) => e.classList.toggle('on', pressed.has(e.dataset.input)))
  document.querySelectorAll('#view-keys .tpad').forEach((e) => {
    const n = Number(e.dataset.tpad)
    const t = r && r.touch[n]
    const f = e.querySelector('.finger')
    f.style.display = t ? 'block' : 'none'
    if (t) { f.style.left = (t.x * 100) + '%'; f.style.top = (t.y * 100) + '%' }
    e.classList.toggle('click', pressed.has(n === 0 ? 'touchpad1-click' : 'touchpad2-click'))
  })
  const g = document.querySelector('[data-gyrolive]')
  if (g) {
    const on = !!(r && r.gyro_active)
    g.classList.toggle('on', on)
    g.querySelector('.dot').className = 'dot' + (on ? ' ok' : '')
    g.querySelector('span:last-child').textContent = on ? 'Gyro is on right now' : 'Gyro is off right now'
  }
}

T.event.listen('pad-raw', (e) => {
  const { id, view } = e.payload
  const before = new Set((K.raw[id] && K.raw[id].pressed) || [])
  K.raw[id] = view
  if (picker && picker.capture && (picker.padId === null || picker.padId === id) && Date.now() - picker.opened > 400) {
    const fresh = view.pressed.filter((i) => !before.has(i) && (!picker.allowed || picker.allowed.includes(i)))
    // A press usually starts with a touch (finger on the touchpad, thumb on the stick): wait a
    // moment for the press before taking the touch.
    const press = fresh.find((i) => !i.endsWith('-touch'))
    const p = picker
    if (press) { clearTimeout(p.touchTimer); closePicker(); p.onPick(press); return }
    if (fresh.length && !p.touchTimer) {
      p.touchTimer = setTimeout(() => { if (picker === p) { closePicker(); p.onPick(fresh[0]) } }, 350)
    }
  }
  if (id === K.padId) applyRaw()
})
T.event.listen('pad-haptic', (e) => {
  if (e.payload.id !== K.padId) return
  const f = document.querySelector(`#view-keys .tpad[data-tpad="${e.payload.touchpad}"] .flash`)
  if (f) { f.classList.add('go'); requestAnimationFrame(() => requestAnimationFrame(() => f.classList.remove('go'))) }
})

// ---------- picker dialog ----------
function openPicker(titleText, options, current, onPick, opts = {}) {
  const d = $('picker')
  $('pickerTitle').textContent = titleText
  $('pickerHint').hidden = !opts.hint
  $('pickerHint').textContent = opts.hint || ''
  $('pickerList').innerHTML = (opts.capture ? `<div class="capture" style="grid-column:1/-1"><div class="spinner" aria-hidden="true"></div>${esc(opts.captureText || 'Press it on the controller…')}</div>` : '') +
    options.map(([v, l, sub]) => `<button type="button" data-pick="${esc(v)}" aria-pressed="${v === current}">${esc(l)}${sub ? `<span class="sub">${esc(sub)}</span>` : ''}</button>`).join('')
  picker = { onPick, capture: !!opts.capture, opened: Date.now(), padId: opts.padId ?? null, allowed: opts.allowed || null, touchTimer: null }
  navBlockUntil = Date.now() + 400
  if (!d.open) d.showModal()
  const cur = d.querySelector('[aria-pressed="true"]') || d.querySelector('[data-pick]') || $('pickerCancel')
  cur.focus()
}
function closePicker() {
  if (picker && picker.capture) navBlockUntil = Date.now() + 400
  picker = null
  const d = $('picker')
  if (d.open) d.close()
}
$('pickerList').addEventListener('click', (ev) => {
  const b = ev.target.closest('[data-pick]')
  if (!b || !picker) return
  const p = picker
  closePicker()
  p.onPick(b.dataset.pick)
})
$('pickerCancel').addEventListener('click', closePicker)
$('picker').addEventListener('close', () => { picker = null })

// ---------- editing ----------
async function saveProfile(mutate) {
  const { kind } = keysTarget()
  const p = structuredClone(currentProfile(kind))
  const original = p.name
  mutate(p)
  await call('save_profile', { original, profile: p })
}

function uniqueName(base) {
  let n = base, i = 2
  while (S.profiles.profiles.some((p) => p.name === n)) n = `${base} ${i++}`
  return n
}

function xboxOptions() { return XBOX.map(([v, l]) => [v, l]) }

function bindInput(input) {
  const { kind } = keysTarget()
  const prof = currentProfile(kind)
  const cur = prof.buttons[input] || DEFAULT_BIND[input] || 'Nothing'
  openPicker(`${inputName(input, kind)[0]} does…`, xboxOptions(), cur, (v) => saveProfile((p) => {
    if (v === (DEFAULT_BIND[input] || 'Nothing')) delete p.buttons[input]
    else p.buttons[input] = v
  }))
}

async function keysAction(act, t) {
  const { pad, kind } = keysTarget()
  if (act === 'k-pad') { K.padId = Number(t.dataset.v); draw(); return true }
  if (act === 'k-kind') { K.kind = t.dataset.v; draw(); return true }
  if (act === 'k-tab') { K.tab = t.dataset.v; draw(); return true }
  if (act === 'k-bind') { bindInput(t.dataset.input); return true }
  if (act === 'k-find') {
    openPicker('Find a control', [], null, (i) => setTimeout(() => bindInput(i), 50),
      { capture: true, padId: pad && pad.id, captureText: 'Press, touch or pull the control on the controller…' })
    return true
  }
  if (act === 'k-assign') {
    const game = t.dataset.game === '1'
    const opts = S.profiles.profiles.map((p) => [p.name, p.name])
    if (game) opts.unshift(['', 'Same as all games'])
    const current = game ? ((title() && S.profiles.by_game[title().title_id] || { by_kind: {} }).by_kind[kind] || '') : S.profiles.by_kind[kind]
    openPicker(game ? `Profile in ${title().name || 'this game'}` : `Profile for ${kindLabel(kind)}`, opts, current,
      (v) => call('assign_profile', { kind, name: v || null, forGame: game }))
    return true
  }
  if (act === 'k-rename') {
    const name = $('pname').value.trim()
    if (!name) { toast('Give the profile a name'); return true }
    await saveProfile((p) => { p.name = name })
    return true
  }
  if (act === 'k-copy') {
    const src = currentProfile(kind)
    const copy = structuredClone(src)
    copy.name = uniqueName(src.name + ' copy')
    await call('save_profile', { original: null, profile: copy })
    // Use the copy where the original was used for this controller (this game if one is running and has its own).
    const t2 = title()
    const forGame = !!(t2 && S.profiles.by_game[t2.title_id] && S.profiles.by_game[t2.title_id].by_kind[kind])
    await call('assign_profile', { kind, name: copy.name, forGame })
    toast(`Made "${copy.name}"`)
    return true
  }
  if (act === 'k-delete') {
    const name = currentProfile(kind).name
    await call('delete_profile', { name })
    toast(`Deleted "${name}"`)
    return true
  }
  if (act === 'k-tp') {
    const n = Number(t.dataset.pad), f = t.dataset.f
    await saveProfile((p) => { p.touchpads[n][f] = t.dataset.v })
    return true
  }
  if (act === 'k-tp-bind') {
    const n = Number(t.dataset.pad), f = t.dataset.f
    const cur = currentProfile(kind).touchpads[n][f]
    openPicker('Touchpad area does…', xboxOptions(), cur, (v) => saveProfile((p) => { p.touchpads[n][f] = v }))
    return true
  }
  if (act === 'k-testhap') { if (pad) call('test_haptic', { padId: pad.id, touchpad: 1, gainDb: currentProfile(kind).haptic_gain_db }); return true }
  if (act === 'k-gyro') { await saveProfile((p) => { p.gyro[t.dataset.f] = t.dataset.v }); return true }
  if (act === 'k-gwhen') {
    const w = t.dataset.v
    await saveProfile((p) => { p.gyro.activation = w === 'always' ? { when: 'always' } : { when: w, input: p.gyro.activation.input || 'right-stick-touch' } })
    return true
  }
  if (act === 'k-ginput') {
    const inputs = pad ? pad.inputs : KIND_INPUTS[kind] || BASIC
    const g = currentProfile(kind).gyro
    openPicker('Gyro control', inputs.map((i) => { const [n, s] = inputName(i, kind); return [i, n, s] }), g.activation.input,
      (v) => saveProfile((p) => { p.gyro.activation = { when: p.gyro.activation.when === 'always' ? 'while-held' : p.gyro.activation.when, input: v } }),
      { capture: !!pad, padId: pad && pad.id, allowed: inputs, captureText: 'Press or touch it on the controller, or choose below' })
    return true
  }
  return false
}

// Checkboxes and sliders.
document.addEventListener('change', (ev) => {
  const t = ev.target
  const act = t.dataset.act
  if (!act || !act.startsWith('k-')) return
  const v = t.type === 'checkbox' ? t.checked : Number(t.value)
  const f = t.dataset.f
  if (act === 'k-tp-check' || act === 'k-tp-range') saveProfile((p) => { p.touchpads[Number(t.dataset.pad)][f] = v })
  if (act === 'k-gyro-check' || act === 'k-gyro-range') saveProfile((p) => { p.gyro[f] = v })
  if (act === 'k-stick-check' || act === 'k-stick-range') saveProfile((p) => { p[f] = v })
  if (act === 'k-gain') {
    saveProfile((p) => { p.haptic_gain_db = v })
    const { pad } = keysTarget()
    if (pad) call('test_haptic', { padId: pad.id, touchpad: 1, gainDb: v })
  }
})
// Slider value text while dragging.
document.addEventListener('input', (ev) => {
  const t = ev.target
  if (t.type !== 'range') return
  const out = document.querySelector(`[data-val="${CSS.escape(t.dataset.key)}"]`)
  if (!out) return
  const v = Number(t.value)
  const k = t.dataset.key
  out.textContent = k === 'gain' ? gainText(v) : (k === 'dz' || k === 'gadz' || k.startsWith('tadz')) ? Math.round(v * 100) + '%' : k === 'gsens' ? v.toFixed(2) : v.toFixed(1) + '×'
})
