mod audio;
mod changes;
mod control;
mod dictation;
mod hyprland;
mod layer_shell;
mod pill;
mod settings;
mod speech;

use std::{env, error::Error, fs::File, path::PathBuf, process::ExitCode, thread};

use control::{Instance, Request};
use dictation::Dictation;
use pill::Pill;

const NAME: &str = env!("CARGO_PKG_NAME");
const TEST_TEXT: &str = "Can we move the call to Thursday at 3:15? I'll bring the budget numbers.";

fn main() -> ExitCode {
    let result = match env::args().nth(1) {
        Some(command) => send(&command),
        None => run(),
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
    println!("{}", control::send(&runtime_dir()?, command)?);
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let texts = test_texts()?;
    let instance = Instance::claim(&runtime_dir()?)?;
    let app = tauri::Builder::default().build(tauri::generate_context!())?;
    let (pill, loaded) = Pill::create(&app)?;
    let handle = app.handle().clone();
    thread::spawn(move || {
        if loaded.recv().is_ok() {
            let dictation = Dictation::new(pill, texts);
            instance.serve(|request| match request {
                Request::Toggle => dictation.toggle().to_string(),
                Request::Status => dictation.status(),
            });
        }
        handle.exit(0);
    });
    app.run(|_, _| {});
    Ok(())
}

fn runtime_dir() -> Result<PathBuf, String> {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "XDG_RUNTIME_DIR isn't set".into())
}

/// Text to type in place of speech. A JSON list in the file that
/// `<NAME>_TEXTS` names replaces the fixed sentence.
fn test_texts() -> Result<Vec<String>, String> {
    let variable = format!("{}_TEXTS", NAME.to_uppercase().replace('-', "_"));
    let Some(path) = env::var_os(&variable) else {
        return Ok(vec![TEST_TEXT.into()]);
    };
    let file = File::open(path).map_err(|error| format!("{variable}: {error}"))?;
    match serde_json::from_reader(file) {
        Ok(texts) if !Vec::is_empty(&texts) => Ok(texts),
        _ => Err(format!("{variable}: not a JSON list of texts")),
    }
}
