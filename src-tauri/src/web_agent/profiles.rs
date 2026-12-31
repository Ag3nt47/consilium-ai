//! Reclaim only a Web Agent session whose owner has gone. A PID, a browser name or
//! a DevTools port can be reused. Check the launch token and exact profile on the
//! same connection used to ask Chromium to close, without signalling any process.

use super::socket::{self, Message};
use crate::chat_workspace::plain;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

const ROOT: &str = "web-agent";
const MARKER: &str = ".consilium-browser-v1";
const CLOSED: &str = "\nclosed";
// Chromium can publish DevToolsActivePort several seconds before the UI thread
// can answer. Keep a separate bounded wait for shutdown, after verification.
const VERIFY: Duration = Duration::from_secs(10);
const SHUTDOWN: Duration = Duration::from_secs(10);

pub(super) struct Profile {
    pub path: PathBuf,
    pub session: String,
    directory: same_file::Handle,
    lease: File,
    closed: bool,
}

fn uuid(text: &str) -> bool {
    Uuid::parse_str(text).is_ok_and(|id| id.to_string() == text)
}

fn small(file: &File) -> Option<String> {
    let mut text = String::new();
    file.take(257).read_to_string(&mut text).ok()?;
    (text.len() <= 256).then_some(text)
}

// remove_dir_all unlinks symlinks but would cross a nested mount. Refuse an
// unexpected directory tree before deleting its contents.
fn check_tree(path: &Path, remaining: usize) -> io::Result<()> {
    let depth = remaining.checked_sub(1).ok_or(io::ErrorKind::InvalidData)?;
    plain(path, true)?;
    for child in fs::read_dir(path)? {
        let child = child?;
        if child.file_type()?.is_dir() {
            check_tree(&child.path(), depth)?;
        }
    }
    Ok(())
}

async fn response(stream: &mut tokio::net::TcpStream) -> io::Result<Message> {
    let mut parts = Vec::new();
    loop {
        match socket::receive(stream, &mut parts).await? {
            Message::Ping(body) => socket::pong(stream, &body).await?,
            reply => return Ok(reply),
        }
    }
}

pub(super) fn endpoint(profile: &Path) -> Option<(u16, String)> {
    let file = profile.join("DevToolsActivePort");
    plain(&file, false).ok()?;
    let text = small(&File::open(file).ok()?)?;
    let mut lines = text.lines();
    let port = lines.next()?.parse::<u16>().ok()?;
    let path = lines.next()?;
    (port != 0 && uuid(path.strip_prefix("/devtools/browser/")?) && lines.next().is_none())
        .then(|| (port, path.to_owned()))
}

impl Profile {
    pub fn create(data: &Path) -> io::Result<Self> {
        fs::create_dir_all(data)?;
        let root = data.canonicalize()?.join(ROOT);
        fs::create_dir_all(&root)?;
        plain(&root, true)?;
        let id = Uuid::new_v4();
        let path = root.join(id.to_string());
        fs::create_dir(&path)?;
        plain(&path, true)?;
        let directory = same_file::Handle::from_path(&path)?;
        let mut lease = File::create_new(path.join(MARKER))?;
        lease.try_lock()?;
        let session = Uuid::new_v4().to_string();
        write!(lease, "{id} {session}")?;
        Ok(Self {
            path,
            session,
            directory,
            lease,
            closed: false,
        })
    }

    fn abandoned(path: PathBuf) -> Option<Self> {
        let id = path.file_name()?.to_str()?;
        if !uuid(id) {
            return None;
        }
        plain(&path, true).ok()?;
        let directory = same_file::Handle::from_path(&path).ok()?;
        let marker = path.join(MARKER);
        plain(&marker, false).ok()?;
        let lease = File::options().read(true).write(true).open(marker).ok()?;
        lease.try_lock().ok()?;
        let record = small(&lease)?;
        let closed = record.strip_suffix(CLOSED);
        let (saved_id, session) = closed.unwrap_or(&record).split_once(' ')?;
        if saved_id != id || !uuid(session) {
            return None;
        }
        Some(Self {
            path,
            session: session.to_owned(),
            directory,
            lease,
            closed: closed.is_some(),
        })
    }

    // The folder may have moved, been exchanged or become a link while Chrome ran.
    fn same_directory(&self) -> io::Result<bool> {
        plain(self.path.parent().ok_or(io::ErrorKind::InvalidInput)?, true)?;
        plain(&self.path, true)?;
        Ok(self.directory == same_file::Handle::from_path(&self.path)?)
    }

    fn still_owned(&self) -> io::Result<bool> {
        if !self.same_directory()? {
            return Ok(false);
        }
        let marker = self.path.join(MARKER);
        plain(&marker, false)?;
        Ok(same_file::Handle::from_file(self.lease.try_clone()?)?
            == same_file::Handle::from_path(marker)?)
    }

    // Preserve the lease until all other files are gone. A locked file on Windows
    // can leave a partial tree, so the next start must know the browser already quit.
    fn mark_closed(&mut self) -> io::Result<()> {
        if !self.still_owned()? {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if !self.closed {
            self.lease.write_all(CLOSED.as_bytes())?;
            self.lease.sync_data()?;
            self.closed = true;
        }
        Ok(())
    }

    fn clear_children(&self) -> io::Result<bool> {
        let mut empty = true;
        for child in fs::read_dir(&self.path)? {
            let child = child?;
            if child.file_name() == MARKER {
                continue;
            }
            empty = false;
            let path = child.path();
            let kind = child.file_type()?;
            if kind.is_dir() {
                check_tree(&path, 64)?;
                if !self.still_owned()? {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                fs::remove_dir_all(path)?;
            } else if kind.is_symlink() {
                // Chromium itself uses symlinks for singleton locks on Unix.
                fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))?;
            } else {
                fs::remove_file(path)?;
            }
        }
        Ok(empty)
    }

