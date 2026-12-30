//! The window that dictated text goes to.

use std::{
    error::Error,
    fmt::Write,
    thread::sleep,
    time::{Duration, Instant},
};

use typing::{Chunk, Keyboard, Stroke};

use crate::{
    backlog::{Backlog, Connections},
    hyprland::{Session, refused},
    marks::mark,
};

/// Keys sent in one go. Hyprland does nothing else meanwhile, so more would
/// make the desktop stutter.
const BATCH: usize = 10;
/// XWayland hears of a new active window apart from the keys, so keys sent just
/// before a switch can end up in the new window. This is how many.
const XWAYLAND_BATCH: usize = 1;
const GAP: Duration = Duration::from_millis(2);
/// The gap when nobody can tell whether the window keeps up.
const SLOW_GAP: Duration = Duration::from_millis(100);
/// Unread bytes that make typing wait. One key adds about 200, and Hyprland
/// closes the app at about 1 MB.
const BUSY: u32 = 16 * 1024;
/// Time for apps to load a new keymap before the first key.
const SETTLE: Duration = Duration::from_millis(50);
/// How long typing waits before the pill says why.
const PATIENCE: Duration = Duration::from_millis(700);
const SHORTEST_POLL: Duration = Duration::from_millis(5);
const LONGEST_POLL: Duration = Duration::from_millis(100);

const LOCKED: &str = "The screen is locked, so typing stopped.";
const NO_WINDOW: &str = "No window is active, so nothing was typed.";
const CLOSED: &str = "The window was closed, so typing stopped.";
const PRESSED: &str = "You pressed a key, so typing stopped.";

const WAIT_LOCKED: &str = "Typing waits until you unlock the screen.";
const WAIT_LAUNCHER: &str = "Close the launcher to finish typing.";
const WAIT_AWAY: &str = "Go back to your window to finish typing.";
/// The one wait that a press of the shortcut can cause by itself.
pub const WAIT_KEYS: &str = "Let go of all keys to finish typing.";
const WAIT_BUSY: &str = "A window is busy, so typing is waiting.";

/// Lua that names the keymap a keyboard has. Virtual keyboards don't say, so
/// theirs is only known to be the same if the keyboard is.
const KEYBOARDS: &str = r#"local function is_virtual(keyboard)
  return keyboard.name:find("hl-virtual-keyboard", 1, true) == 1
