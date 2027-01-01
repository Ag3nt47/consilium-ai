//! The way from the internet to the gateway. Consilium brings none of its own and starts none by
//! itself: the person chooses a program they have installed, and approves the start in the
//! system's own dialog. It ends with a click, with the switch, with the app, or after four hours.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

pub(super) const LONGEST: Duration = Duration::from_secs(4 * 60 * 60);
const START_TIME: Duration = Duration::from_secs(60);

pub(super) struct Program {
    pub id: &'static str,
    pub name: &'static str,
    /// The end of the addresses it gives out.
    ends: &'static str,
    /// Where it lies when it is not on the search path.
    also: &'static str,
    args: fn(u16) -> Vec<String>,
}

pub(super) const PROGRAMS: [Program; 2] = [
    Program {
        id: "cloudflared", name: "Cloudflare Tunnel", ends: ".trycloudflare.com", also: "",
        args: |port| ["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{port}")].map(str::to_owned).into(),
    },
    Program {
        id: "tailscale", name: "Tailscale Funnel", ends: ".ts.net", also: "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        args: |port| ["funnel", &format!("http://127.0.0.1:{port}")].map(str::to_owned).into(),
    },
];

pub(super) fn program(id: &str) -> Option<&'static Program> {
    PROGRAMS.iter().find(|program| program.id == id)
}

impl Program {
    pub fn find(&self, dirs: &[PathBuf]) -> Option<PathBuf> {
        let file = format!("{}{}", self.id, std::env::consts::EXE_SUFFIX);
        dirs.iter().map(|dir| dir.join(&file)).chain((!self.also.is_empty()).then(|| self.also.into())).find(|path| path.is_file())
    }
    pub fn command_line(&self, path: &Path, port: u16) -> String {
        format!("{} {}", path.display(), (self.args)(port).join(" "))
    }
}

struct Running {
    child: tokio::process::Child,
    id: &'static str,
    /// The listener this tunnel reaches, including while the program is still starting.
    port: u16,
    /// Empty until the program has named it.
    address: String,
    since: u64,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The tunnel that is open now: its program, its address and since when. One that ended by itself
/// is not counted.
pub(super) fn open_now() -> Option<(&'static str, String, u64)> {
    let mut running = running();
    if running.as_mut().is_some_and(|tunnel| !matches!(tunnel.child.try_wait(), Ok(None))) {
        *running = None;
    }
    running.as_ref().filter(|tunnel| !tunnel.address.is_empty()).map(|tunnel| (tunnel.id, tunnel.address.clone(), tunnel.since))
}

/// Ends the tunnel. Quick, for it also runs as the app quits.
pub(super) fn close() {
    close_if(|_| true);
}

/// Ends only the tunnel for the listener that is closing.
pub(super) fn close_for_port(port: u16) {
    close_if(|tunnel| tunnel.port == port);
}

fn close_if(wanted: impl FnOnce(&Running) -> bool) {
    let mut running = running();
    if running.as_ref().is_some_and(wanted) {
        if let Some(mut tunnel) = running.take() {
            let _ = tunnel.child.start_kill();
        }
    }
}

/// The address in a line of the program's output, if there is one of the kind it gives out.
fn address(line: &str, ends: &str) -> Option<String> {
    let start = line.find("https://")?;
    let host: String = line[start + 8..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')).collect();
    (host.ends_with(ends) && host.len() > ends.len()).then(|| format!("https://{host}"))
}

/// Starts the program and waits until it names its address.
pub(super) async fn open(program: &'static Program, path: &Path, port: u16) -> Result<String, String> {
    close();
    let mut command = crate::agents::command(path);
    command.args((program.args)(port));
    let mut child = command.spawn().map_err(|error| format!("{} could not be started: {error}", program.name))?;
    let (send, mut lines) = tokio::sync::mpsc::channel::<String>(64);
    // Both are read to the end, for as long as it runs: a full pipe would stop it.
    fn follow(from: Option<impl AsyncRead + Unpin + Send + 'static>, send: tokio::sync::mpsc::Sender<String>) {
        let Some(from) = from else { return };
        tokio::spawn(async move {
            let mut lines = BufReader::new(from).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = send.try_send(line);
            }
        });
    }
    follow(child.stdout.take(), send.clone());
    follow(child.stderr.take(), send);
    // Held from the start, so that `close` ends a program that is still starting too.
    let since = crate::store::now_ms();
    let process = child.id();
    close();
    *running() = Some(Running { child, id: program.id, port, address: String::new(), since });
    let mut last = String::new();
    let found = tokio::time::timeout(START_TIME, async {
        while let Some(line) = lines.recv().await {
            if let Some(address) = address(&line, program.ends) {
                return Some(address);
            }
            if !line.trim().is_empty() {
                last = crate::redact::scrub(line.trim()).chars().take(300).collect();
            }
        }
        None
    }).await;
    match found {
        Ok(Some(address)) => {
            let mut running = running();
            let Some(mine) = running.as_mut().filter(|tunnel| tunnel.child.id() == process) else {
                return Err("The tunnel was closed while it was starting.".into());
            };
            mine.address.clone_from(&address);
            Ok(address)
        }
        _ => {
            let mut running = running();
            if running.as_ref().is_some_and(|tunnel| tunnel.child.id().is_none() || tunnel.child.id() == process) {
                if let Some(mut tunnel) = running.take() { let _ = tunnel.child.start_kill(); }
            }
            Err(format!("{} gave no address{}", program.name, if last.is_empty() { ".".into() } else { format!(". It said: {last}") }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_programs_own_kind_of_address_is_taken() {
        let line = "2026-01-01 INF |  https://three-words-here.trycloudflare.com                 |";
        assert_eq!(address(line, ".trycloudflare.com").as_deref(), Some("https://three-words-here.trycloudflare.com"));
        assert_eq!(address("https://desk.tail1.ts.net/ (Funnel on)", ".ts.net").as_deref(), Some("https://desk.tail1.ts.net"));
        for other in ["see https://developers.cloudflare.com/tunnel", "https://.trycloudflare.com", "http://a.trycloudflare.com", "https://a.trycloudflare.com.example.org"] {
            assert_eq!(address(other, ".trycloudflare.com"), None, "{other}");
        }
    }

    #[test]
    fn a_program_that_is_not_there_is_not_found() {
        let data = crate::test_support::temp("tunnel-find");
        let cloudflared = program("cloudflared").unwrap();
        assert_eq!(cloudflared.find(std::slice::from_ref(&data.0)), None);
        let path = data.0.join(format!("cloudflared{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&path, "").unwrap();
        assert_eq!(cloudflared.find(std::slice::from_ref(&data.0)), Some(path.clone()));
        assert!(cloudflared.command_line(&path, 4321).ends_with("tunnel --no-autoupdate --url http://127.0.0.1:4321"));
    }
}
