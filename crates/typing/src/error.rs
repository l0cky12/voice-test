use std::fmt;

/// Why typing failed. The messages are shown to the user, and never include
/// the text that was being typed.
#[derive(Debug, PartialEq)]
pub enum TypeError {
    NoWayland,
    NoVirtualKeyboard,
    NoKeyboard,
    Keymap,
    NoFreeKey,
    Disconnected,
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::NoWayland => "Can't reach the desktop to type.",
            Self::NoVirtualKeyboard => "This desktop doesn't let apps type.",
            Self::NoKeyboard => "No keyboard found, so nothing was typed.",
            Self::Keymap => "Can't read your keyboard layout, so nothing was typed.",
            Self::NoFreeKey => "Your keyboard layout has no room for these characters.",
            Self::Disconnected => "The desktop stopped the typing partway.",
        })
    }
}

impl std::error::Error for TypeError {}
