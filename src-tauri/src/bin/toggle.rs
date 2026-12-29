//! What the shortcut runs. The app's own command line does the same, but takes
//! 30 ms to load the app's libraries before it can say a word.

use std::{
    env,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

const NAME: &str = env!("CARGO_PKG_NAME");
/// The app answers in under 1 ms, unless it's stuck.
const PATIENCE: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    match toggle() {
        Ok(reply) => {
            println!("{}", reply.trim_end());
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("{NAME}: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn toggle() -> Result<String, String> {
    let folder = env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR isn't set")?;
    let mut app = UnixStream::connect(PathBuf::from(folder).join(format!("{NAME}.sock")))
        .map_err(|_| format!("not running. Start {NAME} first"))?;
    let mut reply = String::new();
    app.set_read_timeout(Some(PATIENCE))
        .and_then(|()| app.write_all(b"toggle\n"))
        .and_then(|()| app.read_to_string(&mut reply))
        .map_err(|error| format!("no reply: {error}"))?;
    if reply.is_empty() {
        return Err("no reply".into());
    }
    Ok(reply)
}
