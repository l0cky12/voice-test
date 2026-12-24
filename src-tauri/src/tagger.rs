//! Asks a small model which words are filler. It runs in a process of its own, so
//! a crash or a slow answer costs a dictation its cleanup and nothing else. Words
//! go through pipes and are never saved.

use std::{
    collections::HashMap,
    error::Error,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

use ort::{session::Session, value::TensorRef};
use serde::Deserialize;

use crate::NAME;

/// The first argument that makes this program the model's process.
pub const COMMAND: &str = "find-filler";
/// The text is typed without the model's changes after this.
const ANSWER_TIME: Duration = Duration::from_millis(250);
/// Loading takes about 0.1 s. A busy disk can take longer.
const CHECK_TIME: Duration = Duration::from_secs(10);
/// More threads than this were no faster.
const THREADS: usize = 4;
/// The model reads this much at once. It was trained on 256 pieces.
const WINDOW_WORDS: usize = 120;
const WINDOW_PIECES: usize = 256;

#[derive(Default)]
pub struct Tagger {
    process: Mutex<Option<Process>>,
}

struct Process {
    model: PathBuf,
    child: Child,
    questions: Sender<String>,
    answers: Receiver<String>,
}

impl Tagger {
    /// Starts the model's process, unless it's already running.
    pub fn get_ready(&self, model: Option<&Path>) {
        let mut process = self.process.lock().unwrap_or_else(PoisonError::into_inner);
        let is_ready = process.as_mut().is_some_and(|process| {
            Some(process.model.as_path()) == model && matches!(process.child.try_wait(), Ok(None))
        });
        if is_ready {
            return;
        }
        *process = model.and_then(|model| {
            Process::start(model)
                .inspect_err(|error| eprintln!("{NAME}: cleanup model: {error}"))
                .ok()
        });
    }

    /// The chance that each word is filler, or `None` when there's no good answer
    /// in time.
    pub fn judge(&self, words: &[&str]) -> Option<Vec<f32>> {
        let mut process = self.process.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = process.as_ref()?.ask(words, ANSWER_TIME);
        if answer.is_none() {
            eprintln!("{NAME}: no usable answer from the cleanup model");
            *process = None;
        }
        answer
    }
}

/// Tries a model that the user picked.
pub fn check(model: &Path) -> Result<(), String> {
    Process::start(model)
        .ok()
        .and_then(|process| process.ask(&["Hello"], CHECK_TIME))
        .map(drop)
        .ok_or_else(|| "This app can't use that file as a cleanup model.".into())
}

impl Process {
    fn start(model: &Path) -> io::Result<Self> {
        // Still this program after an update replaces its file.
        let mut child = Command::new("/proc/self/exe")
            .arg(COMMAND)
            .arg(model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let (questions, to_ask) = channel::<String>();
        let (answered, answers) = channel();
        // A stuck process blocks this thread and not the dictation.
        thread::spawn(move || {
            let mut lines = BufReader::new(output).lines();
            for question in to_ask {
                if writeln!(input, "{question}").is_err() {
                    return;
                }
                let Some(Ok(answer)) = lines.next() else {
                    return;
                };
                let _ = answered.send(answer);
            }
        });
        Ok(Self {
            model: model.into(),
            child,
            questions,
            answers,
        })
    }

    fn ask(&self, words: &[&str], time: Duration) -> Option<Vec<f32>> {
        self.questions
            .send(serde_json::to_string(words).ok()?)
            .ok()?;
        let answer = self.answers.recv_timeout(time).ok()?;
        let chances: Vec<f32> = serde_json::from_str(&answer).ok()?;
        let is_sound = chances.len() == words.len()
            && chances.iter().all(|chance| (0.0..=1.0).contains(chance));
        is_sound.then_some(chances)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The model's process. Reads a JSON list of words per line, writes a list of
/// chances, and ends when the app closes the pipe.
pub fn serve() -> Result<(), Box<dyn Error>> {
    let model = std::env::args_os().nth(2).ok_or("no model file")?;
    let mut model = Model::load(Path::new(&model))?;
    for line in io::stdin().lines() {
        let words: Vec<String> = serde_json::from_str(&line?)?;
        println!("{}", serde_json::to_string(&model.judge(&words)?)?);
    }
    Ok(())
}

struct Model {
    session: Session,
    pieces: Pieces,
}

impl Model {
    /// `tokenizer.json` has to be next to the model.
    fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        let environment = ort::init().build()?;
        Ok(Self {
            pieces: Pieces::load(&path.with_file_name("tokenizer.json"))?,
            session: Session::builder(&environment)?
                .with_intra_threads(THREADS)?
                .with_intra_op_spinning(false)?
                .commit_from_file(path)?,
        })
    }

    fn judge(&mut self, words: &[String]) -> Result<Vec<f32>, Box<dyn Error>> {
        let mut chances = Vec::with_capacity(words.len());
        while chances.len() < words.len() {
            let mut ids = vec![self.pieces.start];
            let mut firsts = Vec::new();
            for word in words[chances.len()..].iter().take(WINDOW_WORDS) {
                let pieces = self.pieces.of(word);
                if !firsts.is_empty() && ids.len() + pieces.len() >= WINDOW_PIECES {
                    break;
                }
                firsts.push(ids.len());
                ids.extend(pieces);
            }
            ids.truncate(WINDOW_PIECES - 1);
            ids.push(self.pieces.end);
            let input = TensorRef::from_array_view(([1, ids.len()], &*ids))?;
            let output = self.session.run(ort::inputs![input])?;
            let (_, found) = output[0].try_extract_tensor::<f32>()?;
            if found.len() != ids.len() {
                return Err("this isn't a model that judges words".into());
            }
            chances.extend(firsts.iter().map(|first| found[*first]));
        }
        Ok(chances)
    }
}

/// Splits words the way BERT models expect: lowercase, marks apart, then the
/// longest pieces in the vocabulary.
struct Pieces {
    vocabulary: HashMap<String, i64>,
    start: i64,
    end: i64,
    unknown: i64,
}

impl Pieces {
    fn load(file: &Path) -> Result<Self, Box<dyn Error>> {
        #[derive(Deserialize)]
        struct Tokenizer {
            model: Vocabulary,
        }
        #[derive(Deserialize)]
        struct Vocabulary {
            vocab: HashMap<String, i64>,
        }
        let tokenizer: Tokenizer = serde_json::from_reader(BufReader::new(File::open(file)?))?;
        Self::new(tokenizer.model.vocab).ok_or_else(|| "the vocabulary has no [CLS]".into())
    }

    fn new(vocabulary: HashMap<String, i64>) -> Option<Self> {
        Some(Self {
            start: *vocabulary.get("[CLS]")?,
            end: *vocabulary.get("[SEP]")?,
            unknown: *vocabulary.get("[UNK]")?,
            vocabulary,
        })
    }

    fn of(&self, word: &str) -> Vec<i64> {
        let word = word.to_lowercase();
        let mut ids = Vec::new();
        for part in word.split_inclusive(|letter: char| !letter.is_alphanumeric()) {
            let mark = part.char_indices().next_back();
            let mark = mark.filter(|(_, letter)| !letter.is_alphanumeric());
            let (letters, mark) = part.split_at(mark.map_or(part.len(), |(at, _)| at));
            for run in [letters, mark] {
                if !run.is_empty() {
                    ids.extend(self.of_run(run).unwrap_or_else(|| vec![self.unknown]));
                }
            }
        }
        if ids.is_empty() {
            ids.push(self.unknown);
        }
        ids
    }

    fn of_run(&self, run: &str) -> Option<Vec<i64>> {
        let mut ids = Vec::new();
        let mut rest = run.to_string();
        while !rest.is_empty() && rest != "##" {
            let (end, id) = rest
                .char_indices()
                .map(|(at, letter)| at + letter.len_utf8())
                .rev()
                .find_map(|end| Some((end, *self.vocabulary.get(&rest[..end])?)))
                .filter(|(end, _)| ids.is_empty() || *end > 2)?;
            ids.push(id);
            rest = format!("##{}", &rest[end..]);
        }
        Some(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_into_the_longest_known_pieces() {
        let vocabulary = [
            "[CLS]", "[SEP]", "[UNK]", "un", "##want", "##ed", "it", "'", "s", ",",
        ];
        let ids = vocabulary.iter().zip(0..);
        let pieces = Pieces::new(ids.map(|(word, id)| (word.to_string(), id)).collect()).unwrap();
        assert_eq!(pieces.of("Unwanted,"), [3, 4, 5, 9]);
        assert_eq!(pieces.of("it's"), [6, 7, 8]);
        assert_eq!(pieces.of("unwantedly"), [2]);
        assert_eq!(pieces.of("€"), [2]);
    }
}
