//! Types text into the focused window through a Wayland virtual keyboard.

mod error;
mod keyboard;
mod plan;

pub use error::TypeError;
pub use keyboard::type_text;
