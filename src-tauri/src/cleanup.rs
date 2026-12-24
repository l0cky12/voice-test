//! Takes filler and cancelled sentences out of the finished text. It only drops
//! words: the ones that stay change in capitals and marks, never in letters.

use std::time::Duration;

use crate::settings::Cleanup;

/// What was said, before cleanup.
#[derive(Debug, Default, PartialEq)]
pub struct Heard {
    pub text: String,
    /// The speech model writes only English.
    pub english: bool,
    pub pauses: Vec<Pause>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pause {
    /// How many words come before it.
    pub after: usize,
    pub time: Duration,
}

#[derive(Debug, Default, PartialEq)]
pub struct Cleaned {
    pub text: String,
    /// Positions in the heard text of the words that "scratch that" removed.
    pub cancelled: Vec<usize>,
}

/// Sounds that are a word in no language.
const SOUNDS: &[&str] = &["uhm", "umm", "ummm", "uhh", "uhhh", "ehm"];
/// Sounds in English that are words elsewhere, such as the German "um".
const ENGLISH_SOUNDS: &[&str] = &["um", "uh", "erm"];

/// No comma follows these, so one that does came from the pause: "to, um, Sam".
const NEVER_BEFORE_COMMA: &[&str] = &[
    "a", "an", "the", "to", "of", "in", "on", "at", "for", "with", "from", "by", "my", "your",
    "his", "her", "its", "our", "their", "is", "are", "was", "were", "and", "or", "if", "into",
    "than",
];

/// Filler in one sentence and meaning in the next, so the model judges them.
/// "Like", "sort of" and "kind of" aren't here: at a cut-off that keeps their
/// real uses, the model never removed one as filler.
const PHRASES: &[&[&str]] = &[&["you", "know"], &["i", "mean"]];
/// In 4,000 sentences without filler, this changed 10.
const SURE: f32 = 0.98;

/// Words said on the way into "scratch that": "no, wait, scratch that".
const LEAD_IN: &[&str] = &[
    "no", "wait", "actually", "oh", "um", "uh", "okay", "ok", "sorry", "well",
];
/// These can also be an answer: "Is it Friday? No. Scratch that."
const ANSWERS: &[&str] = &["no", "okay", "ok"];
/// The full stop after these doesn't end a sentence.
const TITLES: &[&str] = &["mr", "mrs", "ms", "dr", "prof"];
/// "Scratch that" counts when a pause this long, or the end of a sentence, is on
/// both sides of it.
const PAUSE_AROUND: Duration = Duration::from_millis(400);
/// A capital after a pause this long starts a sentence that lacks its full stop.
const PAUSE_BETWEEN: Duration = Duration::from_millis(300);

/// `judge` gives the chance that each word is filler, or nothing when it can't
/// tell in time.
pub fn clean(
    heard: &Heard,
    choices: &Cleanup,
    judge: impl FnOnce(&[&str]) -> Option<Vec<f32>>,
) -> Cleaned {
    let mut text = heard.text.clone();
    let mut cancelled = Vec::new();
    if choices.scratch && heard.english {
        let words: Vec<_> = text.split_whitespace().collect();
        let gone = scratched(&words, &heard.pauses);
        cancelled = (0..gone.len()).filter(|word| gone[*word]).collect();
        text = without(&words, &gone, heard.english);
    }
    if choices.sounds {
        let words: Vec<_> = text.split_whitespace().collect();
        text = without(&words, &sounds(&words, heard.english), heard.english);
    }
    if choices.model.is_some() && heard.english {
        let words: Vec<_> = text.split_whitespace().collect();
        let phrases = phrases(&words);
        if !phrases.is_empty()
            && let Some(chances) = judge(&words)
            && chances.len() == words.len()
        {
            let mut gone = vec![false; words.len()];
            for phrase in phrases {
                if chances[phrase.clone()].iter().all(|chance| *chance >= SURE) {
                    gone[phrase].fill(true);
                }
            }
            text = without(&words, &gone, heard.english);
        }
    }
    Cleaned { text, cancelled }
}

fn scratched(words: &[&str], pauses: &[Pause]) -> Vec<bool> {
    let pause_at = |word: usize, time: Duration| {
        pauses
            .iter()
            .any(|pause| pause.after == word && pause.time >= time)
    };
    let sentence_starts = |word: usize| {
        let (before, word_there) = (words[word - 1], words[word]);
        // "Dr. Smith" and "5 p.m. on Friday" go on after the full stop.
        let goes_on = before.ends_with('.')
            && (TITLES.contains(&bare(before).as_str())
                || word_there.starts_with(char::is_lowercase));
        ends_sentence(before) && !goes_on
            || pause_at(word, PAUSE_BETWEEN) && starts_with_a_capital(word_there)
    };
    let mut gone = vec![false; words.len()];
    // Some speech models write no capitals and no marks, so no sentence has a start.
    if !words
        .iter()
        .any(|word| word.starts_with(char::is_uppercase))
    {
        return gone;
    }
    let mut floor = 0;
    for phrase in 0..words.len().saturating_sub(1) {
        let end = phrase + 2;
        let said = bare(words[phrase]) == "scratch"
            && bare(words[phrase + 1]) == "that"
            && !words[phrase].ends_with(['.', '?', '!', ',']);
        if !said {
            continue;
        }
        let mut lead = phrase;
        while lead > floor
            && !ends_sentence(words[lead - 1])
            && LEAD_IN.contains(&bare(words[lead - 1]).as_str())
        {
            lead -= 1;
        }
        let before = lead == 0
            || ends_sentence(words[lead - 1])
            || pause_at(lead, PAUSE_AROUND)
            || pause_at(phrase, PAUSE_AROUND);
        let after =
            end == words.len() || ends_sentence(words[end - 1]) || pause_at(end, PAUSE_AROUND);
        if !before || !after {
            continue;
        }
        let mut first = lead;
        while first > floor {
            let sentence_end = first;
            first -= 1;
            while first > floor && !sentence_starts(first) {
                first -= 1;
            }
            if !leads_in(&words[first..sentence_end]) {
                break;
            }
        }
        gone[first..end].fill(true);
        if first == floor {
            floor = end;
        }
    }
    gone
}

/// A sentence with nothing to cancel in it, such as "No, wait."
fn leads_in(sentence: &[&str]) -> bool {
    let bare: Vec<_> = sentence.iter().map(|word| bare(word)).collect();
    bare.iter().all(|word| LEAD_IN.contains(&word.as_str()))
        && !bare.iter().all(|word| ANSWERS.contains(&word.as_str()))
}

fn sounds(words: &[&str], english: bool) -> Vec<bool> {
    let mut gone: Vec<_> = words.iter().map(|word| is_sound(word, english)).collect();
    for (at, pair) in words.windows(2).enumerate() {
        // Two words here, "uh oh" and "uh huh" mean something.
        if pair[0].eq_ignore_ascii_case("uh") && ["oh", "huh"].contains(&bare(pair[1]).as_str()) {
            gone[at] = false;
        }
    }
    gone
}

fn is_sound(word: &str, english: bool) -> bool {
    let sound = word.trim_end_matches([',', '.', '?', '!', '…', ';', ':']);
    // "UM" in capitals is initials: "the UM campus".
    if !sound.chars().any(char::is_lowercase) {
        return false;
    }
    let sound = sound.to_lowercase();
    SOUNDS.contains(&sound.as_str()) || english && ENGLISH_SOUNDS.contains(&sound.as_str())
}

fn phrases(words: &[&str]) -> Vec<std::ops::Range<usize>> {
    let bare: Vec<_> = words.iter().map(|word| bare(word)).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let phrase = PHRASES.iter().find(|phrase| {
            let end = at + phrase.len();
            end <= words.len()
                && bare[at..end].iter().zip(**phrase).all(|(a, b)| a == b)
                // Without it, the question mark would move to the words before.
                && !words[end - 1].ends_with('?')
                && words[at..end - 1]
                    .iter()
                    .all(|word| !word.ends_with(['.', '?', '!', ',', ';']))
        });
        let length = phrase.map_or(1, |phrase| phrase.len());
        if phrase.is_some() {
            found.push(at..at + length);
        }
        at += length;
    }
    found
}

