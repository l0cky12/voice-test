//! Prints when each stage of a dictation happens, for `tests/speed/run.py`.
//! Only with `VOICE_TEST_MARKS` set, and never what was said.

use std::{
    env,
    sync::LazyLock,
    time::{SystemTime, UNIX_EPOCH},
};

static ON: LazyLock<bool> = LazyLock::new(|| env::var_os("VOICE_TEST_MARKS").is_some());

pub fn mark(stage: &str) {
    if *ON {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        eprintln!("mark {} {stage}", now.unwrap_or_default().as_nanos());
    }
}

/// The page calls this once it has drawn a change.
#[tauri::command]
pub fn drawn() {
    mark("drawn");
}
