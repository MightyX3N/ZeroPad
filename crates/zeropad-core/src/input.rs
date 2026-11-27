//! Controller input in the Remote Play wire format (input channel, protocol version 9).
//! Ported from xbox-xcloud-player's InputPacket (MIT, Jim Kroon).

use bytes::{BufMut, BytesMut};
use serde::{Deserialize, Serialize};

/// Xbox buttons as bits in the gamepad report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buttons(pub u16);

impl Buttons {
    pub const NEXUS: u16 = 2;
    pub const MENU: u16 = 4;
    pub const VIEW: u16 = 8;
    pub const A: u16 = 16;
    pub const B: u16 = 32;
    pub const X: u16 = 64;
    pub const Y: u16 = 128;
    pub const DPAD_UP: u16 = 256;
    pub const DPAD_DOWN: u16 = 512;
    pub const DPAD_LEFT: u16 = 1024;
    pub const DPAD_RIGHT: u16 = 2048;
    pub const LB: u16 = 4096;
    pub const RB: u16 = 8192;
    pub const LS: u16 = 16384;
    pub const RS: u16 = 32768;

    pub fn set(&mut self, bit: u16, on: bool) {
        if on { self.0 |= bit } else { self.0 &= !bit }
    }
    pub fn has(&self, bit: u16) -> bool {
        self.0 & bit != 0
    }
}

/// One Xbox controller state. Sticks are -1.0..1.0 with up = positive Y; triggers 0.0..1.0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GamepadFrame {
    /// Xbox player slot, 0..3.
    pub index: u8,
    pub buttons: Buttons,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

pub mod report {
    pub const METADATA: u16 = 1;
    pub const GAMEPAD: u16 = 2;
    pub const CLIENT_METADATA: u16 = 8;
    pub const SERVER_METADATA: u16 = 16;
    pub const VIBRATION: u16 = 128;
}

fn axis(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0) as i16
}
fn trigger(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0) as u16
}

fn header(report_type: u16, sequence: u32, timestamp_ms: f64, size: usize) -> BytesMut {
    let mut b = BytesMut::with_capacity(size);
    b.put_u16_le(report_type);
    b.put_u32_le(sequence);
    b.put_f64_le(timestamp_ms);
    b
}

/// First packet on the input channel: client metadata (max touch points).
pub fn client_metadata(sequence: u32, timestamp_ms: f64, max_touchpoints: u8) -> BytesMut {
    let mut b = header(report::CLIENT_METADATA, sequence, timestamp_ms, 15);
    b.put_u8(max_touchpoints);
    b
}

/// A gamepad report with one or more controller frames.
pub fn gamepad_packet(sequence: u32, timestamp_ms: f64, frames: &[GamepadFrame]) -> BytesMut {
    let size = 14 + 1 + 23 * frames.len();
    let mut b = header(report::GAMEPAD, sequence, timestamp_ms, size);
    b.put_u8(frames.len() as u8);
    for f in frames {
        b.put_u8(f.index);
        b.put_u16_le(f.buttons.0);
        b.put_i16_le(axis(f.left_x));
        b.put_i16_le(axis(f.left_y));
        b.put_i16_le(axis(f.right_x));
        b.put_i16_le(axis(f.right_y));
        b.put_u16_le(trigger(f.left_trigger));
        b.put_u16_le(trigger(f.right_trigger));
        b.put_u32_le(1); // physical physicality
        b.put_u32(1); // virtual physicality (big-endian in the original)
    }
    b
}

/// Rumble sent by the console.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Vibration {
    pub index: u8,
    /// 0.0..1.0
    pub left_motor: f32,
    pub right_motor: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub duration_ms: u16,
    pub delay_ms: u16,
    pub repeat: u8,
}

/// What the console sent on the input channel.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerReport {
    Vibration(Vibration),
    /// Server video size (width, height).
    Metadata(u32, u32),
    Other(u16),
}

pub fn parse_server_report(data: &[u8]) -> Option<ServerReport> {
    if data.len() < 2 {
        return None;
    }
    let report_type = data[0] as u16;
    if report_type == report::VIBRATION as u16 {
        if data.len() < 13 {
            return None;
        }
        return Some(ServerReport::Vibration(Vibration {
            index: data[3],
            left_motor: data[4] as f32 / 100.0,
            right_motor: data[5] as f32 / 100.0,
            left_trigger: data[6] as f32 / 100.0,
            right_trigger: data[7] as f32 / 100.0,
            duration_ms: u16::from_le_bytes([data[8], data[9]]),
            delay_ms: u16::from_le_bytes([data[10], data[11]]),
            repeat: data[12],
        }));
    }
    let rt = u16::from_le_bytes([data[0], data[1]]);
    if rt == report::SERVER_METADATA && data.len() >= 10 {
        let height = u32::from_le_bytes([data[2], data[3], data[4], data[5]]);
        let width = u32::from_le_bytes([data[6], data[7], data[8], data[9]]);
        return Some(ServerReport::Metadata(width, height));
    }
    Some(ServerReport::Other(rt))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected bytes produced by the original TypeScript InputPacket with performance.now() = 1234.5
    // (see scripts in tools/protocol-test). Frame: index 0, A + DPadUp, LX 0.5, LY 0.25 (stick up),
    // RX -1, RY 0, LT 0, RT 1.
    #[test]
    fn gamepad_packet_matches_original() {
        let mut buttons = Buttons::default();
        buttons.set(Buttons::A, true);
        buttons.set(Buttons::DPAD_UP, true);
        let f = GamepadFrame { index: 0, buttons, left_x: 0.5, left_y: 0.25, right_x: -1.0, right_y: 0.0, left_trigger: 0.0, right_trigger: 1.0 };
        let b = gamepad_packet(7, 1234.5, &[f]);
        let expected = include!("../tests/gamepad_packet_expected.txt");
        assert_eq!(&b[..], &expected[..]);
    }

    #[test]
    fn metadata_packet_matches_original() {
        let b = client_metadata(0, 1234.5, 1);
        let expected = include!("../tests/metadata_packet_expected.txt");
        assert_eq!(&b[..], &expected[..]);
    }

    #[test]
    fn parses_vibration() {
        let d = [128u8, 0, 0, 2, 40, 30, 55, 70, 120, 0, 0, 0, 0];
        match parse_server_report(&d) {
            Some(ServerReport::Vibration(v)) => {
                assert_eq!(v.index, 2);
                assert!((v.right_trigger - 0.7).abs() < 1e-6);
                assert_eq!(v.duration_ms, 120);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_server_metadata() {
        let mut d = vec![16u8, 0];
        d.extend_from_slice(&1080u32.to_le_bytes());
        d.extend_from_slice(&1920u32.to_le_bytes());
        assert_eq!(parse_server_report(&d), Some(ServerReport::Metadata(1920, 1080)));
    }
}