end
local function keymap(keyboard)
  local parts = { is_virtual(keyboard) and keyboard.address or "real" }
  for _, part in ipairs({ "rules", "model", "layout", "variant", "options" }) do
    parts[#parts + 1] = tostring(keyboard[part])
  end
  return table.concat(parts, "|")
end
local main
local virtual = {}
for _, device in ipairs(hl.get_devices()) do
  if device.type == "keyboard" then
    if device.main then main = device end
    if is_virtual(device) then virtual[#virtual + 1] = device.address end
  end
end
"#;

/// The window that was active when dictation stopped.
pub struct Target {
    session: Session,
    address: String,
    /// Hyprland can give a new window an old one's address, but not its ID.
    id: String,
    pid: u32,
    xwayland: bool,
}

/// What Hyprland did with a batch of keys.
#[derive(Debug, PartialEq)]
enum Answer {
    Typed {
        active: bool,
    },
    Wait(&'static str),
    Stop(&'static str),
    /// Another window is active now, and it belongs to this process.
    Moved(u32),
    /// The keymap in use lacks these keys. The user is on this layout of it.
    WrongKeymap(u32),
}

impl Target {
    /// The window that is active now.
    pub fn active() -> Result<Self, &'static str> {
        let session = Session::current()?;
        let reply = session.ask(
            r#"local window = hl.get_active_window()
if not window then return "none" end
return table.concat({ window.address, window.stable_id, window.pid, tostring(window.xwayland) }, " ")"#,
        )?;
        if reply.locked {
            return Err(LOCKED);
        }
        if reply.answer == "none" {
            return Err(NO_WINDOW);
        }
        let mut words = reply.answer.split(' ');
        let mut word = || words.next().ok_or_else(|| refused(&reply.answer));
        Ok(Self {
            address: word()?.to_owned(),
            id: word()?.to_owned(),
            pid: word()?.parse().map_err(|_| refused(&reply.answer))?,
            xwayland: word()? == "true",
            session,
        })
    }

    /// Types the text into the window, whichever window the user is in now.
    /// While that isn't safe it waits, and `notice` gets the reason to show.
    /// It leaves out the rest of the text once that isn't `wanted` any more.
    pub fn type_text(
        &self,
        text: &str,
        wanted: impl Fn() -> bool,
        notice: impl FnMut(Option<&'static str>),
    ) -> Result<(), Box<dyn Error>> {
        if text.is_empty() {
            return Ok(());
        }
        let mut keys = Keys::connect(&self.session)?;
        let mut pace = Pace::new(self);
        let mut wait = Wait::new(notice);
        let most = if self.xwayland { XWAYLAND_BATCH } else { BATCH };
        // Whether the user has let go of all keys since they came to the window.
        let mut hands_off = false;
        for chunk in keys.keyboard.plan(text)? {
            keys.loaded = false;
            let mut rest = &chunk.strokes[..];
            while !rest.is_empty() {
                if !wanted() {
                    return Ok(());
                }
                if pace.busy() {
                    wait.more(WAIT_BUSY);
                    continue;
                }
                let count = if wait.locked { 0 } else { rest.len().min(most) };
                let (batch, after) = rest.split_at(count);
                let reply = self
                    .session
                    .ask(&self.script(batch, &keys, &pace, hands_off))?;
                let answer = read_answer(&reply.answer)?;
                // The keys of this reply are in the window even so.
                wait.locked = reply.locked;
                match answer {
                    Answer::Typed { active } => {
                        rest = after;
                        mark("keys");
                        hands_off = active;
                        if wait.locked {
                            wait.more(WAIT_LOCKED);
                        } else {
                            wait.over();
                            sleep(pace.gap());
                        }
                    }
                    Answer::Wait(reason) => {
                        hands_off = false;
                        wait.more(if wait.locked { WAIT_LOCKED } else { reason });
                    }
                    Answer::Stop(reason) => return Err(reason.into()),
                    Answer::Moved(pid) => pace.follow(pid),
                    Answer::WrongKeymap(layout) => keys.switch(&chunk, layout, self.xwayland)?,
                }
            }
        }
        Ok(())
    }

    /// Lua that types these keys if nothing is in the way.
    ///
    /// Hyprland hands each key to the window and then gives the keyboard back
    /// to whatever had it, so the window doesn't have to be active. XWayland
    /// windows do. When an XWayland window is active, all keys go to that one.
    ///
    /// Super and Alt don't stop the typing in the active window, because they
    /// start the shortcuts that switch windows. Another key does. The user
    /// typed it there, so it's already among the text.
    fn script(&self, strokes: &[Stroke], keys: &Keys, pace: &Pace, hands_off: bool) -> String {
        let mut codes = String::new();
        for stroke in strokes {
            let mods = if stroke.shift { "SHIFT" } else { "" };
            let _ = write!(codes, "{{{},\"{mods}\"}},", stroke.key + 8);
        }
        let ours = if keys.loaded { &keys.address } else { "" };
        let usual = if strokes.iter().any(|stroke| stroke.added) {
            ""
        } else {
            &keys.usual
        };
        format!(
            r#"{KEYBOARDS}
local window = hl.get_window("address:{address}")
if not window or not window.mapped or window.stable_id ~= "{id}" then return "closed" end
for _, layer in ipairs(hl.get_layers()) do
  if layer.mapped and layer.keyboard_interactivity == 1 then return "launcher" end
end
local active = hl.get_active_window()
local here = active ~= nil and active.address == window.address
if window.xwayland and not here then return "away" end

local super, alt, other = false, false, false
for key = 9, 255 do
  if hl.is_key_down(key) then
    if key == 133 or key == 134 then super = true
    elseif key == 64 or key == 108 then alt = true
    else other = true end
  end
end
if here and {hands_off} and other and not super then return "pressed" end
if super or alt or other then return "held" end

local pid = active and not active.xwayland and active.pid or 0
if pid ~= {pid} then return "moved " .. pid end
if not main then return "no keyboard" end
if main.address ~= "{ours}" and keymap(main) ~= "{usual}" then
  return "keymap " .. main.active_layout_index
end
for _, key in ipairs({{{codes}}}) do
  local sent = hl.dispatch(hl.dsp.send_shortcut({{ mods = key[2], key = "code:" .. key[1], window = "address:{address}" }}))
  if not sent.ok then return tostring(sent.error) end
end
return here and "typed here" or "typed""#,
            address = self.address,
            id = self.id,
            pid = pace.neighbour,
        )
    }
}

fn read_answer(answer: &str) -> Result<Answer, &'static str> {
    let number = |text: &str| text.parse().map_err(|_| refused(answer));
    Ok(match answer.split_once(' ').unwrap_or((answer, "")) {
        ("typed", place) => Answer::Typed {
            active: place == "here",
        },
        ("closed", "") => Answer::Stop(CLOSED),
        ("pressed", "") => Answer::Stop(PRESSED),
        ("launcher", "") => Answer::Wait(WAIT_LAUNCHER),
        ("away", "") => Answer::Wait(WAIT_AWAY),
        ("held", "") => Answer::Wait(WAIT_KEYS),
        ("moved", pid) => Answer::Moved(number(pid)?),
        ("keymap", layout) => Answer::WrongKeymap(number(layout)?),
        _ => return Err(refused(answer)),
    })
}

/// Makes sure that the keymap in use has the keys to type.
struct Keys<'a> {
    session: &'a Session,
    keyboard: Keyboard,
    /// The keymap that was in use at the start. It has all ordinary characters.
    usual: String,
    /// The app's own keyboard in Hyprland.
    address: String,
    /// Whether that keyboard has the current chunk's keymap.
    loaded: bool,
}

impl<'a> Keys<'a> {
    fn connect(session: &'a Session) -> Result<Self, Box<dyn Error>> {
        let before = keymap_in_use(session)?;
        let keyboard = Keyboard::connect()?;
        let unchanged = keymap_in_use(session)? == before;
        // The name is put in a script, where these characters have a meaning.
        let safe = unchanged && !before.contains(['"', '\\', ';', '\n']);
        Ok(Self {
            session,
            keyboard,
            usual: if safe { before } else { String::new() },
            address: String::new(),
            loaded: false,
        })
    }

    /// Puts the chunk's own keymap to use.
    fn switch(&mut self, chunk: &Chunk, layout: u32, xwayland: bool) -> Result<(), Box<dyn Error>> {
        let load = !self.loaded;
        if load {
            let before = virtual_keyboards(self.session)?;
            self.keyboard.load(chunk)?;
            if self.address.is_empty() {
                let after = virtual_keyboards(self.session)?;
                let new = after
                    .into_iter()
                    .find(|keyboard| !before.contains(keyboard));
                self.address = new.ok_or_else(|| refused("the app's keyboard is missing"))?;
            }
            self.loaded = true;
        }
        self.keyboard.activate(layout)?;
        if load || xwayland {
            sleep(SETTLE);
        }
        Ok(())
    }
}

fn keymap_in_use(session: &Session) -> Result<String, &'static str> {
    let script = format!("{KEYBOARDS}return main and keymap(main) or \"\"");
    Ok(session.ask(&script)?.answer)
}

fn virtual_keyboards(session: &Session) -> Result<Vec<String>, &'static str> {
    let script = format!("{KEYBOARDS}return table.concat(virtual, \" \")");
    let reply = session.ask(&script)?;
    Ok(reply.answer.split(' ').map(str::to_owned).collect())
}

