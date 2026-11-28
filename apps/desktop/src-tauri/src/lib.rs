// ZeroPad app (desktop and Android): sign in, pick an Xbox, and the controllers on this device play on it.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;
use zeropad_core::titles::{self, TitleInfo};
use zeropad_core::{Account, AuthState, Console, GssvClient, Quality, Session, SessionEvent, SessionOptions};
use zeropad_pads::keybinds::Profile;
use zeropad_pads::{PadEvent, PadInfo, PadKind, Pads};

mod profiles;

fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ZEROPAD_DATA_DIR") {
        return PathBuf::from(d);
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("ZeroPad")
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    last_console: Option<String>,
    auto_connect: bool,
    /// Show video picture: "low" (the small stream, instant), "upgrade" (switch to a good stream
    /// when shown: reconnects once), "always" (good stream from the start; more data).
    video_quality: String,
    /// Play the game sound on this device while the video is shown.
    video_sound: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self { last_console: None, auto_connect: true, video_quality: "upgrade".into(), video_sound: true }
    }
}

/// Video bitrate (kbit/s) for a stream shown on this device.
const VIDEO_KBPS: u32 = 8000;

#[derive(Debug, Clone, Serialize, Default)]
struct Playing {
    title_id: String,
    name: String,
    image: Option<String>,
    /// Unix seconds when this game was first seen in this session.
    since: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
struct Conn {
    /// "idle", "connecting", "connected"
    phase: String,
    console: Option<Console>,
    status: String,
    error: Option<String>,
    connected_after_ms: Option<u64>,
    video_kbps: u32,
    audio_kbps: u32,
    playing: Option<Playing>,
    /// The session carries a good video stream (not just the tiny one).
    hd: bool,
    /// The video is being shown on this device.
    video: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Snapshot {
    auth: AuthState,
    consoles: Vec<Console>,
    consoles_error: Option<String>,
    pads: Vec<PadInfo>,
    steamless_running: bool,
    steam_running: bool,
    conn: Conn,
    settings: Settings,
    profiles: profiles::Store,
    mock: bool,
}

struct Inner {
    auth: AuthState,
    consoles: Vec<Console>,
    consoles_error: Option<String>,
    pads: Vec<PadInfo>,
    steamless_running: bool,
    steam_running: bool,
    conn: Conn,
    settings: Settings,
    profiles: profiles::Store,
    session: Option<Session>,
    titles: Vec<TitleInfo>,
}

struct App {
    account: Arc<Account>,
    inner: Mutex<Inner>,
    /// Where video/audio frames go while the video is shown (the web view's channel).
    video_channel: std::sync::Mutex<Option<tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>>>,
    pads: std::sync::Mutex<Option<Pads>>,
    last_nav: std::sync::Mutex<Option<(u16, Instant)>>,
}

type AppState = Arc<App>;

impl App {
    async fn snapshot(&self) -> Snapshot {
        let i = self.inner.lock().await;
        Snapshot {
            auth: i.auth.clone(),
            consoles: i.consoles.clone(),
            consoles_error: i.consoles_error.clone(),
            pads: i.pads.clone(),
            steamless_running: i.steamless_running,
            steam_running: i.steam_running,
            conn: i.conn.clone(),
            settings: i.settings.clone(),
            profiles: i.profiles.clone(),
            mock: self.account.is_mock(),
        }
    }
    fn save_settings(s: &Settings) {
        let _ = std::fs::create_dir_all(data_dir());
        let _ = std::fs::write(data_dir().join("settings.json"), serde_json::to_string_pretty(s).unwrap_or_default());
    }
}

/// Gives every controller the profile for its type and the game being played.
fn apply_profiles(st: &App, i: &Inner) {
    let title = i.conn.playing.as_ref().filter(|_| i.conn.phase == "connected").map(|p| p.title_id.as_str());
    if let Some(p) = st.pads.lock().unwrap().as_ref() {
        for pad in &i.pads {
            p.set_profile(pad.id, i.profiles.resolve(pad.kind, title));
        }
    }
}

async fn push(app: &AppHandle) {
    let st: State<'_, AppState> = app.state();
    let snap = st.snapshot().await;
    let _ = app.emit("state", snap);
}

#[tauri::command]
async fn get_state(st: State<'_, AppState>) -> Result<Snapshot, String> {
    Ok(st.snapshot().await)
}

#[derive(Serialize)]
struct CodeOut {
    code: String,
    url: String,
}

#[tauri::command]
async fn sign_in(app: AppHandle, st: State<'_, AppState>) -> Result<CodeOut, String> {
    let code = st.account.start_device_code().await.map_err(|e| format!("Could not reach Microsoft sign-in: {e:#}"))?;
    let out = CodeOut { code: code.user_code.clone(), url: code.verification_uri.clone() };
    st.inner.lock().await.auth = AuthState::Waiting { code: out.code.clone(), url: out.url.clone() };
    push(&app).await;
    let app2 = app.clone();
    let st2: AppState = st.inner().clone();
    tauri::async_runtime::spawn(async move {
        let res = st2.account.finish_device_code(&code).await;
        {
            let mut i = st2.inner.lock().await;
            i.auth = match &res {
                Ok(gamertag) => AuthState::SignedIn { gamertag: gamertag.clone() },
                Err(_) => AuthState::SignedOut,
            };
        }
        if let Err(e) = &res {
            let _ = app2.emit("toast", format!("{e:#}"));
        }
        push(&app2).await;
        if res.is_ok() {
            load_consoles(&app2, &st2).await;
        }
    });
    Ok(out)
}

#[tauri::command]
async fn sign_out(app: AppHandle, st: State<'_, AppState>) -> Result<(), String> {
    disconnect_inner(&st).await;
    st.account.sign_out().await.map_err(|e| e.to_string())?;
    {
        let mut i = st.inner.lock().await;
        i.auth = AuthState::SignedOut;
        i.consoles.clear();
    }
    push(&app).await;
    Ok(())
}

async fn load_consoles(app: &AppHandle, st: &AppState) {
    let res = async {
        let t = st.account.stream_token().await?;
        GssvClient::new(t.base_uri, t.token, Quality::Lowest).consoles().await
    }
    .await;
    let auto = {
        let mut i = st.inner.lock().await;
        match res {
            Ok(list) => {
                i.consoles = list;
                i.consoles_error = None;
            }
            Err(e) => i.consoles_error = Some(format!("{e:#}")),
        }
        // Auto-connect to the last console when it's on and nothing is connected yet.
        let last = i.settings.last_console.clone();
        let auto_on = i.settings.auto_connect && i.session.is_none();
        last.filter(|_| auto_on).and_then(|id| i.consoles.iter().find(|c| c.server_id == id && c.power_state == "On").cloned())
    };
    push(app).await;
    if let Some(c) = auto {
        let _ = connect_inner(app.clone(), st.clone(), c.server_id).await;
    }
}

#[tauri::command]
async fn refresh_consoles(app: AppHandle, st: State<'_, AppState>) -> Result<(), String> {
    load_consoles(&app, st.inner()).await;
    Ok(())
}

#[tauri::command]
async fn set_auto_connect(app: AppHandle, st: State<'_, AppState>, on: bool) -> Result<(), String> {
    {
        let mut i = st.inner.lock().await;
        i.settings.auto_connect = on;
        App::save_settings(&i.settings);
    }
    push(&app).await;
    Ok(())
}

#[tauri::command]
async fn connect(app: AppHandle, st: State<'_, AppState>, server_id: String) -> Result<(), String> {
    connect_inner(app, st.inner().clone(), server_id).await
}

async fn connect_inner(app: AppHandle, st: AppState, server_id: String) -> Result<(), String> {
    let hd = st.inner.lock().await.settings.video_quality == "always";
    connect_with(app, st, server_id, hd, false).await
}

/// Starts a session. `hd`: with a good video stream. `video`: the video is being shown (keep
/// showing it once connected).
async fn connect_with(app: AppHandle, st: AppState, server_id: String, hd: bool, video: bool) -> Result<(), String> {
    disconnect_inner(&st).await;
    let opts = if hd { SessionOptions::with_video(&server_id, VIDEO_KBPS) } else { SessionOptions::controller_only(&server_id) };
    let (session, mut events) = Session::start(st.account.clone(), opts);
    {
        let mut i = st.inner.lock().await;
        let console = i.consoles.iter().find(|c| c.server_id == server_id).cloned();
        let playing = i.conn.playing.clone().filter(|_| video);
        i.conn = Conn { phase: "connecting".into(), console, status: "Starting…".into(), hd, video, playing, ..Default::default() };
        i.session = Some(session.clone());
        i.settings.last_console = Some(server_id.clone());
        App::save_settings(&i.settings);
    }
    push(&app).await;

    // Forward events from this session (ignore them once another session replaced it).
    let st2 = st.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(e) = events.recv().await {
            let current = {
                let i = st2.inner.lock().await;
                i.session.as_ref().map(|s| s.id() == session.id()).unwrap_or(false)
            };
            let ended = matches!(e, SessionEvent::Ended { .. });
            if !current {
                break;
            }
            handle_session_event(&app, &st2, &session, e).await;
            if ended {
                break;
            }
        }
    });
    Ok(())
}

