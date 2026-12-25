//! Takes filler, corrected words and cancelled sentences out of the finished text.
//! It only drops words: the ones that stay change in capitals and marks, never in
//! letters.

use std::{ops::Range, time::Duration};

use serde::{Deserialize, Serialize};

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
    /// Positions in the heard text of the words that the speaker took back.
    pub cancelled: Vec<usize>,
}

/// What the model thinks of a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Opinion {
    /// The chance that it's filler.
    pub filler: f32,
    /// Above zero when what follows the next correction seems to replace it.
    pub replaced: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    Stays,
    Filler,
    /// In a whole sentence that "scratch that" cancels.
    Cancelled,
    /// Replaced by what follows it, in the middle of a sentence too.
    Corrected,
}

impl Fate {
    fn is_taken_back(self) -> bool {
        matches!(self, Self::Cancelled | Self::Corrected)
    }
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

/// People correct themselves with these: "Friday, no, Saturday". Most uses of them
/// aren't corrections, so the model judges each one.
const CORRECTIONS: &[&[&str]] = &[
    &["no"],
    &["wait"],
    &["sorry"],
    &["actually"],
    &["correction"],
    &["i", "mean"],
    &["i", "meant"],
    &["hang", "on"],
    &["hold", "on"],
    &["make", "that"],
    &["or", "rather"],
    &["scratch", "that"],
    &["let", "me", "rephrase", "that"],
    &["let", "me", "rephrase"],
    &["let", "me", "start", "over"],
];
/// Only corrections with one of these can take back a finished sentence.
const TAKES_BACK: &[&[&str]] = &[&["scratch", "that"], &["rephrase"], &["start", "over"]];
/// A sentence with one of these goes with the one before it.
const ADDS: &[&[&str]] = &[
    &["too"],
    &["also"],
    &["as", "well"],
    &["first"],
    &["either"],
    &["another"],
];
/// The end of a sentence that starts with one of these isn't a sentence of its own.
const STARTS_A_PART: &[&str] = &[
    "a", "an", "the", "to", "of", "in", "on", "at", "for", "with", "from", "by", "my", "your",
    "his", "her", "its", "our", "their", "until", "before", "after", "about", "into",
];
/// "Scratch that" goes on with these even without a comma: "Scratch that. I meant Monday."
const GOES_ON: &[&[&str]] = &[
    &["i", "mean"],
    &["i", "meant"],
    &["actually"],
    &["or", "rather"],
];

/// Said around corrections: "oh wait, no".
const AROUND_CORRECTIONS: &[&str] = &["oh", "well", "oops"];
/// How far back a correction can reach, in words.
const REACH: usize = 60;
/// The model reads this many words at once, and at least `CONTEXT` after the ones
/// it judges.
const PASSAGE: usize = 120;
const CONTEXT: usize = 30;
const SURE_OF_CORRECTION: f32 = 0.98;
/// "Scratch that" always takes something back, so this only has to be likely.
const SURE_OF_EXTENT: f32 = 0.7;

/// Words said on the way into "scratch that": "no, wait, scratch that".
const LEAD_IN: &[&str] = &[
    "no", "wait", "actually", "oh", "um", "uh", "okay", "ok", "sorry", "well",
];
/// These can also be an answer: "Is it Friday? No. Scratch that."
const ANSWERS: &[&str] = &["no", "okay", "ok"];
const GREETINGS: &[&[&str]] = &[
    &["hey"],
    &["hi"],
    &["hello"],
    &["dear"],
    &["good", "morning"],
    &["good", "afternoon"],
    &["good", "evening"],
];
/// The most words in the name after a greeting.
const NAME: usize = 3;

/// The full stop after these doesn't end a sentence.
const TITLES: &[&str] = &["mr", "mrs", "ms", "dr", "prof"];
/// "Scratch that" counts when a pause this long, or the end of a sentence, is on
/// both sides of it.
const PAUSE_AROUND: Duration = Duration::from_millis(400);
/// A capital after a pause this long starts a sentence that lacks its full stop.
const PAUSE_BETWEEN: Duration = Duration::from_millis(300);

/// `judge` gives the model's opinion of each word in some passages, or nothing when
/// it can't tell in time.
pub fn clean(
    heard: &Heard,
    choices: &Cleanup,
    judge: impl FnOnce(&[&[&str]]) -> Option<Vec<Vec<Opinion>>>,
) -> Cleaned {
    let heard_words: Vec<_> = heard.text.split_whitespace().collect();
    let sounds = if choices.sounds {
        sounds(&heard_words, heard.english)
    } else {
        vec![Fate::Stays; heard_words.len()]
    };
    let text = without(&heard_words, &sounds, heard.english);
    if !heard.english {
        return Cleaned {
            text,
            cancelled: Vec::new(),
        };
    }
    let words: Vec<_> = text.split_whitespace().collect();
    let pauses = without_sounds(&heard.pauses, &sounds);

    let commands = if choices.scratch {
        commands(&words, &pauses)
    } else {
        Vec::new()
    };
    let (mut corrections, mut phrases) = (Vec::new(), Vec::new());
    if choices.model.is_some() {
        phrases = self::phrases(&words);
        corrections = self::corrections(&words);
        corrections.retain(|correction| {
            !is_scratch(&words[correction.clone()])
                || choices.scratch
                    && (is_set_off(&words, correction) || is_command(&commands, correction))
        });
    }
    let judged = Judged::ask(&words, [&*corrections, &*phrases].concat(), judge);

    let mut fates = vec![Fate::Stays; words.len()];
    for phrase in phrases {
        let opinions = judged.of(&phrase);
        if !opinions.is_empty() && opinions.iter().all(|word| word.filler >= SURE) {
            fates[phrase].fill(Fate::Filler);
        }
    }
    let mut floor = 0;
    for command in &commands {
        let chosen = corrections
            .iter()
            .find(|correction| ends_in(command, correction))
            .and_then(|correction| {
                let start = judged.start(correction, SURE_OF_EXTENT)?;
                let start = start.min(command.start).max(floor);
                Some(start..end_of(command, correction, start, &words)?)
            });
        let (gone, fate) = if let Some(gone) = chosen {
            (gone, Fate::Corrected)
        } else if let Some(start) = sentence_before(&words, &pauses, command, floor) {
            (start..command.end, Fate::Cancelled)
        } else {
            continue;
        };
        if gone.start == floor {
            floor = gone.end;
        }
        fates[gone].fill(fate);
    }
    for correction in corrections {
        if !is_command(&commands, &correction)
            && let Some(start) = judged.start(&correction, SURE_OF_CORRECTION)
            && !may_add(&words, start, &correction)
        {
            fates[start..correction.end].fill(Fate::Corrected);
        }
    }
    Cleaned {
        text: without(&words, &fates, heard.english),
        cancelled: cancelled(&sounds, &fates),
    }
}

/// The pauses, counted in the words that stay.
fn without_sounds(pauses: &[Pause], sounds: &[Fate]) -> Vec<Pause> {
    let mut stayed = vec![0];
    stayed.extend(sounds.iter().scan(0, |count, fate| {
        *count += usize::from(*fate == Fate::Stays);
        Some(*count)
    }));
    let moved = pauses.iter().filter_map(|pause| {
        let after = *stayed.get(pause.after)?;
        Some(Pause { after, ..*pause })
    });
    moved.collect()
}

/// The model's opinions, by passage.
struct Judged {
    passages: Vec<(Range<usize>, Vec<Opinion>)>,
    /// The text without its greeting. With "Hey Sam," in front, the model is wrong
    /// about far more of the same sentences.
    text: Range<usize>,
}

impl Judged {
    fn ask(
        words: &[&str],
        mut spots: Vec<Range<usize>>,
        judge: impl FnOnce(&[&[&str]]) -> Option<Vec<Vec<Opinion>>>,
    ) -> Self {
        spots.sort_by_key(|spot| spot.start);
        let text = greeting(words)..words.len();
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for spot in spots {
            let needed = around(&spot, &text);
            if !ranges.last().is_some_and(|last| is_in(&needed, last)) {
                ranges.push(needed.start..words.len().min(needed.start + PASSAGE));
            }
        }
        let passages: Vec<_> = ranges.iter().map(|range| &words[range.clone()]).collect();
        let opinions = if passages.is_empty() {
            None
        } else {
            judge(&passages)
        };
        Self {
            passages: ranges
                .into_iter()
                .zip(opinions.unwrap_or_default())
                .collect(),
            text,
        }
    }