/// Joins the words that aren't gone. The capital and the full stop of a gone word
/// move to its neighbours.
fn without(words: &[&str], gone: &[bool], english: bool) -> String {
    let mut text = String::new();
    let mut capital = false;
    for (word, gone) in words.iter().zip(gone) {
        if !gone {
            if !text.is_empty() {
                text.push(' ');
            }
            let mut letters = word.chars();
            // Not "IPhone".
            let is_name = word.chars().skip(1).any(char::is_uppercase);
            if capital
                && !is_name
                && let Some(first) = letters.next()
            {
                text.extend(first.to_uppercase());
            }
            capital = false;
            text.push_str(letters.as_str());
            continue;
        }
        if text.is_empty() || ends_sentence(&text) {
            capital |= word.starts_with(char::is_uppercase);
        } else if ends_sentence(word) {
            text.truncate(text.trim_end_matches([',', ';', ':']).len());
            text.extend(word.chars().next_back());
        }
        if english && let Some(before) = text.strip_suffix(',') {
            let last = before.rsplit(' ').next().unwrap_or_default();
            if NEVER_BEFORE_COMMA.contains(&last.to_lowercase().as_str()) {
                text.pop();
            }
        }
    }
    text
}

fn bare(word: &str) -> String {
    word.chars()
        .map(|letter| if letter == '’' { '\'' } else { letter })
        .filter(|letter| letter.is_ascii_alphanumeric() || *letter == '\'')
        .map(|letter| letter.to_ascii_lowercase())
        .collect()
}

