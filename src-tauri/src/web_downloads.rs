//! Files a web pane's page downloads. Every one asks the human where to save it.
//!
//! The web view has to be told at once where a download goes, so the file is received in a private
//! folder while the save dialog is open, as browsers do. It moves to the chosen place when it is
//! complete, and is deleted if the human cancels. It keeps its own file name there, so the web
//! view's own checks on risky file types still apply.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::webview::DownloadEvent;
use tauri::{AppHandle, Manager, Url, Webview};
use tauri_plugin_dialog::DialogExt;

/// Downloads at once, over all panes.
const MAX_RUNNING: usize = 4;
/// After a cancelled dialog the same page may not ask again at once, or it could hold the human in
/// an endless row of dialogs.
const QUIET: Duration = Duration::from_secs(10);
/// How long a refused download may still report its own failure.
const REFUSAL_REPORT: Duration = Duration::from_secs(2);

enum Choice {
    Waiting,
    Cancelled,
    Save(PathBuf),
}

struct Download {
    id: u64,
    pane: String,
    url: String,
    staged: PathBuf,
    choice: Choice,
    /// Whether the transfer succeeded, once it has ended.
    ended: Option<bool>,
    /// The pane was closed during the download, so its web view goes when the download is over.
    close_after: bool,
}

/// By web view label: a web view downloads one file at a time.
#[derive(Default)]
struct Downloads {
    running: HashMap<String, Download>,
    quiet: HashMap<String, Instant>,
    refused: Vec<(String, String, Instant)>,
    next: u64,
}

/// What is left to do once a download has both ended and been answered.
#[derive(Debug, PartialEq)]
enum Outcome {
    Move(PathBuf),
    Discard,
    Failed,
}

static DOWNLOADS: Mutex<Option<Downloads>> = Mutex::new(None);

fn with<T>(run: impl FnOnce(&mut Downloads) -> T) -> T {
    run(DOWNLOADS.lock().unwrap().get_or_insert_with(Downloads::default))
}

impl Downloads {
    fn begin(&mut self, label: &str, pane: &str, url: &str, now: Instant) -> Result<u64, &'static str> {
        let refusal = if self.running.contains_key(label) {
            Some("Another download from this page is not finished yet.")
        } else if self.running.len() >= MAX_RUNNING {
            Some("Too many downloads are running. Wait for one to finish.")
        } else if self.quiet.get(pane).is_some_and(|until| *until > now) {
            Some("You just cancelled a download from this page. Try again in a few seconds.")
        } else {
            None
        };
        if let Some(why) = refusal {
            self.refuse(label, url, now);
            return Err(why);
        }
        self.next += 1;
        self.running.insert(label.into(), Download {
            id: self.next, pane: pane.into(), url: url.into(), staged: PathBuf::new(), choice: Choice::Waiting, ended: None, close_after: false,
        });
        Ok(self.next)
    }

    fn refuse(&mut self, label: &str, url: &str, now: Instant) {
        self.refused.retain(|(_, _, at)| now.duration_since(*at) < REFUSAL_REPORT);
        self.refused.push((label.into(), url.into(), now));
    }

    /// The transfer is over. A refused download can report a failure too, which must not end a
    /// running one from the same address.
    fn ended(&mut self, label: &str, url: &str, success: bool, now: Instant) {
        if !success {
            let refused = self.refused.iter()
                .position(|(l, u, at)| l == label && u == url && now.duration_since(*at) < REFUSAL_REPORT);
            if let Some(refused) = refused {
                self.refused.remove(refused);
                return;
            }
        }
        if let Some(download) = self.running.get_mut(label).filter(|download| download.url == url) {
            download.ended = Some(success);
        }
    }

    fn answered(&mut self, label: &str, id: u64, choice: Choice, now: Instant) {
        let Some(download) = self.running.get_mut(label).filter(|download| download.id == id) else { return };
        if matches!(choice, Choice::Cancelled) {
            self.quiet.insert(download.pane.clone(), now + QUIET);
        }
        download.choice = choice;
    }

    /// Takes a download that needs nothing more from the page or the human. A failed one does not
    /// wait for the dialog, which may still be open.
    fn settle(&mut self, label: &str) -> Option<(Download, Outcome)> {
        let download = self.running.get(label)?;
        let outcome = match (&download.choice, download.ended?) {
            (Choice::Cancelled, _) => Outcome::Discard,
            (_, false) => Outcome::Failed,
            (Choice::Save(to), true) => Outcome::Move(to.clone()),
            (Choice::Waiting, true) => return None,
        };
        Some((self.running.remove(label)?, outcome))
    }
}

