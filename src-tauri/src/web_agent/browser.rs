//! A browser of Consilium's own: an installed Chrome, Edge, Brave or Chromium, started without a
//! window and with an empty profile, so nothing the person is signed in to is in it. It is spoken
//! to over a loopback connection with the browser's own control protocol, and everything it asks
//! the network for is checked here first: a place the person did not approve is never reached.

use super::plan::{place_of, reachable};
use super::socket::{self, Message};
use crate::one_shot;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const CALL: Duration = Duration::from_secs(20);
/// Nothing runs longer than this, whoever forgot it.
const LIFE: Duration = Duration::from_secs(60 * 60);
const PROFILES: &str = "web-agent";
/// Browsers that still run or still have a profile to clear away.
static LIVE: AtomicUsize = AtomicUsize::new(0);

pub fn live() -> usize { LIVE.load(Ordering::SeqCst) }

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Installed { pub name: String, pub path: PathBuf }

/// Where a Chromium browser is on each system. The system and the folders are given, so all three
/// can be tested on any of them.
fn candidates(os: &str, env: impl Fn(&str) -> Option<PathBuf>, path: &[PathBuf]) -> Vec<Installed> {
    let named = |name: &str, path: PathBuf| Installed { name: name.into(), path };
    let mut all = Vec::new();
    // Chosen by the person, for one that stands somewhere else.
    if let Some(path) = env("CONSILIUM_BROWSER") { all.push(named("The browser you named", path)); }
    match os {
        "windows" => for (name, inside) in [
            ("Google Chrome", ["Google", "Chrome", "Application", "chrome.exe"].as_slice()), ("Microsoft Edge", &["Microsoft", "Edge", "Application", "msedge.exe"]),
            ("Brave", &["BraveSoftware", "Brave-Browser", "Application", "brave.exe"]), ("Chromium", &["Chromium", "Application", "chrome.exe"]),
        ] {
            all.extend(["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"].iter().filter_map(|root| env(root)).map(|root| named(name, inside.iter().fold(root, |at, part| at.join(part)))));
        },
        "macos" => for (name, app) in [("Google Chrome", "Google Chrome"), ("Microsoft Edge", "Microsoft Edge"), ("Brave", "Brave Browser"), ("Chromium", "Chromium")] {
            let inside = format!("Applications/{app}.app/Contents/MacOS/{app}");
            all.push(named(name, Path::new("/").join(&inside)));
            all.extend(env("HOME").map(|home| named(name, home.join(&inside))));
        },
        _ => for (name, program) in [
            ("Google Chrome", "google-chrome-stable"), ("Google Chrome", "google-chrome"), ("Chromium", "chromium"), ("Chromium", "chromium-browser"),
            ("Microsoft Edge", "microsoft-edge-stable"), ("Microsoft Edge", "microsoft-edge"), ("Brave", "brave-browser"), ("Brave", "brave"),
        ] {
            all.extend(path.iter().map(|folder| named(name, folder.join(program))));
        },
    }
    all
}

/// The browser that would be used, or nothing when none is installed.
pub fn find() -> Option<Installed> {
    candidates(std::env::consts::OS, |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from), &crate::searchpath::dirs())
        .into_iter().find(|one| one.path.is_file())
}

/// One request the page made.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Request {
    pub method: String,
    /// Without what follows a `?`, which can hold a session or a key.
    pub address: String,
    /// document, xhr, fetch, script and so on, in the browser's words, in lower case.
    pub kind: String,
    pub status: Option<u16>,
    pub failed: Option<String>,
    #[serde(skip)]
    started: Option<Instant>,
    pub ms: Option<u64>,
}

/// What the browser said while a plan ran.
#[derive(Default)]
pub struct Heard {
    pub requests: Vec<Request>,
    ids: HashMap<String, usize>,
    open: usize,
    quiet_since: Option<Instant>,
    /// Errors the page wrote to its console, and those nobody caught.
    pub errors: Vec<String>,
    /// Places the page asked for and was not given, with how often.
    pub blocked: BTreeMap<String, u32>,
    /// Windows it wanted to open, and questions it asked in a box of the browser's own.
    pub aside: Vec<String>,
}

