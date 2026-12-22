//! What only Hyprland needs.

use std::{
    env,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, connect, socket_with};

use crate::NAME;

const REPLY_TIMEOUT: Duration = Duration::from_secs(1);
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(20);

const NO_ANSWER: &str = "Hyprland didn't answer, so typing stopped.";
const REFUSED: &str = "Can't check where the text would go, so typing stopped.";
const LOCKED: &str = "The screen is locked, so typing stopped.";
const NO_WINDOW: &str = "No window is active, so nothing was typed.";
const PANEL: &str = "A launcher or panel is open, so typing stopped.";
const SWITCHED: &str = "You switched windows, so typing stopped.";
const HELD: &str = "A key was held down too long, so nothing was typed.";
const PRESSED: &str = "You pressed a key, so typing stopped.";

/// The window that was active when dictation stopped.
///
/// Typed keys go to whatever has the keyboard, and Hyprland doesn't say what
/// that is. So typing is only allowed when nothing but this window can have it.
pub struct Target {
    socket: PathBuf,
    window: String,
    typing: bool,
}

/// The active window, or `None` outside Hyprland.
pub fn target() -> Result<Option<Target>, &'static str> {
    let Some(session) = env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else {
        return Ok(None);
    };
    let runtime = env::var_os("XDG_RUNTIME_DIR").ok_or(NO_ANSWER)?;
    let socket = Path::new(&runtime)
        .join("hypr")
        .join(session)
        .join(".socket.sock");
    let window = turn_off_shortcuts(&socket)?;
    Ok(Some(Target {
        socket,
        window,
        typing: false,
    }))
}

impl Target {
    /// Returns when the next key is safe to type. Fails if the text could now
    /// go anywhere but the target.
    ///
    /// Hyprland adds the keys a user holds to the ones the app types, so it
    /// waits for their release before the first key. A key pressed later stops
    /// the typing. Ctrl can land on a typed "a" and select everything, and then
    /// one more letter would replace it all.
    ///
    /// Hyprland doesn't report keys on a keyboard whose shortcuts are turned
    /// off (`keybinds = false`), so those still change the text.
    pub fn wait_until_ready(&mut self) -> Result<(), &'static str> {
        let script = format!(
            r#"for _, layer in ipairs(hl.get_layers()) do
  if layer.mapped and layer.keyboard_interactivity ~= 0 then return "panel" end
end
local window = hl.get_active_window()
if not window or window.address ~= "{}" then return "switched" end
for key = 9, 255 do if hl.is_key_down(key) then return "held" end end
return "ready""#,
            self.window
        );
        let deadline = Instant::now() + RELEASE_TIMEOUT;
        loop {
            match ask(&self.socket, &script)?.as_str() {
                "ready" => {
                    self.typing = true;
                    return Ok(());
                }
                "held" if self.typing => return Err(PRESSED),
                "held" if Instant::now() < deadline => thread::sleep(POLL),
                "held" => return Err(HELD),
                "panel" => return Err(PANEL),
                "switched" => return Err(SWITCHED),
                reply => return Err(refused(reply)),
            }
        }
    }
}

/// Stops typed letters from firing desktop shortcuts if the user presses Super
/// just as one is sent. Returns the active window. The rule lasts until
/// Hyprland reloads its config, so it is set for each dictation.
///
/// With `misc.name_vk_after_proc` off, all virtual keyboards share one name.
/// A rule could then hit someone else's keyboard, so none is set.
fn turn_off_shortcuts(socket: &Path) -> Result<String, &'static str> {
    let script = format!(
        r#"if hl.get_config("misc.name_vk_after_proc") then
  hl.device({{ name = "hl-virtual-keyboard-{NAME}", keybinds = false }})
end
local window = hl.get_active_window()
return "window=" .. (window and window.address or "")"#
    );
    let reply = ask(socket, &script)?;
    match reply.strip_prefix("window=") {
        Some("") => Err(NO_WINDOW),
        Some(window) => Ok(window.to_owned()),
        None => Err(refused(&reply)),
    }
}

fn refused(reply: &str) -> &'static str {
    eprintln!("{NAME}: Hyprland refused: {reply}");
    REFUSED
}

/// Runs a Lua script in Hyprland and returns the text it returns. Fails if the
/// screen is locked, which Lua can't tell.
///
/// Both go in one batch, so nothing can change between them. Hyprland splits a
/// batch at semicolons, so the script can't have any. It only sends errors
/// back from Lua, so the script's answer travels as one.
fn ask(socket: &Path, script: &str) -> Result<String, &'static str> {
    let request = format!("[[BATCH]]/locked;/eval error((function()\n{script}\nend)(), 0)");
    let reply = send(socket, &request).map_err(|error| {
        eprintln!("{NAME}: can't ask Hyprland: {error}");
        NO_ANSWER
    })?;
    match reply.trim().split_once('\n') {
        Some(("true", _)) => Err(LOCKED),
        Some(("false", answer)) => {
            let answer = answer.trim();
            Ok(answer.strip_prefix("error: ").unwrap_or(answer).to_owned())
        }
        _ => Err(refused(&reply)),
    }
}

/// Sends one request and reads the reply, in `REPLY_TIMEOUT` at most.
fn send(socket: &Path, request: &str) -> io::Result<String> {
    let deadline = Instant::now() + REPLY_TIMEOUT;
    let mut stream = UnixStream::from(socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?);
    // Set before connecting, because connecting to a stuck Hyprland waits too.
    stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
    connect(&stream, &SocketAddrUnix::new(socket)?)?;
    stream.write_all(request.as_bytes())?;

    let mut reply = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => reply.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    String::from_utf8(reply).map_err(|_| io::ErrorKind::InvalidData.into())
}
