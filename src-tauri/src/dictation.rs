//! One dictation, start to finish.

use std::{
    error::Error,
    fmt,
    iter::Cycle,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
    vec::IntoIter,
};

use crate::{
    NAME,
    audio::{Audio, Recording},
    cleanup,
    marks::mark,
    pill::Pill,
    settings::Store,
    speech::{NO_MODEL, NOT_LOADED, Speech},
    tagger::Tagger,
    target::{Target, WAIT_KEYS},
};

const MESSAGE_TIME: Duration = Duration::from_secs(3);
/// Long enough to reach the button with the mouse.
const BUTTON_TIME: Duration = Duration::from_secs(8);
/// Nobody reacts to the end of a dictation faster than this. A press that comes
/// sooner was meant to stop it, so it must not start a new one. Nor must the
/// rest of a burst of presses, each this soon after the one before.
const REACTION_TIME: Duration = Duration::from_millis(500);
/// How long the pill says why typing waits before a press drops the text. An app
/// that only stalls for a moment must not cost anyone their words.
const STUCK_AFTER: Duration = Duration::from_millis(1500);
const LISTENING: &str = "Listening…";
const WORKING: &str = "Turning speech into text…";
const TYPING: &str = "Typing…";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Listening,
    Typing,
    Failed,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Toggle,
    /// A press while the text is stuck.
    StartOver,
    Typed,
    Failed,
    MessageRead,
}

impl Phase {
    /// The next phase, or `None` when the event means nothing in this one.
    fn after(self, event: Event) -> Option<Phase> {
        match (self, event) {
            (Phase::Idle | Phase::Failed, Event::Toggle) => Some(Phase::Listening),
            (Phase::Listening, Event::Toggle) => Some(Phase::Typing),
            (Phase::Typing, Event::StartOver) => Some(Phase::Listening),
            (Phase::Typing, Event::Typed) => Some(Phase::Idle),
            (Phase::Listening | Phase::Typing, Event::Failed) => Some(Phase::Failed),
            (Phase::Failed, Event::MessageRead) => Some(Phase::Idle),
            _ => None,
        }
    }
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Phase::Idle => "idle",
            Phase::Listening => "listening",
            Phase::Typing => "typing",
            Phase::Failed => "failed",
        })
    }
}

#[derive(Clone)]
pub struct Dictation {
    pill: Pill,
    source: Arc<Source>,
    state: Arc<Mutex<State>>,
}

pub enum Source {
    Speech {
        audio: Arc<Audio>,
        speech: Arc<Speech>,
        settings: Arc<Store>,
        tagger: Arc<Tagger>,
    },
    Texts(Mutex<Cycle<IntoIter<String>>>),
}

struct State {
    phase: Phase,
    number: u32,
    /// What the pill says. Never what the user said.
    message: String,
    recording: Option<Recording>,
    target: Option<Result<Target, &'static str>>,
    /// Since when the pill says that typing waits for something that may never
    /// happen, such as the user going back to a window.
    waiting: Option<Instant>,
    /// When the last dictation ended, or the last press ignored since then.
    ended: Option<Instant>,
}

