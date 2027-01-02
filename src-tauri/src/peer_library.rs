//! The search of files across linked computers.
//!
//! With the switch on, a question the person asks in the search is also sent to each linked
//! computer that is connected. That computer searches only the folders its own person ticked for
//! this, and only while the switch is on there too. It sends back passages with their file and
//! lines, with secrets masked as everywhere. Updated peers keep these payloads out of their
//! disk queues. Replay IDs still persist. A passage put in a message becomes part of that chat.
//!
//! The same file is often on both computers. A passage that is the same text is shown once, with
//! every place it stands in. Similar passages are shown as newer and older versions only when
//! all their timestamps establish that order. `compare` lists where two copies of a folder differ.
//!
//! Requests and answers travel inside the link's authenticated channel like those of
//! `peer_processes`. A computer that has the switch off says so; an older version says nothing,
//! and is then reported as not having answered.

use crate::library::{How, Hit};
use crate::library_files::{loose_print, words, Print};
use crate::peer_protocol::{PacketKind, PeerPacket};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

pub const SWITCH: &str = "library_linked";
pub const REQUEST_KIND: &str = "library_request_v1";
pub const RESPONSE_KIND: &str = "library_response_v1";

/// These two controls serve a waiting search panel. There is no listener after restart.
pub(crate) fn is_exchange(packet: &PeerPacket) -> bool {
    packet.kind == PacketKind::Chat
        && matches!(packet.payload.get("kind").and_then(serde_json::Value::as_str), Some(REQUEST_KIND | RESPONSE_KIND))
}

const MAX_ENVELOPE: usize = crate::peer_protocol::MAX_FRAME_BYTES - 4_096;
const MAX_AGE_MS: u64 = 60_000;
const PATIENCE: Duration = Duration::from_secs(12);
/// Questions of one computer worked on at once.
const AT_ONCE: usize = 3;
const MAX_HITS: usize = 16;
const MAX_FOLDERS: usize = 16;
const MAX_ENTRIES: usize = 6_000;
/// Files named in each list of a comparison.
const NAMED: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Wanted {
    Search { query: String },
    Folders,
    /// The state of every file in one folder.
    Files { folder: String },
}

#[derive(Debug, Serialize, Deserialize)]
struct Request {
    request_id: String,
    asked_at_ms: u64,
    wanted: Wanted,
}

/// A passage on some computer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Passage {
    pub folder: String,
    pub path: String,
    pub start: u32,
    pub end: u32,
    pub heading: String,
    pub text: String,
    pub modified: u64,
    pub how: How,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Entry {
    path: String,
    /// Stands for its text, whatever the line ends.
    print: String,
    modified: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Response {
    request_id: String,
    #[serde(default)]
    hits: Vec<Passage>,
    #[serde(default)]
    folders: Vec<String>,
    // Computed locally before display sanitization. A search can still use its hits.
    #[serde(skip)]
    invalid_folder_names: bool,
    // A peer can omit the inventory for searches and folder lists. Older peers
    // accept an absent field there, but require an array when it is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<Vec<Entry>>,
    #[serde(default)]
    error: Option<String>,
}

const FOLDER_ERROR: &str = "Check the shared folders on the other computer. Use up to 16 distinct, visible names of at most 120 characters each.";

impl Response {
    fn into_folders(self) -> Result<Vec<String>, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.invalid_folder_names {
            return Err(FOLDER_ERROR.into());
        }
        Ok(self.folders)
    }

    fn into_inventory(self) -> Result<Vec<Entry>, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        self.files.ok_or_else(|| "The other computer did not send a file list. Try comparing again.".into())
    }
}

struct Waiting {
    node: String,
    done: oneshot::Sender<Response>,
}