const MOST_HEARD: usize = 400;
const ANOTHER: &str = "The page wanted to open another window";

impl Heard {
    /// Whether nothing has been under way for `time`.
    pub fn quiet_for(&self, time: Duration) -> bool {
        self.open == 0 && self.quiet_since.is_none_or(|since| since.elapsed() >= time)
    }

    /// A new plan starts with an empty record.
    pub fn clear(&mut self) { *self = Heard { quiet_since: Some(Instant::now()), ..Heard::default() }; }
}

type Answer = oneshot::Sender<Result<Value, String>>;

struct Line {
    out: mpsc::UnboundedSender<Send>,
    waiting: Mutex<HashMap<u64, Answer>>,
    next: AtomicU64,
    /// The one page that is driven. Any other is closed.
    own: OnceLock<String>,
}
enum Send { Text(String), Pong(Vec<u8>) }

impl Line {
    fn post(&self, session: Option<&str>, method: &str, params: Value) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session { message["sessionId"] = session.into(); }
        let _ = self.out.send(Send::Text(message.to_string()));
        id
    }

    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        let (answer, wait) = oneshot::channel();
        {
            // The answer can be back before this thread goes on, so its place is made first.
            let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
            waiting.insert(self.post(session, method, params), answer);
        }
        match tokio::time::timeout(CALL, wait).await {
            Ok(Ok(result)) => result.map_err(|why| format!("The browser could not do that ({method}): {why}")),
            Ok(Err(_)) => Err("The browser was closed.".into()),
            Err(_) => Err(format!("The browser did not answer in {} seconds ({method}).", CALL.as_secs())),
        }
    }
}

/// A running browser with one page.
pub struct Browser {
    line: Arc<Line>,
    page: String,
    target: String,
    pub places: Vec<String>,
    pub heard: Arc<Mutex<Heard>>,
    pub stop: CancellationToken,
    pub version: String,
}

