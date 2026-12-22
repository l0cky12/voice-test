//! What only Hyprland needs.

use std::{env, process::Command};

use crate::NAME;

/// Without this, a Super key the user still holds turns typed letters into
/// desktop shortcuts. The rule lasts until Hyprland reloads its config, so it
/// is set before each run. Typing goes ahead even if it fails.
pub fn ignore_shortcuts_while_typing() {
    if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let rule = format!(r#"hl.device({{ name = "hl-virtual-keyboard-{NAME}", keybinds = false }})"#);
    match Command::new("hyprctl").args(["eval", &rule]).output() {
        Ok(output) if output.stdout.trim_ascii() == b"ok" => {}
        Ok(output) => eprintln!(
            "{NAME}: Hyprland refused the typing rule: {}",
            String::from_utf8_lossy(&output.stdout).trim()
        ),
        Err(error) => eprintln!("{NAME}: can't run hyprctl: {error}"),
    }
}