fn ends_sentence(text: &str) -> bool {
    text.ends_with(['.', '?', '!', '…'])
}

fn starts_with_a_capital(word: &str) -> bool {
    let is_i = word
        .strip_prefix('I')
        .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric));
    word.starts_with(char::is_uppercase) && !is_i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(change: impl FnOnce(&mut Cleanup)) -> Cleanup {
        let mut choices = Cleanup {
            sounds: false,
            scratch: false,
            model: None,
        };
        change(&mut choices);
        choices
    }

    fn without_sounds(text: &str, english: bool) -> String {
        let heard = Heard {
            text: text.into(),
            english,
            ..Heard::default()
        };
        clean(&heard, &only(|on| on.sounds = true), |_| None).text
    }

    /// "/" marks a pause of half a second.
    fn scratch(said: &str) -> String {
        let mut heard = Heard {
            english: true,
            ..Heard::default()
        };
        let mut words = Vec::new();
        for word in said.split_whitespace() {
            if word == "/" {
                heard.pauses.push(Pause {
                    after: words.len(),
                    time: Duration::from_millis(500),
                });
            } else {
                words.push(word);
            }
        }
        heard.text = words.join(" ");
        clean(&heard, &only(|on| on.scratch = true), |_| None).text
    }

    fn judged(text: &str, judge: impl FnOnce(&[&str]) -> Option<Vec<f32>>) -> String {
        let heard = Heard {
            text: text.into(),
            english: true,
            ..Heard::default()
        };
        clean(&heard, &only(|on| on.model = Some("model".into())), judge).text
    }

    #[test]
    fn sounds_go_and_the_sentence_stays_tidy() {
        for (said, typed) in [
            ("Um, I think so.", "I think so."),
            ("Uh, the, uh, parental leave.", "The parental leave."),
            ("Well what about uh peppers?", "Well what about peppers?"),
            ("I went home, uh.", "I went home."),
            (
                "I went home. Um, then I slept.",
                "I went home. Then I slept.",
            ),
            ("Send it to, um, Sam.", "Send it to Sam."),
            ("Is it, um? Yes.", "Is it? Yes."),
            ("um hello", "hello"),
            ("Um, iPhone sales are up.", "iPhone sales are up."),
            ("Uh, um, uh", ""),
        ] {
            assert_eq!(without_sounds(said, true), typed, "{said}");
        }
    }

    #[test]
    fn words_that_look_like_sounds_stay() {
        for text in [
            "Uh-huh.",
            "Uh-oh, that broke.",
            "Uh oh, it broke.",
            "uh huh.",
            "It's 5 mm wide.",
            "The ER was full.",
            "The UM campus",
            "Ha, good one.",
            "Ah, I see.",
            "Mm-hmm.",
            "Hmm.",
            "umbrella",
            "",
        ] {
            assert_eq!(without_sounds(text, true), text);
        }
    }

    #[test]
    fn a_word_in_another_language_stays() {
        let german = "Ich komme um acht Uhr.";
        assert_eq!(without_sounds(german, false), german);
        assert_eq!(without_sounds("Ich, uhm, komme.", false), "Ich, komme.");
    }

    #[test]
    fn scratch_that_removes_the_sentence_before_it() {
        for (said, typed) in [
            (
                "Send it Friday. Scratch that. Send it Monday.",
                "Send it Monday.",
            ),
            (
                "Hi there. Send it Friday / scratch that / send it Monday.",
                "Hi there. Send it Monday.",
            ),
            (
                "Hi there / Send it Friday / no wait, scratch that. Send it Monday.",
                "Hi there. Send it Monday.",
            ),
            ("Hi there. Send it Friday. Scratch that.", "Hi there."),
            ("Scratch that. Send it Monday.", "Send it Monday."),
            ("Send it Friday. Scratch that.", ""),
            (
                "Send it Friday. Scratch that. Send it Sunday. Scratch that. Send it Monday.",
                "Send it Monday.",
            ),
            (
                "Hi there. Send it Friday. Scratch that. Scratch that. Send it Monday.",
                "Hi there. Send it Monday.",
            ),
            (
                "Hi there. Send it Friday. No, wait. Scratch that. Send it Monday.",
                "Hi there. Send it Monday.",
            ),
            (
                "Hi there. Is it Friday? No. Scratch that. Yes.",
                "Hi there. Is it Friday? Yes.",
            ),
            (
                "Hi there. Is that okay? Um. Scratch that. Send it.",
                "Hi there. Send it.",
            ),
            (
                "Hi there. Ask Dr. Smith at 5 p.m. on Friday. Scratch that. Ask Sam.",
                "Hi there. Ask Sam.",
            ),
        ] {
            assert_eq!(scratch(said), typed, "{said}");
        }
    }

    #[test]
    fn scratch_that_stays_when_nothing_shows_where_sentences_start() {
        let text = "ask bob / book a room / scratch that / book two";
        assert_eq!(scratch(text), text.replace(" /", ""));
    }

    #[test]
    fn scratch_that_inside_a_sentence_stays() {
        for text in [
            "We should scratch that idea.",
            "We should scratch that.",
            "Can you scratch that off the list?",
            "Scratch that itch.",
            "He said scratch, that is all.",
        ] {
            assert_eq!(scratch(text), text);
        }
        assert_eq!(
            scratch("We should / scratch that idea."),
            "We should scratch that idea."
        );
    }

    #[test]
    fn only_filler_phrases_can_go_and_only_when_the_model_is_sure() {
        let text = "I like it, you know, a lot.";
        let all = |words: &[&str]| Some(vec![1.0; words.len()]);
        assert_eq!(judged(text, all), "I like it, a lot.");
        assert_eq!(
            judged(text, |_| Some(vec![0.0, 0.0, 0.0, 0.99, 0.98, 0.0, 0.0])),
            "I like it, a lot."
        );
        assert_eq!(judged("It was like ten.", all), "It was like ten.");
        assert_eq!(
            judged(text, |_| Some(vec![0.9, 0.97, 0.9, 0.99, 0.97, 0.9, 0.9])),
            text
        );
        assert_eq!(judged("Send it Monday.", all), "Send it Monday.");
        let question = "It's a lot, you know?";
        assert_eq!(judged(question, all), question);
    }

    #[test]
    fn a_useless_answer_changes_nothing() {
        let text = "I like it, you know, a lot.";
        assert_eq!(judged(text, |_| None), text);
        assert_eq!(judged(text, |_| Some(vec![1.0; 3])), text);
        assert_eq!(
            judged(text, |words| Some(vec![f32::NAN; words.len()])),
            text
        );
    }
}