/// Holds the count of running browsers until the program has ended and its profile is gone.
struct Alive(PathBuf);
impl Drop for Alive {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Removes the profiles that a crash left behind.
pub fn sweep(data: &Path) {
    if live() == 0 { let _ = std::fs::remove_dir_all(data.join(PROFILES)); }
}

fn arguments(profile: &Path, places: &[String], show: bool) -> Vec<String> {
    let mut rules: Vec<String> = Vec::new();
    for place in places {
        let Some((host, port)) = place.rsplit_once(':') else { continue };
        // Each approved place leads to itself. The two ordinary web ports go together, as in `reachable`.
        let ports: &[&str] = if matches!(port, "80" | "443") { &["80", "443"] } else { &[port] };
        rules.extend(ports.iter().map(|port| format!("MAP {host}:{port} {host}:{port}")));
    }
    rules.push("MAP * ~NOTFOUND".into());
    let mut all: Vec<String> = [
        "--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check", "--no-service-autorun", "--disable-background-networking", "--disable-component-update",
        "--disable-default-apps", "--disable-extensions", "--disable-sync", "--disable-breakpad", "--disable-domain-reliability", "--disable-client-side-phishing-detection",
        "--metrics-recording-only", "--deny-permission-prompts", "--password-store=basic", "--use-mock-keychain", "--mute-audio", "--hide-scrollbars",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp", "--window-size=1280,800", "--lang=en-US",
    ].map(String::from).to_vec();
    if !show { all.push("--headless=new".into()); }
    // A second wall below the check of each request, and the only one for live connections (web
    // sockets), which cannot be held back one by one: any other name or port leads nowhere.
    all.push(format!("--host-resolver-rules={}", rules.join(", ")));
    all.push(format!("--user-data-dir={}", profile.display()));
    all.push("about:blank".into());
    all
}

impl Browser {
    pub async fn start(installed: &Installed, data: &Path, places: &[String], show: bool) -> Result<Arc<Browser>, String> {
        let profile = data.join(PROFILES).join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&profile).map_err(|e| format!("The browser's folder could not be made: {e}"))?;
        LIVE.fetch_add(1, Ordering::SeqCst);
        let alive = Alive(profile.clone());
        let stop = CancellationToken::new();
        let mut command = tokio::process::Command::new(&installed.path);
        command.args(arguments(&profile, places, show));
        let (ended, mut end) = oneshot::channel();
        let ending = stop.clone();
        tokio::spawn(async move {
            let limits = one_shot::Limits { time: LIFE, keep: one_shot::Keep::Ends(8 * 1024), stop: Some(&ending) };
            let result = one_shot::run(command, None, limits).await;
            // Its files can still be held for a moment by the parts of it that end last.
            for _ in 0..20 {
                if std::fs::remove_dir_all(&alive.0).is_ok() || !alive.0.exists() { break; }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            ending.cancel();
            drop(alive);
            let _ = ended.send(match result {
                Err(e) => e.to_string(),
                Ok(done) => done.stderr.text().lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it ended at once").chars().take(300).collect(),
            });
        });
        let started = Instant::now();
        let (port, path) = loop {
            if let Some(found) = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok().and_then(|text| {
                let mut lines = text.lines();
                Some((lines.next()?.trim().parse::<u16>().ok()?, lines.next()?.trim().to_owned()))
            }) { break found; }
            tokio::select! {
                why = &mut end => return Err(format!("{} could not be started: {}", installed.name, crate::redact::scrub(&why.unwrap_or_default()))),
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
            if started.elapsed() > Duration::from_secs(30) {
                stop.cancel();
                return Err(format!("{} was started but did not answer in 30 seconds.", installed.name));
            }
        };
        match Self::attach(port, &path, places, stop.clone()).await {
            Ok(browser) => Ok(browser),
            Err(why) => { stop.cancel(); Err(why) }
        }
    }

    async fn attach(port: u16, path: &str, places: &[String], stop: CancellationToken) -> Result<Arc<Browser>, String> {
        let stream = socket::connect(port, path).await.map_err(|e| format!("The browser could not be reached: {e}"))?;
        let (mut from, mut to) = stream.into_split();
        let (out, mut queue) = mpsc::unbounded_channel();
        let line = Arc::new(Line { out, waiting: Mutex::new(HashMap::new()), next: AtomicU64::new(1), own: OnceLock::new() });
        let heard = Arc::new(Mutex::new(Heard::default()));
        let ending = stop.clone();
        tokio::spawn(async move {
            loop {
                let next = tokio::select! { _ = ending.cancelled() => break, next = queue.recv() => next };
                let sent = match next {
                    Some(Send::Text(text)) => socket::send(&mut to, &text).await,
                    Some(Send::Pong(body)) => socket::pong(&mut to, &body).await,
                    None => break,
                };
                if sent.is_err() { break; }
            }
        });
        let (reading, listening, ending, allowed) = (line.clone(), heard.clone(), stop.clone(), places.to_vec());
        tokio::spawn(async move {
            let mut parts = Vec::new();
            loop {
                let message = tokio::select! { _ = ending.cancelled() => break, message = socket::receive(&mut from, &mut parts) => message };
                match message {
                    Ok(Message::Text(text)) => {
                        let Ok(mut value) = serde_json::from_str::<Value>(&text) else { continue };
                        if let Some(id) = value["id"].as_u64() {
                            let Some(answer) = reading.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) else { continue };
                            let _ = answer.send(match value["error"]["message"].as_str() { Some(why) => Err(why.to_owned()), None => Ok(value["result"].take()) });
                        } else {
                            hear(&reading, &listening, &allowed, &value);
                        }
                    }
                    Ok(Message::Ping(body)) => { let _ = reading.out.send(Send::Pong(body)); }
                    Ok(Message::Closed) | Err(_) => break,
                }
            }
            // Whoever still waits is told, and nothing is left running behind a dead line.
            reading.waiting.lock().unwrap_or_else(|e| e.into_inner()).clear();
            ending.cancel();
        });
        let version = line.call(None, "Browser.getVersion", json!({})).await?["product"].as_str().unwrap_or("a Chromium browser").to_owned();
        line.call(None, "Browser.setDownloadBehavior", json!({ "behavior": "deny" })).await?;
        let targets = line.call(None, "Target.getTargets", json!({})).await?;
        let target = targets["targetInfos"].as_array().into_iter().flatten().find(|one| one["type"] == "page")
            .and_then(|one| one["targetId"].as_str()).ok_or("The browser opened no page.")?.to_owned();
        let _ = line.own.set(target.clone());
        let page = line.call(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true })).await?["sessionId"].as_str().ok_or("The browser's page could not be used.")?.to_owned();
        guard(&line, &page).await?;
        for (method, params) in [
            ("Page.enable", json!({})), ("Runtime.enable", json!({})), ("Log.enable", json!({})),
            ("Network.setBypassServiceWorker", json!({ "bypass": true })),
        ] { line.call(Some(&page), method, params).await?; }
        // A window the page opens is stopped before it loads anything (see `hear`).
        line.call(None, "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true })).await?;
        Ok(Arc::new(Browser { line, page, target, places: places.to_vec(), heard, stop, version }))
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.within(Some(&self.page), method, params).await
    }