/// Keeps the typing from getting ahead of the apps. That includes the app the
/// user is in, which hears of every key because the keyboard comes and goes.
struct Pace<'a> {
    target: &'a Target,
    backlog: Option<Backlog>,
    window: Option<Connections>,
    /// The process of the active window. 0 when there's none or it's XWayland,
    /// which always keeps up.
    neighbour: u32,
    neighbours: Option<Connections>,
}

impl<'a> Pace<'a> {
    fn new(target: &'a Target) -> Self {
        let mut pace = Self {
            target,
            backlog: Backlog::new().ok(),
            window: None,
            neighbour: 0,
            neighbours: None,
        };
        if !target.xwayland {
            pace.window = pace.connections(target.pid);
        }
        pace
    }

    fn connections(&self, pid: u32) -> Option<Connections> {
        let display = &self.target.session.display;
        self.backlog.as_ref()?.connections(pid, display)
    }

    fn follow(&mut self, pid: u32) {
        self.neighbour = pid;
        self.neighbours = (pid != 0).then(|| self.connections(pid)).flatten();
    }

    fn busy(&self) -> bool {
        let Some(backlog) = &self.backlog else {
            return false;
        };
        let connections = [&self.window, &self.neighbours];
        connections
            .into_iter()
            .flatten()
            .any(|connections| backlog.unread(connections) > BUSY)
    }

    fn gap(&self) -> Duration {
        let window_known = self.target.xwayland || self.window.is_some();
        let neighbour_known = self.neighbour == 0 || self.neighbours.is_some();
        if window_known && neighbour_known {
            GAP
        } else {
            SLOW_GAP
        }
    }
}

/// Waits a moment at a time, and shows the reason once it has been a while.
struct Wait<F> {
    notice: F,
    since: Option<Instant>,
    shown: Option<&'static str>,
    /// Whether the screen was locked when last asked.
    locked: bool,
}

impl<F: FnMut(Option<&'static str>)> Wait<F> {
    fn new(notice: F) -> Self {
        Self {
            notice,
            since: None,
            shown: None,
            locked: false,
        }
    }

    fn more(&mut self, reason: &'static str) {
        let waited = self.since.get_or_insert_with(Instant::now).elapsed();
        if waited > PATIENCE && self.shown != Some(reason) {
            self.shown = Some(reason);
            (self.notice)(self.shown);
        }
        sleep((waited / 20).clamp(SHORTEST_POLL, LONGEST_POLL));
    }

    fn over(&mut self) {
        self.since = None;
        if self.shown.take().is_some() {
            (self.notice)(None);
        }
    }
}
