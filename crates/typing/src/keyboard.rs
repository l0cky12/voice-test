//! The Wayland client that sends planned key presses.

use std::{
    fs::File,
    io::Write,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::FileExt,
    },
    thread::sleep,
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_keyboard::{self, KeyState, KeymapFormat, WlKeyboard},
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
    plan::{Chunk, SHIFT, Stroke, plan},
};

/// Time for apps to load a new keymap before the first key.
const SETTLE: Duration = Duration::from_millis(50);
const KEY_GAP: Duration = Duration::from_millis(2);
/// XWayland apps look keys up late, so a keymap must outlive its last key.
const LINGER: Duration = Duration::from_millis(200);

/// Types `text` into the focused window. Returns once apps have read it all.
/// Tabs, line breaks and other control characters are typed as spaces.
///
/// Calls `before_key` right before each key, and stops typing if it fails.
pub fn type_text<E: From<TypeError>>(
    text: &str,
    before_key: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    if text.is_empty() {
        return Ok(());
    }
    let connection = Connection::connect_to_env().map_err(|_| TypeError::NoWayland)?;
    let (globals, mut queue) =
        registry_queue_init::<Client>(&connection).map_err(|_| TypeError::NoWayland)?;
    let handle = queue.handle();
    let manager: ZwpVirtualKeyboardManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| TypeError::NoVirtualKeyboard)?;
    let seat: WlSeat = globals
        .bind(&handle, 1..=7, ())
        .map_err(|_| TypeError::NoKeyboard)?;

    let chunks = plan(&seat_keymap(&seat, &mut queue)?, text)?;
    let keyboard = VirtualKeyboard {
        device: manager.create_virtual_keyboard(&seat, &handle, ()),
        queue,
        started: Instant::now(),
    };
    keyboard.type_chunks(&chunks, before_key)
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

struct VirtualKeyboard {
    device: ZwpVirtualKeyboardV1,
    queue: EventQueue<Client>,
    started: Instant,
}

impl VirtualKeyboard {
    fn type_chunks<E: From<TypeError>>(
        mut self,
        chunks: &[Chunk],
        mut before_key: impl FnMut() -> Result<(), E>,
    ) -> Result<(), E> {
        for chunk in chunks {
            self.use_keymap(&chunk.keymap)?;
            let typed = self.type_strokes(&chunk.strokes, &mut before_key);
            self.set_shift(false);
            // Not a sync, which never returns if the desktop is stuck.
            let _ = self.queue.flush();
            sleep(LINGER);
            typed?;
        }
        self.device.destroy();
        Ok(self.sync()?)
    }

    fn type_strokes<E: From<TypeError>>(
        &mut self,
        strokes: &[Stroke],
        before_key: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(), E> {
        let mut shift = false;
        for stroke in strokes {
            before_key()?;
            if stroke.shift != shift {
                shift = stroke.shift;
                self.set_shift(shift);
            }
            let time = self.started.elapsed().as_millis() as u32;
            self.device.key(time, stroke.key, KeyState::Pressed.into());
            self.device.key(time, stroke.key, KeyState::Released.into());
            self.sync()?;
            sleep(KEY_GAP);
        }
        Ok(())
    }

    fn use_keymap(&mut self, keymap: &str) -> Result<(), TypeError> {
        let file = keymap_file(keymap).map_err(|_| TypeError::Keymap)?;
        let size = keymap.len() as u32 + 1;
        self.device
            .keymap(KeymapFormat::XkbV1.into(), file.as_fd(), size);
        self.set_shift(false);
        self.sync()?;
        sleep(SETTLE);
        Ok(())
    }

    fn set_shift(&self, shift: bool) {
        self.device
            .modifiers(if shift { SHIFT } else { 0 }, 0, 0, 0);
    }

    fn sync(&mut self) -> Result<(), TypeError> {
        self.queue
            .roundtrip(&mut Client::default())
            .map(|_| ())
            .map_err(|_| TypeError::Disconnected)
    }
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
