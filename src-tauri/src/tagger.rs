//! Asks a small model which words are filler or corrected. It runs in a process of
//! its own, so a crash or a slow answer costs a dictation its cleanup and nothing
//! else. Words go through pipes and are never saved.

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
use serde::{Deserialize, Serialize};

use crate::{NAME, cleanup::Opinion};

/// The first argument that makes this program the model's process.
pub const COMMAND: &str = "judge-words";
/// The text is typed without the model's changes after this.
const ANSWER_TIME: Duration = Duration::from_millis(250);
/// More threads than this were no faster.
const THREADS: usize = 4;
/// The model was trained on this much at once.
const WINDOW_PIECES: usize = 256;

/// The models the user can pick from. Each was measured before it got on this list.
pub const MODELS: &[Choice] = &[Choice {
    id: "small",
    name: "Small",
    bytes: 14_000_000,
}];

#[derive(Serialize)]
pub struct Choice {
    /// Saved in the settings, and the folder that holds `model.onnx` and
    /// `tokenizer.json`.
    id: &'static str,
    name: &'static str,
    bytes: u64,
}

pub struct Tagger {
    folder: PathBuf,
    process: Mutex<Option<Process>>,
}

struct Process {
    model: PathBuf,
    child: Child,
    questions: Sender<String>,
    answers: Receiver<String>,
}

impl Tagger {
    /// `folder` has a folder for each of `MODELS`.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            process: Mutex::default(),
        }
    }

    /// Starts the model's process, unless it's already running.
    pub fn get_ready(&self, model: Option<&str>) {
        let known = MODELS.iter().find(|known| Some(known.id) == model);
        let model = known.map(|known| self.folder.join(known.id).join("model.onnx"));
        let mut process = self.process.lock().unwrap_or_else(PoisonError::into_inner);
        let is_ready = process.as_mut().is_some_and(|process| {
            Some(&process.model) == model.as_ref() && matches!(process.child.try_wait(), Ok(None))
        });
        if is_ready {
            return;
        }
        *process = model.and_then(|model| {
            Process::start(&model)
                .inspect_err(|error| eprintln!("{NAME}: cleanup model: {error}"))
                .ok()
        });
    }

    /// An opinion of each word in each passage, or `None` when there's no good
    /// answer in time.
    pub fn judge(&self, passages: &[&[&str]]) -> Option<Vec<Vec<Opinion>>> {
        let mut process = self.process.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = process.as_ref()?.ask(passages);
        if answer.is_none() {
            eprintln!("{NAME}: no usable answer from the cleanup model");
            if let Some(mut stuck) = process.take() {
                let _ = stuck.child.kill();
                // On a busy computer, the process can take longer to end than its
                // answer was allowed to.
                thread::spawn(move || drop(stuck));
            }
        }
        answer
    }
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

    fn ask(&self, passages: &[&[&str]]) -> Option<Vec<Vec<Opinion>>> {
        self.questions
            .send(serde_json::to_string(passages).ok()?)
            .ok()?;
        let answer = self.answers.recv_timeout(ANSWER_TIME).ok()?;
        let opinions: Vec<_> = serde_json::from_str(&answer).ok()?;
        answers(&opinions, passages).then_some(opinions)
    }
}

/// Whether there's a possible opinion of every word.
fn answers(opinions: &[Vec<Opinion>], passages: &[&[&str]]) -> bool {
    let is_possible = |word: &Opinion| (0.0..=1.0).contains(&word.filler);
    opinions.len() == passages.len()
        && opinions.iter().zip(passages).all(|(opinions, words)| {
            opinions.len() == words.len() && opinions.iter().all(is_possible)
        })
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The model's process. Reads a JSON list of passages per line, writes the opinions
/// of their words, and ends when the app closes the pipe.
pub fn serve() -> Result<(), Box<dyn Error>> {
    let model = std::env::args_os().nth(2).ok_or("no model file")?;
    let mut model = Model::load(Path::new(&model))?;
    for line in io::stdin().lines() {
        let passages: Vec<Vec<String>> = serde_json::from_str(&line?)?;
        let opinions = passages.iter().map(|words| model.judge(words));
        let opinions = opinions.collect::<Result<Vec<_>, _>>()?;
        println!("{}", serde_json::to_string(&opinions)?);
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

    fn judge(&mut self, words: &[String]) -> Result<Vec<Opinion>, Box<dyn Error>> {
        let mut opinions = Vec::with_capacity(words.len());
        while opinions.len() < words.len() {
            let mut ids = vec![self.pieces.start];
            let mut firsts = Vec::new();
            for word in &words[opinions.len()..] {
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
            if found.len() != 2 * ids.len() {
                return Err("this isn't a model that judges words".into());
            }
            opinions.extend(firsts.iter().map(|first| Opinion {
                filler: found[2 * first],
                replaced: found[2 * first + 1],
            }));
        }
        Ok(opinions)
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
    fn an_answer_has_a_possible_opinion_of_every_word() {
        let passages: &[&[&str]] = &[&["Hi", "there."], &["Bye."]];
        let word = |filler| Opinion {
            filler,
            replaced: -3.0,
        };
        assert!(answers(&[vec![word(0.0); 2], vec![word(1.0)]], passages));
        assert!(!answers(&[vec![word(0.0); 2]], passages));
        assert!(!answers(&[vec![word(0.0)], vec![word(0.0)]], passages));
        assert!(!answers(&[vec![word(0.0); 2], vec![word(1.5)]], passages));
        assert!(!answers(
            &[vec![word(0.0); 2], vec![word(f32::NAN)]],
            passages
        ));
    }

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
