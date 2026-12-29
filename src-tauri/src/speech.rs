//! Turns sound into words. Sound and words stay in memory.

use std::{
    fs::File,
    io::Read,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use transcribe_cpp::{
    Backend, Error, ExtSlot, Model, ModelOptions, ParakeetBufferedStreamOptions, Role, RunOptions,
    Session, Stream, StreamExtension, StreamOptions, VadSession, VadSessionOptions,
    sys::TRANSCRIBE_EXT_KIND_PARAKEET_BUFFERED_STREAM,
};

use crate::{
    NAME,
    changes::Changes,
    cleanup::{Heard, Pause},
    marks::mark,
};

/// Samples per second that the models take.
pub const RATE: u32 = 16_000;

/// Parakeet's live text comes from windows of this much sound. Of the 11 sizes
/// measured, this had the shortest delay among those with the fewest wrong words.
const PARAKEET_WINDOW: ParakeetBufferedStreamOptions = ParakeetBufferedStreamOptions {
    left_ms: Some(5600),
    chunk_ms: Some(320),
    right_ms: Some(320),
};

const SPEECH_STARTS: f32 = 0.5;
const SPEECH_GOES_ON: f32 = 0.35;
/// 32 ms frames. A shorter stretch is a click or a knock.
const SHORTEST_SPEECH: u32 = 6;
const FRAME: Duration = Duration::from_millis(32);
/// A silence belongs after the words that had settled this long after its end.
/// That was the right place for 96% of the pauses of 400 ms or more.
const SETTLE_TIME: Duration = Duration::from_millis(250);
/// The model takes sound in these steps, so that a computer that falls behind
/// still puts the pauses in the same places.
const STEP: usize = RATE as usize / 10;

/// People finish talking before they press the key. So while they're quiet, the
/// app gets the text ready that it would type if they stopped now. Once that has
/// stayed the same for `SURE_AFTER`, it keeps it until they speak again.
///
/// Replayed on 294 stops in the pauses of 41 recordings of unscripted speech,
/// this had a text ready for 185 of them, all with the same words as a real stop.
/// Keeping the first text instead changed the words in 5% of its uses.
const QUIET_FRAMES: u32 = 2;
const SURE_AFTER: usize = RATE as usize / 5;
const READY_EVERY: usize = STEP;
/// Until it's sure, a text is only good for this much more sound.
const READY_LASTS: usize = RATE as usize * 3 / 20;
/// The model leaves this much silence for later once a text is sure.
const LONGEST_REST: usize = RATE as usize;

/// A live microphone always gives a little noise, so this is a muted one.
pub const DEAD_LEVEL: f32 = 1e-5;
pub const DEAD_TIME: Duration = Duration::from_secs(2);
const FIRST_SOUND_TIME: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(100);

const LOADING: &str = "Loading the speech model. Keep talking.";
const NO_SOUND: &str = "No sound from the microphone. Is it muted?";
const LOST: &str = "Microphone unplugged. Stop to type what was heard.";
const NOTHING_HEARD: &str = "No speech heard";
// The pill shows a button that opens the Models page next to these two.
pub const NO_MODEL: &str = "No speech model yet.";
pub const NOT_LOADED: &str = "The speech model didn't load.";

/// What a microphone sends during a dictation. The channel closes at the end.
pub enum Sound {
    Samples(Vec<f32>),
    Lost(String),
}

#[derive(Clone)]
pub struct Loaded {
    pub path: PathBuf,
    pub live: bool,
    /// It writes no other language.
    english: bool,
    model: Model,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Clone, Default)]
pub struct Models {
    pub in_use: Option<Loaded>,
    pub loading: Option<PathBuf>,
    pub problem: Option<Problem>,
}

pub struct Speech {
    detector: Model,
    models: Mutex<Models>,
    changes: Changes,
}

impl Speech {
    pub fn new(detector: &Path, changes: Changes) -> Result<Self, String> {
        transcribe_cpp::disable_logging();
        let options = ModelOptions {
            backend: Backend::Cpu,
            ..Default::default()
        };
        let detector = Model::load_with(detector, &options)
            .map_err(|error| format!("can't load {}: {error}", detector.display()))?;
        Ok(Self {
            detector,
            models: Mutex::default(),
            changes,
        })
    }