    /// The opinions of these words and of what they can take back, ending with the
    /// last of the words. Empty without an answer.
    fn up_to(&self, spot: &Range<usize>) -> &[Opinion] {
        let needed = around(spot, &self.text);
        let passage = self
            .passages
            .iter()
            .find(|(range, _)| is_in(&needed, range));
        passage.map_or(&[], |(range, opinions)| {
            &opinions[needed.start - range.start..spot.end - range.start]
        })
    }

    fn of(&self, spot: &Range<usize>) -> &[Opinion] {
        let opinions = self.up_to(spot);
        &opinions[opinions.len().saturating_sub(spot.len())..]
    }

    /// Where the words that this correction takes back start, when the model is at
    /// least this sure of it. Each start scores the sum of its words, and taking
    /// nothing back scores zero.
    fn start(&self, correction: &Range<usize>, sure: f32) -> Option<usize> {
        let opinions = self.up_to(correction);
        let (before, phrase) =
            opinions.split_at_checked(opinions.len().checked_sub(correction.len())?)?;
        let mut score: f32 = phrase.iter().map(|word| word.replaced).sum();
        let scores: Vec<f32> = before
            .iter()
            .rev()
            .map(|word| {
                score += word.replaced;
                score
            })
            .collect();
        let (words_back, best) = (1..).zip(&scores).max_by(|a, b| a.1.total_cmp(b.1))?;
        let all: f32 = scores.iter().map(|score| (score - best).exp()).sum();
        let chance = 1.0 / (all + (-best).exp());
        (chance >= sure).then(|| correction.start - words_back)
    }
}

/// The words the model has to see to judge these.
fn around(spot: &Range<usize>, text: &Range<usize>) -> Range<usize> {
    // "Dear Simon, sorry, hi Simon" corrects the greeting.
    let first = if spot.start > text.start {
        text.start
    } else {
        0
    };
    first.max(spot.start.saturating_sub(REACH))..text.end.min(spot.end + CONTEXT)
}

fn is_in(inner: &Range<usize>, outer: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn is_command(commands: &[Range<usize>], correction: &Range<usize>) -> bool {
    commands.iter().any(|command| ends_in(command, correction))
}

/// Whether the correction has a mark on both sides: "to Paul, scratch that, Peter".
fn is_set_off(words: &[&str], correction: &Range<usize>) -> bool {
    let ends_in_mark = |word: &str| word.ends_with([',', '.', '!', '?', ';', ':']);
    ends_in_mark(words[correction.start - 1]) && ends_in_mark(words[correction.end - 1])
}

/// Whether the "scratch that" of this command is part of the correction.
fn ends_in(command: &Range<usize>, correction: &Range<usize>) -> bool {
    is_in(&(command.end - 2..command.end), correction)
}

/// Where the words that go with this command end. The correction can go on after it:
/// "to Bob on Friday. Scratch that. No, Monday." `None` when what goes on isn't a
/// correction, as in "Scratch that. Hold on to it."
fn end_of(
    command: &Range<usize>,
    correction: &Range<usize>,
    start: usize,
    words: &[&str],
) -> Option<usize> {
    if correction.end == command.end || starts_a_sentence(words, start) || start == greeting(words)
    {
        return Some(command.end);
    }
    let after: Vec<_> = words[command.end..correction.end]
        .iter()
        .map(|word| bare(word))
        .collect();
    let goes_on = words[correction.end - 1].ends_with(',')
        || (0..after.len()).any(|at| {
            length_at(&after, at, GOES_ON).is_some_and(|length| at + length == after.len())
        });
    goes_on.then_some(correction.end)
}

/// Whether the sentence after the correction may add to the words before it: "Send Bob
/// the file. Wait, send him the link too." The model is as sure of these as of real
/// corrections.
fn may_add(words: &[&str], start: usize, correction: &Range<usize>) -> bool {
    let has = |words: &[&str], phrases| {
        let bare: Vec<_> = words.iter().map(|word| bare(word)).collect();
        (0..bare.len()).any(|at| length_at(&bare, at, phrases).is_some())
    };
    let after = &words[correction.end..];
    let next = after.split_inclusive(|word| ends_sentence(word)).next();
    let is_after_a_sentence = starts_a_sentence(words, correction.start);
    let has_a_finished_sentence = is_after_a_sentence && !is_part(words, start..correction.start)
        || (start + 1..correction.start).any(|at| starts_a_sentence(words, at));
    !has(&words[correction.clone()], TAKES_BACK)
        && (has_a_finished_sentence || next.is_some_and(|next| has(next, ADDS)))
}

/// Whether these words, up to the end of a sentence, are only a part of it: "on Friday"
/// but not "Please [close the door]".
fn is_part(words: &[&str], end: Range<usize>) -> bool {
    !starts_a_sentence(words, end.start)
        && end.start != greeting(words)
        && !words[end.start - 1].ends_with(',')
        && (end.len() == 1 || STARTS_A_PART.contains(&bare(words[end.start]).as_str()))
}

fn starts_a_sentence(words: &[&str], at: usize) -> bool {
    if at == 0 {
        return true;
    }
    let before = words[at - 1];
    // "Dr. Smith" and "5 p.m. on Friday" go on after the full stop.
    let goes_on = before.ends_with('.')
        && (TITLES.contains(&bare(before).as_str()) || words[at].starts_with(char::is_lowercase));
    ends_sentence(before) && !goes_on
}

/// How many words greet someone at the start: "Hey Sam," or only the "Hey" of "Hey Sam
/// the meeting", where nothing shows where the name ends.
fn greeting(words: &[&str]) -> usize {
    let first: Vec<_> = words.iter().take(2).map(|word| bare(word)).collect();
    let Some(hello) = length_at(&first, 0, GREETINGS) else {
        return 0;
    };
    let ends = |word: &str| {
        word.ends_with(',') || ends_sentence(word) && !TITLES.contains(&bare(word).as_str())
    };
    let mark = words[hello - 1..]
        .iter()
        .take(NAME + 1)
        .position(|word| ends(word));
    hello + mark.unwrap_or(0)
}

/// The positions in the heard text of what was taken back, with the sounds inside it.
fn cancelled(sounds: &[Fate], fates: &[Fate]) -> Vec<usize> {
    let mut cancelled = Vec::new();
    let mut sounds_since = Vec::new();
    let mut fates = fates.iter();
    let mut was_taken_back = false;
    for (at, sound) in sounds.iter().enumerate() {
        if *sound != Fate::Stays {
            sounds_since.push(at);
            continue;
        }
        let is_taken_back = fates.next().is_some_and(|fate| fate.is_taken_back());
        if is_taken_back && was_taken_back {
            cancelled.append(&mut sounds_since);
        }
        sounds_since.clear();
        if is_taken_back {
            cancelled.push(at);
        }
        was_taken_back = is_taken_back;
    }
    cancelled
}

/// Finds each "scratch that" said on its own, with the words that lead into it.
fn commands(words: &[&str], pauses: &[Pause]) -> Vec<Range<usize>> {
    let pause_at = |word| has_pause(pauses, word, PAUSE_AROUND);
    let mut found = Vec::new();
    for phrase in 0..words.len().saturating_sub(1) {
        let end = phrase + 2;
        let said = bare(words[phrase]) == "scratch"
            && bare(words[phrase + 1]) == "that"
            && !words[phrase].ends_with(['.', '?', '!', ',']);
        if !said {
            continue;
        }
        let mut lead = phrase;
        while lead > 0
            && !ends_sentence(words[lead - 1])
            && LEAD_IN.contains(&bare(words[lead - 1]).as_str())
        {
            lead -= 1;
        }
        let before =
            lead == 0 || ends_sentence(words[lead - 1]) || pause_at(lead) || pause_at(phrase);
        let after = end == words.len() || ends_sentence(words[end - 1]) || pause_at(end);
        if before && after {
            found.push(lead..end);
        }
    }
    found
}

/// Where the sentence before a command starts. `None` when nothing in the text shows
/// where sentences start.
fn sentence_before(
    words: &[&str],
    pauses: &[Pause],
    command: &Range<usize>,
    floor: usize,
) -> Option<usize> {
    // Some speech models write no capitals and no marks.
    if !words
        .iter()
        .any(|word| word.starts_with(char::is_uppercase))
    {
        return None;
    }
    let sentence_starts = |word: usize| {
        starts_a_sentence(words, word)
            || has_pause(pauses, word, PAUSE_BETWEEN) && starts_with_a_capital(words[word])
    };
    let mut first = command.start;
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
    Some(first)
}

fn has_pause(pauses: &[Pause], word: usize, time: Duration) -> bool {
    pauses
        .iter()
        .any(|pause| pause.after == word && pause.time >= time)
}

/// A sentence with nothing to cancel in it, such as "No, wait."
fn leads_in(sentence: &[&str]) -> bool {
    let bare: Vec<_> = sentence.iter().map(|word| bare(word)).collect();
    bare.iter().all(|word| LEAD_IN.contains(&word.as_str()))
        && !bare.iter().all(|word| ANSWERS.contains(&word.as_str()))
}

fn sounds(words: &[&str], english: bool) -> Vec<Fate> {
    let mut fates: Vec<_> = words
        .iter()
        .map(|word| {
            if is_sound(word, english) {
                Fate::Filler
            } else {
                Fate::Stays
            }
        })
        .collect();
    for (at, pair) in words.windows(2).enumerate() {
        // Two words here, "uh oh" and "uh huh" mean something.
        if pair[0].eq_ignore_ascii_case("uh") && ["oh", "huh"].contains(&bare(pair[1]).as_str()) {
            fates[at] = Fate::Stays;
        }
    }
    fates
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

fn phrases(words: &[&str]) -> Vec<Range<usize>> {
    let bare: Vec<_> = words.iter().map(|word| bare(word)).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let end = at + length_at(&bare, at, PHRASES).unwrap_or(1);
        let is_whole = words[at..end - 1]
            .iter()
            .all(|word| !word.ends_with(['.', '?', '!', ',', ';']));
        // "When I say early, I mean five" needs its "I mean". Filler has a mark after it.
        let says_what_is_meant = bare[at] == "i" && !words[end - 1].ends_with([',', '.', ';', '!']);
        // "Just so you know, I'll be late." Filler has a comma before it: "So, you know, I left."
        let says_what_it_is_for =
            bare[at] == "you" && at > 0 && words[at - 1].to_lowercase() == "so";
        // Without the phrase, its question mark would move to the words before.
        let is_question = words[end - 1].ends_with('?');
        if end > at + 1 && is_whole && !is_question && !says_what_is_meant && !says_what_it_is_for {
            found.push(at..end);
        }
        at = end;
    }
    found
}

/// Finds the phrases that can correct what's before them: the longest runs of
/// `CORRECTIONS` with words on both sides.
fn corrections(words: &[&str]) -> Vec<Range<usize>> {
    let bare: Vec<_> = words.iter().map(|word| bare(word)).collect();
    let is_around = |at: usize| {
        bare.get(at)
            .is_some_and(|word| AROUND_CORRECTIONS.contains(&word.as_str()))
    };
    let length = |at| length_at(&bare, at, CORRECTIONS);
    let is_asked = |at: usize| words[at].ends_with('?');
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let Some(first) = length(at) else {
            at += 1;
            continue;
        };
        let (mut start, mut end) = (at, at + first);
        while !is_asked(end - 1)
            && let Some(more) =
                length(end).or_else(|| (is_around(end) && length(end + 1).is_some()).then_some(1))
        {
            end += more;
        }
        let floor = found.last().map_or(0, |last| last.end);
        // "It went well. Actually, it went really well."
        let ends_the_words_before =
            |at: usize| ends_sentence(words[at]) && !ends_sentence(words[at - 1]);
        while start > floor + 1 && is_around(start - 1) && !ends_the_words_before(start - 1) {
            start -= 1;
        }
        // "Is it Friday? No, Saturday." is an answer. "Scratch that" never is.
        let is_answer = start > 0 && is_asked(start - 1) && !is_scratch(&words[start..end]);
        if start > 0 && end < words.len() && !is_asked(end - 1) && !is_answer {
            found.push(start..end);
        }
        at = end;
    }
    found
}

/// How long the phrase at this word is, if there is one.
fn length_at(bare: &[String], at: usize, phrases: &[&[&str]]) -> Option<usize> {
    let phrase = phrases.iter().find(|phrase| {
        bare.get(at..at + phrase.len())
            .is_some_and(|words| words.iter().zip(**phrase).all(|(a, b)| a == b))
    });
    phrase.map(|phrase| phrase.len())
}

fn is_scratch(correction: &[&str]) -> bool {
    correction.iter().any(|word| bare(word) == "scratch")
}

/// Joins the words that stay. Capitals and full stops move to the neighbours of the
/// words that go, except the full stop in a correction: "Send it Friday. No,
/// Saturday" is one sentence.
fn without(words: &[&str], fates: &[Fate], english: bool) -> String {
    let mut text = String::new();
    let mut capital = false;
    let mut goes_on = false;
    for (word, fate) in words.iter().zip(fates) {
        if *fate == Fate::Stays {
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
            } else if goes_on
                && !is_name
                // The letter A keeps its capital: "a B, no, A".
                && word.len() > 1
                && NEVER_BEFORE_COMMA.contains(&word.to_lowercase().as_str())
            {
                text.extend(letters.by_ref().flat_map(char::to_lowercase));
            }
            (capital, goes_on) = (false, false);
            text.push_str(letters.as_str());
            continue;
        }
        if text.is_empty() || ends_sentence(&text) {
            capital |= word.starts_with(char::is_uppercase);
        } else if *fate != Fate::Corrected && ends_sentence(word) {
            text.truncate(text.trim_end_matches([',', ';', ':']).len());
            text.extend(word.chars().next_back());
        } else {
            goes_on = *fate == Fate::Corrected;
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
    fn said(said: &str) -> Heard {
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
        heard
    }

    fn scratch(text: &str) -> String {
        clean(&said(text), &only(|on| on.scratch = true), |_| None).text
    }

    fn with_model(on: &mut Cleanup) {
        on.model = Some("model".into());
    }

    fn judged(text: &str, judge: impl FnOnce(&[&[&str]]) -> Option<Vec<Vec<Opinion>>>) -> String {
        clean(&said(text), &only(with_model), judge).text
    }

    /// A model that thinks these words are filler with this chance.
    fn filler<'a>(
        words: &'a [&str],
        chance: f32,
    ) -> impl Fn(&[&[&str]]) -> Option<Vec<Vec<Opinion>>> + 'a {
        opinions(move |word| Opinion {
            filler: if words.contains(&word) { chance } else { 0.0 },
            replaced: -9.0,
        })
    }

