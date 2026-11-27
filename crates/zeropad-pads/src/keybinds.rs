//! Keybinds: which controller button becomes which Xbox button, plus stick options.
//! Step 2 has the engine and the default layout; the editor comes in step 3.

use sdl3::gamepad::Button;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeropad_core::input::{Buttons, GamepadFrame};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub enum XboxButton {
    A, B, X, Y, LeftBumper, RightBumper, LeftTrigger, RightTrigger, View, Menu, Xbox,
    LeftStick, RightStick, DPadUp, DPadDown, DPadLeft, DPadRight, Nothing,
}

impl XboxButton {
    pub fn bit(self) -> Option<u16> {
        Some(match self {
            Self::A => Buttons::A,
            Self::B => Buttons::B,
            Self::X => Buttons::X,
            Self::Y => Buttons::Y,
            Self::LeftBumper => Buttons::LB,
            Self::RightBumper => Buttons::RB,
            Self::View => Buttons::VIEW,
            Self::Menu => Buttons::MENU,
            Self::Xbox => Buttons::NEXUS,
            Self::LeftStick => Buttons::LS,
            Self::RightStick => Buttons::RS,
            Self::DPadUp => Buttons::DPAD_UP,
            Self::DPadDown => Buttons::DPAD_DOWN,
            Self::DPadLeft => Buttons::DPAD_LEFT,
            Self::DPadRight => Buttons::DPAD_RIGHT,
            _ => return None,
        })
    }
}

/// Controller buttons by position (SDL names), so a PlayStation Cross and a Switch B both are "south".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum PadButton {
    South, East, West, North, Back, Guide, Start, LeftStick, RightStick, LeftShoulder, RightShoulder,
    DPadUp, DPadDown, DPadLeft, DPadRight, Misc1, LeftPaddle1, RightPaddle1, LeftPaddle2, RightPaddle2, Touchpad,
}

impl PadButton {
    pub const ALL: [PadButton; 21] = [
        Self::South, Self::East, Self::West, Self::North, Self::Back, Self::Guide, Self::Start, Self::LeftStick,
        Self::RightStick, Self::LeftShoulder, Self::RightShoulder, Self::DPadUp, Self::DPadDown, Self::DPadLeft,
        Self::DPadRight, Self::Misc1, Self::LeftPaddle1, Self::RightPaddle1, Self::LeftPaddle2, Self::RightPaddle2,
        Self::Touchpad,
    ];
    pub fn sdl(self) -> Button {
        match self {
            Self::South => Button::South,
            Self::East => Button::East,
            Self::West => Button::West,
            Self::North => Button::North,
            Self::Back => Button::Back,
            Self::Guide => Button::Guide,
            Self::Start => Button::Start,
            Self::LeftStick => Button::LeftStick,
            Self::RightStick => Button::RightStick,
            Self::LeftShoulder => Button::LeftShoulder,
            Self::RightShoulder => Button::RightShoulder,
            Self::DPadUp => Button::DPadUp,
            Self::DPadDown => Button::DPadDown,
            Self::DPadLeft => Button::DPadLeft,
            Self::DPadRight => Button::DPadRight,
            Self::Misc1 => Button::Misc1,
            Self::LeftPaddle1 => Button::LeftPaddle1,
            Self::RightPaddle1 => Button::RightPaddle1,
            Self::LeftPaddle2 => Button::LeftPaddle2,
            Self::RightPaddle2 => Button::RightPaddle2,
            Self::Touchpad => Button::Touchpad,
        }
    }
    fn default_xbox(self) -> XboxButton {
        match self {
            Self::South => XboxButton::A,
            Self::East => XboxButton::B,
            Self::West => XboxButton::X,
            Self::North => XboxButton::Y,
            Self::Back => XboxButton::View,
            Self::Guide => XboxButton::Xbox,
            Self::Start => XboxButton::Menu,
            Self::LeftStick => XboxButton::LeftStick,
            Self::RightStick => XboxButton::RightStick,
            Self::LeftShoulder => XboxButton::LeftBumper,
            Self::RightShoulder => XboxButton::RightBumper,
            Self::DPadUp => XboxButton::DPadUp,
            Self::DPadDown => XboxButton::DPadDown,
            Self::DPadLeft => XboxButton::DPadLeft,
            Self::DPadRight => XboxButton::DPadRight,
            // PS touchpad click = View, like on PlayStation remote play apps. Paddles unbound.
            Self::Touchpad => XboxButton::View,
            _ => XboxButton::Nothing,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub map: BTreeMap<PadButton, XboxButton>,
    /// Stick dead zone, 0.0..0.5.
    pub deadzone: f32,
    pub invert_left_y: bool,
    pub invert_right_y: bool,
    pub swap_sticks: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            map: PadButton::ALL.iter().map(|b| (*b, b.default_xbox())).collect(),
            deadzone: 0.1,
            invert_left_y: false,
            invert_right_y: false,
            swap_sticks: false,
        }
    }
}

impl Profile {
    pub fn buttons(&self) -> impl Iterator<Item = (Button, XboxButton)> + '_ {
        self.map.iter().filter(|(_, x)| **x != XboxButton::Nothing).map(|(p, x)| (p.sdl(), *x))
    }

    pub fn apply_sticks(&self, f: &mut GamepadFrame) {
        let dz = |x: f32, y: f32| -> (f32, f32) {
            let m = (x * x + y * y).sqrt();
            if m < self.deadzone {
                (0.0, 0.0)
            } else {
                // Rescale so movement starts smoothly at the edge of the dead zone. Not limited to a
                // circle: like a real Xbox stick, the corners still reach full on both axes.
                let s = ((m - self.deadzone) / (1.0 - self.deadzone)) / m;
                ((x * s).clamp(-1.0, 1.0), (y * s).clamp(-1.0, 1.0))
            }
        };
        (f.left_x, f.left_y) = dz(f.left_x, f.left_y);
        (f.right_x, f.right_y) = dz(f.right_x, f.right_y);
        if self.invert_left_y {
            f.left_y = -f.left_y;
        }
        if self.invert_right_y {
            f.right_y = -f.right_y;
        }
        if self.swap_sticks {
            std::mem::swap(&mut f.left_x, &mut f.right_x);
            std::mem::swap(&mut f.left_y, &mut f.right_y);
        }
    }
}
