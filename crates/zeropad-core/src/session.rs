//! A Remote Play session used as a controller connection.
//!
//! Flow (confirmed against a real Series X with the protocol test):
//! play → wait for "Provisioned" (sending the console sign-in token on "ReadyToConnect") →
//! WebRTC offer with audio + video (video limited to the smallest stream) and four data
//! channels → SDP and ICE exchange → message-channel handshake → controller input.

use crate::api::{GssvClient, Quality, sdp_offer_body};
use crate::auth::Account;
use crate::input::{self, GamepadFrame, ServerReport, Vibration};
use crate::sdp;
use crate::titles::{RunningTitle, parse_running_title};
use anyhow::{Context, Result, bail};
use bytes::BytesMut;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, mpsc};
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelInit};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateInit, RTCIceGatheringState, RTCPeerConnectionIceEvent, RTCPeerConnectionState,
    RTCSessionDescription, Registry, register_default_interceptors,
};
use webrtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use rtc::peer_connection::configuration::media_engine::MIME_TYPE_OPUS;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};

#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub server_id: String,
    pub quality: Quality,
    /// Video bitrate limit in kbit/s when `quality` is `Lowest`.
    pub video_kbps: u32,
}

impl SessionOptions {
    pub fn controller_only(server_id: impl Into<String>) -> Self {
        Self { server_id: server_id.into(), quality: Quality::Lowest, video_kbps: 500 }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum SessionEvent {
    /// Human-readable progress ("Waiting for the Xbox…").
    Status { text: String },
    /// Controller input now reaches the console.
    Ready { after_ms: u64 },
    Title(RunningTitle),
    Rumble(Vibration),
    Stats { video_kbps: u32, audio_kbps: u32 },
    Ended { reason: String },
}

type Pc = Arc<dyn PeerConnection>;

struct Shared {
    pads: Mutex<[Option<GamepadFrame>; 4]>,
    announced: Mutex<[bool; 4]>,
    dirty: AtomicBool,
    input: Mutex<Option<Arc<dyn DataChannel>>>,
    control: Mutex<Option<Arc<dyn DataChannel>>>,
    ready: AtomicBool,
    stopped: AtomicBool,
    seq: AtomicU64,
    video_bytes: AtomicU64,
    audio_bytes: AtomicU64,
    started: Instant,
    events: mpsc::UnboundedSender<SessionEvent>,
}

impl Shared {
    fn emit(&self, e: SessionEvent) {
        let _ = self.events.send(e);
    }
    fn status(&self, text: impl Into<String>) {
        let text = text.into();
        log::info!("{text}");
        self.emit(SessionEvent::Status { text });
    }
    fn timestamp_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }
}

/// A running controller session. Dropping it does not stop it; call [`Session::stop`].
#[derive(Clone)]
pub struct Session {
    id: u64,
    shared: Arc<Shared>,
    api: Arc<Mutex<Option<(GssvClient, String)>>>,
    pc: Arc<Mutex<Option<Pc>>>,
}

impl Session {
    /// Starts connecting in the background. Progress and results arrive as [`SessionEvent`]s.
    pub fn start(account: Arc<Account>, opts: SessionOptions) -> (Session, mpsc::UnboundedReceiver<SessionEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            pads: Mutex::new([None; 4]),
            announced: Mutex::new([false; 4]),
            dirty: AtomicBool::new(false),
            input: Mutex::new(None),
            control: Mutex::new(None),
            ready: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            seq: AtomicU64::new(0),
            video_bytes: AtomicU64::new(0),
            audio_bytes: AtomicU64::new(0),
            started: Instant::now(),
            events: tx,
        });
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let session = Session { id: NEXT.fetch_add(1, Ordering::SeqCst), shared, api: Arc::new(Mutex::new(None)), pc: Arc::new(Mutex::new(None)) };
        let s = session.clone();
        tokio::spawn(async move {
            if let Err(e) = s.run(account, opts).await {
                if !s.shared.stopped.load(Ordering::SeqCst) {
                    let reason = format!("{e:#}");
                    log::warn!("session failed: {reason}");
                    s.shared.emit(SessionEvent::Ended { reason });
                }
                s.cleanup().await;
            }
        });
        (session, rx)
    }

    /// Unique id of this session within the process.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_ready(&self) -> bool {
        self.shared.ready.load(Ordering::SeqCst)
    }

    /// Sets the state of one Xbox controller slot (0..3). `None` unplugs it.
    pub async fn set_pad(&self, slot: usize, frame: Option<GamepadFrame>) {
        if slot >= 4 {
            return;
        }
        let mut pads = self.shared.pads.lock().await;
        let changed = pads[slot] != frame;
        pads[slot] = frame.map(|mut f| {
            f.index = slot as u8;
            f
        });
        drop(pads);
        if changed {
            self.shared.dirty.store(true, Ordering::SeqCst);
            if self.is_ready() {
                announce_pads(&self.shared).await;
            }
        }
    }

    pub async fn stop(&self) {
        if self.shared.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.emit(SessionEvent::Ended { reason: "Disconnected".into() });
        self.cleanup().await;
    }

    async fn cleanup(&self) {
        self.shared.ready.store(false, Ordering::SeqCst);
        if let Some(pc) = self.pc.lock().await.take() {
            let _ = pc.close().await;
        }
        if let Some((api, path)) = self.api.lock().await.take() {
            let _ = api.stop(&path).await;
        }
    }

    async fn run(&self, account: Arc<Account>, opts: SessionOptions) -> Result<()> {
        let sh = self.shared.clone();
        sh.status("Asking the Xbox for a session…");
        let token = account.stream_token().await?;
        let api = GssvClient::new(&token.base_uri, &token.token, opts.quality);
        let path = api.play(&opts.server_id).await?;
        *self.api.lock().await = Some((api.clone(), path.clone()));

        // Wait for the console.
        let mut sent_token = false;
        let mut last = String::new();
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if sh.stopped.load(Ordering::SeqCst) {
                return Ok(());
            }
            let (state, raw) = match api.state(&path).await {
                Ok(s) => s,
                Err(e) => {
                    log::debug!("state poll: {e}");
                    (String::from("?"), Value::Null)
                }
            };
            if state != last {
                log::info!("session state: {state}");
                last = state.clone();
            }
            match state.as_str() {
                "ReadyToConnect" if !sent_token => {
                    sh.status("Signing in on the Xbox…");
                    api.connect(&path, &account.console_transfer_token().await?).await?;
                    sent_token = true;
                }
                "Provisioned" => break,
                "Failed" | "Error" => bail!("The Xbox could not start a session: {}", raw["errorDetails"]),
                _ => {}
            }
            if Instant::now() > deadline {
                bail!("The Xbox did not get ready within 90 seconds. Is it on, with remote features enabled?");
            }
            tokio::time::sleep(Duration::from_millis(700)).await;
        }

        // Keep the session alive.
        {
            let (api, path, sh) = (api.clone(), path.clone(), sh.clone());
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    if sh.stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let _ = api.keepalive(&path).await;
                }
            });
        }

        sh.status("Connecting…");
        let (gather_tx, mut gather_rx) = mpsc::unbounded_channel::<()>();
        let candidates = Arc::new(std::sync::Mutex::new(Vec::<RTCIceCandidateInit>::new()));
        let handler = Arc::new(Handler { shared: sh.clone(), gather_tx, candidates: candidates.clone() });

        let mut media = MediaEngine::default();
        media.register_default_codecs()?;
        let registry = register_default_interceptors(Registry::new(), &mut media)?;
        let mut addrs: Vec<String> = local_ipv4s().into_iter().map(|ip| format!("{ip}:0")).collect();
        if account.is_mock() || addrs.is_empty() {
            addrs.push("127.0.0.1:0".into());
        }
        let pc: Pc = Arc::new(
            PeerConnectionBuilder::new()
                .with_configuration(RTCConfigurationBuilder::new().build())
                .with_media_engine(media)
                .with_interceptor_registry(registry)
                .with_handler(handler)
                .with_udp_addrs(addrs)
                .build()
                .await?,
        );
        *self.pc.lock().await = Some(pc.clone());

        // Audio is send+receive like xbox.com (the send side is for party chat; nothing is sent).
        pc.add_transceiver_from_kind(
            RtpCodecKind::Audio,
            Some(RTCRtpTransceiverInit {
                direction: RTCRtpTransceiverDirection::Sendrecv,
                send_encodings: vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(rand_ssrc()), ..Default::default() },
                    codec: RTCRtpCodec {
                        mime_type: MIME_TYPE_OPUS.to_owned(),
                        clock_rate: 48000,
                        channels: 2,
                        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
                        rtcp_feedback: vec![],
                    },
                    ..Default::default()
                }],
                ..Default::default()
            }),
        )
        .await?;
        pc.add_transceiver_from_kind(
            RtpCodecKind::Video,
            Some(RTCRtpTransceiverInit { direction: RTCRtpTransceiverDirection::Recvonly, ..Default::default() }),
        )
        .await?;

        let dc = |protocol: &str| RTCDataChannelInit { ordered: true, protocol: protocol.into(), ..Default::default() };
        let chat = pc.create_data_channel("chat", Some(dc("chatV1"))).await?;
        let control = pc.create_data_channel("control", Some(dc("controlV1"))).await?;
        let input_ch = pc.create_data_channel("input", Some(dc("1.0"))).await?;
        let message = pc.create_data_channel("message", Some(dc("messageV1"))).await?;
        drop(chat);
        *sh.control.lock().await = Some(control.clone());
        *sh.input.lock().await = Some(input_ch.clone());
        tokio::spawn(control_loop(sh.clone(), control));
        tokio::spawn(input_loop(sh.clone(), input_ch));
        tokio::spawn(message_loop(sh.clone(), message));

        // Offer: smallest video stream, stereo audio.
        // The bitrate limit and stereo flag only tell the console how to send to us, so they are
        // added to the copy sent to the Xbox; the local description stays as generated.
        let offer = pc.create_offer(None).await?;
        pc.set_local_description(offer.clone()).await?;
        let mut text = sdp::stereo_audio(&offer.sdp);
        if opts.quality == Quality::Lowest {
            text = sdp::limit_video_bitrate(&text, opts.video_kbps);
        }

        let answer = api.exchange(&path, "sdp", sdp_offer_body(&text)).await?;
        let parsed = answer.parsed.clone().unwrap_or(Value::Null);
        let Some(answer_sdp) = parsed["sdp"].as_str() else {
            bail!("The Xbox did not accept the connection offer: {}", answer.raw.chars().take(300).collect::<String>());
        };
        log::info!("Xbox answered the offer (channels: control {}, input {}, message {})", parsed["control"], parsed["input"], parsed["message"]);
        pc.set_remote_description(RTCSessionDescription::answer(answer_sdp.to_string())?).await?;

        // Send our network addresses once gathered (max 3 s).
        let _ = tokio::time::timeout(Duration::from_secs(3), gather_rx.recv()).await;
        let local: Vec<RTCIceCandidateInit> = candidates.lock().unwrap().clone();
        log::info!("local candidates: {}", sdp::summarise(&local.iter().map(|c| c.candidate.clone()).collect::<Vec<_>>()));
        let body = json!({
            "candidates": local.iter().map(|c| json!({
                "candidate": c.candidate, "sdpMid": c.sdp_mid, "sdpMLineIndex": c.sdp_mline_index,
                "usernameFragment": c.username_fragment
            }).to_string()).collect::<Vec<_>>()
        });
        let ice = api.exchange(&path, "ice", body).await?;
        let Some(list) = ice.parsed.filter(|v| v.is_array()) else {
            bail!("The Xbox did not send its network details: {}", ice.raw.chars().take(300).collect::<String>());
        };
        let remote = sdp::parse_remote_candidates(&list);
        log::info!("Xbox candidates: {}", sdp::summarise(&remote.iter().map(|c| c.candidate.clone()).collect::<Vec<_>>()));
        for c in remote {
            let init = RTCIceCandidateInit { candidate: c.candidate.clone(), sdp_mid: c.sdp_mid, sdp_mline_index: c.sdp_mline_index, ..Default::default() };
            if let Err(e) = pc.add_ice_candidate(init).await {
                log::debug!("skipped candidate {}: {e}", c.candidate);
            }
        }

        // Stats once a second.
        {
            let sh = sh.clone();
            tokio::spawn(async move {
                let mut last = (0u64, 0u64);
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    if sh.stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let v = sh.video_bytes.load(Ordering::Relaxed);
                    let a = sh.audio_bytes.load(Ordering::Relaxed);
                    sh.emit(SessionEvent::Stats {
                        video_kbps: ((v - last.0) * 8 / 1000) as u32,
                        audio_kbps: ((a - last.1) * 8 / 1000) as u32,
                    });
                    last = (v, a);
                }
            });
        }
        Ok(())
    }
}

