//! One dictation, start to finish.

use std::{
    error::Error,
    fmt,
    iter::Cycle,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
    vec::IntoIter,
};

use crate::{
    audio::{Audio, Recording},
    cleanup,
    hyprland::{self, Target},
    pill::Pill,
    settings::Store,
    speech::{NO_MODEL, NOT_LOADED, Speech, Words},
    tagger::Tagger,
};

const MESSAGE_TIME: Duration = Duration::from_secs(3);
/// Long enough to reach the button with the mouse.
const BUTTON_TIME: Duration = Duration::from_secs(8);
/// How long crossed-out words stay after the rest is typed.
const CANCELLED_TIME: Duration = Duration::from_millis(1500);
const WORKING: &str = "Turning speech into text…";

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
    /// What the pill shows.
    words: Words,
    recording: Option<Recording>,
    target: Option<Result<Target, &'static str>>,
}

impl State {
    fn replace_old_advice(&mut self) {
        if self.phase == Phase::Typing && self.words.notice.is_some() {
            self.words.notice = Some(WORKING.into());
        }
    }
}

impl Dictation {
    pub fn new(pill: Pill, source: Source) -> Self {
        let state = State {
            phase: Phase::Idle,
            number: 0,
            words: Words::default(),
            recording: None,
            target: None,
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
        match (state.phase, &state.words.notice) {
            (Phase::Failed, Some(message)) => format!("failed: {message}"),
            (phase, _) => phase.to_string(),
        }
    }

    /// Starts listening, or stops and types what was heard.
    pub fn toggle(&self) -> Phase {
        let mut state = self.state();
        let Some(phase) = state.phase.after(Event::Toggle) else {
            return state.phase;
        };
        state.phase = phase;
        if phase == Phase::Typing {
            // Before the reply, so a window switched to after it isn't the target.
            state.target = Some(hyprland::target());
            state.replace_old_advice();
            self.pill.show(phase, &state.words);
            state.recording = None;
            if let Source::Texts(_) = *self.source {
                let text = state.words.settled.clone();
                self.in_background(state.number, move |this| this.type_text(&text));
            }
            return phase;
        }
        state.number += 1;
        state.target = None;
        state.words = Words::default();
        match self.start(&mut state) {
            Ok(()) => self.pill.show(phase, &state.words),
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
            state.words.settled = self.next_text();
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
            let heard = speech.transcribe(&sounds, |words| this.show(number, words))?;
            let cleaned = cleanup::clean(&heard, &choices, |words| tagger.judge(words));
            let settled = if cleaned.cancelled.is_empty() {
                cleaned.text.clone()
            } else {
                heard.text
            };
            let words = Words {
                settled,
                cancelled: cleaned.cancelled,
                ..Words::default()
            };
            this.show(number, words);
            if cleaned.text.is_empty() {
                return Ok(());
            }
            this.type_text(&cleaned.text)
        });
        Ok(())
    }

    fn next_text(&self) -> String {
        let Source::Texts(texts) = &*self.source else {
            return String::new();
        };
        let mut texts = texts.lock().unwrap_or_else(PoisonError::into_inner);
        texts.next().unwrap_or_default()
    }

    fn in_background(
        &self,
        number: u32,
        work: impl FnOnce(&Self) -> Result<(), Box<dyn Error>> + Send + 'static,
    ) {
        let this = self.clone();
        thread::spawn(move || match work(&this) {
            Ok(()) => this.finish(number, Event::Typed),
            Err(message) => this.fail(&mut this.state(), message.to_string()),
        });
    }

    fn type_text(&self, text: &str) -> Result<(), Box<dyn Error>> {
        let target = self.state().target.take();
        let mut target = target.ok_or("The dictation was stopped too early")??;
        typing::type_text(text, || Ok(target.wait_until_ready()?))
    }

    fn show(&self, number: u32, words: Words) {
        let mut state = self.state();
        if state.number == number {
            state.words = words;
            state.replace_old_advice();
            self.pill.show(state.phase, &state.words);
        }
    }

    fn fail(&self, state: &mut State, message: String) {
        if let Some(phase) = state.phase.after(Event::Failed) {
            state.phase = phase;
            state.recording = None;
            let button = match message.as_str() {
                NO_MODEL => Some("Add a model"),
                NOT_LOADED => Some("Open Models"),
                _ => None,
            };
            state.words = Words {
                notice: Some(message),
                button,
                ..Words::default()
            };
            self.pill.show(phase, &state.words);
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
            if std::mem::take(&mut state.words).cancelled.is_empty() {
                self.pill.hide();
                return;
            }
            let this = self.clone();
            thread::spawn(move || {
                thread::sleep(CANCELLED_TIME);
                let state = this.state();
                if state.number == number {
                    this.pill.hide();
                }
            });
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