async fn handle_session_event(app: &AppHandle, st: &AppState, session: &Session, e: SessionEvent) {
    let mut lookup: Option<String> = None;
    {
        let mut i = st.inner.lock().await;
        match &e {
            SessionEvent::Status { text } => i.conn.status = text.clone(),
            SessionEvent::Ready { after_ms } => {
                i.conn.phase = "connected".into();
                i.conn.status = "Connected".into();
                i.conn.connected_after_ms = Some(*after_ms);
                if i.conn.video {
                    attach_video(st, session).await;
                }
            }
            SessionEvent::Stats { video_kbps, audio_kbps } => {
                i.conn.video_kbps = *video_kbps;
                i.conn.audio_kbps = *audio_kbps;
            }
            SessionEvent::Title(t) => {
                let same = i.conn.playing.as_ref().map(|p| p.title_id == t.title_id).unwrap_or(false);
                if !same {
                    let known = i.titles.iter().find(|x| x.title_id == t.title_id).cloned();
                    i.conn.playing = Some(Playing {
                        title_id: t.title_id.clone(),
                        name: known.as_ref().map(|k| k.name.clone()).unwrap_or_default(),
                        image: known.and_then(|k| k.image),
                        since: now_secs(),
                    });
                    if i.conn.playing.as_ref().map(|p| p.name.is_empty()).unwrap_or(false) {
                        lookup = Some(t.title_id.clone());
                    }
                }
            }
            SessionEvent::Rumble(v) => {
                if let Some(p) = st.pads.lock().unwrap().as_ref() {
                    p.rumble(*v);
                }
                return;
            }
            SessionEvent::Ended { reason } => {
                let was_connected = i.conn.phase == "connected";
                i.conn.phase = "idle".into();
                i.conn.error = if reason == "Disconnected" { None } else { Some(reason.clone()) };
                i.conn.status = if was_connected { "Disconnected".into() } else { "Not connected".into() };
                i.session = None;
            }
        }
    }
    let _ = session;
    if matches!(e, SessionEvent::Title(_) | SessionEvent::Ended { .. } | SessionEvent::Ready { .. }) {
        let i = st.inner.lock().await;
        apply_profiles(st, &i);
    }
    if let Some(id) = lookup {
        let st2 = st.clone();
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            let info = match st2.account.web_token().await {
                Ok(tok) => titles::lookup(&st2.account.titlehub_base(), &tok, &id).await.ok(),
                Err(_) => None,
            };
            let mut i = st2.inner.lock().await;
            if let Some(p) = i.conn.playing.as_mut().filter(|p| p.title_id == id) {
                match &info {
                    Some(t) => {
                        p.name = t.name.clone();
                        p.image = t.image.clone();
                    }
                    None => p.name = format!("Game {id}"),
                }
            }
            if let Some(t) = info {
                i.titles.push(t);
            }
            drop(i);
            push(&app2).await;
        });
    }
    push(app).await;
}

