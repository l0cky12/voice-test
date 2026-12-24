//! The Wayland client that gives apps the keymap for the planned key presses.

use std::{
    fs::File,
    io::Write,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::FileExt,
    },
    thread::sleep,
    time::Duration,
};

use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_keyboard::{self, KeymapFormat, WlKeyboard},
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};

use crate::{
    TypeError,
    plan::{Chunk, plan},
};

/// XWayland apps look keys up late, so a keymap must outlive its last key.
const LINGER: Duration = Duration::from_millis(200);

/// A keyboard that holds keymaps but never sends a key. Whoever types does that.
///
/// It only appears in the desktop once a keymap is loaded.
pub struct Keyboard {
    manager: ZwpVirtualKeyboardManagerV1,
    seat: WlSeat,
    queue: EventQueue<Client>,
    keymap: String,
    device: Option<ZwpVirtualKeyboardV1>,
}

impl Keyboard {
    /// Reads the keymap that is in use now.
    pub fn connect() -> Result<Self, TypeError> {
        let connection = Connection::connect_to_env().map_err(|_| TypeError::NoWayland)?;
        let (globals, mut queue) =
            registry_queue_init::<Client>(&connection).map_err(|_| TypeError::NoWayland)?;
        let handle = queue.handle();
        let manager = globals
            .bind(&handle, 1..=1, ())
            .map_err(|_| TypeError::NoVirtualKeyboard)?;
        let seat = globals
            .bind(&handle, 1..=7, ())
            .map_err(|_| TypeError::NoKeyboard)?;
        let keymap = seat_keymap(&seat, &mut queue)?;
        Ok(Self {
            manager,
            seat,
            queue,
            keymap,
            device: None,
        })
    }

    /// The key presses that type `text`. Tabs, line breaks and other control
    /// characters become spaces.
    pub fn plan(&self, text: &str) -> Result<Vec<Chunk>, TypeError> {
        plan(&self.keymap, text)
    }

    /// Loads a chunk's keymap. Apps don't use it until `activate`.
    pub fn load(&mut self, chunk: &Chunk) -> Result<(), TypeError> {
        self.linger();
        let device = self.device.get_or_insert_with(|| {
            self.manager
                .create_virtual_keyboard(&self.seat, &self.queue.handle(), ())
        });
        let file = keymap_file(&chunk.keymap).map_err(|_| TypeError::Keymap)?;
        let size = chunk.keymap.len() as u32 + 1;
        device.keymap(KeymapFormat::XkbV1.into(), file.as_fd(), size);
        self.sync()
    }

    /// Gives apps the loaded keymap, until the user presses a key on another
    /// keyboard. `layout` is which of the keymap's layouts the user is on.
    pub fn activate(&mut self, layout: u32) -> Result<(), TypeError> {
        if let Some(device) = &self.device {
            device.modifiers(0, 0, 0, layout);
        }
        self.sync()
    }

    fn sync(&mut self) -> Result<(), TypeError> {
        self.queue
            .roundtrip(&mut Client::default())
            .map(|_| ())
            .map_err(|_| TypeError::Disconnected)
    }

    fn linger(&self) {
        if self.device.is_some() {
            sleep(LINGER);
        }
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        self.linger();
    }
}

fn seat_keymap(seat: &WlSeat, queue: &mut EventQueue<Client>) -> Result<String, TypeError> {
    let mut client = Client::default();
    let keyboard = seat.get_keyboard(&queue.handle(), ());
    queue
        .roundtrip(&mut client)
        .map_err(|_| TypeError::NoKeyboard)?;
    if keyboard.version() >= wl_keyboard::REQ_RELEASE_SINCE {
        keyboard.release();
    }
    let (fd, size) = client.keymap.ok_or(TypeError::NoKeyboard)?;
    let mut bytes = vec![0; size as usize];
    File::from(fd)
        .read_exact_at(&mut bytes, 0)
        .map_err(|_| TypeError::Keymap)?;
    let text = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    String::from_utf8(text.to_vec()).map_err(|_| TypeError::Keymap)
}

/// The keymap in shared memory, ending in the NUL that the protocol requires.
fn keymap_file(keymap: &str) -> std::io::Result<File> {
    let mut file = File::from(rustix::fs::memfd_create(
        "keymap",
        rustix::fs::MemfdFlags::CLOEXEC,
    )?);
    file.write_all(keymap.as_bytes())?;
    file.write_all(&[0])?;
    Ok(file)
}

#[derive(Default)]
struct Client {
    keymap: Option<(OwnedFd, u32)>,
}

impl Dispatch<WlKeyboard, ()> for Client {
    fn event(
        client: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap {
            format: WEnum::Value(KeymapFormat::XkbV1),
            fd,
            size,
        } = event
        {
            client.keymap = Some((fd, size));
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