    async fn within(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        tokio::select! {
            _ = self.stop.cancelled() => Err("The browser was closed.".into()),
            result = self.line.call(session, method, params) => result,
        }
    }

    pub fn is_open(&self) -> bool { !self.stop.is_cancelled() }

    /// The page's address and title, as the browser itself has them.
    pub async fn whereabouts(&self) -> Result<(String, String), String> {
        let info = self.within(None, "Target.getTargetInfo", json!({ "targetId": self.target })).await?;
        let text = |name: &str| info["targetInfo"][name].as_str().unwrap_or_default().to_owned();
        Ok((text("url"), text("title")))
    }

    /// Runs one of this module's own functions beside the page, in a world its scripts cannot
    /// reach, and gives back what it returns.
    pub async fn ask(&self, function: &str, args: Value) -> Result<Value, String> {
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let frame = tree["frameTree"]["frame"]["id"].as_str().ok_or("The page has gone.")?;
        let world = self.call("Page.createIsolatedWorld", json!({ "frameId": frame, "worldName": "consilium" })).await?;
        let result = self.call("Runtime.callFunctionOn", json!({
            "functionDeclaration": include_str!("page.js"), "executionContextId": world["executionContextId"],
            "arguments": [{ "value": function }, { "value": args }], "returnByValue": true, "awaitPromise": true,
        })).await?;
        if let Some(why) = result["exceptionDetails"]["exception"]["description"].as_str().or(result["exceptionDetails"]["text"].as_str()) {
            return Err(format!("The page could not be read: {}", why.lines().next().unwrap_or_default()));
        }
        Ok(result["result"]["value"].clone())
    }
}