async fn disconnect_inner(st: &AppState) {
    let s = st.inner.lock().await.session.take();
    if let Some(s) = s {
        s.stop().await;
    }
    let mut i = st.inner.lock().await;
    if i.conn.phase != "idle" {
        i.conn.phase = "idle".into();
        i.conn.status = "Disconnected".into();
    }
    apply_profiles(st, &i);
}

/// Sends the session's video and audio frames to the web view's channel. Each message:
/// [kind: 1 video / 2 audio][key: 0/1][RTP timestamp: u32 LE] + the frame.
async fn attach_video(st: &AppState, session: &Session) {
    let ch = st.video_channel.lock().unwrap().clone();
    let Some(ch) = ch else { return };
    let sink: zeropad_core::MediaSink = Arc::new(move |f: zeropad_core::MediaFrame| {
        let mut b = Vec::with_capacity(f.data.len() + 6);
        b.push(if f.kind == zeropad_core::MediaKind::Video { 1 } else { 2 });
        b.push(f.key as u8);
        b.extend_from_slice(&f.timestamp.to_le_bytes());
        b.extend_from_slice(&f.data);
        let _ = ch.send(tauri::ipc::InvokeResponseBody::Raw(b));
    });
    session.set_media_sink(Some(sink)).await;
}

/// Show (or hide) the game's video on this device, Wii U style. With the "upgrade" setting the
/// first time it is shown in a session, ZeroPad reconnects with a good stream (a few seconds).
#[tauri::command]
fn video_channel(st: State<'_, AppState>, channel: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>) {
    *st.video_channel.lock().unwrap() = Some(channel);
}