impl Dictation {
    pub fn new(pill: Pill, source: Source) -> Self {
        let state = State {
            phase: Phase::Idle,
            number: 0,
            message: String::new(),
            recording: None,
            target: None,
            waiting: None,
            ended: None,
        };
        Self {
            pill,
            source: Arc::new(source),
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// The phase, and the message when it failed.
    pub fn status(&self) -> String {
        let state = self.state();
        match state.phase {
            Phase::Failed => format!("failed: {}", state.message),
            phase => phase.to_string(),
        }
    }

    /// Starts listening, or stops and types what was heard. When that text is
    /// stuck, drops the rest of it and starts listening. Logs what each press
    /// did, because a press that seems to do nothing leaves no other trace.
    pub fn toggle(&self) -> Phase {
        let mut state = self.state();
        if state
            .ended
            .is_some_and(|ended| ended.elapsed() < REACTION_TIME)
        {
            eprintln!("{NAME}: press ignored: too soon after the last dictation");
            state.ended = Some(Instant::now());
            return state.phase;
        }
        let stuck = state
            .waiting
            .is_some_and(|since| since.elapsed() >= STUCK_AFTER);
        if stuck {
            state.waiting = None;
            eprintln!("{NAME}: stuck text dropped: {}", state.message);
            // The next press of someone who thinks the shortcut is dead must
            // not stop the new dictation.
            state.ended = Some(Instant::now());
        }
        let event = if stuck {
            Event::StartOver
        } else {
            Event::Toggle
        };
        let Some(phase) = state.phase.after(event) else {
            eprintln!("{NAME}: press ignored: {}", state.message);
            return state.phase;
        };
        eprintln!("{NAME}: press: {phase}");
        state.phase = phase;
        if phase == Phase::Typing {
            // Before the reply, so a window switched to after it isn't the target.
            state.target = Some(Target::active());
            self.say(&mut state, WORKING, None);
            state.recording = None;
            if let Source::Texts(texts) = &*self.source {
                let mut texts = texts.lock().unwrap_or_else(PoisonError::into_inner);
                let text = texts.next().unwrap_or_default();
                let number = state.number;
                self.in_background(number, move |this| this.type_text(number, &text));
            }
            return phase;
        }
        state.number += 1;
        state.target = None;
        match self.start(&mut state) {
            Ok(()) => self.say(&mut state, LISTENING, None),
            Err(message) => self.fail(&mut state, message),
        }
        state.phase
    }

    fn start(&self, state: &mut State) -> Result<(), String> {
        let Source::Speech {
            audio,
            speech,
            settings,
            tagger,
        } = &*self.source
        else {
            return Ok(());
        };
        if let Some(reason) = speech.why_not_ready() {
            return Err(reason);
        }
        let devices = audio.devices();
        let settings = settings.get();
        let microphone = devices.microphone(settings.microphone.as_ref())?;
        let (recording, sounds) = audio.record(&microphone.name);
        state.recording = Some(recording);
        let (number, speech, tagger) = (state.number, speech.clone(), tagger.clone());
        let choices = settings.cleanup;
        self.in_background(number, move |this| {
            tagger.get_ready(choices.model.as_deref());
            let heard = speech.transcribe(&sounds, |notice| {
                this.show(number, Phase::Listening, notice.unwrap_or(LISTENING));
            })?;
            mark("words");
            let text = cleanup::clean(&heard, &choices, |words| tagger.judge(words));
            mark("clean");
            if text.is_empty() {
                return Ok(());
            }
            this.type_text(number, &text)
        });
        Ok(())
    }

    fn in_background(
        &self,
        number: u32,
        work: impl FnOnce(&Self) -> Result<(), Box<dyn Error>> + Send + 'static,
    ) {
        let this = self.clone();
        thread::spawn(move || match work(&this) {
            Ok(()) => this.finish(number, Event::Typed),
            Err(message) => {
                let mut state = this.state();
                if state.number == number {
                    this.fail(&mut state, message.to_string());
                }
            }
        });
    }

    fn type_text(&self, number: u32, text: &str) -> Result<(), Box<dyn Error>> {
        self.show(number, Phase::Typing, TYPING);
        let target = self.state().target.take();
        let target = target.ok_or("The dictation was stopped too early")??;
        let wanted = || self.state().number == number;
        target.type_text(text, wanted, |notice| {
            let mut state = self.state();
            if state.number == number {
                state.waiting = notice
                    .filter(|reason| *reason != WAIT_KEYS)
                    .map(|_| state.waiting.unwrap_or_else(Instant::now));
                self.say(&mut state, notice.unwrap_or(TYPING), None);
            }
        })
    }

    /// Changes what the pill says, unless the dictation has left this phase.
    fn show(&self, number: u32, phase: Phase, message: &str) {
        let mut state = self.state();
        if state.number == number && state.phase == phase {
            self.say(&mut state, message, None);
        }
    }

    fn say(&self, state: &mut State, message: &str, button: Option<&str>) {
        state.message = message.into();
        self.pill.show(state.phase, message, button);
    }

    fn fail(&self, state: &mut State, message: String) {
        if let Some(phase) = state.phase.after(Event::Failed) {
            eprintln!("{NAME}: dictation failed: {message}");
            state.phase = phase;
            state.recording = None;
            state.waiting = None;
            state.ended = Some(Instant::now());
            let button = match message.as_str() {
                NO_MODEL => Some("Add a model"),
                NOT_LOADED => Some("Open Models"),
                _ => None,
            };
            self.say(state, &message, button);
            let (this, number) = (self.clone(), state.number);
            thread::spawn(move || {
                thread::sleep(if button.is_some() {
                    BUTTON_TIME
                } else {
                    MESSAGE_TIME
                });
                this.finish(number, Event::MessageRead);
            });
        }
    }

    /// Hides a failure's message before its time is up.
    pub fn dismiss(&self) {
        let number = self.state().number;
        self.finish(number, Event::MessageRead);
    }

    fn finish(&self, number: u32, event: Event) {
        let mut state = self.state();
        if state.number != number {
            return;
        }
        if let Some(phase) = state.phase.after(event) {
            state.phase = phase;
            state.waiting = None;
            if let Event::Typed = event {
                eprintln!("{NAME}: dictation done");
                state.ended = Some(Instant::now());
            }
            self.pill.hide();
            mark("hidden");
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(events: &[Event]) -> Phase {
        events.iter().fold(Phase::Idle, |phase, event| {
            phase.after(*event).unwrap_or(phase)
        })
    }

    #[test]
    fn two_toggles_type_then_return_to_idle() {
        use Event::*;
        assert_eq!(run(&[Toggle]), Phase::Listening);
        assert_eq!(run(&[Toggle, Toggle]), Phase::Typing);
        assert_eq!(run(&[Toggle, Toggle, Typed]), Phase::Idle);
    }

    #[test]
    fn toggle_does_nothing_while_typing() {
        use Event::*;
        assert_eq!(run(&[Toggle, Toggle, Toggle]), Phase::Typing);
        assert_eq!(run(&[Toggle, Toggle, Toggle, Typed]), Phase::Idle);
    }

    #[test]
    fn starting_over_only_replaces_text_being_typed() {
        use Event::*;
        assert_eq!(run(&[Toggle, Toggle, StartOver]), Phase::Listening);
        let next = [Toggle, Toggle, StartOver, Toggle];
        assert_eq!(run(&next), Phase::Typing);
        assert_eq!(run(&[StartOver]), Phase::Idle);
        assert_eq!(run(&[Toggle, StartOver]), Phase::Listening);
    }

    #[test]
    fn a_failure_shows_until_read_or_the_next_toggle() {
        use Event::*;
        let failed = [Toggle, Toggle, Failed];
        assert_eq!(run(&failed), Phase::Failed);
        assert_eq!(run(&[Toggle, Failed]), Phase::Failed);
        assert_eq!(run(&[&failed[..], &[MessageRead]].concat()), Phase::Idle);
        let restarted = [&failed[..], &[Toggle, MessageRead]].concat();
        assert_eq!(run(&restarted), Phase::Listening);
    }
}
