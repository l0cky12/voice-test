//! What only Hyprland needs.

use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, connect, socket_with};

use crate::NAME;

/// Typing goes on for a while, and Hyprland can be busy for a moment in it.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

const NOT_HYPRLAND: &str = "Typing only works in Hyprland, so nothing was typed.";
const NO_ANSWER: &str = "Hyprland didn't answer, so typing stopped.";
const REFUSED: &str = "Hyprland refused the typing, so it stopped.";

/// The Hyprland session that the app types into.
pub struct Session {
    socket: PathBuf,
    /// The name of the socket that apps connect to.
    pub display: String,
}

pub struct Reply {
    pub locked: bool,
    pub answer: String,
}

impl Session {
    /// With two sessions running, the variables could name one each, and then
    /// the text would go to the wrong one.
    pub fn current() -> Result<Self, &'static str> {
        Self::find().ok_or(NOT_HYPRLAND)
    }

    fn find() -> Option<Self> {
        let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
        let signature = env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let folder = fs::canonicalize(runtime.join("hypr").join(signature)).ok()?;
        let lock = fs::read_to_string(folder.join("hyprland.lock")).ok()?;
        let display = lock.lines().nth(1)?;
        let theirs = folder.ancestors().nth(2)?.join(display);
        // The variable holds a name or a full path, and `join` takes both.
        let ours = fs::canonicalize(runtime.join(env::var_os("WAYLAND_DISPLAY")?)).ok()?;
        (ours == theirs).then(|| Self {
            socket: folder.join(".socket.sock"),
            display: display.to_owned(),
        })
    }

    /// Runs a Lua script in Hyprland and returns the text it returns, and
    /// whether the screen is locked, which Lua can't tell. The script runs
    /// either way.
    ///
    /// Nothing else happens in Hyprland while a script runs. Hyprland splits a
    /// batch at semicolons, so the script can't have any. It only sends errors
    /// back from Lua, so the script's answer travels as one.
    pub fn ask(&self, script: &str) -> Result<Reply, &'static str> {
        let request = format!("[[BATCH]]/locked;/eval error((function()\n{script}\nend)(), 0)");
        let reply = send(&self.socket, &request).map_err(|error| {
            eprintln!("{NAME}: can't ask Hyprland: {error}");
            NO_ANSWER
        })?;
        let (locked, answer) = match reply.trim().split_once('\n') {
            Some(("true", answer)) => (true, answer),
            Some(("false", answer)) => (false, answer),
            _ => return Err(refused(&reply)),
        };
        let answer = answer.trim();
        Ok(Reply {
            locked,
            answer: answer.strip_prefix("error: ").unwrap_or(answer).to_owned(),
        })
    }
}

pub fn refused(reply: &str) -> &'static str {
    eprintln!("{NAME}: Hyprland refused: {reply}");
    REFUSED
}

/// Brings one of the app's own windows to the front. Hyprland ignores an app
/// that asks for this the usual way, unless `misc.focus_on_activate` is on.
/// Does nothing in other desktops.
pub fn bring_forward(title: &str) {
    let Ok(session) = Session::current() else {
        return;
    };
    let script = format!(
        r#"for _, window in ipairs(hl.get_windows()) do
  if window.pid == {} and window.title == "{title}" then
    hl.dispatch(hl.dsp.focus({{ window = "address:" .. window.address }}))
    hl.dispatch(hl.dsp.window.bring_to_top())
    return "done"
  end
end
return "no such window""#,
        std::process::id()
    );
    match session.ask(&script) {
        Ok(reply) if reply.answer != "done" => {
            eprintln!("{NAME}: can't bring {title} forward: {}", reply.answer);
        }
        _ => {}
    }
}

/// Sends one request and reads the reply, in `REPLY_TIMEOUT` at most.
fn send(socket: &Path, request: &str) -> io::Result<String> {
    let deadline = Instant::now() + REPLY_TIMEOUT;
    let mut stream = UnixStream::from(socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?);
    // Set before connecting, because connecting to a stuck Hyprland waits too.
    stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
    connect(&stream, &SocketAddrUnix::new(socket)?)?;
    stream.set_write_timeout(Some(time_left(deadline)?))?;
    stream.write_all(request.as_bytes())?;

    let mut reply = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        stream.set_read_timeout(Some(time_left(deadline)?))?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => reply.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    String::from_utf8(reply).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(left)
}