#[tauri::command]
async fn show_video(app: AppHandle, st: State<'_, AppState>, on: bool) -> Result<(), String> {
    let st = st.inner().clone();
    let (session, upgrade, server) = {
        let mut i = st.inner.lock().await;
        i.conn.video = on;
        let upgrade = on && !i.conn.hd && i.settings.video_quality == "upgrade" && i.conn.phase == "connected";
        (i.session.clone(), upgrade, i.conn.console.as_ref().map(|c| c.server_id.clone()))
    };
    let Some(session) = session else { return Err("Not connected".into()) };
    if on {
        // Show the stream there is right away; then switch to the good one if wanted.
        attach_video(&st, &session).await;
        if upgrade {
            if let Some(server) = server {
                push(&app).await;
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = connect_with(app2, st, server, true, true).await;
                });
                return Ok(());
            }
        }
    } else {
        session.set_media_sink(None).await;
    }
    push(&app).await;
    Ok(())
}

#[tauri::command]
async fn set_video_settings(app: AppHandle, st: State<'_, AppState>, quality: Option<String>, sound: Option<bool>) -> Result<(), String> {
    {
        let mut i = st.inner.lock().await;
        if let Some(q) = quality.filter(|q| ["low", "upgrade", "always"].contains(&q.as_str())) {
            i.settings.video_quality = q;
        }
        if let Some(s) = sound {
            i.settings.video_sound = s;
        }
        App::save_settings(&i.settings);
    }
    push(&app).await;
    Ok(())
}

#[tauri::command]
async fn disconnect(app: AppHandle, st: State<'_, AppState>) -> Result<(), String> {
    disconnect_inner(st.inner()).await;
    push(&app).await;
    Ok(())
}

