//! Works out the key presses that type a text, and gives apps the keymap for them.

mod error;
mod keyboard;
mod plan;

pub use error::TypeError;
pub use keyboard::Keyboard;
pub use plan::{Chunk, Stroke};
