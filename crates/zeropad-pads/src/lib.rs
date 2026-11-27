//! Controllers on this device, read with SDL3, turned into Xbox controller frames.
//!
//! SDL3 reads PlayStation, Xbox, Switch, Steam (2015 and 2026) and most other controllers
//! directly — the Steam Controller (2026) without Steam. Controllers get Xbox player slots in the
//! order they are connected. Runs on its own thread; talk to it through [`Pads`].

pub mod keybinds;
mod test_pad;

use keybinds::{Profile, XboxButton};
use sdl3::event::Event;
use sdl3::gamepad::{Axis, Gamepad, GamepadType};
use serde::Serialize;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use zeropad_core::input::{Buttons, GamepadFrame, Vibration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PadKind {
    SteamController,
    DualSense,
    DualShock4,
    Xbox,
    SwitchPro,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct PadInfo {
    /// SDL instance id, stable while connected.
    pub id: u32,
    pub name: String,
    pub kind: PadKind,
    /// Xbox player slot 0..3, or None when all four are taken or the pad is ignored.
    pub slot: Option<u8>,
    /// Battery percentage, if the controller reports one.
    pub battery: Option<u8>,
    pub wired: bool,
    /// Why this pad is not used (e.g. a virtual copy made by SteamlessController).
    pub ignored: Option<String>,
    pub touchpads: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum PadEvent {
    /// The list of controllers changed.
    List { pads: Vec<PadInfo>, steamless_running: bool },
    /// New state for one Xbox slot. `None` = unplugged.
    Frame { slot: u8, frame: Option<GamepadFrame> },
}

enum Command {
    Rumble(Vibration),
    SetProfile(Profile),
    Stop,
}

/// Handle to the controller thread.
pub struct Pads {
    cmd: mpsc::Sender<Command>,
    join: Option<thread::JoinHandle<()>>,
}

impl Pads {
    /// Starts reading controllers. Events are delivered to `on_event` from the controller thread.
    pub fn start(on_event: impl Fn(PadEvent) + Send + 'static) -> Result<Pads, String> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("zeropad-pads".into())
            .spawn(move || {
                if let Err(e) = run(cmd_rx, &on_event, &ready_tx) {
                    log::error!("controller thread: {e}");
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Pads { cmd: cmd_tx, join: Some(join) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("controller system did not start".into()),
        }
    }

    pub fn rumble(&self, v: Vibration) {
        let _ = self.cmd.send(Command::Rumble(v));
    }

    pub fn set_profile(&self, p: Profile) {
        let _ = self.cmd.send(Command::SetProfile(p));
    }
}

impl Drop for Pads {
    fn drop(&mut self) {
        let _ = self.cmd.send(Command::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

struct Open {
    id: u32,
    pad: Gamepad,
    slot: Option<u8>,
    last: Option<GamepadFrame>,
    kind: PadKind,
    vendor: u16,
    product: u16,
    ignored: Option<String>,
}

fn kind_of(pad: &Gamepad) -> PadKind {
    let vendor = pad.vendor_id().unwrap_or(0);
    if vendor == 0x28de {
        return PadKind::SteamController;
    }
    match pad.r#type() {
        GamepadType::PS5 => PadKind::DualSense,
        GamepadType::PS4 => PadKind::DualShock4,
        GamepadType::Xbox360 | GamepadType::XboxOne => PadKind::Xbox,
        GamepadType::NintendoSwitchPro | GamepadType::NintendoSwitchJoyconPair => PadKind::SwitchPro,
        _ => PadKind::Other,
    }
}

fn steamless_running(sys: &mut sysinfo::System) -> bool {
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes().values().any(|p| p.name().to_string_lossy().to_lowercase().contains("steamlesscontroller"))
}

/// The virtual pads SteamlessController creates (ViGEm: Xbox 360 or DualShock 4).
fn looks_virtual(vendor: u16, product: u16) -> bool {
    matches!((vendor, product), (0x045e, 0x028e) | (0x054c, 0x05c4) | (0x054c, 0x09cc))
}

fn axis(v: i16) -> f32 {
    (v as f32 / 32767.0).clamp(-1.0, 1.0)
}
fn trig(v: i16) -> f32 {
    (v.max(0) as f32 / 32767.0).clamp(0.0, 1.0)
}

/// Reads one controller into an Xbox frame, applying the keybind profile.
fn read_frame(pad: &Gamepad, profile: &Profile) -> GamepadFrame {
    let mut f = GamepadFrame::default();
    let mut b = Buttons::default();
    for (sdl, xbox) in profile.buttons() {
        if pad.button(sdl) {
            match xbox {
                XboxButton::LeftTrigger => f.left_trigger = 1.0,
                XboxButton::RightTrigger => f.right_trigger = 1.0,
                other => {
                    if let Some(bit) = other.bit() {
                        b.set(bit, true);
                    }
                }
            }
        }
    }
    f.buttons = b;
    f.left_x = axis(pad.axis(Axis::LeftX));
    f.left_y = -axis(pad.axis(Axis::LeftY)); // SDL: down positive. Xbox: up positive.
    f.right_x = axis(pad.axis(Axis::RightX));
    f.right_y = -axis(pad.axis(Axis::RightY));
    f.left_trigger = f.left_trigger.max(trig(pad.axis(Axis::TriggerLeft)));
    f.right_trigger = f.right_trigger.max(trig(pad.axis(Axis::TriggerRight)));
    profile.apply_sticks(&mut f);
    f
}

fn run(cmd_rx: mpsc::Receiver<Command>, on_event: &dyn Fn(PadEvent), ready: &mpsc::Sender<Result<(), String>>) -> Result<(), String> {
    // Read controllers even when the window is not focused, and use SDL's own drivers
    // (needed for the Steam Controller without Steam, touchpads, gyro, rumble).
    sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    sdl3::hint::set("SDL_JOYSTICK_HIDAPI", "1");
    sdl3::hint::set("SDL_JOYSTICK_HIDAPI_STEAM", "1");
    sdl3::hint::set("SDL_JOYSTICK_HIDAPI_PS4_RUMBLE", "1");
    sdl3::hint::set("SDL_JOYSTICK_HIDAPI_PS5_RUMBLE", "1");
    let sdl = sdl3::init().map_err(|e| e.to_string())?;
    let gp = sdl.gamepad().map_err(|e| e.to_string())?;
    let mut events = sdl.event_pump().map_err(|e| e.to_string())?;
    let _ = ready.send(Ok(()));

    let mut open: Vec<Open> = Vec::new();
    let mut profile = Profile::default();
    let mut sys = sysinfo::System::new().map_err(|e| e.to_string())?;
    let mut steamless = steamless_running(&mut sys);
    let mut last_proc_check = Instant::now();
    let mut list_dirty = true;
    let mut last_battery_check = Instant::now();
    let mut test_pads = test_pad::TestPads::from_env();

    loop {
        // Commands from the app.
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                Command::Stop => return Ok(()),
                Command::SetProfile(p) => profile = p,
                Command::Rumble(v) => {
                    if let Some(o) = open.iter_mut().find(|o| o.slot == Some(v.index)) {
                        let ms = (v.duration_ms as u32).max(1);
                        let _ = o.pad.set_rumble((v.left_motor * 65535.0) as u16, (v.right_motor * 65535.0) as u16, ms);
                        if v.left_trigger > 0.0 || v.right_trigger > 0.0 {
                            let _ = o.pad.set_rumble_triggers((v.left_trigger * 65535.0) as u16, (v.right_trigger * 65535.0) as u16, ms);
                        }
                    }
                }
            }
        }

        if let Some(tp) = test_pads.as_mut() {
            tp.poll();
        }

        // Plug / unplug.
        while let Some(ev) = events.poll_event() {
            match ev {
                Event::GamepadAdded { which, .. } => {
                    let which_raw = which.raw();
                    if open.iter().any(|o| o.id == which_raw) {
                        continue;
                    }
                    match gp.open(which) {
                        Ok(pad) => {
                            let kind = kind_of(&pad);
                            let vendor = pad.vendor_id().unwrap_or(0);
                            let product = pad.product_id().unwrap_or(0);
                            log::info!("controller connected: {} ({kind:?}, {vendor:04x}:{product:04x})", pad.name().unwrap_or_default());
                            open.push(Open { id: which_raw, pad, slot: None, last: None, kind, vendor, product, ignored: None });
                            list_dirty = true;
                        }
                        Err(e) => log::warn!("could not open controller {which}: {e}"),
                    }
                }
                Event::GamepadRemoved { which, .. } => {
                    if let Some(pos) = open.iter().position(|o| o.id == which.raw()) {
                        let o = open.remove(pos);
                        if let Some(slot) = o.slot {
                            on_event(PadEvent::Frame { slot, frame: None });
                        }
                        log::info!("controller disconnected: {which}");
                        list_dirty = true;
                    }
                }
                _ => {}
            }
        }

        if last_proc_check.elapsed() > Duration::from_secs(3) {
            let now = steamless_running(&mut sys);
            if now != steamless {
                steamless = now;
                list_dirty = true;
            }
            last_proc_check = Instant::now();
        }
        if last_battery_check.elapsed() > Duration::from_secs(30) {
            list_dirty = true;
            last_battery_check = Instant::now();
        }

        if list_dirty {
            list_dirty = false;
            // SteamlessController copies a Steam Controller into a virtual pad. When both are
            // present, use the real one and ignore the copy, so one controller = one player.
            let has_steam = open.iter().any(|o| o.kind == PadKind::SteamController);
            for o in open.iter_mut() {
                let ignore = steamless && has_steam && looks_virtual(o.vendor, o.product);
                o.ignored = ignore.then(|| "Copy made by SteamlessController — ZeroPad uses the real Steam Controller".to_string());
                if ignore {
                    if let Some(slot) = o.slot.take() {
                        on_event(PadEvent::Frame { slot, frame: None });
                    }
                }
            }
            // Give free slots to unassigned pads, in connection order.
            for i in 0..open.len() {
                if open[i].slot.is_none() && open[i].ignored.is_none() {
                    let used: Vec<u8> = open.iter().filter_map(|o| o.slot).collect();
                    if let Some(free) = (0u8..4).find(|s| !used.contains(s)) {
                        open[i].slot = Some(free);
                        let _ = open[i].pad.set_player_index(free as u16);
                        open[i].last = None;
                    }
                }
            }
            let pads = open
                .iter()
                .map(|o| {
                    let power = o.pad.power_info();
                    PadInfo {
                        id: o.id,
                        name: o.pad.name().unwrap_or_else(|| "Controller".into()),
                        kind: o.kind,
                        slot: o.slot,
                        battery: (power.percentage >= 0).then_some(power.percentage as u8),
                        wired: matches!(o.pad.connection_state(), Ok(sdl3::joystick::ConnectionState::Wired)),
                        ignored: o.ignored.clone(),
                        touchpads: o.pad.touchpads_count(),
                    }
                })
                .collect();
            on_event(PadEvent::List { pads, steamless_running: steamless });
        }

        // Read state.
        gp.update();
        for o in open.iter_mut() {
            let Some(slot) = o.slot else { continue };
            let mut f = read_frame(&o.pad, &profile);
            f.index = slot;
            if o.last != Some(f) {
                o.last = Some(f);
                on_event(PadEvent::Frame { slot, frame: Some(f) });
            }
        }

        thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests;
