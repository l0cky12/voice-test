//! The settings window: devices, speech models and cleanup. The page in `ui/settings.js`
//! draws what `View` holds and calls the commands here.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use gtk::prelude::*;
use serde::Serialize;
use tauri::{
    AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
    ipc::{Channel, Invoke},
};

use crate::{
    NAME,
    audio::{Audio, Device, Recording},
    changes::Changes,
    dictation::{Dictation, Source},
    hyprland, pill,
    settings::{ChosenDevice, Cleanup, ModelFile, Store},
    speech::{DEAD_LEVEL, DEAD_TIME, Sound, Speech},
    tagger::{self, Tagger},
};

const LABEL: &str = "settings";
const SIZE: (f64, f64) = (760.0, 540.0);
const SMALLEST_SIZE: (f64, f64) = (400.0, 400.0);
const METER_TIME: Duration = Duration::from_millis(50);
const METER_FLOOR_DB: f32 = -60.0;
const TEST_TIME: Duration = Duration::from_secs(3);
const ALREADY_LOADING: &str = "Another model is still loading. Try again when it's done.";

#[derive(Clone)]
pub struct Parts {
    audio: Arc<Audio>,
    speech: Arc<Speech>,
    settings: Arc<Store>,
    changes: Changes,
    newest_watch: Arc<AtomicU32>,
    test_recording: Arc<Mutex<Vec<f32>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    microphone: Picker,
    output: Picker,
    models: Vec<ModelRow>,
    loading: Option<LoadingModel>,
    problem: Option<ModelProblem>,
    cleanup: Cleanup,
}

#[derive(Serialize)]
struct Picker {
    devices: Vec<Device>,
    chosen: Option<ChosenDevice>,
    default: Option<String>,
    trouble: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelRow {
    path: PathBuf,
    name: String,
    bytes: Option<u64>,
    live: bool,
    in_use: bool,
}

#[derive(Serialize)]
struct LoadingModel {
    name: String,
    path: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelProblem {
    name: String,
    reason: String,
    still_using: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
enum Update {
    View(serde_json::Value),
    /// How loud the microphone is, from 0 to 1.
    Level {
        level: f32,
        silent: bool,
    },
}

pub fn commands() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        watch,
        choose_microphone,
        choose_output,
        record_test,
        play_test,
        add_model,
        use_model,
        remove_model,
        hide_problem,
        remove_sounds,
        allow_scratch,
        add_cleanup_model,
        remove_cleanup_model,
        pill::set_button,
        open_models,
    ]
}

/// Opens the window, or brings it to the front, on the given page of
/// `ui/settings.html`.
pub fn open(app: &AppHandle, page: Option<&str>) -> &'static str {
    let opened = match app.get_webview_window(LABEL) {
        Some(window) => bring_forward(&window, page),
        None => create(app, page.unwrap_or("audio")),
    };
    match opened {
        Ok(()) => "opening settings",
        Err(error) => {
            eprintln!("{NAME}: settings window: {error}");
            "can't open settings"
        }
    }
}

fn title() -> String {
    format!("{NAME} settings")
}

fn bring_forward(window: &WebviewWindow, page: Option<&str>) -> tauri::Result<()> {
    if let Some(page) = page {
        window.eval(format!("open('{page}')"))?;
    }
    window.set_focus()?;
    hyprland::bring_forward(&title());
    Ok(())
}

fn create(app: &AppHandle, page: &str) -> tauri::Result<()> {
    let address = format!("settings.html?{page}");
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(address.into()))
        .title(title())
        .inner_size(SIZE.0, SIZE.1)
        .min_inner_size(SMALLEST_SIZE.0, SMALLEST_SIZE.1)
        // Tauri serves the app's pages once per folder. The incognito pill uses up the default one.
        .data_directory(app.path().app_local_data_dir()?.join(LABEL))
        .build()
        .map(drop)
}

impl Parts {
    pub fn new(
        audio: Arc<Audio>,
        speech: Arc<Speech>,
        settings: Arc<Store>,
        changes: Changes,
    ) -> Self {
        Self {
            audio,
            speech,
            settings,
            changes,
            newest_watch: Arc::default(),
            test_recording: Arc::default(),
        }
    }

    pub fn source(&self) -> Source {
        Source::Speech {
            audio: self.audio.clone(),
            speech: self.speech.clone(),
            settings: self.settings.clone(),
            tagger: Arc::new(Tagger::default()),
        }
    }

    pub fn load_saved_model(&self) {
        let Some(path) = self.settings.get().model else {
            return;
        };
        self.speech.start_loading(&path);
        let this = self.clone();
        thread::spawn(move || this.finish_loading(&path));
    }

    fn load(&self, path: &Path) -> Result<(), String> {
        if !self.speech.start_loading(path) {
            return Err(ALREADY_LOADING.into());
        }
        self.finish_loading(path)
    }

