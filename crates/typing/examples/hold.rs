//! Holds left Ctrl for 100 ms on a keyboard of its own, for tests/typing/stops.py.
//!
//! A press right after a keyboard appears nearly always lands on a letter being
//! typed, which is the worst case. With a wait in between, few do.

use std::{error::Error, os::fd::AsFd, thread::sleep, time::Duration};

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

const LEFT_CTRL: u32 = 29;
const CTRL: u32 = 4;

fn main() -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Client>(&connection)?;
    let handle = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=7, ())?;
    let manager: ZwpVirtualKeyboardManagerV1 = globals.bind(&handle, 1..=1, ())?;
    let keyboard = manager.create_virtual_keyboard(&seat, &handle, ());
    seat.get_keyboard(&handle, keyboard.clone());
    queue.roundtrip(&mut Client)?;

    keyboard.key(0, LEFT_CTRL, KeyState::Pressed.into());
    keyboard.modifiers(CTRL, 0, 0, 0);
    queue.roundtrip(&mut Client)?;
    sleep(Duration::from_millis(100));
    keyboard.key(100, LEFT_CTRL, KeyState::Released.into());
    keyboard.modifiers(0, 0, 0, 0);
    queue.roundtrip(&mut Client)?;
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