    pub fn models(&self) -> Models {
        self.lock().clone()
    }

    /// Marks a model as loading. Only one can load at a time, so this is false
    /// while another one is.
    pub fn start_loading(&self, path: &Path) -> bool {
        let mut models = self.lock();
        if models.loading.is_some() {
            return false;
        }
        models.loading = Some(path.into());
        models.problem = None;
        drop(models);
        self.changes.notify();
        true
    }

    /// Loads the model that `start_loading` marked. The next dictation uses it.
    /// When it can't be loaded, the old one stays.
    pub fn load(&self, path: &Path) -> Option<Loaded> {
        let loaded = load(path);
        let mut models = self.lock();
        models.loading = None;
        let result = match loaded {
            Ok(loaded) => {
                models.in_use = Some(loaded.clone());
                Some(loaded)
            }
            Err(reason) => {
                models.problem = Some(Problem {
                    path: path.into(),
                    reason,
                });
                None
            }
        };
        drop(models);
        self.changes.notify();
        result
    }

    pub fn forget_problem(&self) {
        self.lock().problem = None;
        self.changes.notify();
    }

    /// Follows one dictation until `sounds` closes, then returns what was said.
    /// `show` gets each new notice for the user, or `None` when all is well.
    pub fn transcribe(
        &self,
        sounds: &Receiver<Sound>,
        show: impl FnMut(Option<&'static str>),
    ) -> Result<Heard, String> {
        // Measured on 10 s of sound: 18 ms on one thread, 2.2 s on the default.
        let options = VadSessionOptions { n_threads: 1 };
        let detector = self.detector.vad_session_with(&options).map_err(explain)?;
        let mut ear = Ear::new(sounds, detector, show);
        let Loaded {
            model,
            live,
            english,
            ..
        } = self.model_for(&mut ear)?;
        let mut session = model.session().map_err(explain)?;
        let text = if live {
            live_text(&model, &mut session, &mut ear)?
        } else {
            whole_text(&mut session, &mut ear)?
        };
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Err(ear.nothing_heard().into());
        }
        Ok(Heard {
            text,
            english,
            pauses: ear.silences.between_words(),
        })
    }