/// Every request of a session is held until `hear` lets it go.
async fn guard(line: &Line, session: &str) -> Result<(), String> {
    line.call(Some(session), "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] })).await?;
    line.call(Some(session), "Network.enable", json!({})).await?;
    line.call(Some(session), "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true })).await.map(|_| ())
}

fn short(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { text.chars().take(most - 1).chain(['…']).collect() }
}

/// An address without its question part, which can hold a session or a key.
pub fn bare(address: &str) -> String {
    let end = address.find(['?', '#']).unwrap_or(address.len());
    short(&address[..end], 200)
}

/// What the browser tells without being asked. It runs on the reading task, so it never waits.
fn hear(line: &Arc<Line>, heard: &Mutex<Heard>, places: &[String], value: &Value) {
    let (session, params) = (value["sessionId"].as_str(), &value["params"]);
    let text = |name: &str| params[name].as_str().unwrap_or_default();
    let mut heard = heard.lock().unwrap_or_else(|e| e.into_inner());
    match value["method"].as_str().unwrap_or_default() {
        "Fetch.requestPaused" => {
            let address = params["request"]["url"].as_str().unwrap_or_default();
            let place = tauri::Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https")).and_then(|url| place_of(&url));
            if place.as_ref().is_some_and(|place| reachable(places, place)) {
                line.post(session, "Fetch.continueRequest", json!({ "requestId": text("requestId") }));
            } else {
                line.post(session, "Fetch.failRequest", json!({ "requestId": text("requestId"), "errorReason": "BlockedByClient" }));
                if heard.blocked.len() < 40 { *heard.blocked.entry(place.unwrap_or_else(|| short(address, 60))).or_default() += 1; }
            }
        }
        "Network.requestWillBeSent" => {
            let id = text("requestId").to_owned();
            let status = params["redirectResponse"]["status"].as_u64().map(|status| status as u16);
            if let Some(at) = heard.ids.remove(&id) {
                // The same request again: the first was answered with another address.
                heard.requests[at].status = status;
                heard.requests[at].ms = heard.requests[at].started.map(|at| at.elapsed().as_millis() as u64);
                heard.open = heard.open.saturating_sub(1);
            }
            let address = params["request"]["url"].as_str().unwrap_or_default();
            if heard.requests.len() < MOST_HEARD && address.starts_with("http") {
                let request = Request { method: params["request"]["method"].as_str().unwrap_or_default().into(), address: bare(address), kind: text("type").to_ascii_lowercase(), started: Some(Instant::now()), ..Request::default() };
                heard.requests.push(request);
                let at = heard.requests.len() - 1;
                heard.ids.insert(id, at);
                // An open stream never ends, and waiting for it would be waiting forever.
                if text("type") != "EventSource" { heard.open += 1; }
            }
        }
        "Network.responseReceived" => {
            if let Some(at) = heard.ids.get(text("requestId")).copied() {
                heard.requests[at].status = params["response"]["status"].as_u64().map(|status| status as u16);
            }
        }
        method @ ("Network.loadingFinished" | "Network.loadingFailed") => {
            if let Some(at) = heard.ids.remove(text("requestId")) {
                let request = &mut heard.requests[at];
                request.ms = request.started.map(|at| at.elapsed().as_millis() as u64);
                if method.ends_with("Failed") && params["canceled"] != true { request.failed = Some(short(text("errorText"), 80)); }
                if request.kind != "eventsource" { heard.open = heard.open.saturating_sub(1); }
                heard.quiet_since = Some(Instant::now());
            }
        }
        "Network.webSocketCreated" => {
            let place = tauri::Url::parse(text("url")).ok().and_then(|url| place_of(&url)).unwrap_or_default();
            if !reachable(places, &place) && heard.blocked.len() < 40 { *heard.blocked.entry(place).or_default() += 1; }
        }
        "Runtime.exceptionThrown" if heard.errors.len() < 30 => {
            let detail = &params["exceptionDetails"];
            heard.errors.push(short(detail["exception"]["description"].as_str().or(detail["text"].as_str()).unwrap_or("an error"), 240));
        }
        "Runtime.consoleAPICalled" if text("type") == "error" && heard.errors.len() < 30 => {
            let words: Vec<&str> = params["args"].as_array().into_iter().flatten().filter_map(|arg| arg["value"].as_str().or(arg["description"].as_str())).collect();
            heard.errors.push(short(&words.join(" "), 240));
        }
        "Page.javascriptDialogOpening" => {
            // Never a yes: a page's question is not the person's.
            line.post(session, "Page.handleJavaScriptDialog", json!({ "accept": text("type") == "alert" }));
            heard.aside.push(format!("The page asked in a box ({}): “{}”. It was closed{}.", short(text("type"), 20), short(text("message"), 160), if text("type") == "alert" { "" } else { " without a yes" }));
        }
        "Page.windowOpen" => heard.aside.push(format!("{ANOTHER} ({}). It was not followed; “open” goes there.", bare(params["url"].as_str().unwrap_or_default()))),
        "Target.attachedToTarget" => {
            let info = &params["targetInfo"];
            if info["targetId"].as_str() == line.own.get().map(String::as_str) { return }
            let child = params["sessionId"].as_str().unwrap_or_default().to_owned();
            if info["type"] == "page" {
                // The page that opened it stands still until it is let go, so it is: cut off from
                // the network and already told to close, it loads nothing.
                line.post(Some(&child), "Network.emulateNetworkConditions", json!({ "offline": true, "latency": 0, "downloadThroughput": 0, "uploadThroughput": 0 }));
                line.post(None, "Target.closeTarget", json!({ "targetId": info["targetId"] }));
                line.post(Some(&child), "Runtime.runIfWaitingForDebugger", json!({}));
                if !heard.aside.last().is_some_and(|said| said.starts_with(ANOTHER)) { heard.aside.push(format!("{ANOTHER}. It was not followed.")); }
            } else {
                // A frame or a worker with a process of its own is held to the same places, and
                // only then allowed to begin.
                let (line, worker) = (line.clone(), info["type"] == "worker");
                tokio::spawn(async move {
                    // A page's own worker asks the network through the page, where it is held.
                    let ready = if worker { line.call(Some(&child), "Network.enable", json!({})).await.map(|_| ()) } else { guard(&line, &child).await };
                    if let Err(why) = ready { eprintln!("web agent: a part of the page was not let in: {why}"); return }
                    line.post(Some(&child), "Runtime.runIfWaitingForDebugger", json!({}));
                });
            }
        }
        _ => {}
    }
    heard.aside.truncate(12);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_looked_for_where_each_system_keeps_one() {
        let env = |name: &str| match name { "ProgramFiles" => Some(PathBuf::from("P")), "LocalAppData" => Some("L".into()), "HOME" => Some("/Users/you".into()), _ => None };
        let paths = |os| candidates(os, env, &["/usr/bin".into()]).into_iter().map(|one| one.path).collect::<Vec<_>>();
        assert!(paths("windows").contains(&["P", "Microsoft", "Edge", "Application", "msedge.exe"].iter().collect()));
        assert!(paths("windows").contains(&["L", "Google", "Chrome", "Application", "chrome.exe"].iter().collect()));
        assert!(paths("macos").contains(&PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")));
        assert!(paths("linux").contains(&PathBuf::from("/usr/bin/chromium")));
        let own = candidates("linux", |name| (name == "CONSILIUM_BROWSER").then(|| "/opt/b".into()), &[]);
        assert_eq!(own[0].path, PathBuf::from("/opt/b"));
    }

    #[test]
    fn the_browser_is_started_shut_off_and_without_a_window() {
        let args = arguments(Path::new("/data/p"), &["localhost:5173".into(), "example.com:443".into()], false);
        assert!(args.contains(&"--host-resolver-rules=MAP localhost:5173 localhost:5173, MAP example.com:80 example.com:80, MAP example.com:443 example.com:443, MAP * ~NOTFOUND".to_string()));
        assert!(args.iter().any(|arg| arg == "--headless=new") && args.contains(&"--user-data-dir=/data/p".to_string()));
        // Its own walls stay up: Consilium never starts a browser without its sandbox.
        assert!(!args.iter().any(|arg| arg.contains("no-sandbox") || arg.contains("disable-web-security")));
    }

    #[test]
    fn an_address_is_kept_without_its_question() {
        assert_eq!(bare("https://example.com/a?token=abc#x"), "https://example.com/a");
    }
}
