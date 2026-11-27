//! Touchpad haptics for the Steam Controller (2026), like Steam plays them: a click when a
//! touchpad is pressed down and small ticks while the finger moves. Without these, pressing a
//! touchpad feels the same as touching it.
//!
//! SDL's driver for this controller (SDL_hidapi_steam_triton.c) only sends rumble, so ZeroPad
//! opens the same HID device and writes Valve's haptic command output report itself
//! (ID_OUT_REPORT_HAPTIC_COMMAND 0x82 from SDL's controller_structs.h):
//! `[0x82, side (1 left, 2 right), command (1 tick, 2 click), gain dB (i8)]`.

use crate::keybinds::Haptic;
use sdl3::gamepad::Gamepad;
use std::ffi::CString;
use std::time::{Duration, Instant};

const REPORT_HAPTIC_COMMAND: u8 = 0x82;
const CMD_TICK: u8 = 1;
const CMD_CLICK: u8 = 2;

/// The output report for one haptic effect.
pub fn report(h: Haptic) -> [u8; 4] {
    let (pad, cmd, gain) = match h {
        Haptic::Tick { pad, gain_db } => (pad, CMD_TICK, gain_db),
        Haptic::Click { pad, gain_db } => (pad, CMD_CLICK, gain_db),
    };
    // Touchpad 1 = left side, touchpad 2 = right side.
    let side = if pad == 0 { 1 } else { 2 };
    [REPORT_HAPTIC_COMMAND, side, cmd, gain.clamp(-24, 6) as u8]
}

pub struct Haptics {
    dev: *mut sdl3::sys::hidapi::SDL_hid_device,
    last: [Instant; 2],
    failed: u32,
}

// The device handle is only used from the controller thread.
unsafe impl Send for Haptics {}

impl Haptics {
    /// Opens the controller's HID device for writing, next to SDL's own handle.
    pub fn open(pad: &Gamepad) -> Option<Haptics> {
        let path = pad.path()?;
        let c = CString::new(path.clone()).ok()?;
        unsafe {
            sdl3::sys::hidapi::SDL_hid_init();
            let dev = sdl3::sys::hidapi::SDL_hid_open_path(c.as_ptr());
            if dev.is_null() {
                log::warn!("touchpad haptics: could not open {path}: {}", sdl3::get_error());
                return None;
            }
            let start = Instant::now() - Duration::from_secs(1);
            Some(Haptics { dev, last: [start, start], failed: 0 })
        }
    }

    pub fn play(&mut self, h: Haptic) {
        let (pad, click) = match h {
            Haptic::Tick { pad, .. } => (pad as usize, false),
            Haptic::Click { pad, .. } => (pad as usize, true),
        };
        // Ticks no faster than every 15 ms per side, so fast swipes don't turn into a buzz.
        if !click && self.last[pad.min(1)].elapsed() < Duration::from_millis(15) {
            return;
        }
        self.last[pad.min(1)] = Instant::now();
        let r = report(h);
        let rc = unsafe { sdl3::sys::hidapi::SDL_hid_write(self.dev, r.as_ptr(), r.len()) };
        if rc < 0 {
            self.failed += 1;
            if self.failed == 1 || self.failed % 100 == 0 {
                log::warn!("touchpad haptics: write failed ({} times): {}", self.failed, sdl3::get_error());
            }
        }
    }
}

impl Drop for Haptics {
    fn drop(&mut self) {
        unsafe {
            sdl3::sys::hidapi::SDL_hid_close(self.dev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_match_valve_layout() {
        assert_eq!(report(Haptic::Click { pad: 0, gain_db: 0 }), [0x82, 1, 2, 0]);
        assert_eq!(report(Haptic::Tick { pad: 1, gain_db: -6 }), [0x82, 2, 1, 0xfa]);
        assert_eq!(report(Haptic::Click { pad: 1, gain_db: 40 }), [0x82, 2, 2, 6]);
    }
}