    fn model_for(&self, ear: &mut Ear<impl FnMut(Option<&'static str>)>) -> Result<Loaded, String> {
        loop {
            let models = self.models();
            if let Some(loaded) = models.in_use {
                return Ok(loaded);
            }
            if models.loading.is_none() {
                return Err(self.why_not_ready().unwrap_or_default());
            }
            if ear.listen()? {
                ear.show(Some(LOADING));
            } else {
                thread::sleep(POLL);
            }
        }
    }

    pub fn why_not_ready(&self) -> Option<String> {
        let models = self.models();
        if models.in_use.is_some() || models.loading.is_some() {
            return None;
        }
        let why = if models.problem.is_some() {
            NOT_LOADED
        } else {
            NO_MODEL
        };
        Some(why.into())
    }

    fn lock(&self) -> MutexGuard<'_, Models> {
        self.models.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn live_text(
    model: &Model,
    session: &mut Session,
    ear: &mut Ear<impl FnMut(Option<&'static str>)>,
) -> Result<String, String> {
    let mut stream = open_stream(model, session).map_err(explain)?;
    mark("model ready");
    let mut ready: Option<Ready> = None;
    let mut fed = 0;
    loop {
        let more = ear.listen()?;
        if ear.quiet.was_broken() {
            ready = None;
        }
        let new = fed + ear.unread.len() - ready.as_ref().map_or(0, |ready| ready.at);
        if let Some(ready) = &ready {
            if !more && (ready.is_sure() || new <= READY_LASTS) {
                return Ok(ready.text.clone());
            }
            // A stop would have to wait for the model to go through the silence.
            if more && ready.is_sure() && ear.unread.len() < LONGEST_REST {
                continue;
            }
        }
        let sound = std::mem::take(&mut ear.unread);
        let began = Instant::now();
        for step in sound.chunks(STEP) {
            stream.feed(step).map_err(explain)?;
            let settled = stream.text().committed.split_whitespace().count();
            ear.silences.settle(step.len(), settled);
        }
        fed += sound.len();
        if !more {
            break;
        }
        ear.show(None);
        // The model just ran, so the user may have stopped meanwhile.
        if began.elapsed() > FRAME {
            continue;
        }
        let due = ready
            .as_ref()
            .is_none_or(|ready| !ready.is_sure() && fed - ready.at >= READY_EVERY);
        if ear.heard && ear.quiet.frames >= QUIET_FRAMES && due {
            let text = stream.preview().ok();
            // The first word can take the model a moment longer than the detector.
            let text = text.filter(|text| !text.trim().is_empty());
            ready = text.map(|text| Ready {
                since: match ready {
                    Some(before) if before.text == text => before.since,
                    _ => fed,
                },
                text,
                at: fed,
            });
        }
    }
    if !ear.heard {
        return Ok(String::new());
    }
    mark("fed");
    stream.finalize().map_err(explain)?;
    Ok(stream.text().full)
}

/// The text to type if the user stops now.
struct Ready {
    text: String,
    /// How much sound it covers, and how much the first one like it did.
    at: usize,
    since: usize,
}

impl Ready {
    fn is_sure(&self) -> bool {
        self.at - self.since >= SURE_AFTER
    }
}

fn whole_text(
    session: &mut Session,
    ear: &mut Ear<impl FnMut(Option<&'static str>)>,
) -> Result<String, String> {
    while ear.listen()? {
        ear.show(None);
    }
    if !ear.heard {
        return Ok(String::new());
    }
    let sound = std::mem::take(&mut ear.unread);
    session
        .run(&sound, &RunOptions::default())
        .map(|transcript| transcript.text)
        .map_err(explain)
}

fn open_stream<'a>(model: &Model, session: &'a mut Session) -> Result<Stream<'a>, Error> {
    let family = model
        .accepts_ext(
            ExtSlot::Stream,
            TRANSCRIBE_EXT_KIND_PARAKEET_BUFFERED_STREAM,
        )
        .then_some(StreamExtension::ParakeetBuffered(PARAKEET_WINDOW));
    let options = StreamOptions {
        family,
        ..Default::default()
    };
    session.stream(&RunOptions::default(), &options)
}

struct Ear<'a, Show> {
    sounds: &'a Receiver<Sound>,
    show: Show,
    shown: Option<&'static str>,
    unread: Vec<f32>,
    detector: VadSession,
    stretch: Stretch,
    silences: Silences,
    heard: bool,
    quiet: Quiet,
    lost: bool,
    ended: bool,
    started: Instant,
    alive: Option<Instant>,
    any_samples: bool,
}

impl<'a, Show: FnMut(Option<&'static str>)> Ear<'a, Show> {
    fn new(sounds: &'a Receiver<Sound>, detector: VadSession, show: Show) -> Self {
        Self {
            sounds,
            show,
            shown: None,
            unread: Vec::new(),
            detector,
            stretch: Stretch::default(),
            silences: Silences::default(),
            heard: false,
            quiet: Quiet::default(),
            lost: false,
            ended: false,
            started: Instant::now(),
            alive: None,
            any_samples: false,
        }
    }

    fn listen(&mut self) -> Result<bool, String> {
        if self.ended {
            return Ok(false);
        }
        let mut next = self.sounds.recv_timeout(POLL);
        loop {
            match next {
                Ok(Sound::Samples(samples)) => self.take_in(samples)?,
                Ok(Sound::Lost(reason)) if !self.heard => return Err(reason),
                Ok(Sound::Lost(_)) => self.lost = true,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    let last = self.detector.stream_flush().map_err(explain)?;
                    self.notice_speech(&last.probs);
                    self.ended = true;
                    mark("closed");
                    return Ok(false);
                }
            }
            next = self.sounds.recv_timeout(Duration::ZERO);
        }
        if !self.any_samples && self.started.elapsed() > FIRST_SOUND_TIME {
            return Err("The microphone isn't sending any sound".into());
        }
        Ok(true)
    }

    fn take_in(&mut self, samples: Vec<f32>) -> Result<(), String> {
        if !self.any_samples {
            mark("first sound");
        }
        self.any_samples = true;
        if samples.iter().any(|sample| sample.abs() > DEAD_LEVEL) {
            self.alive = Some(Instant::now());
        }
        let found = self.detector.stream_feed(&samples).map_err(explain)?;
        self.notice_speech(&found.probs);
        self.unread.extend(samples);
        Ok(())
    }

    fn notice_speech(&mut self, probabilities: &[f32]) {
        for probability in probabilities {
            self.heard |= self.stretch.add(*probability);
            self.silences.add(*probability);
            self.quiet.add(*probability);
        }
    }

    fn show(&mut self, notice: Option<&'static str>) {
        let trouble = if self.ended {
            None
        } else if self.lost {
            Some(LOST)
        } else {
            self.is_dead().then_some(NO_SOUND)
        };
        let notice = trouble.or(notice);
        if notice != self.shown {
            self.shown = notice;
            (self.show)(notice);
        }
    }

    fn is_dead(&self) -> bool {
        self.alive.unwrap_or(self.started).elapsed() > DEAD_TIME
    }

    fn nothing_heard(&self) -> &'static str {
        if self.alive.is_none() {
            NO_SOUND
        } else {
            NOTHING_HEARD
        }
    }
}