fn rand_ssrc() -> u32 {
    (uuid::Uuid::new_v4().as_u128() & 0x7fff_ffff) as u32 | 1
}

fn local_ipv4s() -> Vec<std::net::Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(list) = local_ip_address::list_afinet_netifas() {
        for (_, ip) in list {
            if let std::net::IpAddr::V4(v4) = ip {
                if !v4.is_loopback() && !v4.is_link_local() && !out.contains(&v4) {
                    out.push(v4);
                }
            }
        }
    }
    out
}

struct Handler {
    shared: Arc<Shared>,
    gather_tx: mpsc::UnboundedSender<()>,
    candidates: Arc<std::sync::Mutex<Vec<RTCIceCandidateInit>>>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json() {
            self.candidates.lock().unwrap().push(init);
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.gather_tx.send(());
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        log::info!("connection: {state}");
        match state {
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed | RTCPeerConnectionState::Disconnected => {
                if !self.shared.stopped.swap(true, Ordering::SeqCst) {
                    self.shared.ready.store(false, Ordering::SeqCst);
                    let reason = match state {
                        RTCPeerConnectionState::Failed => "The connection to the Xbox failed.",
                        _ => "The Xbox closed the connection.",
                    };
                    self.shared.emit(SessionEvent::Ended { reason: reason.into() });
                }
            }
            _ => {}
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        // Video and audio are received but never decoded; only their size is counted.
        let kind = track.kind().await;
        let sh = self.shared.clone();
        tokio::spawn(async move {
            while let Some(evt) = track.poll().await {
                if let TrackRemoteEvent::OnRtpPacket(p) = evt {
                    let n = p.payload.len() as u64;
                    match kind {
                        RtpCodecKind::Video => sh.video_bytes.fetch_add(n, Ordering::Relaxed),
                        _ => sh.audio_bytes.fetch_add(n, Ordering::Relaxed),
                    };
                }
            }
        });
    }
}

async fn send_text(ch: &Arc<dyn DataChannel>, text: &str) {
    if let Err(e) = ch.send(BytesMut::from(text.as_bytes())).await {
        log::debug!("send failed: {e}");
    }
}

fn message(target: &str, content: Value) -> String {
    json!({ "type": "Message", "content": content.to_string(), "id": uuid::Uuid::new_v4().to_string(), "target": target, "cv": "" }).to_string()
}

async fn message_loop(sh: Arc<Shared>, ch: Arc<dyn DataChannel>) {
    while let Some(evt) = ch.poll().await {
        match evt {
            DataChannelEvent::OnOpen => {
                send_text(&ch, &json!({ "type": "Handshake", "version": "messageV1", "id": "be0bfc6d-1e83-4c8a-90ed-fa8601c5a179", "cv": "0" }).to_string()).await;
            }
            DataChannelEvent::OnMessage(msg) => {
                let Ok(v) = serde_json::from_slice::<Value>(&msg.data) else { continue };
                match v["type"].as_str() {
                    Some("HandshakeAck") => {
                        on_handshake(&sh, &ch).await;
                    }
                    Some("TransactionStart") | Some("Message") => {
                        let target = v["target"].as_str().unwrap_or_default();
                        let content = v["content"].as_str().unwrap_or_default();
                        match target {
                            "/streaming/properties/titleinfo" => {
                                if let Some(t) = parse_running_title(content) {
                                    sh.emit(SessionEvent::Title(t));
                                }
                            }
                            "/streaming/sessionLifetimeManagement/serverInitiatedDisconnect" => {
                                let done = json!({ "type": "TransactionComplete", "content": "\"\"", "id": v["id"], "cv": "" });
                                send_text(&ch, &done.to_string()).await;
                                if !sh.stopped.swap(true, Ordering::SeqCst) {
                                    sh.emit(SessionEvent::Ended { reason: "The Xbox ended the session.".into() });
                                }
                            }
                            "/streaming/systemUi/messages/ShowMessageDialog" if v["type"] == "TransactionStart" => {
                                // No screen to show it on: answer like pressing the first button.
                                let done = json!({ "type": "TransactionComplete", "content": json!({ "Result": 0 }).to_string(), "id": v["id"], "cv": "" });
                                send_text(&ch, &done.to_string()).await;
                            }
                            _ => log::debug!("message: {target}"),
                        }
                    }
                    _ => {}
                }
            }
            DataChannelEvent::OnClose => break,
            _ => {}
        }
    }
}

async fn on_handshake(sh: &Arc<Shared>, message_ch: &Arc<dyn DataChannel>) {
    log::info!("handshake done");
    // Authorise the control channel, as xbox.com does.
    if let Some(control) = sh.control.lock().await.clone() {
        send_text(&control, &json!({ "message": "authorizationRequest", "accessKey": "4BDB3609-C1F1-4195-9B37-FEFF45DA8B8E" }).to_string()).await;
    }
    // Client metadata starts the input channel.
    if let Some(input_ch) = sh.input.lock().await.clone() {
        let seq = sh.seq.fetch_add(1, Ordering::SeqCst) as u32;
        let _ = input_ch.send(input::client_metadata(seq, sh.timestamp_ms(), 1)).await;
    }
    // Client configuration.
    for (target, content) in [
        ("/streaming/systemUi/configuration", json!({ "version": [0, 2, 0], "systemUis": [] })),
        ("/streaming/properties/clientappinstallidchanged", json!({ "clientAppInstallId": "c97d7ee0-73b2-4239-bf1d-9d805a338429" })),
        ("/streaming/characteristics/orientationchanged", json!({ "orientation": 0 })),
        ("/streaming/characteristics/touchinputenabledchanged", json!({ "touchInputEnabled": false })),
        ("/streaming/characteristics/clientdevicecapabilities", json!({})),
        ("/streaming/characteristics/dimensionschanged", json!({
            "horizontal": 1920, "vertical": 1080, "preferredWidth": 1920, "preferredHeight": 1080,
            "safeAreaLeft": 0, "safeAreaTop": 0, "safeAreaRight": 1920, "safeAreaBottom": 1080, "supportsCustomResolution": true
        })),
    ] {
        send_text(message_ch, &message(target, content)).await;
    }
    sh.ready.store(true, Ordering::SeqCst);
    announce_pads(sh).await;
    sh.emit(SessionEvent::Ready { after_ms: sh.started.elapsed().as_millis() as u64 });
}

/// Tells the console which controller slots are plugged in.
async fn announce_pads(sh: &Arc<Shared>) {
    let Some(control) = sh.control.lock().await.clone() else { return };
    let pads = *sh.pads.lock().await;
    let mut announced = sh.announced.lock().await;
    for i in 0..4 {
        let present = pads[i].is_some();
        if present != announced[i] {
            send_text(&control, &json!({ "message": "gamepadChanged", "gamepadIndex": i, "wasAdded": present }).to_string()).await;
            announced[i] = present;
        }
    }
}

async fn control_loop(_sh: Arc<Shared>, ch: Arc<dyn DataChannel>) {
    while let Some(evt) = ch.poll().await {
        if let DataChannelEvent::OnClose = evt {
            break;
        }
    }
}

async fn input_loop(sh: Arc<Shared>, ch: Arc<dyn DataChannel>) {
    // Sender: every 4 ms check for changes; send at least every 16 ms like xbox.com.
    {
        let sh = sh.clone();
        let ch = ch.clone();
        tokio::spawn(async move {
            let mut last_sent = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(4)).await;
                if sh.stopped.load(Ordering::SeqCst) {
                    break;
                }
                if !sh.ready.load(Ordering::SeqCst) {
                    continue;
                }
                let changed = sh.dirty.swap(false, Ordering::SeqCst);
                if !changed && last_sent.elapsed() < Duration::from_millis(16) {
                    continue;
                }
                let frames: Vec<GamepadFrame> = sh.pads.lock().await.iter().flatten().copied().collect();
                if frames.is_empty() {
                    continue;
                }
                let seq = sh.seq.fetch_add(1, Ordering::SeqCst) as u32;
                let t0 = Instant::now();
                if ch.send(input::gamepad_packet(seq, sh.timestamp_ms(), &frames)).await.is_err() {
                    break;
                }
                let took = t0.elapsed();
                if took > Duration::from_millis(8) {
                    log::debug!("input send took {took:?}");
                }
                last_sent = Instant::now();
            }
        });
    }
    while let Some(evt) = ch.poll().await {
        match evt {
            DataChannelEvent::OnMessage(msg) => match input::parse_server_report(&msg.data) {
                Some(ServerReport::Vibration(v)) => sh.emit(SessionEvent::Rumble(v)),
                Some(ServerReport::Metadata(w, h)) => log::info!("server video {w}x{h}"),
                _ => {}
            },
            DataChannelEvent::OnClose => break,
            _ => {}
        }
    }
}

/// Convenience for tools: wait until the session is ready or ended.
pub async fn wait_ready(rx: &mut mpsc::UnboundedReceiver<SessionEvent>, timeout: Duration) -> Result<Vec<SessionEvent>> {
    let mut seen = Vec::new();
    let end = tokio::time::Instant::now() + timeout;
    loop {
        let e = tokio::time::timeout_at(end, rx.recv()).await.context("timed out waiting for the Xbox")?;
        let Some(e) = e else { bail!("session ended") };
        let done = matches!(e, SessionEvent::Ready { .. });
        if let SessionEvent::Ended { reason } = &e {
            bail!("{reason}");
        }
        seen.push(e);
        if done {
            return Ok(seen);
        }
    }
}
