//! One dictation, start to finish. Fixed texts stand in for speech.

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
    hyprland::{self, Target},
    pill::Pill,
};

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
    /// Counts dictations, so an old failure can't hide a newer one's message.
    number: u32,
    /// What the pill shows.
    current: String,
    texts: Cycle<IntoIter<String>>,
}

impl Dictation {
    pub fn new(pill: Pill, texts: Vec<String>) -> Self {
        let state = State {
            phase: Phase::Idle,
            number: 0,
            current: String::new(),
            texts: texts.into_iter().cycle(),
        };
        Self {
            pill,
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// The phase, and the message when it failed.
    pub fn status(&self) -> String {
        let state = self.state();
        match state.phase {
            Phase::Failed => format!("failed: {}", state.current),
            phase => phase.to_string(),
        }
    }

    /// Starts listening, or stops and types what was heard.
    pub fn toggle(&self) -> Phase {
        let mut state = self.state();
        let Some(phase) = state.phase.after(Event::Toggle) else {
            return state.phase;
        };
        state.phase = phase;
        if phase == Phase::Listening {
            state.number += 1;
            state.current = state.texts.next().unwrap_or_default();
        } else {
            let dictation = self.clone();
            let (number, text) = (state.number, state.current.clone());
            // Before the reply, so a window switched to after it isn't the target.
            let target = hyprland::target();
            thread::spawn(move || dictation.type_text(number, &text, target));
        }
        self.pill.show(phase, &state.current);
        phase
    }

    fn type_text(&self, number: u32, text: &str, target: Result<Target, &'static str>) {
        match type_into(target, text) {
            Ok(()) => self.finish(number, Event::Typed),
            Err(message) => {
                self.fail(message.to_string());
                thread::sleep(MESSAGE_TIME);
                self.finish(number, Event::MessageRead);
            }
        }
    }

    fn fail(&self, message: String) {
        let mut state = self.state();
        if let Some(phase) = state.phase.after(Event::TypingFailed) {
            state.phase = phase;
            state.current = message;
            self.pill.show(phase, &state.current);
        }
    }

    fn finish(&self, number: u32, event: Event) {
        let mut state = self.state();
        if state.number != number {
            return;
        }
        if let Some(phase) = state.phase.after(event) {
            state.phase = phase;
            self.pill.hide();
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn type_into(target: Result<Target, &'static str>, text: &str) -> Result<(), Box<dyn Error>> {
    let mut target = target?;
    typing::type_text(text, || Ok(target.wait_until_ready()?))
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
