//! ZeroPad core.
//!
//! Signs in to Xbox (Microsoft device-code sign-in), lists the user's consoles and runs a
//! Remote Play session whose only real job is carrying controller input. The Xbox refuses
//! sessions without video, so video is negotiated at the lowest quality and never decoded.
//!
//! The protocol follows xbox-xcloud-player and xal-node by Jim Kroon (MIT), confirmed against a
//! real Xbox Series X with ZeroPad's protocol test (tools/protocol-test).

pub mod api;
pub mod auth;
pub mod input;
pub mod sdp;
pub mod session;
pub mod titles;

pub use api::{Console, GssvClient, Quality};
pub use auth::{Account, AuthState, DeviceCode};
pub use input::{Buttons, GamepadFrame};
pub use session::{MediaFrame, MediaKind, MediaSink, Session, SessionEvent, SessionOptions};
