//! How far behind an app is with what the desktop sent it.
//!
//! Hyprland closes an app's connection once about 1 MB waits there unread, and
//! the app dies with it. A long text typed into a busy window could do that.
//! The kernel knows how much is waiting in each socket (`man 7 sock_diag`).

use std::{collections::HashSet, fs, io, os::fd::OwnedFd};

use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, netlink, recv, send, socket_with,
};

const SOCK_DIAG_BY_FAMILY: u16 = 20;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const SHOW_NAME: u32 = 1;
const SHOW_PEER: u32 = 4;
const SHOW_QUEUE: u32 = 0x10;
const NAME: u16 = 0;
const PEER: u16 = 2;
const QUEUE: u16 = 4;

/// Sizes of `nlmsghdr`, `unix_diag_msg` and `nlattr`.
const HEADER: usize = 16;
const MESSAGE: usize = 16;
const ATTRIBUTE: usize = 4;

pub struct Backlog {
    kernel: OwnedFd,
}

/// An app's connections to the desktop, as socket inodes.
pub struct Connections(Vec<u32>);

#[derive(Default)]
struct Socket {
    inode: u32,
    name: Vec<u8>,
    peer: u32,
    unread: u32,
}

impl Backlog {
    pub fn new() -> io::Result<Self> {
        let kernel = socket_with(
            AddressFamily::NETLINK,
            SocketType::DGRAM,
            SocketFlags::CLOEXEC,
            Some(netlink::SOCK_DIAG),
        )?;
        Ok(Self { kernel })
    }

    /// The connections that process `pid` has to the desktop, whose socket is
    /// called `display`. `None` when they can't be found.
    pub fn connections(&self, pid: u32, display: &str) -> Option<Connections> {
        let theirs = socket_inodes(pid).ok()?;
        let sockets = self.ask(0, SHOW_NAME | SHOW_PEER).ok()?;
        // The desktop's end of a connection is the one with a name.
        let desktop: HashSet<_> = sockets
            .iter()
            .filter(|socket| {
                let name = socket.name.strip_suffix(b"\0").unwrap_or(&socket.name);
                name.rsplit(|byte| *byte == b'/').next() == Some(display.as_bytes())
            })
            .map(|socket| socket.inode)
            .collect();
        let found: Vec<_> = sockets
            .iter()
            .filter(|socket| theirs.contains(&socket.inode) && desktop.contains(&socket.peer))
            .map(|socket| socket.inode)
            .collect();
        (!found.is_empty()).then_some(Connections(found))
    }

    /// Bytes waiting in the fullest connection. A closed one has none.
    pub fn unread(&self, connections: &Connections) -> u32 {
        connections
            .0
            .iter()
            .filter_map(|inode| self.ask(*inode, SHOW_QUEUE).ok()?.first().map(|s| s.unread))
            .max()
            .unwrap_or(0)
    }

    /// Asks about one Unix socket, or about all of them when `inode` is 0.
    fn ask(&self, inode: u32, show: u32) -> io::Result<Vec<Socket>> {
        let all = inode == 0;
        let flags = NLM_F_REQUEST | if all { NLM_F_DUMP } else { 0 };
        let mut request = Vec::with_capacity(HEADER + 24);
        request.extend(40u32.to_ne_bytes());
        request.extend(SOCK_DIAG_BY_FAMILY.to_ne_bytes());
        request.extend(flags.to_ne_bytes());
        request.extend([0; 8]);
        request.extend([AddressFamily::UNIX.as_raw() as u8, 0, 0, 0]);
        // Sockets in any state, whatever their cookie.
        for field in [u32::MAX, inode, show, u32::MAX, u32::MAX] {
            request.extend(field.to_ne_bytes());
        }
        send(&self.kernel, &request, SendFlags::empty())?;

        let mut sockets = Vec::new();
        let mut buffer = vec![0; 1 << 16];
        loop {
            let (count, _) = recv(&self.kernel, buffer.as_mut_slice(), RecvFlags::empty())?;
            let mut rest = &buffer[..count];
            while let Some((kind, message, after)) = next_message(rest) {
                match kind {
                    NLMSG_DONE => return Ok(sockets),
                    NLMSG_ERROR => return Err(io::ErrorKind::NotFound.into()),
                    _ => sockets.extend(read_socket(message)),
                }
                rest = after;
            }
            if !all {
                return Ok(sockets);
            }
        }
    }
}

fn socket_inodes(pid: u32) -> io::Result<HashSet<u32>> {
    let files = fs::read_dir(format!("/proc/{pid}/fd"))?;
    Ok(files
        .flatten()
        .filter_map(|file| {
            let link = fs::read_link(file.path()).ok()?;
            let inode = link.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?;
            inode.parse().ok()
        })
        .collect())
}

/// Splits off the first netlink message: its type, its contents and the rest.
fn next_message(bytes: &[u8]) -> Option<(u16, &[u8], &[u8])> {
    let length = number(bytes, 0)? as usize;
    let message = bytes.get(HEADER..length)?;
    Some((
        short(bytes, 4)?,
        message,
        bytes.get(length.next_multiple_of(4)..).unwrap_or_default(),
    ))
}

fn read_socket(message: &[u8]) -> Option<Socket> {
    let mut socket = Socket {
        inode: number(message, 4)?,
        ..Socket::default()
    };
    let mut rest = message.get(MESSAGE..)?;
    while let Some(length) = short(rest, 0).map(usize::from) {
        let Some(value) = rest.get(ATTRIBUTE..length) else {
            break;
        };
        match short(rest, 2)? {
            NAME => socket.name = value.to_vec(),
            PEER => socket.peer = number(value, 0)?,
            QUEUE => socket.unread = number(value, 0)?,
            _ => {}
        }
        rest = rest.get(length.next_multiple_of(4)..).unwrap_or_default();
    }
    Some(socket)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        os::unix::net::{UnixListener, UnixStream},
        process,
    };

    use super::*;

    #[test]
    fn counts_what_an_app_has_not_read_from_the_desktop() {
        let folder = tempfile::tempdir().unwrap();
        let connect = |name| {
            let path = folder.path().join(name);
            let listener = UnixListener::bind(&path).unwrap();
            let app = UnixStream::connect(&path).unwrap();
            (app, listener.accept().unwrap().0)
        };
        let (mut app, mut desktop) = connect("wayland-test");
        let (_other_app, mut other) = connect("something-else");
        other.write_all(&[0; 500]).unwrap();

        let backlog = Backlog::new().unwrap();
        let find = |name| backlog.connections(process::id(), name);
        let connections = find("wayland-test").unwrap();
        assert_eq!(backlog.unread(&connections), 0);
        desktop.write_all(&[0; 300]).unwrap();
        assert_eq!(backlog.unread(&connections), 300);
        app.read_exact(&mut [0; 200]).unwrap();
        assert_eq!(backlog.unread(&connections), 100);

        drop(app);
        assert_eq!(backlog.unread(&connections), 0);
        assert!(find("no-such-desktop").is_none());
    }
}
