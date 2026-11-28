//! ZeroPad command line.
//!
//!   zeropad-cli signin            sign in with a code at microsoft.com/link
//!   zeropad-cli signout
//!   zeropad-cli consoles          list your consoles
//!   zeropad-cli connect [NAME]    connect this device's controllers to an Xbox (Ctrl+C to stop)
//!
//! Options for connect: --full-video (normal video quality), --seconds N (stop after N s),
//! --test-press (no controllers: press A every second, for testing), --video-test (receive the
//! video and sound as frames for 5 s after connecting and print what arrived).

use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use zeropad_core::{Account, AuthState, GssvClient, Quality, Session, SessionEvent, SessionOptions};
use zeropad_core::input::{Buttons, GamepadFrame};

fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ZEROPAD_DATA_DIR") {
        return PathBuf::from(d);
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("ZeroPad")
}

#[tokio::main]
async fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,webrtc=warn,rtc=warn")).init();
    if let Err(e) = run().await {
        eprintln!("\nError: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    let account = Arc::new(Account::load(data_dir().join("signin.json")));
    match cmd {
        "signin" => {
            let code = account.start_device_code().await?;
            println!("\nOpen {} and enter the code:  {}\n", code.verification_uri, code.user_code);
            let gt = account.finish_device_code(&code).await?;
            println!("Signed in as {gt}.");
        }
        "signout" => {
            account.sign_out().await?;
            println!("Signed out.");
        }
        "status" => match account.state().await {
            AuthState::SignedIn { gamertag } => println!("Signed in as {gamertag}."),
            _ => println!("Not signed in. Run: zeropad-cli signin"),
        },
        "consoles" => {
            for c in list_consoles(&account).await? {
                println!("{}  ({}, {})  id {}", c.device_name, c.console_type, c.power_state, c.server_id);
            }
        }
        "connect" => connect(account, &args[1..]).await?,
        _ => {
            println!("ZeroPad command line\n\n  zeropad-cli signin\n  zeropad-cli consoles\n  zeropad-cli connect [console name or id] [--full-video] [--seconds N] [--test-press]\n  zeropad-cli signout");
        }
    }
    Ok(())
}

async fn list_consoles(account: &Account) -> Result<Vec<zeropad_core::Console>> {
    if !account.has_saved_sign_in().await {
        bail!("Not signed in. Run: zeropad-cli signin");
    }
    let t = account.stream_token().await?;
    GssvClient::new(t.base_uri, t.token, Quality::Lowest).consoles().await
}

/// Shows the stream as frames for 5 seconds and prints what arrived (no decoding).
async fn video_report(s: Session) {
    use std::sync::Mutex as M;
    use zeropad_core::{MediaFrame, MediaKind};
    #[derive(Default)]
    struct C { video: u32, keys: u32, bytes: usize, audio: u32, first_key_has_sps: Option<bool> }
    let c = Arc::new(M::new(C::default()));
    let c2 = c.clone();
    s.set_media_sink(Some(Arc::new(move |f: MediaFrame| {
        let mut c = c2.lock().unwrap();
        match f.kind {
            MediaKind::Video => {
                c.video += 1;
                c.bytes += f.data.len();
                if f.key {
                    c.keys += 1;
                    if c.first_key_has_sps.is_none() {
                        c.first_key_has_sps = Some(f.data.windows(5).any(|w| w[..4] == [0, 0, 0, 1] && w[4] & 0x1f == 7) || f.data.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7));
                    }
                }
            }
            MediaKind::Audio => c.audio += 1,
        }
    })))
    .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    s.set_media_sink(None).await;
    let c = c.lock().unwrap();
    println!(
        "VIDEO-TEST video frames {} ({} key, {} KB), audio packets {}, first key frame has SPS: {:?}",
        c.video, c.keys, c.bytes / 1024, c.audio, c.first_key_has_sps
    );
}