#[derive(Default)]
struct Stretch {
    frames: u32,
}

impl Stretch {
    fn add(&mut self, probability: f32) -> bool {
        let speech = if self.frames == 0 {
            SPEECH_STARTS
        } else {
            SPEECH_GOES_ON
        };
        self.frames = if probability >= speech {
            self.frames + 1
        } else {
            0
        };
        self.frames >= SHORTEST_SPEECH
    }
}

#[derive(Default)]
struct Quiet {
    /// How many frames in a row had no speech.
    frames: u32,
    broken: bool,
}

impl Quiet {
    fn add(&mut self, probability: f32) {
        if probability < SPEECH_GOES_ON {
            self.frames += 1;
        } else {
            self.frames = 0;
            self.broken = true;
        }
    }

    /// Whether there was speech since the last call, however short. A word can
    /// come and go while the model is busy.
    fn was_broken(&mut self) -> bool {
        std::mem::take(&mut self.broken)
    }
}

#[derive(Default)]
struct Silences {
    frames: u32,
    quiet_from: Option<u32>,
    found: Vec<Range<u32>>,
    samples: usize,
    /// How many words had settled after each step of sound.
    settled: Vec<(Duration, usize)>,
}

impl Silences {
    fn add(&mut self, probability: f32) {
        if probability < SPEECH_GOES_ON {
            self.quiet_from.get_or_insert(self.frames);
        } else if probability >= SPEECH_STARTS
            && let Some(start) = self.quiet_from.take()
        {
            self.found.push(start..self.frames);
        }
        self.frames += 1;
    }

    fn settle(&mut self, samples: usize, words: usize) {
        self.samples += samples;
        let time = Duration::from_millis(self.samples as u64 * 1000 / u64::from(RATE));
        self.settled.push((time, words));
    }

    /// A model that isn't live tells nothing about when a word was said.
    fn between_words(&self) -> Vec<Pause> {
        if self.settled.is_empty() {
            return Vec::new();
        }
        let pause = |silence: &Range<u32>| {
            let by = FRAME * silence.end + SETTLE_TIME;
            let steps = self.settled.partition_point(|(time, _)| *time <= by);
            Pause {
                after: steps.checked_sub(1).map_or(0, |step| self.settled[step].1),
                time: FRAME * silence.len() as u32,
            }
        };
        self.found.iter().map(pause).collect()
    }
}

