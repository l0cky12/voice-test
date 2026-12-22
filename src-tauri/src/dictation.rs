//! One dictation, start to finish. Fixed texts stand in for speech.

use std::{
    fmt,
    iter::Cycle,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
    vec::IntoIter,
};

use crate::{hyprland, pill::Pill};

const MESSAGE_TIME: Duration = Duration::from_secs(3);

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
    TypingFailed,
    MessageRead,
}

impl Phase {
    /// The next phase, or `None` when the event means nothing in this one.
    fn after(self, event: Event) -> Option<Phase> {
        match (self, event) {
            (Phase::Idle | Phase::Failed, Event::Toggle) => Some(Phase::Listening),
            (Phase::Listening, Event::Toggle) => Some(Phase::Typing),
            (Phase::Typing, Event::Typed) => Some(Phase::Idle),
            (Phase::Typing, Event::TypingFailed) => Some(Phase::Failed),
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
    state: Arc<Mutex<State>>,
}

struct State {
    phase: Phase,
    current: String,
    texts: Cycle<IntoIter<String>>,
}

impl Dictation {
    pub fn new(pill: Pill, texts: Vec<String>) -> Self {
        let state = State {
            phase: Phase::Idle,
            current: String::new(),
            texts: texts.into_iter().cycle(),
        };
        Self {
            pill,
            state: Arc::new(Mutex::new(state)),
        }
    }

    pub fn phase(&self) -> Phase {
        self.state().phase
    }

    /// Starts listening, or stops and types what was heard.
    pub fn toggle(&self) -> Phase {
        let mut state = self.state();
        let Some(phase) = state.phase.after(Event::Toggle) else {
            return state.phase;
        };
        state.phase = phase;
        if phase == Phase::Listening {
            state.current = state.texts.next().unwrap_or_default();
        } else {
            let dictation = self.clone();
            let text = state.current.clone();
            thread::spawn(move || dictation.type_text(&text));
        }
        self.pill.show(phase, &state.current);
        phase
    }

    fn type_text(&self, text: &str) {
        hyprland::ignore_shortcuts_while_typing();
        match typing::type_text(text) {
            Ok(()) => self.finish(Event::Typed),
            Err(error) => {
                self.fail(&error.to_string());
                thread::sleep(MESSAGE_TIME);
                self.finish(Event::MessageRead);
            }
        }
    }

    fn fail(&self, message: &str) {
        let mut state = self.state();
        if let Some(phase) = state.phase.after(Event::TypingFailed) {
            state.phase = phase;
            self.pill.show(phase, message);
        }
    }

    fn finish(&self, event: Event) {
        let mut state = self.state();
        if let Some(phase) = state.phase.after(event) {
            state.phase = phase;
            self.pill.hide();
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
        let failed = [Toggle, Toggle, TypingFailed];
        assert_eq!(run(&failed), Phase::Failed);
        assert_eq!(run(&[&failed[..], &[MessageRead]].concat()), Phase::Idle);
        let restarted = [&failed[..], &[Toggle, MessageRead]].concat();
        assert_eq!(run(&restarted), Phase::Listening);
    }
}
