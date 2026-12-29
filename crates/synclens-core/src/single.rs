//! Keeps one copy per user. The first holds a lock file and listens on a
//! socket in the runtime folder; a later one hands over its request and exits.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, thread};

use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::request::{FileRequest, is_action};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Show the window. Carries the launcher's Wayland token, if any.
    Activate(Option<String>),
    File(FileRequest),
}

/// Held for as long as the app runs.
pub struct Claim {
    // Unlocked by the kernel when the process ends, however it ends.
    _lock: File,
    listener: UnixListener,
}

/// A folder private to the user and cleared at logout.
pub fn runtime_dir() -> io::Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        && dir.is_absolute()
    {
        return Ok(dir);
    }
    let uid = fs::metadata("/proc/self")?.uid();
    let dir = env::temp_dir().join(format!("synclens-{uid}"));
    match DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let found = fs::symlink_metadata(&dir)?;
    if !found.is_dir() || found.uid() != uid || found.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!(
            "{} is not private",
            dir.display()
        )));
    }
    Ok(dir)
}

/// `None` when another copy is running.
pub fn claim(dir: &Path, id: &str) -> io::Result<Option<Claim>> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(format!("{id}.lock")))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(None),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    // With the lock held, a socket file is left over from a crash.
    let socket = dir.join(format!("{id}.socket"));
    let _ = fs::remove_file(&socket);
    Ok(Some(Claim {
        _lock: lock,
        listener: UnixListener::bind(socket)?,
    }))
}

impl Claim {
    /// Calls `received` from a background thread for each later launch.
    pub fn listen(&self, received: impl Fn(Message) + Send + 'static) -> io::Result<()> {
        let listener = self.listener.try_clone()?;
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A client that never finishes must not block later ones.
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    if let Some(message) = decode(&line) {
                        received(message);
                    }
                }
            }
        });
        Ok(())
    }
}

/// Passes this launch on to the running copy.
pub fn hand_over(dir: &Path, id: &str, request: Option<&FileRequest>) -> io::Result<()> {
    let socket = dir.join(format!("{id}.socket"));
    let mut stream = UnixStream::connect(&socket);
    // The first copy may still be starting and not listening yet.
    for _ in 0..10 {
        if stream.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(200));
        stream = UnixStream::connect(&socket);
    }
    let token = env::var("XDG_ACTIVATION_TOKEN").ok();
    stream?.write_all(encode(token.as_deref(), request).as_bytes())
}

fn encode(token: Option<&str>, request: Option<&FileRequest>) -> String {
    let mut text = "activate".to_owned();
    if let Some(token) = token.filter(|t| !t.is_empty() && !t.contains(char::is_whitespace)) {
        text += &format!(" {token}");
    }
    text.push('\n');
    // After the activation, so the request picks the window to show.
    if let Some(request) = request {
        let path = utf8_percent_encode(&request.path, NON_ALPHANUMERIC);
        text += &format!("file {} {path}\n", request.action);
    }
    text
}

fn decode(line: &str) -> Option<Message> {
    let mut parts = line.split_whitespace();
    match (parts.next()?, parts.next(), parts.next()) {
        ("activate", token, None) => Some(Message::Activate(token.map(str::to_owned))),
        ("file", Some(action), Some(path)) if is_action(action) => {
            Some(Message::File(FileRequest {
                action: action.to_owned(),
                path: percent_decode_str(path).decode_utf8_lossy().into_owned(),
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn second_copy_hands_over() {
        let dir = env::temp_dir().join(format!("synclens-single-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("t.socket"), "left over").unwrap();
        let first = claim(&dir, "t").unwrap().unwrap();
        assert!(claim(&dir, "t").unwrap().is_none());
        let (tx, rx) = mpsc::channel();
        first.listen(move |m| tx.send(m).unwrap()).unwrap();
        let request = FileRequest {
            action: "share".into(),
            path: "/a b/\u{e9}%\n".into(),
        };
        hand_over(&dir, "t", Some(&request)).unwrap();
        let wait = Duration::from_secs(5);
        assert!(matches!(rx.recv_timeout(wait), Ok(Message::Activate(_))));
        assert_eq!(rx.recv_timeout(wait), Ok(Message::File(request)));
        drop(first);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lines() {
        assert_eq!(encode(Some("tok"), None), "activate tok\n");
        assert_eq!(
            decode("activate tok"),
            Some(Message::Activate(Some("tok".into())))
        );
        assert_eq!(decode("file rm /x"), None);
        assert_eq!(decode(""), None);
    }
}