/// A plain file name, whatever the page suggested.
fn safe_name(suggested: &Path) -> String {
    let name: String = suggested.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
        .chars()
        // The direction marks can make "exe.txt" read as something it is not.
        .filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let name = name.trim().trim_matches('.').trim();
    if name.is_empty() {
        return "download".into();
    }
    if name.chars().count() <= 120 {
        return name.into();
    }
    // Shortened from the middle, so it keeps its type.
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if end.chars().count() <= 16 => (stem, format!(".{end}")),
        _ => (name, String::new()),
    };
    stem.chars().take(120 - end.chars().count()).chain(end.chars()).collect()
}

fn root() -> Option<PathBuf> {
    Some(crate::data_dir()?.join("web-downloads"))
}

/// Deletes what an earlier run left unfinished. Called before any page is open.
pub fn sweep() {
    if let Some(root) = root() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Marks a file as coming from the internet, so the system checks it before it is first opened.
fn mark_from_internet(file: &Path) {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let value = format!("0081;{now:x};Consilium;");
        // SAFETY: both strings end in a zero byte and the value is as long as it says. A mark
        // WebKit already made is kept.
        unsafe {
            libc::setxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, libc::XATTR_CREATE);
        }
    }
    #[cfg(windows)]
    {
        use std::io::Write;
        let mut stream = file.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        if let Ok(mut mark) = std::fs::OpenOptions::new().write(true).create_new(true).open(stream) {
            let _ = mark.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n");
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = file;
}

/// Moves a finished file to where the human chose. The dialog has already asked about replacing.
fn deliver(staged: &Path, to: &Path) -> io::Result<()> {
    mark_from_internet(staged);
    if std::fs::rename(staged, to).is_ok() {
        return Ok(());
    }
    // Another drive: copied beside the target first, so a failed copy never leaves half a file there.
    let beside = to.with_file_name(format!(".consilium-{}.part", uuid::Uuid::new_v4()));
    let copied = std::fs::copy(staged, &beside).and_then(|_| {
        mark_from_internet(&beside);
        std::fs::rename(&beside, to)
    });
    if copied.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    copied
}

fn finish(app: &AppHandle, label: &str) {
    let Some((download, outcome)) = with(|all| all.settle(label)) else { return };
    let (app, label) = (app.clone(), label.to_string());
    // Copying to another drive can take a while, and this may be the main thread.
    std::thread::spawn(move || {
        let name = download.staged.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (kind, detail) = match outcome {
            Outcome::Move(to) => match deliver(&download.staged, &to) {
                Ok(()) => ("saved", to.display().to_string()),
                Err(error) => ("download-failed", format!("{name}: {error}")),
            },
            Outcome::Discard => ("download-cancelled", name),
            Outcome::Failed => ("download-failed", format!("{name}: the download did not finish")),
        };
        if let Some(folder) = download.staged.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
        super::web_panes::tell(&app, &download.pane, kind, &detail);
        if let Some(view) = app.get_webview(&label) {
            // A window a page opened only to download something has nothing in it.
            let empty = label.starts_with(super::web_panes::POPUP_PREFIX) && view.url().is_ok_and(|url| url.as_str() == "about:blank");
            if download.close_after || empty {
                let _ = view.close();
            }
        }
    });
}

fn may_download(url: &Url) -> bool {
    url.scheme() == "data" || (url.scheme() != "about" && super::web_panes::may_open(url))
}

fn requested(view: &Webview, pane: &str, url: &Url, destination: &mut PathBuf) -> Result<(), String> {
    let (app, label) = (view.app_handle().clone(), view.label().to_string());
    if !may_download(url) {
        with(|all| all.refuse(&label, url.as_str(), Instant::now()));
        return Err("Consilium saves files from public https addresses only.".into());
    }
    let id = with(|all| all.begin(&label, pane, url.as_str(), Instant::now()))?;
    let name = safe_name(destination);
    let folder = root().map(|root| root.join(uuid::Uuid::new_v4().to_string()));
    let Some(folder) = folder.filter(|folder| std::fs::create_dir_all(folder).is_ok()) else {
        with(|all| {
            all.running.remove(&label);
            all.refuse(&label, url.as_str(), Instant::now());
        });
        return Err("Consilium could not make room for the download on this computer.".into());
    };
    let staged = folder.join(&name);
    with(|all| if let Some(download) = all.running.get_mut(&label) { download.staged = staged.clone() });
    *destination = staged;

    let mut dialog = app.dialog().file().set_title("Save the file from this web page").set_file_name(&name);
    if let Some(downloads) = dirs::download_dir() {
        dialog = dialog.set_directory(downloads);
    }
    dialog.save_file(move |chosen| {
        let choice = match chosen.and_then(|path| path.into_path().ok()) {
            Some(path) => Choice::Save(path),
            None => Choice::Cancelled,
        };
        with(|all| all.answered(&label, id, choice, Instant::now()));
        finish(&app, &label);
    });
    Ok(())
}

/// Answers a web view's download events. True lets the download start.
pub fn on_download(view: &Webview, pane: &str, event: DownloadEvent<'_>) -> bool {
    match event {
        DownloadEvent::Requested { url, destination } => match requested(view, pane, &url, destination) {
            Ok(()) => {
                super::web_panes::tell(view.app_handle(), pane, "download", &safe_name(destination));
                true
            }
            Err(why) => {
                super::web_panes::tell(view.app_handle(), pane, "download-failed", &why);
                false
            }
        },
        DownloadEvent::Finished { url, success, .. } => {
            with(|all| all.ended(view.label(), url.as_str(), success, Instant::now()));
            finish(view.app_handle(), view.label());
            true
        }
        _ => false,
    }
}

/// Whether a web view must stay until its download is over. It then closes by itself.
pub fn keep_until_done(label: &str) -> bool {
    with(|all| all.running.get_mut(label).map(|download| download.close_after = true).is_some())
}

/// A web view is gone, and its download with it.
pub fn view_closed(app: &AppHandle, label: &str) {
    with(|all| if let Some(download) = all.running.get_mut(label) {
        download.ended.get_or_insert(false);
    });
    finish(app, label);
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.com/a.zip";

    fn begun(all: &mut Downloads, now: Instant) -> u64 {
        all.begin("web-pane-1", "https://example.com/", URL, now).unwrap()
    }

    #[test]
    fn a_file_moves_only_after_it_has_arrived_and_the_human_has_chosen() {
        let now = Instant::now();
        for dialog_first in [true, false] {
            let mut all = Downloads::default();
            let id = begun(&mut all, now);
            if dialog_first {
                all.answered("web-pane-1", id, Choice::Save("/x/a.zip".into()), now);
                assert!(all.settle("web-pane-1").is_none());
                all.ended("web-pane-1", URL, true, now);
            } else {
                all.ended("web-pane-1", URL, true, now);
                assert!(all.settle("web-pane-1").is_none());
                all.answered("web-pane-1", id, Choice::Save("/x/a.zip".into()), now);
            }
            assert_eq!(all.settle("web-pane-1").unwrap().1, Outcome::Move("/x/a.zip".into()));
            assert!(all.running.is_empty());
        }
    }

    #[test]
    fn cancelling_discards_the_file_and_the_page_cannot_ask_again_at_once() {
        let now = Instant::now();
        let mut all = Downloads::default();
        let id = begun(&mut all, now);
        all.answered("web-pane-1", id, Choice::Cancelled, now);
        all.ended("web-pane-1", URL, true, now);
        assert_eq!(all.settle("web-pane-1").unwrap().1, Outcome::Discard);
        assert!(all.begin("web-pane-1", "https://example.com/", URL, now).is_err());
        assert!(all.begin("web-popup-2", "https://example.com/", URL, now).is_err(), "nor through a window it opened");
        assert!(all.begin("web-pane-1", "https://example.com/", URL, now + QUIET).is_ok());
    }

    #[test]
    fn a_refused_second_download_does_not_end_the_first() {
        let now = Instant::now();
        let mut all = Downloads::default();
        begun(&mut all, now);
        assert!(all.begin("web-pane-1", "https://example.com/", URL, now).is_err());
        all.ended("web-pane-1", URL, false, now);
        assert!(all.settle("web-pane-1").is_none());
        all.ended("web-pane-1", URL, false, now);
        assert_eq!(all.settle("web-pane-1").unwrap().1, Outcome::Failed, "its own failure still counts");
    }

    #[test]
    fn a_late_answer_never_reaches_a_newer_download() {
        let now = Instant::now();
        let mut all = Downloads::default();
        let old = begun(&mut all, now);
        all.ended("web-pane-1", URL, false, now);
        assert!(all.settle("web-pane-1").is_some());
        begun(&mut all, now);
        all.answered("web-pane-1", old, Choice::Save("/x/old".into()), now);
        all.ended("web-pane-1", URL, true, now);
        assert!(all.settle("web-pane-1").is_none());
    }

    #[test]
    fn a_suggested_name_is_only_ever_a_name() {
        for (suggested, name) in [("/x/Downloads/report.pdf", "report.pdf"), ("..", "download"), ("/x/.bashrc", "bashrc"),
            ("/x/a:b?.txt", "a_b_.txt"), ("/x/photo\u{202e}gpj.exe", "photogpj.exe"), ("/x/setup.exe. ", "setup.exe")] {
            assert_eq!(safe_name(Path::new(suggested)), name, "{suggested}");
        }
        let long = safe_name(Path::new(&format!("/x/{}.tar", "n".repeat(300))));
        assert_eq!(long.chars().count(), 120);
        assert!(long.ends_with(".tar"));
    }

    #[test]
    fn only_public_pages_and_files_a_page_made_itself_are_saved() {
        for (address, allowed) in [(URL, true), ("blob:https://example.com/1", true), ("data:text/csv,a", true), ("http://example.com/a", false),
            ("https://192.168.1.1/config", false), ("file:///etc/passwd", false), ("about:blank", false)] {
            assert_eq!(may_download(&Url::parse(address).unwrap()), allowed, "{address}");
        }
    }

    #[test]
    fn a_delivered_file_replaces_the_chosen_one_and_is_marked() {
        let folder = std::env::temp_dir().join(format!("consilium-web-download-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let (staged, to) = (folder.join("staged.txt"), folder.join("chosen.txt"));
        std::fs::write(&staged, "new").unwrap();
        std::fs::write(&to, "old").unwrap();
        deliver(&staged, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        assert!(!staged.exists());
        #[cfg(target_os = "macos")]
        {
            let marks = std::process::Command::new("/usr/bin/xattr").arg(&to).output().unwrap();
            assert!(String::from_utf8_lossy(&marks.stdout).contains("com.apple.quarantine"));
        }
        #[cfg(windows)]
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", to.display())).unwrap().contains("ZoneId=3"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
