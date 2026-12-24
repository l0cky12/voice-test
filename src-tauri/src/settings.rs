//! The choices that survive a restart: devices, speech models and cleanup.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};

use crate::{NAME, changes::Changes};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    /// `None` follows the system's default microphone.
    pub microphone: Option<ChosenDevice>,
    /// `None` follows the system's default output.
    pub output: Option<ChosenDevice>,
    pub model: Option<PathBuf>,
    pub models: Vec<ModelFile>,
    pub cleanup: Cleanup,
}

/// What to take out of the text before it's typed.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Cleanup {
    /// "Um", "uh" and the like.
    pub sounds: bool,
    /// The sentence before "scratch that".
    pub scratch: bool,
    /// A model that finds filler such as "you know".
    pub model: Option<PathBuf>,
}

impl Default for Cleanup {
    fn default() -> Self {
        Self {
            sounds: true,
            scratch: false,
            model: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ChosenDevice {
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ModelFile {
    pub path: PathBuf,
    pub live: bool,
}

pub struct Store {
    file: PathBuf,
    settings: Mutex<Settings>,
    changes: Changes,
}

impl Store {
    pub fn open(file: PathBuf, changes: Changes, first: impl FnOnce() -> Settings) -> Self {
        let settings = match fs::read(&file) {
            Ok(json) => serde_json::from_slice(&json).unwrap_or_else(|error| {
                eprintln!("{NAME}: {} is damaged: {error}", file.display());
                first()
            }),
            Err(_) => first(),
        };
        Self {
            file,
            settings: Mutex::new(settings),
            changes,
        }
    }

    pub fn get(&self) -> Settings {
        self.lock().clone()
    }

    /// Changes the settings and saves them. The change still applies until the
    /// app closes when saving fails.
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.lock();
        change(&mut settings);
        let saved = save(&self.file, &settings);
        drop(settings);
        self.changes.notify();
        saved.map_err(|error| format!("Can't save the settings: {error}"))
    }

    fn lock(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Replaces the file in one step, so a crash never leaves half of it.
fn save(file: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("json.new");
    fs::write(&new, serde_json::to_vec_pretty(settings)?)?;
    fs::rename(new, file)
}

pub fn file() -> Result<PathBuf, String> {
    let folder = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| Some(env::home_dir()?.join(".config")))
        .ok_or("no home folder to keep settings in")?;
    Ok(folder.join(NAME).join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(file: &Path) -> Store {
        Store::open(file.into(), Changes::default(), Settings::default)
    }

    #[test]
    fn choices_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new/settings.json");
        let microphone = ChosenDevice {
            name: "alsa_input.usb".into(),
            label: "Desk mic".into(),
        };
        open(&file)
            .update(|settings| settings.microphone = Some(microphone.clone()))
            .unwrap();
        assert_eq!(open(&file).get().microphone, Some(microphone));
    }

    #[test]
    fn settings_from_before_cleanup_get_its_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(&file, r#"{"models": []}"#).unwrap();
        let cleanup = open(&file).get().cleanup;
        assert!(cleanup.sounds && !cleanup.scratch && cleanup.model.is_none());
    }

    #[test]
    fn a_damaged_file_gives_the_first_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(&file, "{\"microphone\":").unwrap();
        assert_eq!(open(&file).get(), Settings::default());
    }
}