    /// A model that thinks these words were replaced.
    fn replaced<'a>(words: &'a [&str]) -> impl Fn(&[&[&str]]) -> Option<Vec<Vec<Opinion>>> + 'a {
        opinions(|word| Opinion {
            filler: 0.0,
            replaced: if words.contains(&word) { 9.0 } else { -9.0 },
        })
    }

    fn opinions(of: impl Fn(&str) -> Opinion) -> impl Fn(&[&[&str]]) -> Option<Vec<Vec<Opinion>>> {
        move |passages| {
            let judge = |words: &&[&str]| words.iter().map(|word| of(&bare(word))).collect();
            Some(passages.iter().map(judge).collect())
        }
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
        let short = "I like it, a lot.";
        assert_eq!(judged(text, filler(&["you", "know"], 0.98)), short);
        assert_eq!(judged(text, filler(&["you", "know"], 0.97)), text);
        assert_eq!(judged(text, filler(&["you"], 1.0)), text);
        let mean = filler(&["i", "mean"], 1.0);
        assert_eq!(judged("I mean, it's a lot.", mean), "It's a lot.");
        for text in [
            "It was like ten.",
            "Send it Monday.",
            "It's a lot, you know?",
            "When I say early, I mean five.",
            "Just so you know, I'll be late.",
        ] {
            let all = opinions(|_| Opinion {
                filler: 1.0,
                replaced: -9.0,
            });
            assert_eq!(judged(text, all), text);
        }
    }

    #[test]
    fn a_correction_replaces_what_the_model_chose() {
        for (said, wrong, typed) in [
            (
                "Send it Friday, no, Saturday.",
                &["friday", "no"][..],
                "Send it Saturday.",
            ),
            (
                "Send it Friday. No, Saturday.",
                &["friday", "no"],
                "Send it Saturday.",
            ),
            (
                "Meet at, um, two, sorry, um, three.",
                &["two", "sorry"],
                "Meet at, um, um, three.",
            ),
            (
                "Send it on Friday. Oh wait, no. On Saturday.",
                &["on", "friday", "oh", "wait", "no"],
                "Send it on Saturday.",
            ),
            ("She got a B. No, A.", &["b", "no"], "She got a A."),
            (
                "Ask Sam. Call Bob, I mean, ask Ann.",
                &["call", "bob", "i", "mean"],
                "Ask Sam. Ask Ann.",
            ),
            (
                "It broke. Let me rephrase that, it stopped.",
                &["it", "broke", "let", "me", "rephrase", "that"],
                "It stopped.",
            ),
        ] {
            assert_eq!(judged(said, replaced(wrong)), typed, "{said}");
        }
    }

    #[test]
    fn a_correction_stays_when_the_model_is_not_sure() {
        for text in ["Send it Friday, no, Saturday.", "There is no wait today."] {
            assert_eq!(judged(text, replaced(&[])), text);
            let unsure = opinions(|_| Opinion {
                filler: 0.0,
                replaced: 0.1,
            });
            assert_eq!(judged(text, unsure), text);
        }
    }

    #[test]
    fn the_model_is_asked_only_about_phrases_that_can_correct() {
        for text in [
            "No, send it Friday.",
            "Send it Friday, no?",
            "Is it Friday? No, Saturday.",
            "Send it Friday, actually",
            "Send it Friday, scratch that, Saturday.",
            "Send it Friday.",
        ] {
            assert_eq!(judged(text, |_| panic!("{text}")), text);
        }
    }

    #[test]
    fn the_model_chooses_how_much_scratch_that_removes() {
        let both = only(|on| {
            on.scratch = true;
            with_model(on);
        });
        let heard = said("Hi. Send it to Bob / no, scratch that / to Ann.");
        let some = replaced(&["to", "bob", "no", "scratch", "that"]);
        assert_eq!(clean(&heard, &both, some).text, "Hi. Send it to Ann.");
        assert_eq!(clean(&heard, &both, |_| None).text, "Hi. To Ann.");
        assert_eq!(clean(&heard, &both, replaced(&[])).text, "Hi. To Ann.");
    }

    #[test]
    fn a_correction_after_scratch_that_goes_with_it() {
        let both = only(|on| {
            on.scratch = true;
            with_model(on);
        });
        for (text, wrong, typed) in [
            (
                "Send it to Bob on Friday. Scratch that. No, Monday.",
                &["friday", "scratch", "that", "no"][..],
                "Send it to Bob on Monday.",
            ),
            (
                "Send it to Bob on Friday. Scratch that. I meant Monday.",
                &["friday", "scratch", "that", "i", "meant"],
                "Send it to Bob on Monday.",
            ),
            (
                "Send it to Bob on Friday. Scratch that. I mean Monday.",
                &["friday", "scratch", "that", "i", "mean"],
                "Send it to Bob on Monday.",
            ),
            (
                "Send it to Bob. Scratch that. Hold on to it.",
                &["to", "bob", "scratch", "that", "hold", "on"],
                "Hold on to it.",
            ),
            (
                "Can you go? I can. Scratch that. No, I can't.",
                &["i", "can", "scratch", "that", "no"],
                "Can you go? No, I can't.",
            ),
        ] {
            let typed_now = clean(&said(text), &both, replaced(wrong)).text;
            assert_eq!(typed_now, typed, "{text}");
        }
    }

    #[test]
    fn a_sentence_that_the_next_one_adds_to_stays() {
        for text in [
            "Close the door. Wait, open the window.",
            "Hi. Close the door. Wait, open the window.",
            "Send Bob the file, wait, send Bob the link too.",
            "Send Bob the file, wait, send the link as well.",
        ] {
            let all = opinions(|word| Opinion {
                filler: 0.0,
                replaced: if word == "hi" { -99.0 } else { 9.0 },
            });
            assert_eq!(judged(text, all), text);
        }
        let all = replaced(&["send", "bob", "the", "file", "let", "me", "start", "over"]);
        let text = "Send Bob the file. Let me start over. Call Ann too.";
        assert_eq!(judged(text, all), "Call Ann too.");
    }

    #[test]
    fn a_finished_sentence_stays() {
        for text in [
            "Please close the door. Wait, open the window.",
            "Okay, close the door. Wait, open the window.",
            "Tomorrow we close the door. Wait, open the window.",
            "Hey the door is shut. Wait, open the window.",
            "The meeting went well. Actually, it went really well.",
            "I paid Ann. I paid Bob. No, Carl.",
        ] {
            let kept = ["please", "okay", "tomorrow", "hey"];
            let all = opinions(|word| Opinion {
                filler: 0.0,
                replaced: if kept.contains(&word) { -99.0 } else { 9.0 },
            });
            assert_eq!(judged(text, all), text);
        }
    }

    #[test]
    fn the_end_of_a_sentence_can_be_replaced() {
        for (text, wrong, typed) in [
            (
                "Send it to Bob on Friday. No, on Monday.",
                &["on", "friday", "no"][..],
                "Send it to Bob on Monday.",
            ),
            (
                "Send it to Dr. Smith. No, Jones.",
                &["smith", "no"],
                "Send it to Dr. Jones.",
            ),
            (
                "Meet me at 5 p.m. on Friday. No, Monday.",
                &["friday", "no"],
                "Meet me at 5 p.m. on Monday.",
            ),
        ] {
            assert_eq!(judged(text, replaced(wrong)), typed, "{text}");
        }
    }

    #[test]
    fn the_model_does_not_see_the_greeting() {
        for (text, seen) in [
            ("Hey Sam, send it Friday, no, Monday.", 5),
            ("Hi Dr. Lee, send it Friday, no, Monday.", 5),
            ("Good morning. Send it Friday, no, Monday.", 5),
            ("Hey Sam send it Friday, no, Monday.", 6),
            ("Send it Friday, no, Monday.", 5),
            ("Dear Simon, sorry, hi Simon.", 5),
        ] {
            let mut lengths = Vec::new();
            judged(text, |passages| {
                lengths = passages.iter().map(|words| words.len()).collect();
                None
            });
            assert_eq!(lengths, [seen], "{text}");
        }
        let all = opinions(|_| Opinion {
            filler: 0.0,
            replaced: 9.0,
        });
        let text = "Hey Sam, call Bob, no, email Ann.";
        assert_eq!(judged(text, all), "Hey Sam, email Ann.");
    }

    #[test]
    fn scratch_that_between_commas_needs_the_model_and_no_pause() {
        let both = only(|on| {
            on.scratch = true;
            with_model(on);
        });
        for (text, typed) in [
            ("Send it to Bob, scratch that, Ann.", "Send it to Ann."),
            (
                "The bob scratch that, he said.",
                "The bob scratch that, he said.",
            ),
        ] {
            let bob = replaced(&["bob", "scratch", "that"]);
            assert_eq!(clean(&said(text), &both, bob).text, typed);
            assert_eq!(clean(&said(text), &both, |_| None).text, text);
        }
    }

    #[test]
    fn a_long_text_is_judged_in_passages_around_each_correction() {
        let filling = "word ".repeat(400);
        let text = format!("{filling}Friday, no, Saturday {filling}Bob, sorry, Ann {filling}end.");
        let mut lengths = Vec::new();
        let typed = judged(&text, |passages| {
            lengths.extend(passages.iter().map(|words| words.len()));
            replaced(&["friday", "no", "bob", "sorry"])(passages)
        });
        assert_eq!(lengths, [PASSAGE, PASSAGE]);
        assert_eq!(
            typed,
            format!("{filling}Saturday {filling}Ann {filling}end.")
        );
    }

    #[test]
    fn the_words_taken_back_are_counted_in_the_heard_text() {
        let heard = said("Um, send it, uh, Friday, um, no, uh, Saturday.");
        let choices = only(|on| {
            on.sounds = true;
            with_model(on);
        });
        let cleaned = clean(&heard, &choices, replaced(&["friday", "no"]));
        assert_eq!(cleaned.text, "Send it, Saturday.");
        assert_eq!(cleaned.cancelled, [4, 5, 6]);
    }

    #[test]
    fn no_answer_changes_nothing() {
        let text = "I like it, you know, a lot, no, a bit.";
        assert_eq!(judged(text, |_| None), text);
    }
}
