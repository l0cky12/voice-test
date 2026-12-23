//! The Unix socket a desktop shortcut uses to control the running app.

use std::{
    fmt::Display,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::NAME;

const LONGEST_COMMAND: u64 = 64;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(1);

pub enum Request {
    Toggle,
    Status,
    Settings,
}

enum Command {
    Request(Request),
    Quit,
}

impl Command {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "toggle" => Some(Self::Request(Request::Toggle)),
            "status" => Some(Self::Request(Request::Status)),
            "settings" => Some(Self::Request(Request::Settings)),
            "quit" => Some(Self::Quit),
            _ => None,
        }
    }
}

pub fn is_running(runtime_dir: &Path) -> bool {
    UnixStream::connect(socket_path(runtime_dir)).is_ok()
}

/// Sends a command to the running app and returns its reply.
pub fn send(runtime_dir: &Path, command: &str) -> Result<String, String> {
    if Command::parse(command).is_none() {
        return Err("unknown command. Use toggle, status, settings or quit".into());
    }
    let mut stream = UnixStream::connect(socket_path(runtime_dir))
        .map_err(|_| format!("not running. Start {NAME} first"))?;
    let mut reply = String::new();
    writeln!(stream, "{command}")
        .and_then(|()| stream.read_to_string(&mut reply))
        .map_err(|error| format!("no reply: {error}"))?;
    Ok(reply.trim_end().into())
}

/// The one running copy of the app. The lock ends with the process, so a
/// socket file left by a crash never blocks the next start.
pub struct Instance {
    listener: UnixListener,
    _lock: File,
}

impl Instance {
    pub fn claim(runtime_dir: &Path) -> Result<Self, String> {
        let lock = File::create(runtime_dir.join(format!("{NAME}.lock")))
            .map_err(|error| format!("can't create the lock file: {error}"))?;
        lock.try_lock()
            .map_err(|_| String::from("already running"))?;
        let path = socket_path(runtime_dir);
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(path)
            .map_err(|error| format!("can't create the control socket: {error}"))?;
        Ok(Self {
            listener,
            _lock: lock,
        })
    }

    /// Answers commands until one of them is `quit`.
    pub fn serve<Reply: Display>(&self, answer: impl Fn(Request) -> Reply) {
        for stream in self.listener.incoming().flatten() {
            let Ok(word) = read_command(&stream) else {
                continue;
            };
            // A client that left without reading its reply is no problem.
            let reply = |text: &dyn Display| drop(writeln!(&stream, "{text}"));
            match Command::parse(&word) {
                Some(Command::Request(request)) => reply(&answer(request)),
                Some(Command::Quit) => return reply(&"quitting"),
                None => reply(&"unknown command"),
            }
        }
    }
}

fn read_command(stream: &UnixStream) -> io::Result<String> {
    stream.set_read_timeout(Some(CLIENT_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new(stream.take(LONGEST_COMMAND)).read_line(&mut line)?;
    Ok(line.trim_end().into())
}

fn socket_path(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join(format!("{NAME}.sock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn commands_get_their_replies_until_quit() {
        let dir = tempfile::tempdir().unwrap();
        let instance = Instance::claim(dir.path()).unwrap();
        let server = thread::spawn(move || {
            instance.serve(|request| match request {
                Request::Toggle => "listening",
                Request::Status => "idle",
                Request::Settings => "opening settings",
            })
        });
        assert_eq!(send(dir.path(), "toggle"), Ok("listening".into()));
        assert_eq!(send(dir.path(), "status"), Ok("idle".into()));
        assert!(send(dir.path(), "dance").is_err());
        assert_eq!(send(dir.path(), "quit"), Ok("quitting".into()));
        server.join().unwrap();
        assert!(send(dir.path(), "status").is_err());
    }

    #[test]
    fn a_second_copy_is_refused_while_the_first_runs() {
        let dir = tempfile::tempdir().unwrap();
        let first = Instance::claim(dir.path()).unwrap();
        assert!(Instance::claim(dir.path()).is_err());
        drop(first);
        assert!(dir.path().join(format!("{NAME}.sock")).exists());
        assert!(Instance::claim(dir.path()).is_ok());
    }
}