/// Controller → app, in order on one task (spawning a task per frame could reorder them and leave
/// a button stuck). While connected, frames go to the Xbox. Otherwise the D-pad / stick and A / B
/// move around the app (sent as "nav" events and handled with normal focus order).
async fn pad_loop(app: AppHandle, st: AppState, mut rx: tokio::sync::mpsc::UnboundedReceiver<PadEvent>) {
    while let Some(e) = rx.recv().await {
        match e {
            PadEvent::List { pads, steamless_running, steam_running } => {
                {
                    let mut i = st.inner.lock().await;
                    i.pads = pads;
                    i.steamless_running = steamless_running;
                    i.steam_running = steam_running;
                    apply_profiles(&st, &i);
                }
                push(&app).await;
            }
            PadEvent::Raw { id, view } => {
                let _ = app.emit("pad-raw", serde_json::json!({ "id": id, "view": view }));
            }
            PadEvent::Haptic { id, touchpad, click } => {
                let _ = app.emit("pad-haptic", serde_json::json!({ "id": id, "touchpad": touchpad, "click": click }));
            }
            PadEvent::Frame { slot, frame } => {
                let session = st.inner.lock().await.session.clone();
                match session {
                    Some(s) => s.set_pad(slot as usize, frame).await,
                    None => {
                        if let Some(f) = frame {
                            ui_nav(&app, &st, &f);
                        }
                    }
                }
            }
        }
    }
}

fn ui_nav(app: &AppHandle, st: &AppState, f: &zeropad_core::GamepadFrame) {
    use zeropad_core::Buttons as B;
    let b = f.buttons;
    let mut pressed: u16 = 0;
    for bit in [B::DPAD_UP, B::DPAD_DOWN, B::DPAD_LEFT, B::DPAD_RIGHT, B::A, B::B] {
        if b.has(bit) {
            pressed = bit;
            break;
        }
    }
    if pressed == 0 {
        if f.left_y > 0.7 { pressed = B::DPAD_UP } else if f.left_y < -0.7 { pressed = B::DPAD_DOWN }
        else if f.left_x < -0.7 { pressed = B::DPAD_LEFT } else if f.left_x > 0.7 { pressed = B::DPAD_RIGHT }
    }
    let mut last = st.last_nav.lock().unwrap();
    let fire = match (*last, pressed) {
        (_, 0) => { *last = None; false }
        (Some((p, t)), cur) if p == cur => {
            // Held: repeat after 400 ms, then every 120 ms (not for A/B).
            let held = t.elapsed().as_millis();
            if cur != B::A && cur != B::B && held > 400 { *last = Some((cur, Instant::now() - std::time::Duration::from_millis(280))); true } else { false }
        }
        (_, cur) => { *last = Some((cur, Instant::now())); true }
    };
    if fire {
        let name = match pressed {
            x if x == B::DPAD_UP => "up",
            x if x == B::DPAD_DOWN => "down",
            x if x == B::DPAD_LEFT => "left",
            x if x == B::DPAD_RIGHT => "right",
            x if x == B::A => "ok",
            _ => "back",
        };
        let _ = app.emit("nav", name);
    }
}

async fn save_store(app: &AppHandle, st: &AppState, i: &Inner) -> Result<(), String> {
    i.profiles.save(&data_dir())?;
    apply_profiles(st, i);
    let _ = app;
    Ok(())
}

#[tauri::command]
async fn save_profile(app: AppHandle, st: State<'_, AppState>, original: Option<String>, profile: Profile) -> Result<(), String> {
    {
        let mut i = st.inner.lock().await;
        i.profiles.upsert(original.as_deref(), profile)?;
        save_store(&app, st.inner(), &i).await?;
    }
    push(&app).await;
    Ok(())
}

#[tauri::command]
async fn delete_profile(app: AppHandle, st: State<'_, AppState>, name: String) -> Result<(), String> {
    {
        let mut i = st.inner.lock().await;
        i.profiles.delete(&name)?;
        save_store(&app, st.inner(), &i).await?;
    }
    push(&app).await;
    Ok(())
}

/// Chooses the profile for a controller type: for all games, or (`for_game`) for the game being played.
#[tauri::command]
async fn assign_profile(app: AppHandle, st: State<'_, AppState>, kind: PadKind, name: Option<String>, for_game: bool) -> Result<(), String> {
    {
        let mut i = st.inner.lock().await;
        let game = if for_game {
            let p = i.conn.playing.clone().ok_or("No game is running")?;
            Some((p.title_id, p.name))
        } else {
            None
        };
        i.profiles.assign(kind, name.as_deref(), game.as_ref().map(|(a, b)| (a.as_str(), b.as_str())))?;
        save_store(&app, st.inner(), &i).await?;
    }
    push(&app).await;
    Ok(())
}