    fn finish_loading(&self, path: &Path) -> Result<(), String> {
        let Some(loaded) = self.speech.load(path) else {
            return Ok(());
        };
        let file = ModelFile {
            path: loaded.path,
            live: loaded.live,
        };
        let settings = self.settings.get();
        if settings.model.as_ref() == Some(&file.path) && settings.models.contains(&file) {
            return Ok(());
        }
        self.settings.update(|settings| {
            settings.model = Some(file.path.clone());
            match settings.models.iter_mut().find(|m| m.path == file.path) {
                Some(known) => *known = file,
                None => settings.models.push(file),
            }
        })
    }

    fn view(&self) -> View {
        let settings = self.settings.get();
        let devices = self.audio.devices();
        let output_trouble = devices.output(settings.output.as_ref()).err();
        let models = self.speech.models();
        let in_use = models.in_use.map(|loaded| loaded.path);
        let rows = settings.models.into_iter().map(|model| ModelRow {
            name: name(&model.path),
            bytes: model.path.metadata().ok().map(|file| file.len()),
            in_use: in_use.as_ref() == Some(&model.path),
            path: model.path,
            live: model.live,
        });
        View {
            microphone: Picker {
                default: label(&devices.microphones, devices.default_microphone.as_ref()),
                trouble: devices.microphone(settings.microphone.as_ref()).err(),
                chosen: settings.microphone,
                devices: devices.microphones,
            },
            output: Picker {
                default: label(&devices.outputs, devices.default_output.as_ref()),
                trouble: output_trouble,
                chosen: settings.output,
                devices: devices.outputs,
            },
            models: rows.collect(),
            loading: models.loading.map(|path| LoadingModel {
                name: name(&path),
                path,
            }),
            problem: models.problem.map(|problem| ModelProblem {
                name: name(&problem.path),
                reason: problem.reason,
                still_using: in_use.as_deref().map(name),
            }),
            cleanup: settings.cleanup,
        }
    }

    fn microphone(&self) -> Result<String, String> {
        let devices = self.audio.devices();
        let chosen = self.settings.get().microphone;
        Ok(devices.microphone(chosen.as_ref())?.name.clone())
    }

    fn keep_updating(&self, window: &WebviewWindow, page: &Channel<Update>, meter: bool) {
        let mine = self.newest_watch.fetch_add(1, Ordering::Relaxed) + 1;
        let is_newest = || self.newest_watch.load(Ordering::Relaxed) == mine;
        let is_open = || window.app_handle().get_webview_window(LABEL).is_some();
        let (mut seen, mut shown) = (u64::MAX, serde_json::Value::Null);
        let mut level: Option<Meter> = None;
        while is_newest() && is_open() {
            let now = self.changes.wait(seen, METER_TIME);
            if now != seen {
                seen = now;
                let view = serde_json::json!(self.view());
                if view != shown && page.send(Update::View(view.clone())).is_err() {
                    return;
                }
                shown = view;
                let device = self.microphone().ok().filter(|_| meter);
                if level.as_ref().map(|meter| &meter.device) != device.as_ref() {
                    level = device.map(|device| Meter::open(&self.audio, device));
                    let _ = page.send(Update::Level {
                        level: 0.0,
                        silent: false,
                    });
                }
            }
            if let Some(update) = level.as_mut().and_then(Meter::read) {
                let _ = page.send(update);
            }
        }
    }
}

struct Meter {
    device: String,
    _recording: Recording,
    sounds: Receiver<Sound>,
    alive: Instant,
    read: Instant,
}

impl Meter {
    fn open(audio: &Audio, device: String) -> Self {
        let (recording, sounds) = audio.record(&device);
        Self {
            device,
            _recording: recording,
            sounds,
            alive: Instant::now(),
            read: Instant::now(),
        }
    }

    fn read(&mut self) -> Option<Update> {
        if self.read.elapsed() < METER_TIME {
            return None;
        }
        self.read = Instant::now();
        let samples: Vec<f32> = self.sounds.try_iter().flat_map(samples).collect();
        if loudest(&samples) > DEAD_LEVEL {
            self.alive = Instant::now();
        }
        Some(Update::Level {
            level: level(&samples),
            silent: self.alive.elapsed() > DEAD_TIME,
        })
    }
}

fn samples(sound: Sound) -> Vec<f32> {
    match sound {
        Sound::Samples(samples) => samples,
        Sound::Lost(_) => Vec::new(),
    }
}

fn loudest(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |most, sample| most.max(sample.abs()))
}

fn level(samples: &[f32]) -> f32 {
    let power = samples.iter().map(|sample| sample * sample).sum::<f32>();
    let db = 10.0 * (power / samples.len().max(1) as f32).log10();
    (1.0 - db / METER_FLOOR_DB).clamp(0.0, 1.0)
}