async fn connect(account: Arc<Account>, args: &[String]) -> Result<()> {
    let mut want: Option<String> = None;
    let mut quality = Quality::Lowest;
    let mut seconds: Option<u64> = None;
    let mut test_press = false;
    let mut video_test = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--full-video" => quality = Quality::Full,
            "--seconds" => seconds = it.next().and_then(|s| s.parse().ok()),
            "--test-press" => test_press = true,
            "--video-test" => video_test = true,
            other => want = Some(other.to_string()),
        }
    }
    let consoles = list_consoles(&account).await?;
    let console = match &want {
        Some(w) => consoles.iter().find(|c| c.server_id == *w || c.device_name.eq_ignore_ascii_case(w)),
        None => consoles.iter().find(|c| c.power_state == "On").or(consoles.first()),
    }
    .context("No matching console. Run: zeropad-cli consoles")?
    .clone();
    println!("Connecting to {} ({})…", console.device_name, console.power_state);

    let mut opts = if video_test { SessionOptions::with_video(&console.server_id, 8000) } else { SessionOptions::controller_only(&console.server_id) };
    if quality == Quality::Full {
        opts.quality = quality;
    }
    let (session, mut events) = Session::start(account.clone(), opts);

    // Controllers on this device.
    #[cfg(feature = "pads")]
    let pads = if test_press {
        None
    } else {
        // Frames are applied in order by one task.
        let s = session.clone();
        let (ftx, mut frx) = tokio::sync::mpsc::unbounded_channel::<(u8, Option<GamepadFrame>)>();
        tokio::spawn(async move {
            while let Some((slot, frame)) = frx.recv().await {
                s.set_pad(slot as usize, frame).await;
            }
        });
        Some(
            zeropad_pads::Pads::start(move |e| match e {
                zeropad_pads::PadEvent::Frame { slot, frame } => {
                    let _ = ftx.send((slot, frame));
                }
                zeropad_pads::PadEvent::List { pads, steamless_running, steam_running } => {
                    for p in &pads {
                        let slot = p.slot.map(|s| format!("player {}", s + 1)).unwrap_or_else(|| "not used".into());
                        println!("  controller: {} ({:?}) → {}{}", p.name, p.kind, slot, p.ignored.as_ref().map(|r| format!(" — {r}")).unwrap_or_default());
                    }
                    if steamless_running {
                        println!("  SteamlessController is running. ZeroPad reads the Steam Controller itself, so you can close it.");
                    }
                    if steam_running {
                        println!("  Steam is running. Steam may use your controller for its desktop layout (mouse, touchpads). Close Steam if buttons act strangely.");
                    }
                }
                _ => {}
            })
            .map_err(|e| anyhow::anyhow!("controllers: {e}"))?,
        )
    };

    if test_press {
        let s = session.clone();
        tokio::spawn(async move {
            let mut on = false;
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                on = !on;
                let mut b = Buttons::default();
                b.set(Buttons::A, on);
                s.set_pad(0, Some(GamepadFrame { buttons: b, left_x: if on { 0.8 } else { 0.0 }, right_trigger: if on { 0.6 } else { 0.0 }, ..Default::default() })).await;
            }
        });
    }

    let stop_at = seconds.map(|s| tokio::time::Instant::now() + Duration::from_secs(s));
    loop {
        let next = async {
            match stop_at {
                Some(t) => tokio::time::timeout_at(t, events.recv()).await.ok().flatten(),
                None => events.recv().await,
            }
        };
        tokio::select! {
            e = next => {
                let Some(e) = e else {
                    if stop_at.is_some() { println!("Time's up, disconnecting."); }
                    break;
                };
                match &e {
                    SessionEvent::Status { text } => println!("{text}"),
                    SessionEvent::Ready { after_ms } => {
                        println!("Connected in {:.1} s. Your controllers now play on the Xbox. Ctrl+C to stop.", *after_ms as f64 / 1000.0);
                        if video_test {
                            let s = session.clone();
                            tokio::spawn(async move { video_report(s).await });
                        }
                    }
                    SessionEvent::Title(t) => println!("Running on Xbox: title {} ({})", t.title_id, t.package),
                    SessionEvent::Rumble(v) => {
                        log::debug!("rumble {v:?}");
                        #[cfg(feature = "pads")]
                        if let Some(p) = &pads { p.rumble(*v); }
                    }
                    SessionEvent::Stats { video_kbps, audio_kbps } => log::debug!("video {video_kbps} kbit/s, audio {audio_kbps} kbit/s"),
                    SessionEvent::Ended { reason } => { println!("Disconnected: {reason}"); break; }
                }
                if std::env::var("ZEROPAD_PRINT_EVENTS").is_ok() {
                    println!("EVENT {}", serde_json::to_string(&e).unwrap_or_default());
                }
            }
            _ = tokio::signal::ctrl_c() => { println!("Stopping…"); break; }
        }
    }
    session.stop().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    Ok(())
}