/// Live controller inputs for the keybind editor.
#[tauri::command]
fn watch_pads(st: State<'_, AppState>, on: bool) {
    if let Some(p) = st.pads.lock().unwrap().as_ref() {
        p.watch(on);
    }
}

#[tauri::command]
fn test_haptic(st: State<'_, AppState>, pad_id: u32, touchpad: u8, gain_db: i8) {
    if let Some(p) = st.pads.lock().unwrap().as_ref() {
        p.test_haptic(pad_id, touchpad, gain_db);
    }
}

#[tauri::command]
async fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if !(url.starts_with("https://www.microsoft.com/") || url.starts_with("https://microsoft.com/") || url.starts_with("https://github.com/MightyX3N/")) {
        return Err("not allowed".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

fn init_logging() {
    let filter = "info,webrtc=warn,rtc=warn,rtc_ice=warn";
    #[cfg(target_os = "android")]
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("ZeroPad").with_filter(
        android_logger::FilterBuilder::new().parse(filter).build(),
    ));
    #[cfg(not(target_os = "android"))]
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(filter)).init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();
    let settings: Settings = std::fs::read_to_string(data_dir().join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let account = Arc::new(Account::load(data_dir().join("signin.json")));
    let state: AppState = Arc::new(App {
        account,
        inner: Mutex::new(Inner {
            auth: AuthState::SignedOut,
            consoles: vec![],
            consoles_error: None,
            pads: vec![],
            steamless_running: false,
            steam_running: false,
            conn: Conn { phase: "idle".into(), status: "Not connected".into(), ..Default::default() },
            settings,
            profiles: profiles::Store::load(&data_dir()),
            session: None,
            titles: vec![],
        }),
        video_channel: std::sync::Mutex::new(None),
        pads: std::sync::Mutex::new(None),
        last_nav: std::sync::Mutex::new(None),
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(state.clone())
        .invoke_handler(tauri::generate_handler![get_state, sign_in, sign_out, refresh_consoles, set_auto_connect, connect, disconnect, open_link, save_profile, delete_profile, assign_profile, watch_pads, test_haptic, show_video, set_video_settings, video_channel])
        .setup(move |app| {
            let handle = app.handle().clone();
            // Controllers.
            let (pad_tx, pad_rx) = tokio::sync::mpsc::unbounded_channel();
            tauri::async_runtime::spawn(pad_loop(handle.clone(), state.clone(), pad_rx));
            match Pads::start(move |e| { let _ = pad_tx.send(e); }) {
                Ok(p) => *state.pads.lock().unwrap() = Some(p),
                Err(e) => log::error!("controllers unavailable: {e}"),
            }
            // Saved sign-in → consoles → auto-connect.
            let st = state.clone();
            tauri::async_runtime::spawn(async move {
                let auth = if st.account.has_saved_sign_in().await { st.account.state().await } else { AuthState::SignedOut };
                let signed_in = matches!(auth, AuthState::SignedIn { .. });
                st.inner.lock().await.auth = auth;
                push(&handle).await;
                if signed_in {
                    load_consoles(&handle, &st).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // End the Xbox session before the app goes away, so the console is free right away.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle().clone();
                let st: AppState = app.state::<AppState>().inner().clone();
                let busy = st.inner.try_lock().map(|i| i.session.is_some()).unwrap_or(true);
                if busy {
                    api.prevent_close();
                    tauri::async_runtime::spawn(async move {
                        disconnect_inner(&st).await;
                        app.exit(0);
                    });
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building ZeroPad")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                let st: AppState = app.state::<AppState>().inner().clone();
                tauri::async_runtime::block_on(async move { disconnect_inner(&st).await });
            }
        });
}