fn name(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

fn label(devices: &[Device], name: Option<&String>) -> Option<String> {
    let device = devices.iter().find(|device| Some(&device.name) == name);
    device.map(|device| device.label.clone())
}

#[tauri::command]
fn watch(window: WebviewWindow, parts: State<Parts>, page: Channel<Update>, meter: bool) {
    let parts = parts.inner().clone();
    thread::spawn(move || parts.keep_updating(&window, &page, meter));
}

#[tauri::command]
fn choose_microphone(parts: State<Parts>, device: Option<ChosenDevice>) -> Result<(), String> {
    parts
        .settings
        .update(|settings| settings.microphone = device)
}

#[tauri::command]
fn choose_output(parts: State<Parts>, device: Option<ChosenDevice>) -> Result<(), String> {
    parts.settings.update(|settings| settings.output = device)
}

#[tauri::command(async)]
fn record_test(parts: State<Parts>) -> Result<(), String> {
    let (recording, sounds) = parts.audio.record(&parts.microphone()?);
    let end = Instant::now() + TEST_TIME;
    let mut heard = Vec::new();
    loop {
        match sounds.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Sound::Samples(samples)) => heard.extend(samples),
            Ok(Sound::Lost(reason)) => return Err(reason),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(recording);
    if loudest(&heard) <= DEAD_LEVEL {
        return Err("No sound came from the microphone. It may be muted.".into());
    }
    *parts
        .test_recording
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = heard;
    Ok(())
}

#[tauri::command(async)]
fn play_test(parts: State<Parts>) -> Result<(), String> {
    let heard = std::mem::take(
        &mut *parts
            .test_recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    );
    let chosen = parts.settings.get().output;
    let devices = parts.audio.devices();
    parts
        .audio
        .play(&devices.output(chosen.as_ref())?.name, heard)
}

/// `None` when the user cancels.
fn pick_file(
    window: &WebviewWindow,
    title: &'static str,
    kind: &'static str,
    pattern: &'static str,
) -> Result<Option<PathBuf>, String> {
    let (picked, answer) = mpsc::channel();
    let parent = window.clone();
    let asked = window.run_on_main_thread(move || {
        let dialog = gtk::FileChooserNative::new(
            Some(title),
            parent.gtk_window().ok().as_ref(),
            gtk::FileChooserAction::Open,
            Some("Add"),
            Some("Cancel"),
        );
        let models = gtk::FileFilter::new();
        models.set_name(Some(kind));
        models.add_pattern(pattern);
        dialog.add_filter(models);
        let everything = gtk::FileFilter::new();
        everything.set_name(Some("All files"));
        everything.add_pattern("*");
        dialog.add_filter(everything);
        dialog.set_modal(true);
        // The dialog's own `run` would freeze the pill and this window while it's open.
        gtk::glib::MainContext::default().spawn_local(async move {
            let answer = dialog.run_future().await;
            let accepted = answer == gtk::ResponseType::Accept;
            let _ = picked.send(dialog.filename().filter(|_| accepted));
        });
    });
    asked.map_err(|error| format!("Can't open the file picker: {error}"))?;
    Ok(answer.recv().unwrap_or_default())
}

#[tauri::command(async)]
fn add_model(window: WebviewWindow, parts: State<Parts>) -> Result<(), String> {
    match pick_file(&window, "Add a model file", "GGUF models", "*.gguf")? {
        Some(path) => parts.load(&path),
        None => Ok(()),
    }
}

#[tauri::command(async)]
fn use_model(parts: State<Parts>, path: PathBuf) -> Result<(), String> {
    parts.load(&path)
}

#[tauri::command]
fn remove_model(parts: State<Parts>, path: PathBuf) -> Result<(), String> {
    parts.settings.update(|settings| {
        settings.models.retain(|model| model.path != path);
        if settings.model.as_ref() == Some(&path) {
            settings.model = None;
        }
    })
}

/// The pill's button.
#[tauri::command(async)]
fn open_models(app: AppHandle, dictation: State<Dictation>) {
    dictation.dismiss();
    open(&app, Some("models"));
}

#[tauri::command]
fn hide_problem(parts: State<Parts>) {
    parts.speech.forget_problem();
}

#[tauri::command]
fn remove_sounds(parts: State<Parts>, on: bool) -> Result<(), String> {
    parts
        .settings
        .update(|settings| settings.cleanup.sounds = on)
}

#[tauri::command]
fn allow_scratch(parts: State<Parts>, on: bool) -> Result<(), String> {
    parts
        .settings
        .update(|settings| settings.cleanup.scratch = on)
}

#[tauri::command(async)]
fn add_cleanup_model(window: WebviewWindow, parts: State<Parts>) -> Result<(), String> {
    let picked = pick_file(&window, "Choose a cleanup model", "ONNX models", "*.onnx")?;
    let Some(path) = picked else {
        return Ok(());
    };
    tagger::check(&path)?;
    parts
        .settings
        .update(|settings| settings.cleanup.model = Some(path))
}

#[tauri::command]
fn remove_cleanup_model(parts: State<Parts>) -> Result<(), String> {
    parts
        .settings
        .update(|settings| settings.cleanup.model = None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_is_empty_for_silence_and_full_at_the_loudest() {
        assert_eq!(level(&[]), 0.0);
        assert_eq!(level(&[0.0; 800]), 0.0);
        assert_eq!(level(&[1.0; 800]), 1.0);
        let speech = level(&[0.05; crate::speech::RATE as usize / 20]);
        assert!((0.4..0.7).contains(&speech), "{speech}");
    }
}
