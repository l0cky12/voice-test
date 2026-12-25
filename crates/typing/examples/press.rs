//! Presses keys on a keyboard of its own, like a user would, for tests/typing.
//!
//! argv, in order: `30` taps the key with that evdev code, `+29` presses it,
//! `-29` lets go, `mods=4` sets the modifiers and `wait=100` waits that many
//! milliseconds.
//!
//! A press right after a keyboard appears nearly always lands on a letter being
//! typed, which is the worst case. With a wait in between, few do.

use std::{env, error::Error, os::fd::AsFd, thread::sleep, time::Duration};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_keyboard::{self, KeyState, WlKeyboard},
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};

fn main() -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Client>(&connection)?;
    let handle = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=7, ())?;
    let manager: ZwpVirtualKeyboardManagerV1 = globals.bind(&handle, 1..=1, ())?;
    let keyboard = manager.create_virtual_keyboard(&seat, &handle, ());
    seat.get_keyboard(&handle, keyboard.clone());
    queue.roundtrip(&mut Client)?;

    for word in env::args().skip(1) {
        if let Some(time) = word.strip_prefix("wait=") {
            sleep(Duration::from_millis(time.parse()?));
        } else if let Some(mods) = word.strip_prefix("mods=") {
            keyboard.modifiers(mods.parse()?, 0, 0, 0);
        } else if let Some(key) = word.strip_prefix('+') {
            keyboard.key(0, key.parse()?, KeyState::Pressed.into());
        } else if let Some(key) = word.strip_prefix('-') {
            keyboard.key(0, key.parse()?, KeyState::Released.into());
        } else {
            let key = word.parse()?;
            keyboard.key(0, key, KeyState::Pressed.into());
            keyboard.key(0, key, KeyState::Released.into());
        }
        queue.roundtrip(&mut Client)?;
    }
    Ok(())
}

struct Client;

/// Gives the new keyboard the same keymap as the real one.
impl Dispatch<WlKeyboard, ZwpVirtualKeyboardV1> for Client {
    fn event(
        _: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        keyboard: &ZwpVirtualKeyboardV1,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap { format, fd, size } = event {
            keyboard.keymap(format.into(), fd.as_fd(), size);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Client {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Client: ignore WlSeat);
delegate_noop!(Client: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Client: ZwpVirtualKeyboardV1);