static WAITING: LazyLock<Mutex<HashMap<String, Waiting>>> = LazyLock::new(Mutex::default);
static ACTIVE: LazyLock<Mutex<HashSet<(String, String)>>> = LazyLock::new(Mutex::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hex(print: &Print) -> String {
    print.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn envelope<T: Serialize>(kind: &str, content: &T) -> Option<serde_json::Value> {
    let payload = serde_json::json!({
        "conversation": "", "title": "", "id": uuid::Uuid::new_v4().to_string(),
        "sender": "system", "kind": kind, "to": [], "text": serde_json::to_string(content).ok()?,
    });
    (serde_json::to_vec(&payload).ok()?.len() <= MAX_ENVELOPE).then_some(payload)
}

/// One line of another computer's text, without what could hide or reorder it.
fn line(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')).take(most).collect()
}

// Compare copies sends the selected name back as the exact lookup key. Reject
// names that would change in a preview or collide visually in the folder menu.
fn valid_folder_names(names: &[String]) -> bool {
    let mut labels = HashSet::new();
    names.len() <= MAX_FOLDERS && names.iter().all(|name| {
        if *name != line(name, 120) {
            return false;
        }
        let label = name.split_whitespace().collect::<Vec<_>>().join(" ");
        !label.is_empty() && labels.insert(label)
    })
}

// Unlike a search preview, a file list cannot be shortened or have its paths
// rewritten. Either operation can make different files appear to be the same.
fn valid_inventory(files: &[Entry]) -> bool {
    let mut paths = HashSet::new();
    files.len() <= MAX_ENTRIES && files.iter().all(|entry| {
        !entry.path.is_empty() && entry.path == line(&entry.path, 400)
            && paths.insert(entry.path.as_str())
            && entry.print.len() == 16 && entry.print.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// What another computer sent, within the bounds of what this one would send.
fn bounded(mut response: Response) -> Response {
    response.hits.truncate(MAX_HITS);
    for hit in &mut response.hits {
        hit.folder = line(&hit.folder, 120);
        hit.path = line(&hit.path, 400);
        hit.heading = line(&hit.heading, 300);
        hit.text = crate::redact::scrub(&hit.text).chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(1_700).collect();
        hit.end = hit.end.max(hit.start);
    }
    response.hits.retain(|hit| !hit.path.is_empty() && !hit.text.trim().is_empty());
    response.invalid_folder_names = !valid_folder_names(&response.folders);
    response.folders.truncate(MAX_FOLDERS);
    response.folders.iter_mut().for_each(|name| *name = line(name, 120));
    if response.files.as_deref().is_some_and(|files| !valid_inventory(files)) {
        response.files = None;
        response.error = Some("The other computer returned an invalid or oversized file list. Try comparing again.".into());
    }
    response.error = response.error.map(|error| line(&crate::redact::scrub(&error), 300));
    response
}

/// What this computer answers. It looks only into the folders ticked here.
async fn answer(data: &Path, request: Request) -> Response {
    let mut response = Response { request_id: request.request_id, ..Response::default() };
    if !crate::features::is_on(data, SWITCH) {
        response.error = Some("The search across linked computers is switched off there.".into());
        return response;
    }
    let shared = crate::library::shared(data);
    response.folders = shared.iter().map(|(name, _)| name.clone()).take(MAX_FOLDERS).collect();
    if shared.is_empty() {
        response.error = Some("No folder is ticked for linked computers there.".into());
        return response;
    }
    // Older readers may already have shortened a key before asking for files.
    if !matches!(&request.wanted, Wanted::Search { .. }) && !valid_folder_names(&response.folders) {
        response.folders.clear();
        response.error = Some(FOLDER_ERROR.into());
        return response;
    }
    match request.wanted {
        Wanted::Folders => {}
        Wanted::Search { query } => {
            let mut found: Vec<(usize, Passage)> = Vec::new();
            for (name, root) in shared.into_iter().take(MAX_FOLDERS) {
                if let Ok(hits) = crate::library::search_there(&root, &query, 8).await {
                    found.extend(hits.into_iter().enumerate().map(|(rank, hit)| (rank, passage(&name, hit))));
                }
            }
            // The best of each folder first, so that a long list of one does not hide another.
            found.sort_by_key(|(rank, _)| *rank);
            response.hits = found.into_iter().map(|(_, hit)| hit).take(MAX_HITS).collect();
        }
        Wanted::Files { folder } => match shared.into_iter().take(MAX_FOLDERS).find(|(name, _)| *name == folder) {
            None => response.error = Some("That folder is not ticked for linked computers there.".into()),
            Some((_, root)) => match crate::ui_request::blocking(move || crate::library::fresh(&root)).await {
                Ok(folder) => {
                    let files = entries(&folder);
                    if files.len() > MAX_ENTRIES {
                        response.error = Some(format!("That folder has more than {MAX_ENTRIES} files, which is too many to compare."));
                    } else {
                        response.files = Some(files);
                    }
                }
                Err(_) => response.error = Some("That folder could not be read there.".into()),
            },
        },
    }
    response
}

fn passage(folder: &str, hit: Hit) -> Passage {
    Passage { folder: folder.into(), path: hit.path, start: hit.start, end: hit.end, heading: hit.heading, text: hit.text, modified: hit.modified, how: hit.how }
}

fn entries(folder: &crate::library_files::Folder) -> Vec<Entry> {
    folder.files.iter().map(|(path, file)| Entry { path: path.clone(), print: hex(&file.print), modified: file.modified }).collect()
}

/// One packet of this feature, after `peer_sync` checked who sent it and that it is a new one.
pub(crate) fn take(packet: &PeerPacket, kind: &str, text: &str) {
    if kind == REQUEST_KIND { take_request(packet, text) } else { take_response(packet, text) }
}

/// Answers one request of a linked computer.
fn take_request(packet: &PeerPacket, text: &str) {
    let now = crate::store::now_ms();
    let Ok(request) = serde_json::from_str::<Request>(text) else { return };
    // The packet's own time is renewed when it is sent again; the time it was asked is not.
    if uuid::Uuid::parse_str(&request.request_id).is_err() || packet.timestamp_ms.abs_diff(now) > MAX_AGE_MS || request.asked_at_ms.abs_diff(packet.timestamp_ms) > MAX_AGE_MS {
        return;
    }
    if matches!(&request.wanted, Wanted::Search { query } if query.chars().count() > 500) {
        return;
    }
    let (Some(data), mark) = (crate::data_dir(), (packet.node_id.clone(), request.request_id.clone())) else { return };
    {
        let mut active = lock(&ACTIVE);
        if active.iter().filter(|(node, _)| *node == mark.0).count() >= AT_ONCE || !active.insert(mark.clone()) {
            return;
        }
    }
    tauri::async_runtime::spawn(async move {
        let response = answer(&data, request).await;
        lock(&ACTIVE).remove(&mark);
        let payload = envelope(RESPONSE_KIND, &response).or_else(|| envelope(RESPONSE_KIND, &Response {
            request_id: response.request_id.clone(), error: Some("The answer was too large to send.".into()), ..Response::default()
        }));
        if let (Some(link), Some(payload)) = (crate::link_handle(), payload) {
            let _ = link.send_connected_to(&mark.0, PacketKind::Chat, payload);
        }
    });
}

/// Hands an answer to the question that waits for it, if this is the computer that was asked.
fn take_response(packet: &PeerPacket, text: &str) {
    let Ok(response) = serde_json::from_str::<Response>(text) else { return };
    let mut waiting = lock(&WAITING);
    if waiting.get(&response.request_id).is_some_and(|waiting| waiting.node == packet.node_id) {
        if let Some(waiting) = waiting.remove(&response.request_id) {
            let _ = waiting.done.send(bounded(response));
        }
    }
}

async fn ask(node: &str, wanted: Wanted) -> Result<Response, String> {
    let link = crate::link_handle().filter(|link| link.enabled()).ok_or("No computer is linked.")?;
    let request = Request { request_id: uuid::Uuid::new_v4().to_string(), asked_at_ms: crate::store::now_ms(), wanted };
    let payload = envelope(REQUEST_KIND, &request).ok_or("The question is too long.")?;
    let (done, answered) = oneshot::channel();
    lock(&WAITING).insert(request.request_id.clone(), Waiting { node: node.to_string(), done });
    let sent = link.send_connected_to(node, PacketKind::Chat, payload);
    let answer = match sent {
        Err(_) => Err("It is not connected.".to_string()),
        Ok(_) => match tokio::time::timeout(PATIENCE, answered).await {
            Ok(Ok(response)) => Ok(response),
            _ => Err("It did not answer. It may run an older version of Consilium.".to_string()),
        },
    };
    lock(&WAITING).remove(&request.request_id);
    answer
}

// Putting the answers together.

/// Where a passage stands.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Place {
    /// Empty for this computer.
    pub computer: String,
    pub folder: String,
    pub path: String,
    pub start: u32,
    pub end: u32,
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Merged {
    #[serde(flatten)]
    pub place: Place,
    pub heading: String,
    pub text: String,
    pub how: How,
    /// The same text in other places.
    pub also: Vec<Place>,
    /// Other versions of it, older than this one.
    pub older: Vec<Place>,
}

impl Merged {
    /// Every copy of the displayed text must be newer than every copy of the other text.
    fn newer_than(&self, other: &Self) -> bool {
        let earliest = self.also.iter().fold(self.place.modified, |time, place| time.min(place.modified));
        std::iter::once(&other.place).chain(&other.also).all(|place| place.modified != 0 && place.modified < earliest)
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether two texts are two versions of one passage: most of their words are the same.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (HashSet<String>, HashSet<String>) = (words(a).into_iter().collect(), words(b).into_iter().collect());
    let both = a.intersection(&b).count();
    both >= 4 && both as f32 / (a.len() + b.len() - both) as f32 >= 0.6
}

/// One list from the answers of several computers, each in its own order, this one first. The
/// same text stands in it once.
fn merge(answers: Vec<(String, Vec<Passage>)>, most: usize) -> Vec<Merged> {
    // A later answer may supply an identical copy with a conflicting time. Collect all
    // locations before deciding whether it is safe to hide a different passage.
    let mut distinct: Vec<Merged> = Vec::new();
    let mut prints: HashMap<Print, usize> = HashMap::new();
    let longest = answers.iter().map(|(_, hits)| hits.len()).max().unwrap_or(0);
    for rank in 0..longest {
        for (computer, hits) in &answers {
            let Some(hit) = hits.get(rank) else { continue };
            let place = Place { computer: computer.clone(), folder: hit.folder.clone(), path: hit.path.clone(), start: hit.start, end: hit.end, modified: hit.modified };
            let print = loose_print(&hit.text);
            if let Some(at) = prints.get(&print) {
                distinct[*at].also.push(place);
                continue;
            }
            prints.insert(print, distinct.len());
            distinct.push(Merged { place, heading: hit.heading.clone(), text: hit.text.clone(), how: hit.how, also: vec![], older: vec![] });
        }
    }
    let mut out: Vec<Merged> = Vec::new();
    for mut candidate in distinct {
        let version = out.iter_mut().find(|one| {
            one.place.computer != candidate.place.computer
                && file_name(&one.place.path) == file_name(&candidate.place.path)
                && (one.newer_than(&candidate) || candidate.newer_than(one))
                && alike(&one.text, &candidate.text)
        });
        if let Some(one) = version {
            if candidate.place.modified > one.place.modified {
                std::mem::swap(one, &mut candidate);
            }
            one.older.extend(candidate.older);
            one.older.push(candidate.place);
            one.older.extend(candidate.also);
        } else {
            out.push(candidate);
        }
    }
    out.truncate(most);
    out
}

/// Where two copies of a folder differ.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Compared {
    pub same: usize,
    pub differ: usize,
    pub only_here: usize,
    pub only_there: usize,
    /// The first files that differ, and whether this computer has the newer one.
    pub changed: Vec<Changed>,
    pub here: Vec<String>,
    pub there: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Changed {
    pub path: String,
    /// Equal or unavailable modification times cannot establish an order.
    pub newer_here: Option<bool>,
}

fn compared(here: Vec<Entry>, there: Vec<Entry>) -> Compared {
    let mut out = Compared::default();
    let mut there: BTreeMap<String, Entry> = there.into_iter().map(|entry| (entry.path.clone(), entry)).collect();
    for own in here {
        match there.remove(&own.path) {
            Some(other) if other.print == own.print => out.same += 1,
            Some(other) => {
                out.differ += 1;
                let newer_here = (own.modified != 0 && other.modified != 0 && own.modified != other.modified)
                    .then_some(own.modified > other.modified);
                out.changed.push(Changed { path: own.path, newer_here });
            }
            None => {
                out.only_here += 1;
                out.here.push(own.path);
            }
        }
    }
    out.only_there = there.len();
    out.there = there.into_keys().take(NAMED).collect();
    out.here.truncate(NAMED);
    out.changed.truncate(NAMED);
    out
}

// The person's side.

#[derive(Debug, Clone, Serialize)]
pub struct Computer {
    pub node_id: String,
    pub name: String,
    pub connected: bool,
}

#[derive(Debug, Serialize)]
pub struct Asked {
    pub name: String,
    pub found: usize,
    /// Why there is no answer, in words.
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Together {
    pub hits: Vec<Merged>,
    pub computers: Vec<Asked>,
}

fn computers() -> Vec<Computer> {
    let Some(link) = crate::link_handle().filter(|link| link.enabled()) else { return vec![] };
    link.status().peers.into_iter().map(|peer| Computer { node_id: peer.node_id, name: line(&peer.name, 80), connected: peer.connected }).collect()
}

fn wanted(engine: &crate::engine::Engine) -> Result<(), String> {
    crate::features::is_on(&engine.data, SWITCH).then_some(()).ok_or_else(|| "Turn on the search across linked computers first.".to_string())
}

type State<'a> = tauri::State<'a, crate::AppState>;

#[tauri::command]
pub async fn peer_library_computers(state: State<'_>) -> Result<Vec<Computer>, String> {
    if wanted(&state.engine).is_err() {
        return Ok(vec![]);
    }
    crate::ui_request::blocking(|| Ok(computers())).await
}

/// The question to this computer's folder and to every linked computer, as one list.
#[tauri::command]
pub async fn peer_library_search(state: State<'_>, conversation: Option<String>, source: String, query: String) -> Result<Together, String> {
    let engine = state.engine.clone();
    wanted(&engine)?;
    let root = crate::library::source_folder(&engine, conversation.as_deref(), &source)?;
    let name = root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let own = crate::library::search_there(&root, &query, MAX_HITS).await?;
    let mut answers = vec![(String::new(), own.into_iter().map(|hit| passage(&name, hit)).collect::<Vec<_>>())];
    let asked = computers();
    let mut asking = tokio::task::JoinSet::new();
    for (at, computer) in asked.iter().cloned().enumerate() {
        let query: String = query.chars().take(500).collect();
        asking.spawn(async move { (at, ask(&computer.node_id, Wanted::Search { query }).await) });
    }
    let mut came: Vec<(usize, Result<Response, String>)> = asking.join_all().await;
    came.sort_by_key(|(at, _)| *at);
    let mut reports = Vec::new();
    for (at, answer) in came {
        let name = asked[at].name.clone();
        match answer {
            Ok(response) => {
                reports.push(Asked { name: name.clone(), found: response.hits.len(), problem: response.error });
                answers.push((name, response.hits));
            }
            Err(problem) => reports.push(Asked { name, found: 0, problem: Some(problem) }),
        }
    }
    Ok(Together { hits: merge(answers, crate::library::MOST), computers: reports })
}

/// The folders a linked computer lets this one search.
#[tauri::command]
pub async fn peer_library_folders(state: State<'_>, node_id: String) -> Result<Vec<String>, String> {
    wanted(&state.engine)?;
    let response = ask(&node_id, Wanted::Folders).await?;
    response.into_folders()
}

#[tauri::command]
pub async fn peer_library_compare(state: State<'_>, conversation: Option<String>, source: String, node_id: String, folder: String) -> Result<Compared, String> {
    let engine = state.engine.clone();
    wanted(&engine)?;
    let root: PathBuf = crate::library::source_folder(&engine, conversation.as_deref(), &source)?;
    let files = ask(&node_id, Wanted::Files { folder }).await?.into_inventory()?;
    crate::ui_request::blocking(move || Ok(compared(entries(&*crate::library::fresh(&root)?), files))).await
}

#[cfg(test)]
#[path = "peer_library_tests.rs"]
mod tests;
