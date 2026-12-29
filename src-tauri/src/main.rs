mod audio;
mod backlog;
mod changes;
mod cleanup;
mod control;
mod dictation;
mod hyprland;
mod layer_shell;
mod marks;
mod pill;
mod settings;
mod settings_window;
mod speech;
mod tagger;
mod target;

use std::{
    env,
    error::Error,
    fs::File,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
};

use tauri::{Manager, path::BaseDirectory};

use audio::Audio;
use changes::Changes;
use control::{Instance, Request};
use dictation::{Dictation, Source};
use pill::Pill;
use settings::{Settings, Store};
use settings_window::Parts;
use speech::Speech;
use tagger::Tagger;

const NAME: &str = env!("CARGO_PKG_NAME");
const SILENCE_MODEL: &str = "models/silero-vad.gguf";
const CLEANUP_MODELS: &str = "models/cleanup";
/// Another app's model, used in place until the user picks one.
const FOUND_MODEL: &str = ".t3/userdata/speech/models/parakeet-unified-en-0.6b-Q8_0.gguf";

fn main() -> ExitCode {
    let result = match env::args().nth(1) {
        Some(command) if command == tagger::COMMAND => tagger::serve(),
        Some(command) => send(&command),
        None => run(false),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{NAME}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn send(command: &str) -> Result<(), Box<dyn Error>> {
    let runtime_dir = runtime_dir()?;
    if command == "settings" && !control::is_running(&runtime_dir) {
        return run(true);
    }
    println!("{}", control::send(&runtime_dir, command)?);
    Ok(())
}

fn run(with_settings: bool) -> Result<(), Box<dyn Error>> {
    let texts = test_texts()?;
    let instance = Instance::claim(&runtime_dir()?)?;
    let app = tauri::Builder::default()
        .invoke_handler(settings_window::commands())
        .build(tauri::generate_context!())?;
    let (pill, loaded) = Pill::create(&app)?;

    let changes = Changes::default();
    let detector = app.path().resolve(SILENCE_MODEL, BaseDirectory::Resource)?;
    let cleanup_models = app
        .path()
        .resolve(CLEANUP_MODELS, BaseDirectory::Resource)?;
    let settings = Store::open(settings::file()?, changes.clone(), first_settings);
    let parts = Parts::new(
        Arc::new(Audio::start(changes.clone())),
        Arc::new(Speech::new(&detector, changes.clone())?),
        Arc::new(settings),
        Arc::new(Tagger::new(cleanup_models)),
        changes,
    );
    parts.load_saved_model();
    let source = match texts {
        Some(texts) => Source::Texts(Mutex::new(texts.into_iter().cycle())),
        None => parts.source(),
    };
    app.manage(parts);
    let dictation = Dictation::new(pill, source);
    app.manage(dictation.clone());

    let handle = app.handle().clone();
    thread::spawn(move || {
        if loaded.recv().is_ok() {
            if with_settings {
                settings_window::open(&handle, None);
            }
            instance.serve(|request| match request {
                Request::Toggle => {
                    marks::mark("toggle");
                    dictation.toggle().to_string()
                }
                Request::Status => dictation.status(),
                Request::Settings => settings_window::open(&handle, None).into(),
            });
        }
        handle.exit(0);
    });
    app.run(|_, _| {});
    Ok(())
}

fn first_settings() -> Settings {
    let model = env::home_dir()
        .map(|home| home.join(FOUND_MODEL))
        .filter(|model| model.is_file());
    Settings {
        model,
        ..Settings::default()
    }
}

fn runtime_dir() -> Result<PathBuf, String> {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "XDG_RUNTIME_DIR isn't set".into())
}

/// Text for the typing tests to type in place of speech: a JSON list in the file
/// that `<NAME>_TEXTS` names.
fn test_texts() -> Result<Option<Vec<String>>, String> {
    let variable = format!("{}_TEXTS", NAME.to_uppercase().replace('-', "_"));
    let Some(path) = env::var_os(&variable) else {
        return Ok(None);
    };
    let file = File::open(path).map_err(|error| format!("{variable}: {error}"))?;
    match serde_json::from_reader(file) {
        Ok(texts) if !Vec::is_empty(&texts) => Ok(Some(texts)),
        _ => Err(format!("{variable}: not a JSON list of texts")),
    }
}
