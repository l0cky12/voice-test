//! What only Hyprland needs.

use std::{
    env,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use crate::NAME;

const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(20);
const HELD: &str = "a key is held";

/// Makes it safe to type, or says why it isn't.
///
/// Hyprland adds the keys the user holds to the ones the app types. Shift
/// makes capitals, and Ctrl or Alt makes the text vanish. So this waits until
/// every key is up. The device rule covers a Super key pressed after that,
/// which would turn letters into desktop shortcuts. The rule lasts until
/// Hyprland reloads its config, so it is set each time.
pub fn prepare_to_type() -> Result<(), &'static str> {
    if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(());
    }
    let script = format!(
        r#"hl.device({{ name = "hl-virtual-keyboard-{NAME}", keybinds = false }})
for key = 9, 255 do if hl.is_key_down(key) then error("{HELD}") end end"#
    );
    let deadline = Instant::now() + RELEASE_TIMEOUT;
    loop {
        let reply = Command::new("hyprctl").args(["eval", &script]).output();
        let reply = reply.map_err(|_| "Can't run hyprctl, so nothing was typed.")?;
        let reply = String::from_utf8_lossy(&reply.stdout);
        if reply.trim() == "ok" {
            return Ok(());
        }
        if !reply.contains(HELD) {
            eprintln!("{NAME}: Hyprland refused: {}", reply.trim());
            return Err("Can't check for held keys, so nothing was typed.");
        }
        if Instant::now() > deadline {
            return Err("A key was still held down, so nothing was typed.");
        }
        thread::sleep(POLL);
    }
}