fn load(path: &Path) -> Result<Loaded, String> {
    check_file(path)?;
    let on = |backend| {
        let options = ModelOptions {
            backend,
            ..Default::default()
        };
        let model = Model::load_with(path, &options)?;
        if !model.roles().contains(Role::Asr) {
            return Ok(None);
        }
        let abilities = model.capabilities()?;
        let live = abilities.supports_streaming;
        let english = !abilities.languages.is_empty()
            && abilities
                .languages
                .iter()
                .all(|language| language == "en" || language.starts_with("en-"));
        warm_up(&model, live)?;
        Ok(Some((model, live, english)))
    };
    // A graphics card can be too small or too old for a model the processor runs.
    let loaded: Result<_, Error> = on(Backend::Auto).or_else(|error| {
        eprintln!("{NAME}: {}: {error}. Trying the processor", path.display());
        on(Backend::Cpu)
    });
    match loaded {
        Ok(Some((model, live, english))) => Ok(Loaded {
            path: path.into(),
            live,
            english,
            model,
        }),
        Ok(None) => Err("This model does something other than turn speech into text.".into()),
        Err(error) => {
            eprintln!("{NAME}: {}: {error}", path.display());
            Err(match error {
                Error::OutOfMemory(_) => "There isn't enough memory to load it.",
                _ => "The file is damaged, or it's a kind of model this app can't run.",
            }
            .into())
        }
    }
}

fn check_file(path: &Path) -> Result<(), String> {
    let mut start = [0; 4];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut start));
    match read {
        Ok(()) if &start == b"GGUF" => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err("The file isn't there anymore.".into())
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err("This app isn't allowed to read the file.".into())
        }
        _ => Err("This isn't a GGUF model file.".into()),
    }
}

/// Runs a little silence, because the first run on a graphics card can take
/// seconds longer than the rest.
fn warm_up(model: &Model, live: bool) -> Result<(), Error> {
    let silence = vec![0.0; RATE as usize * 2];
    let mut session = model.session()?;
    if live {
        let mut stream = open_stream(model, &mut session)?;
        stream.feed(&silence)?;
        stream.finalize()?;
    } else {
        session.run(&silence, &RunOptions::default())?;
    }
    Ok(())
}

fn explain(error: Error) -> String {
    match error {
        Error::OutOfMemory(_) => "Not enough memory to turn speech into text",
        Error::InputTooLong(_) | Error::OutputTruncated { .. } => {
            "That was too long for this speech model"
        }
        _ => "The speech model stopped working. Try again",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(probabilities: &[f32]) -> bool {
        let mut stretch = Stretch::default();
        probabilities.iter().any(|p| stretch.add(*p))
    }

    #[test]
    fn a_short_word_is_speech_and_clicks_are_not() {
        assert!(heard(&[0.1, 0.6, 0.9, 0.9, 0.4, 0.8, 0.7, 0.1]));
        assert!(!heard(&[0.9, 0.9, 0.1].repeat(20)));
        assert!(!heard(&[0.4; 40]));
    }

    #[test]
    fn a_word_that_came_and_went_still_breaks_the_quiet() {
        let mut quiet = Quiet::default();
        [0.1, 0.1, 0.1].map(|p| quiet.add(p));
        assert!(!quiet.was_broken());
        [0.6, 0.1, 0.1, 0.1].map(|p| quiet.add(p));
        assert!(quiet.frames >= QUIET_FRAMES);
        assert!(quiet.was_broken());
        assert!(!quiet.was_broken());
    }

    #[test]
    fn a_pause_falls_between_the_words_around_it() {
        let mut silences = Silences::default();
        let (speech, quiet) = (0.9, 0.1);
        // 640 ms of speech, 640 ms of silence, then speech again.
        for frame in 0..60 {
            silences.add(if (20..40).contains(&frame) {
                quiet
            } else {
                speech
            });
        }
        for step in 1..=20 {
            silences.settle(STEP, if step <= 15 { 3 } else { 4 });
        }
        let pause = Pause {
            after: 3,
            time: Duration::from_millis(640),
        };
        assert_eq!(silences.between_words(), [pause]);
    }

    #[test]
    fn a_file_that_is_no_model_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.gguf");
        assert!(check_file(&file).unwrap_err().contains("isn't there"));
        std::fs::write(&file, "Buy milk").unwrap();
        assert!(check_file(&file).unwrap_err().contains("isn't a GGUF"));
    }
}