    fn finish(mut self) -> io::Result<()> {
        self.mark_closed()?;
        // Chrome may flush another file after closing its control socket. Keep
        // the lease through a quiet interval, restarting it after every write.
        let mut quiet = 0;
        for _ in 0..20 {
            if !self.still_owned()? {
                return Err(io::ErrorKind::InvalidData.into());
            }
            quiet = if self.clear_children().unwrap_or(false) {
                quiet + 1
            } else {
                0
            };
            if quiet >= 3 && self.still_owned()? {
                fs::remove_file(self.path.join(MARKER))?;
                drop(self.lease);
                let result = fs::remove_dir(&self.path);
                // A final write can race the very last empty check. Recreate a
                // closed marker only in the exact directory we still hold.
                if result.is_err()
                    && plain(&self.path, true).is_ok()
                    && self.directory == same_file::Handle::from_path(&self.path)?
                {
                    let id = self.path.file_name().ok_or(io::ErrorKind::InvalidData)?;
                    let mut record = File::create_new(self.path.join(MARKER))?;
                    write!(record, "{} {}{CLOSED}", id.to_string_lossy(), self.session)?;
                    record.sync_data()?;
                }
                return result;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    pub async fn remove(self) {
        if !matches!(
            tokio::task::spawn_blocking(move || self.finish()).await,
            Ok(Ok(()))
        ) {
            eprintln!("Web Agent profile cleanup was incomplete.");
        }
    }

    fn matches(&self, arguments: &[String]) -> bool {
        let only = |key: &str, value: &str| {
            let mut values = arguments.iter().filter_map(|arg| arg.strip_prefix(key));
            values.next() == Some(value) && values.next().is_none()
        };
        only("--consilium-web-agent=", &self.session)
            && only(
                "--user-data-dir=",
                &crate::worktree::plain(&self.path).to_string_lossy(),
            )
            && only("--remote-debugging-port=", "0")
            && arguments.iter().any(|arg| arg == "--enable-automation")
    }

    async fn verified_connection(&self) -> Option<tokio::net::TcpStream> {
        let (port, path) = endpoint(&self.path)?;
        let mut attempts = 0;
        let mut stream = loop {
            match socket::connect(port, &path).await {
                Ok(stream) => break stream,
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused && attempts < 2 => {
                    attempts += 1;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(_) => return None,
            }
        };
        let probe = json!({"id": 1, "method": "Browser.getBrowserCommandLine"});
        socket::send(&mut stream, &probe.to_string()).await.ok()?;
        let Message::Text(reply) = response(&mut stream).await.ok()? else {
            return None;
        };
        let reply: Value = serde_json::from_str(&reply).ok()?;
        let arguments: Vec<String> =
            serde_json::from_value(reply["result"]["arguments"].clone()).ok()?;
        if reply["id"] != 1 || !self.matches(&arguments) || !self.still_owned().ok()? {
            return None;
        }
        Some(stream)
    }

    async fn close_verified(mut stream: tokio::net::TcpStream) -> Option<()> {
        socket::send(&mut stream, r#"{"id":2,"method":"Browser.close"}"#)
            .await
            .ok()?;
        let Message::Text(reply) = response(&mut stream).await.ok()? else {
            return None;
        };
        let reply: Value = serde_json::from_str(&reply).ok()?;
        if reply["id"] != 2 || !reply["result"].is_object() {
            return None;
        }
        // Wait for the verified browser to disconnect before removing its files.
        match response(&mut stream).await {
            Ok(Message::Closed) => Some(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
                ) =>
            {
                Some(())
            }
            _ => None,
        }
    }

    async fn close(&self) -> bool {
        let Ok(Some(stream)) = tokio::time::timeout(VERIFY, self.verified_connection()).await
        else {
            #[cfg(test)]
            eprintln!("Browser recovery could not verify the launch.");
            return false;
        };
        let closed = matches!(
            tokio::time::timeout(SHUTDOWN, Self::close_verified(stream)).await,
            Ok(Some(()))
        );
        #[cfg(test)]
        if !closed {
            eprintln!("Verified browser did not confirm shutdown and disconnect.");
        }
        closed
    }
}

/// Called off the UI thread once at startup, even if the feature was switched off.
/// Earlier unmarked profiles and ambiguous sessions are deliberately left alone.
pub(crate) fn recover_profiles(data: &Path) {
    let Ok(data) = data.canonicalize() else {
        return;
    };
    let root = data.join(ROOT);
    if plain(&root, true).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async move {
        let started = std::time::Instant::now();
        for entry in entries.flatten() {
            if started.elapsed() >= Duration::from_secs(5) {
                break;
            }
            let Some(profile) = Profile::abandoned(entry.path()) else {
                continue;
            };
            if profile.closed || profile.close().await {
                if !profile.closed {
                    // A disconnected DevTools socket may precede browser shutdown.
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                profile.remove().await;
            }
        }
    });
}

#[cfg(test)]
#[path = "profiles_tests.rs"]
mod tests;
