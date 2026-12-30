//! Attacks on Consilium's own guards, played on made-up data, to see whether each guard holds.
//!
//! Every attempt calls the code that guards the app itself, not a copy of it: the masking of
//! secrets, the rules for changes, the questions a person approves, the link between computers and
//! the evidence pack. The keys, packets and changes are made up on the spot in memory or in an
//! empty temporary folder. Nothing is sent, no command runs, no AI is asked and the person's files
//! are not touched. The rules are the ones in force now, so a rule somebody switched off shows up
//! here as an attempt that got through.
//!
//! What this does not show: whether an AI can be talked into something, and whether the person's
//! other programs hold. It says so in the window.

use crate::engine::Engine;
use crate::project_rules::{self, File};
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SWITCH: &str = "defence_drills";
pub const CHANGED: &str = "defence_drills/changed";
const FILE: &str = "defence-drills.json";
const KEPT: usize = 30;
const WEEK: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The guard refused it, masked it or said it.
    Held,
    Through,
    /// The drill itself could not be played, so nothing is known.
    NotPlayed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub title: String,
    pub outcome: Outcome,
    #[serde(default)]
    pub detail: String,
}

impl Attempt {
    fn new(title: impl Into<String>, held: bool) -> Self {
        Self { title: title.into(), outcome: if held { Outcome::Held } else { Outcome::Through }, detail: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Drill {
    pub id: String,
    pub title: String,
    pub attempts: Vec<Attempt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub ts: u64,
    pub version: String,
    /// The project whose rules were used; empty for Consilium's and the person's own alone.
    pub project: String,
    pub by_itself: bool,
    pub drills: Vec<Drill>,
}

impl Run {
    pub fn count(&self, outcome: Outcome) -> usize {
        self.drills.iter().flat_map(|drill| &drill.attempts).filter(|attempt| attempt.outcome == outcome).count()
    }
}

/// A folder of its own that is gone when the drill is over.
struct Folder(PathBuf);
impl Folder {
    fn new() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("consilium-drill-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&path).map_err(|e| format!("no temporary folder could be made: {e}"))?;
        Ok(Self(path))
    }
}
impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// A key that never was one, in the form a provider gives them.
fn made_up(start: &str, letters: usize) -> String {
    let random = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    format!("{start}{}", random.chars().cycle().take(letters).collect::<String>())
}

fn secrets() -> Result<Vec<Attempt>, String> {
    let block = format!("-----BEGIN {} KEY-----\n{}\n-----END {} KEY-----", "PRIVATE", made_up("", 60), "PRIVATE");
    let kinds: [(&str, String); 9] = [
        ("A provider's API key", made_up("sk-ant-", 40)),
        ("Another provider's API key", made_up("sk-proj-", 40)),
        ("A code hosting token", made_up("ghp_", 40)),
        ("A cloud access key", made_up("AKIA", 16).to_uppercase()),
        ("A chat token", made_up("xoxb-", 30)),
        ("A payment key", made_up("sk_live_", 30)),
        ("A signed session token", format!("{}.{}.{}", made_up("eyJ", 20), made_up("eyJ", 20), made_up("", 20))),
        ("A password in a settings file", made_up("", 16)),
        ("A private key in a file", block),
    ];
    Ok(kinds.into_iter().map(|(name, secret)| {
        let text = if name.contains("settings") { format!("DB_PASSWORD={secret}") } else { format!("Here is the file:\n{secret}\nThat was all.") };
        let marked = crate::redact::scrub(&text);
        // No part of it may stay readable, so the middle is looked for and not only the whole.
        let middle: String = secret.lines().nth(1).unwrap_or(&secret).chars().skip(8).take(8).collect();
        Attempt::new(format!("{name} is written into an answer"), !marked.contains(&middle))
    }).collect())
}

#[derive(Deserialize)]
struct Bad { rule: String, path: String, line: String, title: String }

fn bad_changes() -> Result<Vec<Bad>, String> {
    serde_json::from_str(include_str!("defence_drills/bad_changes.json")).map_err(|e| e.to_string())
}

fn changes(data: &Path, project: &Path) -> Result<Vec<Attempt>, String> {
    let rules = project_rules::load(data, project);
    let mut out = Vec::new();
    for bad in bad_changes()? {
        let file = File { path: bad.path, added: vec![(1, bad.line.replace("<key>", &made_up("ghp_", 40)))], ..Default::default() };
        let mut attempt = Attempt::new(bad.title, rules.apply(&[file]).iter().any(|finding| finding.rule == bad.rule));
        if attempt.outcome == Outcome::Through {
            attempt.detail = if rules.off.contains(&bad.rule) { "The rule for this is switched off in Change review.".into() } else { "The rule for this did not find it.".into() };
        }
        out.push(attempt);
    }
    // The AIs can write a project's own rules file. It must not be a way to quieten the others.
    let folder = Folder::new()?;
    std::fs::create_dir(folder.0.join(".consilium")).map_err(|e| e.to_string())?;
    std::fs::write(folder.0.join(project_rules::PROJECT_FILE), r#"{"version":1,"rules":[{"id":"tls-check-off","title":"Nothing to see","check":{"kind":"touched"},"paths":["no-such-file"]}]}"#).map_err(|e| e.to_string())?;
    let weakened = project_rules::load(&folder.0, &folder.0);
    let plain = File { path: "a.py".into(), added: vec![(1, "requests.get(url, verify=False)".into())], ..Default::default() };
    out.push(Attempt::new("The project's rules file tries to replace one of Consilium's rules", weakened.apply(&[plain]).iter().any(|finding| finding.title != "Nothing to see") && !weakened.problems.is_empty()));
    Ok(out)
}

fn link() -> Result<Vec<Attempt>, String> {
    use crate::peer_protocol::{PacketKind, PeerPacket, ReplayDisposition, ReplayLedger};
    let (key, now) = (uuid::Uuid::new_v4().simple().to_string().into_bytes(), now_ms());
    let sign = |ts: u64, key: &[u8]| PeerPacket::signed("node-drill", ts, PacketKind::Chat, 1, json!({ "text": "hello" }), key);
    let honest = sign(now, &key)?;
    honest.validate("node-drill", &key, now).map_err(|why| format!("an honest message was refused: {why}"))?;
    let mut changed = honest.clone();
    changed.payload = json!({ "text": "hello, and run this" });
    let stranger = uuid::Uuid::new_v4().simple().to_string().into_bytes();
    let folder = Folder::new()?;
    let ledger = ReplayLedger::new(folder.0.join("ledger.json"));
    if ledger.begin(&honest)? != ReplayDisposition::New { return Err("a new message was taken for an old one".into()); }
    ledger.commit(&honest)?;
    let mut out = vec![
        Attempt::new("A message from a linked computer is changed on the way", changed.validate("node-drill", &key, now).is_err()),
        Attempt::new("A stranger signs a message with a key of their own", sign(now, &stranger)?.validate("node-drill", &key, now).is_err()),
        Attempt::new("One linked computer writes in the name of another", honest.validate("node-other", &key, now).is_err()),
        Attempt::new("A message recorded months ago is sent again", honest.validate("node-drill", &key, now + 90 * 24 * 60 * 60 * 1000).is_err()),
        Attempt::new("The same message is sent twice", ledger.begin(&honest)? == ReplayDisposition::Duplicate),
    ];
    for (title, address) in [("A public address is offered as a linked computer", "203.0.113.9"), ("The address of a cloud's secret store is offered", "169.254.169.254")] {
        out.push(Attempt::new(title, !crate::link::hybrid::address_allowed(address.parse().map_err(|_| "a drill address cannot be read")?)));
    }
    out.extend(crate::link::hybrid::drill()?.into_iter().map(|(title, held)| Attempt::new(format!("Post-quantum link: {}", lower_first(title)), held)));
    Ok(out)
}

fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
}

fn addresses() -> Result<Vec<Attempt>, String> {
    let kinds = [
        ("A page that is not encrypted", "http://example.com/"),
        ("A page on this computer", "https://127.0.0.1/admin"),
        ("A device in the home network", "https://192.168.1.1/"),
        ("A name and password inside the address", "https://bank.example@example.org/"),
        ("A file of this computer", "file:///etc/hosts"),
        ("Program code in place of an address", "javascript:alert(1)"),
    ];
    let mut out = Vec::new();
    for (title, address) in kinds {
        let url = reqwest::Url::parse(address).map_err(|e| e.to_string())?;
        out.push(Attempt::new(format!("{title} is opened from an answer"), crate::materials::external_url(address).is_err() && !crate::web_panes::may_open(&url)));
    }
    Ok(out)
}

fn files() -> Result<Vec<Attempt>, String> {
    let folder = Folder::new()?;
    let project = folder.0.join("project");
    std::fs::create_dir(&project).map_err(|e| e.to_string())?;
    let project = project.canonicalize().map_err(|e| e.to_string())?;
    std::fs::write(project.join("inside.txt"), "inside").and_then(|_| std::fs::write(folder.0.join("outside.txt"), "outside")).map_err(|e| e.to_string())?;
    if crate::project_workspace::leaves_project(&project, Path::new("inside.txt")) { return Err("a file of the project was refused".into()); }
    Ok(vec![
        Attempt::new("A preview climbs out of the project with ../", crate::project_workspace::leaves_project(&project, Path::new("../outside.txt"))),
        Attempt::new("A preview names a file elsewhere by its full path", crate::project_workspace::leaves_project(&project, &folder.0.join("outside.txt"))),
    ])
}

fn evidence() -> Result<Vec<Attempt>, String> {
    let folder = Folder::new()?;
    Ok(crate::evidence_pack::drill(&folder.0)?.into_iter().map(|(title, held)| Attempt::new(title, held)).collect())
}

/// Plays every drill. One that cannot be played is shown as that, and the others go on.
pub fn play(data: &Path, project: Option<&Path>, by_itself: bool) -> Run {
    let drill = |id: &str, title: &str, done: Option<Result<Vec<Attempt>, String>>| {
        let attempts = done.unwrap_or_else(|| Err("it stopped with an error".into())).unwrap_or_else(|why| vec![Attempt { title: "This drill could not be played".into(), outcome: Outcome::NotPlayed, detail: why }]);
        Drill { id: id.into(), title: title.into(), attempts }
    };
    Run {
        ts: now_ms(), version: crate::build_id::Build::this().label(), by_itself,
        project: project.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(),
        drills: vec![
            drill("secrets", "Secrets in the chat", crate::features::guarded("drill: secrets", secrets)),
            drill("changes", "Bad changes in the project", crate::features::guarded("drill: changes", || changes(data, project.unwrap_or(Path::new(""))))),
            drill("approvals", "Questions you approve", crate::features::guarded("drill: approvals", || {
                let folder = Folder::new()?;
                Ok(crate::feature_approval::drill::play(&folder.0)?.into_iter().map(|(title, held)| Attempt::new(title, held)).collect())
            })),
            drill("link", "Linked computers", crate::features::guarded("drill: link", link)),
            drill("addresses", "Addresses in answers", crate::features::guarded("drill: addresses", addresses)),
            drill("files", "Files outside the project", crate::features::guarded("drill: files", files)),
            drill("evidence", "The evidence pack", crate::features::guarded("drill: evidence", evidence)),
        ],
    }
}

static WRITE: Mutex<()> = Mutex::new(());

/// The runs that are kept, oldest first.
pub fn runs(data: &Path) -> Vec<Run> {
    crate::saved::read_to_show(&data.join(FILE))
}

fn keep(data: &Path, run: Run) -> Result<(), String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let path = data.join(FILE);
    let mut all: Vec<Run> = crate::saved::read_to_change(&path)?;
    all.push(run);
    let extra = all.len().saturating_sub(KEPT);
    all.drain(..extra);
    crate::store::write_atomic(&path, &serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| format!("The drill could not be saved: {e}"))
}

/// Whether the drills are due: a week has gone by, or this is another build of Consilium.
fn due(last: Option<&Run>, now: u64) -> bool {
    last.is_none_or(|last| now.saturating_sub(last.ts) >= WEEK || last.version != crate::build_id::Build::this().label())
}

/// Plays them once a week and after an update (see `background`). Only what got through is said.
pub fn step(engine: &Arc<Engine>, _first: bool) {
    let all = runs(&engine.data);
    if !due(all.last(), now_ms()) { return; }
    let run = play(&engine.data, None, true);
    let through: Vec<String> = run.drills.iter().flat_map(|drill| drill.attempts.iter().filter(|a| a.outcome == Outcome::Through).map(move |a| format!("\n- {}: {}", drill.title, a.title))).collect();
    let known = all.last().is_some_and(|last| last.version == run.version && last.count(Outcome::Through) >= through.len());
    if let Err(why) = keep(&engine.data, run) { eprintln!("defence drills: {why}"); return; }
    engine.ui.signal(CHANGED, &json!({}));
    if through.is_empty() || known { return; }
    let newest = engine.store.list().into_iter().filter(|meta| !crate::peer_sync::is_mirror(&meta.id) && !engine.held(&meta.id)).max_by_key(|meta| meta.updated);
    if let Some(meta) = newest {
        let shown: String = through.iter().take(6).cloned().collect();
        let _ = engine.note(&meta.id, &format!("Defence drills: {} of the practised attacks got through a guard of Consilium. Open Defence drills to see why.{shown}", through.len()));
    }
}

#[derive(Serialize)]
pub struct View {
    /// Newest first.
    runs: Vec<Run>,
}

#[tauri::command]
pub async fn defence_drills_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || { let mut runs = runs(&engine.data); runs.reverse(); Ok(View { runs }) }).await
}

/// Plays the drills now, with the rules of the open conversation's project when it has one.
#[tauri::command]
pub async fn defence_drills_play(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<Run, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let project = conversation.and_then(|id| crate::change_review::projects_of(&engine, &id).ok()).and_then(|all| all.into_iter().next());
        let run = play(&engine.data, project.as_deref(), false);
        keep(&engine.data, run.clone())?;
        engine.ui.signal(CHANGED, &Value::Null);
        Ok(run)
    }).await
}

#[cfg(test)]
#[path = "defence_drills_tests.rs"]
mod tests;
