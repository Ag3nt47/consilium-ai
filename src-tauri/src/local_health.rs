//! Looking after the local models: finding out why one will not run, telling the council, and
//! letting council members put it right.
//!
//! - `examine` checks a local model step by step: is its program installed, does its server
//!   answer, is the model there, is there memory and disk for it, and does it answer a test
//!   question. `Findings::report` turns that into a note with the exact fix for each problem.
//!   Consilium posts it to the conversation when a local model fails to start or to answer, so the
//!   other council members see what is wrong and can help.
//! - Council members act with a line of their own in a reply: `LOCAL_AI: check @id`,
//!   `LOCAL_AI: start @id` (force starts require the human's power dialog),
//!   `LOCAL_AI: stop @id`, `LOCAL_AI: rules @id` (the rule-book check) and `LOCAL_AI: cleanup`.
//! - `cleanup` frees what is safe to free: memory held by local models nobody is using, and
//!   Consilium's own leftover temporary files. It never closes the person's apps and never deletes
//!   their files or models; it lists those as commands for the person to approve.
//!
//! Nothing here switches off or unloads a model that is answering, in this conversation or any
//! other: `auto_power` knows every model at work in this app, and each switch-off asks it first.

use crate::customai::CustomAi;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
/// A model that has to be read from disk first can take this long to give its first word.
const TEST_TIMEOUT: Duration = Duration::from_secs(120);
/// The same model's trouble is reported to a conversation once in this time.
const REPORT_EVERY: Duration = Duration::from_secs(10 * 60);
/// Below this much free disk a model can fail to load or to be pulled.
const LOW_DISK_MB: u64 = 5 * 1024;
/// A temporary file from an interrupted save is safe to remove after this long.
const STALE_TEMP: Duration = Duration::from_secs(60 * 60);
const MAX_LISTED: usize = 6;
const MAX_DIRECTIVES: usize = 4;

/// What a council member asked for with a `LOCAL_AI:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directive {
    Check(String),
    Start { id: String, force: bool },
    Stop(String),
    /// Ask it the rule-book check (see `rulebooks::confirm`).
    Rules(String),
    Cleanup,
}

/// The `LOCAL_AI:` lines of a reply, outside command boxes; at most a few per reply.
pub fn directives(reply: &str) -> Vec<Directive> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in reply.lines() {
        let line = line.trim();
        if fenced {
            fenced = !crate::runcmd::fenced_block_end(line);
            continue;
        }
        if crate::runcmd::fenced_block_start(line).is_some() {
            fenced = true;
            continue;
        }
        let Some(rest) = crate::store::strip_prefix_ignore_ascii_case(line, "LOCAL_AI:") else { continue };
        let mut words = rest.split_whitespace();
        let verb = words.next().unwrap_or_default().to_lowercase();
        let id = words
            .next()
            .map(|word| word.trim_start_matches('@').trim_end_matches(['.', ',', ';']).to_lowercase())
            .filter(|id| !id.is_empty());
        let directive = match (verb.as_str(), id) {
            ("cleanup" | "clean" | "clean-up", _) => Directive::Cleanup,
            ("check" | "verify" | "test", Some(id)) => Directive::Check(id),
            ("start" | "on", Some(id)) => Directive::Start { id, force: false },
            ("force", Some(id)) => Directive::Start { id, force: true },
            ("stop" | "off", Some(id)) => Directive::Stop(id),
            ("rules" | "rulebooks" | "rule-books", Some(id)) => Directive::Rules(id),
            _ => continue,
        };
        if !out.contains(&directive) && out.len() < MAX_DIRECTIVES {
            out.push(directive);
        }
    }
    out
}

/// What a check-up of one local model found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Findings {
    pub id: String,
    pub name: String,
    pub model: String,
    pub base_url: String,
    /// "ollama", "lm-studio" or "openai-compatible".
    pub runner: String,
    /// For Ollama: whether its program is on this computer. None when that does not apply.
    pub program_found: Option<bool>,
    pub server_answers: bool,
    /// None when the server could not be asked.
    pub model_installed: Option<bool>,
    /// Some of the models the server does have, for a wrong or missing model name.
    pub listed: Vec<String>,
    pub model_mb: Option<u64>,
    pub available_mb: u64,
    pub total_mb: u64,
    pub free_disk_mb: u64,
    pub cpu_percent: u8,
    /// The test question: how long the answer took, or why there was none. None when not asked.
    pub test: Option<Result<u64, String>>,
    /// It was answering a request when checked, so no test question was put in its way.
    pub at_work: bool,
}

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

fn runner_name(runner: &str) -> &'static str {
    match runner {
        "ollama" => "Ollama",
        "lm-studio" => "LM Studio",
        _ => "its server",
    }
}

impl Findings {
    /// What the model needs to run, from its file size; None when the size is unknown.
    fn needs_mb(&self) -> Option<u64> {
        self.model_mb.map(|mb| (mb as f64 * 1.15) as u64 + 1024)
    }

    fn short_of_memory(&self) -> bool {
        self.needs_mb().is_some_and(|need| need > self.available_mb)
    }

    pub fn runs(&self) -> bool {
        matches!(self.test, Some(Ok(_)))
    }

    /// Each thing that is wrong, with how to put it right, most basic first.
    fn problems(&self, os: &str) -> Vec<String> {
        let id = &self.id;
        let mut out = Vec::new();
        if !self.server_answers {
            match (self.runner.as_str(), self.program_found) {
                ("ollama", Some(false)) => {
                    let how = match os {
                        "macos" => "On this Mac: `brew install ollama`, or the app from https://ollama.com/download.",
                        "windows" => "On Windows: `winget install Ollama.Ollama`, or the installer from https://ollama.com/download.",
                        _ => "On Linux: follow https://ollama.com/download/linux.",
                    };
                    out.push(format!(
                        "Ollama is not installed on this computer. {how} Installing needs the human's approval: post the command as an install request. Then `ollama pull {}` and `LOCAL_AI: start @{id}`.",
                        self.model
                    ));
                }
                ("ollama", _) => out.push(format!(
                    "Ollama is installed but its server is not answering at {}. Write `LOCAL_AI: start @{id}` and Consilium starts it; by hand it is `ollama serve`.",
                    self.base_url
                )),
                ("lm-studio", _) => out.push(format!(
                    "LM Studio's server is not answering at {}. The human opens LM Studio, loads {}, and switches on its local server (Developer tab).",
                    self.base_url, self.model
                )),
                _ => out.push(format!(
                    "Nothing answers at {}. Write `LOCAL_AI: start @{id}` if Consilium has a launcher for it; otherwise the human starts its server.",
                    self.base_url
                )),
            }
        }
        if self.model_installed == Some(false) {
            let have = if self.listed.is_empty() { String::new() } else { format!(" It does have: {}.", self.listed.join(", ")) };
            out.push(match self.runner.as_str() {
                "ollama" => format!(
                    "The model {} is not installed in Ollama.{have} Run `ollama pull {}` in a command box (it downloads several GB and needs the internet), or change this AI to a model that is installed.",
                    self.model, self.model
                ),
                _ => format!(
                    "{} does not have the model {} loaded.{have} The human loads it there, or changes this AI's model name to one that is.",
                    capitalised(runner_name(&self.runner)), self.model
                ),
            });
        }
        if let Some(need) = self.needs_mb().filter(|_| self.short_of_memory()) {
            out.push(format!(
                "Memory is short: it needs about {} and {} is free. `LOCAL_AI: cleanup` can release idle automatically started models. Retry `LOCAL_AI: start @{id}` once memory is available, or the human can explicitly choose Start anyway in the model's power dialog.",
                gb(need), gb(self.available_mb)
            ));
        }
        if self.free_disk_mb > 0 && self.free_disk_mb < LOW_DISK_MB {
            out.push(format!(
                "The disk is nearly full ({} free). `LOCAL_AI: cleanup` removes Consilium's leftover temporary files and lists the installed models nobody uses, which the human can delete.",
                gb(self.free_disk_mb)
            ));
        }
        if let Some(Err(why)) = &self.test {
            let low = why.to_lowercase();
            let hint = if ["out of memory", "not enough memory", "insufficient memory", "requires more system memory", "failed to allocate memory"].iter().any(|phrase| low.contains(phrase)) {
                format!(" The response reported insufficient memory. Recheck available memory and retry `LOCAL_AI: check @{id}` once it is available.")
            } else if low.contains("timed out") || low.contains("timeout") {
                " It may still be loading, or be too big for this computer: check again in a minute, and if it stays slow let the scout in Local AIs pick a model that fits.".to_string()
            } else {
                String::new()
            };
            out.push(format!("Its server answers, but the model did not answer a test question: {why}.{hint}"));
        }
        out
    }

    /// The note for the council: what was checked, what is wrong, and how to fix it.
    pub fn report(&self, os: &str) -> String {
        let mut lines = vec![format!(
            "Local AI check: {} (model {}, {} at {})",
            self.name,
            if self.model.is_empty() { "not set" } else { &self.model },
            runner_name(&self.runner),
            self.base_url
        )];
        if let Some(found) = self.program_found {
            lines.push(format!("- Ollama program: {}.", if found { "installed" } else { "not found on this computer" }));
        }
        lines.push(format!("- Server: {}.", if self.server_answers { "answering" } else { "not answering" }));
        match self.model_installed {
            Some(true) => lines.push(match self.model_mb {
                Some(mb) => format!("- Model: installed ({}).", gb(mb)),
                None => "- Model: installed.".to_string(),
            }),
            Some(false) => lines.push("- Model: not installed.".to_string()),
            None => {}
        }
        lines.push(format!(
            "- This computer: {} of {} memory free, {} of disk free, processor {}% busy.",
            gb(self.available_mb), gb(self.total_mb), gb(self.free_disk_mb), self.cpu_percent
        ));
        match &self.test {
            Some(Ok(ms)) => lines.push(format!("- Test question: answered in {:.1} s.", *ms as f64 / 1000.0)),
            Some(Err(_)) => lines.push("- Test question: no answer.".to_string()),
            None if self.at_work => lines.push("- Test question: not asked, because it is answering a request right now.".to_string()),
            None => lines.push("- Test question: not asked, because of the above.".to_string()),
        }
        let problems = self.problems(os);
        if problems.is_empty() {
            lines.push(if self.runs() {
                format!("{} runs. Mention @{} to give it work.", self.name, self.id)
            } else if self.at_work {
                format!("{} is at work. Write `LOCAL_AI: check @{}` when it has answered to test it.", self.name, self.id)
            } else {
                format!("Nothing is wrong that Consilium can see. Write `LOCAL_AI: check @{}` to test it again.", self.id)
            });
            return lines.join("\n");
        }
        lines.push(if self.runs() {
            format!("{} runs, with a warning:", self.name)
        } else {
            "What is wrong, and how to fix it:".to_string()
        });
        for (i, problem) in problems.iter().enumerate() {
            lines.push(format!("{}. {problem}", i + 1));
        }
        if !self.runs() {
            lines.push(format!(
                "Any council member can help: take it with a TASK: line, fix it, then write `LOCAL_AI: check @{}` on a line of its own to test that it runs.",
                self.id
            ));
        }
        lines.join("\n")
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

fn runner_of(base_url: &str) -> String {
    match reqwest::Url::parse(base_url).ok().and_then(|url| url.port_or_known_default()) {
        Some(11434) => "ollama",
        Some(1234) => "lm-studio",
        _ => "openai-compatible",
    }
    .into()
}

/// Whether a program of this name is in a folder on PATH.
pub(crate) fn on_path(program: &str) -> bool {
    installed(program).is_some()
}

/// Where `program` is. An app opened from the Finder or a desktop menu has a shorter search path
/// than a terminal, so the usual install folders are looked in too.
pub(crate) fn installed(program: &str) -> Option<std::path::PathBuf> {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    let own: Vec<_> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    let find = |dirs: Vec<std::path::PathBuf>| dirs.into_iter().map(|dir| dir.join(&file)).find(|path| path.is_file());
    find(own).or_else(|| find(crate::searchpath::dirs()))
}

#[derive(Deserialize)]
struct ModelList {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    #[serde(default)]
    id: String,
}

fn same_model(a: &str, b: &str) -> bool {
    crate::local_scout::canonical(a) == crate::local_scout::canonical(b)
}

/// Whether this AI is answering right now: in this turn (`busy`) or in any other conversation.
fn answering(busy: &[String], id: &str) -> bool {
    busy.iter().any(|other| other == id) || crate::auto_power::global().is_busy(id)
}

/// Switches a local model off without holding up the other answers: stopping a server waits for
/// its process to end.
async fn switch_off(id: &str) -> Option<crate::localpower::PowerReport> {
    let id = id.to_string();
    tokio::task::spawn_blocking(move || crate::localpower::turn_off(&id)).await.ok()
}

/// For a model that runs on a paired computer: why it is not checked from here. This computer's
/// memory, disk and programs say nothing about that one's.
fn hosted_elsewhere(entry: &CustomAi) -> Option<String> {
    entry.host.as_deref().filter(|host| !host.is_empty() && *host != "local").map(|_| {
        format!(
            "Local AI check: {} runs on a paired computer, so it cannot be checked, started or stopped from this one. Open Consilium on that computer and write `LOCAL_AI: check @{}` there.",
            entry.name, entry.id
        )
    })
}

/// Memory, disk and processor at one moment.
#[derive(Debug, Clone, Copy, Default)]
struct Sample {
    available_mb: u64,
    total_mb: u64,
    free_disk_mb: u64,
    cpu_percent: u8,
}

/// Measures this computer; `path` picks the disk. Off the async threads: it can take a moment.
async fn sample(path: &Path) -> Sample {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let host = crate::resources::HostResources::sample("", Some(&path));
        Sample {
            available_mb: host.available_memory_mb.unwrap_or(0),
            total_mb: host.total_memory_mb,
            free_disk_mb: host.free_disk_bytes / (1024 * 1024),
            cpu_percent: host.cpu_percent,
        }
    })
    .await
    .unwrap_or_default()
}

/// Checks one local model, step by step. `ask` is false to skip the test question.
pub async fn examine(entry: &CustomAi, data: &Path, ask: bool) -> Findings {
    let base = entry.base_url.trim_end_matches('/').to_string();
    let runner = runner_of(&base);
    let now = sample(data).await;
    let mut found = Findings {
        id: entry.id.clone(),
        name: entry.name.clone(),
        model: entry.model.clone(),
        base_url: base.clone(),
        program_found: (runner == "ollama").then(|| on_path("ollama")),
        runner,
        available_mb: now.available_mb,
        total_mb: now.total_mb,
        free_disk_mb: now.free_disk_mb,
        cpu_percent: now.cpu_percent,
        ..Findings::default()
    };
    let Ok(client) = reqwest::Client::builder().user_agent("Consilium").timeout(PROBE_TIMEOUT).build() else { return found };
    let listed = match client.get(format!("{base}/models")).send().await {
        Ok(response) if response.status().is_success() => crate::web_answer::json::<ModelList>(response).await.ok(),
        _ => None,
    };
    found.server_answers = listed.is_some();
    // A server that answers is proof enough that its program is there, wherever it is installed.
    if found.server_answers && found.program_found == Some(false) {
        found.program_found = Some(true);
    }
    let Some(listed) = listed else { return found };
    let names: Vec<String> = listed.data.into_iter().map(|model| model.id).filter(|id| !id.is_empty()).collect();
    if !entry.model.is_empty() {
        found.model_installed = Some(names.iter().any(|name| same_model(name, &entry.model)));
    }
    found.listed = names.into_iter().take(MAX_LISTED).collect();
    if found.runner == "ollama" {
        let native = base.trim_end_matches("/v1");
        if let Ok(tags) = crate::ollama::list_models(Some(native)).await {
            found.model_mb = tags.iter().find(|tag| same_model(&tag.name, &entry.model)).map(|tag| tag.size / (1024 * 1024));
        }
    }
    if !ask || found.model_installed == Some(false) {
        return found;
    }
    let started = Instant::now();
    let mut body = serde_json::json!({
        "messages": [{ "role": "user", "content": "Reply with the one word: ready" }],
        "max_tokens": 8,
        "stream": false,
    });
    if !entry.model.is_empty() {
        body["model"] = entry.model.clone().into();
    }
    let answer = crate::ollama_window::request(&client, &base, &body).timeout(TEST_TIMEOUT).send().await;
    found.test = Some(match answer {
        Err(error) if error.is_timeout() => Err(format!("it timed out after {} s", TEST_TIMEOUT.as_secs())),
        Err(error) => Err(error.without_url().to_string()),
        Ok(response) => {
            let status = response.status();
            // A test answer that broke off is a failed test; what it says then is why.
            let text = crate::ollama_window::completion(crate::web_answer::refusal(response).await);
            let said = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|value| value["choices"][0]["message"].as_object().cloned())
                .is_some();
            if status.is_success() && said {
                Ok(started.elapsed().as_millis() as u64)
            } else {
                let detail: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
                Err(format!("HTTP {}{}", status.as_u16(), if detail.is_empty() { String::new() } else { format!(": {detail}") }))
            }
        }
    });
    // The numbers the council reads are those after the model has loaded.
    let after = sample(data).await;
    found.available_mb = after.available_mb;
    found.cpu_percent = after.cpu_percent;
    found
}

fn reported() -> &'static Mutex<HashMap<(String, String), Instant>> {
    static REPORTED: OnceLock<Mutex<HashMap<(String, String), Instant>>> = OnceLock::new();
    REPORTED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Whether this model's trouble is due a report in this conversation; marks it reported.
fn due(conversation: &str, id: &str, now: Instant) -> bool {
    let mut seen = reported().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = (conversation.to_string(), id.to_string());
    if seen.get(&key).is_some_and(|at| now.duration_since(*at) < REPORT_EVERY) {
        return false;
    }
    seen.insert(key, now);
    true
}

/// The note for the council after a local model failed to start or answer; None when the same
/// trouble was reported to this conversation a little while ago, or the AI is not a local model.
pub async fn trouble(conversation: &str, id: &str, data: &Path) -> Option<String> {
    let entry = crate::customai::entry(id).filter(|entry| entry.local)?;
    if !due(conversation, id, Instant::now()) {
        return None;
    }
    if let Some(elsewhere) = hosted_elsewhere(&entry) {
        return Some(elsewhere);
    }
    // No test question: it has just failed one, and a second would hold a stuck server longer.
    let found = examine(&entry, data, false).await;
    let mut report = found.report(std::env::consts::OS);
    report = report.replacen("- Test question: not asked, because of the above.\n", "", 1);
    Some(report)
}

fn local_entry(id: &str) -> Result<CustomAi, String> {
    let entry = crate::customai::entry(id)
        .filter(|entry| entry.local)
        .ok_or_else(|| format!("LOCAL_AI: @{id} is not a local model in Consilium, so nothing was done."))?;
    match hosted_elsewhere(&entry) {
        Some(elsewhere) => Err(elsewhere),
        None => Ok(entry),
    }
}

/// Only the configured model on this computer can receive the short readiness probe.
/// Keep a switched-off model off even if its server also serves another AI.
pub(crate) async fn check_on_demand(id: &str, data: &Path) -> Result<String, String> {
    let entry = local_entry(id)?;
    if crate::localpower::loopback_port(&entry.base_url).is_none() {
        return Err("This check is only available for a model server on this computer.".into());
    }
    let on = crate::localpower::state(id) == Some("on");
    Ok(manual_report(&entry, data, on).await)
}

async fn manual_report(entry: &CustomAi, data: &Path, on: bool) -> String {
    let busy = answering(&[], &entry.id);
    let ask = on && !busy;
    let _asking = ask.then(|| crate::auto_power::global().busy(&entry.id));
    let mut found = examine(entry, data, ask).await;
    found.at_work = busy;
    let report = found.report(std::env::consts::OS);
    if on || busy {
        report
    } else {
        format!("This AI is off or still starting. The test question was skipped.\n{report}")
    }
}

/// What `cleanup` freed and what it found, as a note.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cleaned {
    pub memory_before_mb: u64,
    pub memory_after_mb: u64,
    pub disk_before_mb: u64,
    pub disk_after_mb: u64,
    pub cpu_percent: u8,
    /// What was done, in plain words.
    pub done: Vec<String>,
    /// Local models that are on and idle but were switched on by a person or a council member,
    /// so they are not this clean-up's to switch off: `(name, id)`.
    pub left_on: Vec<(String, String)>,
    /// Installed models no council AI uses: `(tag, size in MB)`.
    pub unused_models: Vec<(String, u64)>,
    pub top_apps: Vec<String>,
}

impl Cleaned {
    pub fn report(&self) -> String {
        let mut lines = vec!["Local AI clean-up".to_string()];
        if self.done.is_empty() {
            lines.push("- Nothing needed freeing: no idle local model was holding memory and Consilium had no leftover temporary files.".into());
        }
        lines.extend(self.done.iter().map(|done| format!("- {done}")));
        if !self.left_on.is_empty() {
            let named = self.left_on.iter().map(|(name, id)| format!("{name} (`LOCAL_AI: stop @{id}`)")).collect::<Vec<_>>().join(", ");
            lines.push(format!(
                "- On and idle, but switched on by a person or a council member, so left on: {named}. Stop one with its line if its memory is needed."
            ));
        }
        lines.push(format!(
            "- Memory free: {} before, {} now. Disk free: {} before, {} now. Processor {}% busy.",
            gb(self.memory_before_mb), gb(self.memory_after_mb), gb(self.disk_before_mb), gb(self.disk_after_mb), self.cpu_percent
        ));
        if !self.unused_models.is_empty() {
            let total: u64 = self.unused_models.iter().map(|(_, mb)| mb).sum();
            lines.push(format!(
                "- Installed models no council AI uses ({} in all). Consilium does not delete models; if the human agrees, post the command in a command box:",
                gb(total)
            ));
            for (name, mb) in self.unused_models.iter().take(MAX_LISTED) {
                lines.push(format!("  `ollama rm {name}` frees {}", gb(*mb)));
            }
        }
        if !self.top_apps.is_empty() {
            lines.push(format!(
                "- Using the most memory now: {}. Consilium never closes the human's apps; ask them if one can go.",
                self.top_apps.join(", ")
            ));
        }
        lines.join("\n")
    }
}

/// Files left by saves that were interrupted, old enough to be dead. Only the exact name
/// `store::write_atomic` gives them counts (`name.<pid>-<8 hex digits>.tmp`), and folders of the
/// person's own attachments are never looked into.
fn stale_temp_files(dir: &Path, depth: usize, now: SystemTime, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_dir() {
            if depth > 0 && !name.ends_with(".files") {
                stale_temp_files(&path, depth - 1, now, out);
            }
            continue;
        }
        let Some(stem) = name.strip_suffix(".tmp") else { continue };
        let Some((_, mark)) = stem.rsplit_once('.') else { continue };
        let atomic = mark.split_once('-').is_some_and(|(pid, random)| {
            !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && random.len() == 8 && random.bytes().all(|b| b.is_ascii_hexdigit())
        });
        let old = meta.modified().ok().and_then(|at| now.duration_since(at).ok()).is_some_and(|age| age >= STALE_TEMP);
        if atomic && old {
            out.push(path);
        }
    }
}

#[derive(Deserialize)]
struct Loaded {
    #[serde(default)]
    models: Vec<LoadedModel>,
}

#[derive(Deserialize)]
struct LoadedModel {
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: u64,
}

/// Frees what is safe to free. `busy` are the AIs answering in this turn and `keep` those the
/// same reply asks to start; their models are left alone, as is any model answering elsewhere.
pub async fn cleanup(data: &Path, busy: &[String], keep: &[String]) -> Cleaned {
    let before = sample(data).await;
    let mut cleaned =
        Cleaned { memory_before_mb: before.available_mb, disk_before_mb: before.free_disk_mb, ..Cleaned::default() };
    let locals: Vec<CustomAi> = crate::customai::local_models()
        .into_iter()
        .filter_map(|model| crate::customai::entry(&model.id))
        .filter(|entry| hosted_elsewhere(entry).is_none())
        .collect();
    let in_use = |entry: &CustomAi| keep.contains(&entry.id) || answering(busy, &entry.id);

    // Local model servers that are on with nobody using them. Only those Consilium switched on by
    // itself are its to switch off; `turn_off_if_auto_idle` checks ownership and busy state before changing power, so a model
    // that starts answering in another conversation meanwhile stays on.
    for entry in locals.iter().filter(|entry| !in_use(entry)) {
        if !(crate::localpower::controlled(&entry.id) && crate::localpower::is_on(&entry.id)) {
            continue;
        }
        let id = entry.id.clone();
        let switched = tokio::task::spawn_blocking(move || crate::localpower::turn_off_if_auto_idle(&id)).await.ok().flatten();
        if switched.is_some() {
            cleaned.done.push(format!("Turned off {}, which Consilium had switched on and nobody was using. `LOCAL_AI: start @{}` turns it back on.", entry.name, entry.id));
        } else if !crate::auto_power::global().is_busy(&entry.id) {
            cleaned.left_on.push((entry.name.clone(), entry.id.clone()));
        }
    }

    // Models Ollama still holds in memory. Asking it to let go keeps Ollama itself running.
    let mut endpoints: Vec<String> = locals
        .iter()
        .filter(|entry| runner_of(&entry.base_url) == "ollama")
        .map(|entry| entry.base_url.trim_end_matches('/').trim_end_matches("/v1").to_string())
        .collect();
    endpoints.sort();
    endpoints.dedup();
    if let Ok(client) = reqwest::Client::builder().user_agent("Consilium").timeout(PROBE_TIMEOUT).build() {
        for endpoint in &endpoints {
            let loaded = match client.get(format!("{endpoint}/api/ps")).send().await {
                Ok(response) => crate::web_answer::json::<Loaded>(response).await.map(|loaded| loaded.models).unwrap_or_default(),
                Err(_) => continue,
            };
            for model in loaded {
                let answering = locals.iter().any(|entry| in_use(entry) && same_model(&entry.model, &model.name));
                if answering || model.name.is_empty() {
                    continue;
                }
                let body = serde_json::json!({ "model": model.name, "keep_alive": 0 });
                if client.post(format!("{endpoint}/api/generate")).json(&body).send().await.is_ok_and(|r| r.status().is_success()) {
                    cleaned.done.push(format!("Unloaded {} from Ollama's memory ({}). It loads again when next asked.", model.name, gb(model.size / (1024 * 1024))));
                }
            }
            if let Ok(tags) = crate::ollama::list_models(Some(endpoint)).await {
                for tag in tags {
                    if !locals.iter().any(|entry| same_model(&entry.model, &tag.name)) {
                        cleaned.unused_models.push((tag.name, tag.size / (1024 * 1024)));
                    }
                }
            }
        }
    }
    cleaned.unused_models.sort_by_key(|model| std::cmp::Reverse(model.1));

    // Consilium's own leftovers on disk.
    let folder = data.to_path_buf();
    let removed = tokio::task::spawn_blocking(move || {
        let mut stale = Vec::new();
        stale_temp_files(&folder, 2, SystemTime::now(), &mut stale);
        let mut bytes = 0u64;
        let mut count = 0usize;
        for path in stale {
            let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            if std::fs::remove_file(&path).is_ok() {
                bytes += size;
                count += 1;
            }
        }
        (count, bytes)
    })
    .await
    .unwrap_or_default();
    if removed.0 > 0 {
        cleaned.done.push(format!(
            "Removed {} leftover temporary file{} of Consilium's own ({:.1} MB).",
            removed.0, if removed.0 == 1 { "" } else { "s" }, removed.1 as f64 / 1_048_576.0
        ));
    }

    tokio::time::sleep(Duration::from_millis(600)).await;
    let after = sample(data).await;
    cleaned.memory_after_mb = after.available_mb;
    cleaned.disk_after_mb = after.free_disk_mb;
    cleaned.cpu_percent = after.cpu_percent;
    cleaned.top_apps = tokio::task::spawn_blocking(|| crate::localpower::top_apps(4)).await.unwrap_or_default();
    cleaned
}

/// Carries out a reply's `LOCAL_AI:` lines for `by` and gives one note for each. A clean-up
/// goes first and spares the models the same reply starts, so "force it on, then clean up" does
/// not switch off what it has just started. `stopped` is asked before each line: after Stop,
/// nothing more is started or switched off.
/// How a local model answered the rule-book check, as a note.
async fn rule_book_check(entry: &CustomAi, data: &Path) -> String {
    let dir = crate::rulebooks::library_dir(data);
    // Counted as at work, so nothing switches it off between the question and the answer.
    let _asking = crate::auto_power::global().busy(&entry.id);
    match crate::rulebooks::confirm(entry, &dir).await {
        Ok(checked) => checked.note(),
        Err(why) => format!(
            "{} could not be asked the rule-book check: {}. `LOCAL_AI: check @{}` says what is wrong with it.",
            entry.name,
            why.trim_end_matches('.'),
            entry.id
        ),
    }
}

/// Carries out `LOCAL_AI:` lines. A running local model is asked the rule-book check when due.
pub async fn act(
    directives: Vec<Directive>,
    by: &str,
    data: &Path,
    busy: &[String],
    stopped: &(dyn Fn() -> bool + Send + Sync),
) -> Vec<String> {
    let starting: Vec<String> = directives
        .iter()
        .filter_map(|directive| match directive {
            Directive::Start { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    let (first, rest): (Vec<Directive>, Vec<Directive>) = directives.into_iter().partition(|directive| *directive == Directive::Cleanup);
    let mut notes = Vec::new();
    for directive in first.into_iter().chain(rest) {
        if stopped() {
            break;
        }
        let note = match directive {
            Directive::Cleanup => format!("{by} asked for a clean-up.\n{}", cleanup(data, busy, &starting).await.report()),
            Directive::Check(id) => match local_entry(&id) {
                Err(why) => why,
                // A test question would queue behind the answer it is giving and time out.
                Ok(entry) if answering(busy, &id) => {
                    let mut found = examine(&entry, data, false).await;
                    found.at_work = true;
                    found.report(std::env::consts::OS)
                }
                Ok(entry) => examine(&entry, data, true).await.report(std::env::consts::OS),
            },
            Directive::Rules(id) => match local_entry(&id) {
                Err(why) => why,
                // The questions would queue behind the answer it is giving and time out.
                Ok(entry) if answering(busy, &id) => {
                    format!("{} is answering right now. Ask for its rule-book check again when it has finished.", entry.name)
                }
                Ok(entry) => rule_book_check(&entry, data).await,
            },
            Directive::Stop(id) => match local_entry(&id) {
                Err(why) => why,
                Ok(entry) if answering(busy, &id) => format!("{} is answering right now, so it was left on.", entry.name),
                Ok(entry) => {
                    // No longer one Consilium switched on by itself: nothing else switches it off twice.
                    crate::auto_power::global().release(&id);
                    match switch_off(&id).await {
                        Some(report) => format!("{by} switched off local model {}. {}", entry.name, report.detail),
                        None => format!("{} could not be switched off.", entry.name),
                    }
                }
            },
            Directive::Start { id, force: true } => format!("{by} requested a forced start for @{id}. This requires the human's explicit Start anyway confirmation in its local power dialog. No forced start was performed."),
            Directive::Start { id, force: false } => match local_entry(&id) {
                Err(why) => why,
                Ok(entry) => {
                    let result = crate::localpower::turn_on(&id, false).await;
                    let on = matches!(&result, Ok(report) if report.state == "on");
                    let mut note = format!(
                        "{by} asked to start {}. {}",
                        entry.name,
                        crate::localpower::status_note(&entry.name, &result)
                    );
                    if on {
                        // Being switched on is not yet proof that it answers.
                        let found = examine(&entry, data, true).await;
                        note.push('\n');
                        note.push_str(&found.report(std::env::consts::OS));
                        // Every local model shows it has read the rules as it comes online.
                        let dir = crate::rulebooks::library_dir(data);
                        if found.runs() && !answering(busy, &id) {
                            let _asking = crate::auto_power::global().busy(&id);
                            if let Some(checked) = crate::rulebooks::confirm_online(&id, &dir).await {
                                note.push('\n');
                                note.push_str(&checked);
                            }
                        }
                    } else if matches!(&result, Ok(report) if report.short_by_mb.is_some()) {
                        note.push_str(&format!(
                            "\nRetry `LOCAL_AI: start @{id}` once memory is available. Only the human can authorize Start anyway in its local power dialog."
                        ));
                    } else {
                        let found = examine(&entry, data, false).await;
                        note.push('\n');
                        note.push_str(&found.report(std::env::consts::OS));
                    }
                    note
                }
            },
        };
        notes.push(note);
    }
    notes
}

/// The prompt section for a cloud AI that shares its council with local models.
pub fn for_council(locals: &[(String, String)]) -> String {
    let names: Vec<String> = locals.iter().map(|(id, name)| format!("{name} (@{id})")).collect();
    format!(
        "\n\nLOCAL AI CARE\nThe local models in this council ({}) run on this computer and can fail to start or to answer. When that happens \
         Consilium posts a \"Local AI check\" note saying what is wrong and how to fix it: help put it right, then verify. A line of its own in \
         your reply acts: `LOCAL_AI: check @id` tests that the model really answers and posts the result; `LOCAL_AI: start @id` switches it \
         on when memory permits; if it is short, wait until resources improve. Only the human can choose Start anyway in its power dialog. `LOCAL_AI: stop @id` switches it off; `LOCAL_AI: rules @id` asks it the rule-book check and posts \
         how it answered (local models get it by themselves when they come online and the check is due); `LOCAL_AI: cleanup` frees memory \
         held by idle local models and removes Consilium's leftover temporary files (it never closes the human's apps or deletes their files or \
         models). Installing software, pulling a model or deleting one changes the human's computer: post the exact command as a command box \
         or install request and say why.",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ollama(id: &str) -> Findings {
        Findings {
            id: id.into(),
            name: "Qwen Coder".into(),
            model: "qwen2.5-coder:7b".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            runner: "ollama".into(),
            program_found: Some(true),
            server_answers: true,
            model_installed: Some(true),
            listed: vec!["qwen2.5-coder:7b".into(), "llama3.2:latest".into()],
            model_mb: Some(4813),
            available_mb: 9 * 1024,
            total_mb: 16 * 1024,
            free_disk_mb: 52 * 1024,
            cpu_percent: 23,
            test: Some(Ok(3200)),
            at_work: false,
        }
    }

    #[test]
    fn council_members_act_with_a_line_of_their_own() {
        let reply = "I'll look at Qwen.\nLOCAL_AI: check @Qwen.\nlocal_ai: force qwen\nLOCAL_AI: start @llama\nLOCAL_AI: stop @phi\nLOCAL_AI: cleanup\nLOCAL_AI: check @qwen";
        assert_eq!(directives(reply), [
            Directive::Check("qwen".into()),
            Directive::Start { id: "qwen".into(), force: true },
            Directive::Start { id: "llama".into(), force: false },
            Directive::Stop("phi".into()),
        ], "a few per reply, each once");
        assert_eq!(directives("LOCAL_AI: clean-up"), [Directive::Cleanup]);
        assert_eq!(directives("LOCAL_AI: rules @qwen"), [Directive::Rules("qwen".into())]);
        // Talking about the lines, or quoting them in a command box, does nothing.
        assert!(directives("You can write `LOCAL_AI: force @qwen` to start it.\n```text\nLOCAL_AI: cleanup\n```\nLOCAL_AI: start\nLOCAL_AI: dance @qwen").is_empty());
    }

    #[test]
    fn a_model_that_runs_is_reported_as_running() {
        let report = ollama("qwen").report("linux");
        assert_eq!(report, "Local AI check: Qwen Coder (model qwen2.5-coder:7b, Ollama at http://127.0.0.1:11434/v1)\n\
            - Ollama program: installed.\n\
            - Server: answering.\n\
            - Model: installed (4.7 GB).\n\
            - This computer: 9.0 GB of 16.0 GB memory free, 52.0 GB of disk free, processor 23% busy.\n\
            - Test question: answered in 3.2 s.\n\
            Qwen Coder runs. Mention @qwen to give it work.");
        // It runs, but on the last of the disk: said as a warning, not a failure.
        let low = Findings { free_disk_mb: 2 * 1024, ..ollama("qwen") };
        let report = low.report("linux");
        assert!(report.contains("Qwen Coder runs, with a warning:\n1. The disk is nearly full (2.0 GB free)."), "{report}");
        assert!(!report.contains("Any council member can help"));
    }

    #[test]
    fn each_thing_wrong_comes_with_its_fix() {
        // Not installed at all: the install command for this system, which the human approves.
        let none = Findings { program_found: Some(false), server_answers: false, model_installed: None, model_mb: None, test: None, ..ollama("qwen") };
        let mac = none.report("macos");
        assert!(mac.contains("- Ollama program: not found on this computer.\n- Server: not answering.\n- This computer:"), "{mac}");
        assert!(mac.contains("- Test question: not asked, because of the above.\nWhat is wrong, and how to fix it:\n1. Ollama is not installed on this computer. On this Mac: `brew install ollama`"));
        assert!(mac.contains("Installing needs the human's approval") && mac.contains("`ollama pull qwen2.5-coder:7b` and `LOCAL_AI: start @qwen`"));
        assert!(none.report("windows").contains("`winget install Ollama.Ollama`"));
        assert!(none.report("linux").contains("https://ollama.com/download/linux"));
        assert!(mac.ends_with("then write `LOCAL_AI: check @qwen` on a line of its own to test that it runs."));

        // Installed, server down: Consilium can start it.
        let down = Findings { program_found: Some(true), ..none.clone() };
        assert!(down.report("linux").contains("1. Ollama is installed but its server is not answering at http://127.0.0.1:11434/v1. Write `LOCAL_AI: start @qwen`"));
        let studio = Findings { runner: "lm-studio".into(), program_found: None, base_url: "http://127.0.0.1:1234/v1".into(), ..none.clone() };
        let report = studio.report("windows");
        assert!(!report.contains("Ollama program") && report.contains("LM Studio's server is not answering at http://127.0.0.1:1234/v1. The human opens LM Studio"));

        // The model was never pulled; what is there instead is named.
        let missing = Findings { model_installed: Some(false), model_mb: None, listed: vec!["llama3.2:latest".into()], test: None, ..ollama("qwen") };
        let report = missing.report("linux");
        assert!(report.contains("- Model: not installed.") && report.contains("1. The model qwen2.5-coder:7b is not installed in Ollama. It does have: llama3.2:latest. Run `ollama pull qwen2.5-coder:7b`"), "{report}");

        // Too little memory, and a test that failed for it.
        let tight = Findings { available_mb: 3 * 1024, test: Some(Err("HTTP 500: model requires more system memory".into())), ..ollama("qwen") };
        let report = tight.report("linux");
        assert!(report.contains("1. Memory is short: it needs about 6.4 GB and 3.0 GB is free. `LOCAL_AI: cleanup` can release idle automatically started models. Retry `LOCAL_AI: start @qwen` once memory is available"), "{report}");
        assert!(report.contains("2. Its server answers, but the model did not answer a test question: HTTP 500: model requires more system memory. The response reported insufficient memory"));
        let slow = Findings { test: Some(Err("it timed out after 120 s".into())), ..ollama("qwen") };
        assert!(slow.report("linux").contains("let the scout in Local AIs pick a model that fits"));
    }

    /// A local server that lists `models` and answers a chat request with `chat` (status, body).
    async fn server(models: &'static str, chat: (&'static str, &'static str)) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                // Headers are enough to route by; the small bodies arrive with them.
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&raw).to_string();
                let (status, body) = if head.starts_with("GET /v1/models") {
                    ("200 OK", models)
                } else if head.starts_with("POST /v1/chat/completions") {
                    chat
                } else {
                    ("404 Not Found", "{}")
                };
                let response = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        base
    }

    fn entry(base_url: String, model: &str) -> CustomAi {
        CustomAi { id: "qwen".into(), name: "Qwen Coder".into(), base_url, model: model.into(), local: true, host: None, launcher: None }
    }

    #[tokio::test]
    async fn a_check_up_asks_the_model_itself_whether_it_runs() {
        const MODELS: &str = r#"{"data":[{"id":"qwen2.5-coder:7b"},{"id":"llama3.2:latest"}]}"#;
        const READY: &str = r#"{"choices":[{"message":{"role":"assistant","content":"ready"}}]}"#;
        let data = std::env::temp_dir();

        let mut found = examine(&entry(server(MODELS, ("200 OK", READY)).await, "qwen2.5-coder:7b"), &data, true).await;
        assert!(found.server_answers && found.model_installed == Some(true) && found.runs(), "{found:?}");
        assert_eq!(found.listed, ["qwen2.5-coder:7b", "llama3.2:latest"]);
        // Keep the report assertion independent of the machine running the test. The
        // sample itself remains covered by the real total-memory check below.
        found.available_mb = 8 * 1024;
        found.free_disk_mb = 64 * 1024;
        assert!(found.total_mb > 0 && found.report("linux").contains("Qwen Coder runs. Mention @qwen to give it work."));

        // The server is up but the model fails: its own words are passed on.
        let broken = examine(&entry(server(MODELS, ("500 Internal Server Error", r#"{"error":"model requires more system memory"}"#)).await, "qwen2.5-coder:7b"), &data, true).await;
        assert_eq!(broken.test, Some(Err(r#"HTTP 500: {"error":"model requires more system memory"}"#.to_string())));
        assert!(broken.report("linux").contains("The response reported insufficient memory"));

        // A model the server does not have is not asked anything.
        let missing = examine(&entry(server(MODELS, ("200 OK", READY)).await, "phi4"), &data, true).await;
        assert_eq!((missing.model_installed, missing.test.clone()), (Some(false), None));
        assert!(missing.report("linux").contains("does not have the model phi4 loaded. It does have: qwen2.5-coder:7b, llama3.2:latest."));

        // Nothing listening at all.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = format!("http://{}/v1", listener.local_addr().unwrap());
        drop(listener);
        let down = examine(&entry(closed.clone(), "qwen2.5-coder:7b"), &data, true).await;
        assert!(!down.server_answers && down.model_installed.is_none() && down.test.is_none());
        assert!(down.report("linux").contains(&format!("1. Nothing answers at {closed}. Write `LOCAL_AI: start @qwen`")));
    }

    #[tokio::test]
    async fn human_checks_only_ask_models_that_are_on_and_idle() {
        let base = server(r#"{"data":[{"id":"tiny"}]}"#, ("200 OK", r#"{"choices":[{"message":{"content":"ready"}}]}"#)).await;
        let mut model = entry(base, "tiny");
        model.id = "manual-health-test".into();
        let data = std::env::temp_dir();
        let off = manual_report(&model, &data, false).await;
        assert!(off.contains("off or still starting") && off.contains("Test question: not asked"), "{off}");
        let answering = crate::auto_power::global().busy(&model.id);
        let busy = manual_report(&model, &data, true).await;
        assert!(busy.contains("Test question: not asked, because it is answering"), "{busy}");
        drop(answering);
        let ready = manual_report(&model, &data, true).await;
        assert!(ready.contains("Test question: answered"), "{ready}");
        assert!(!crate::auto_power::global().is_busy(&model.id));
    }

    #[test]
    fn a_clean_up_says_what_it_freed_and_leaves_the_rest_to_the_human() {
        let cleaned = Cleaned {
            memory_before_mb: 2048, memory_after_mb: 7168, disk_before_mb: 4096, disk_after_mb: 4100, cpu_percent: 31,
            done: vec!["Unloaded llama3.2:latest from Ollama's memory (2.3 GB). It loads again when next asked.".into()],
            left_on: vec![("Qwen Coder".into(), "qwen".into())],
            unused_models: vec![("llama3.3:70b".into(), 43520), ("phi4:latest".into(), 9318)],
            top_apps: vec!["chrome (3.1 GB)".into()],
        };
        assert_eq!(cleaned.report(), "Local AI clean-up\n\
            - Unloaded llama3.2:latest from Ollama's memory (2.3 GB). It loads again when next asked.\n\
            - On and idle, but switched on by a person or a council member, so left on: Qwen Coder (`LOCAL_AI: stop @qwen`). Stop one with its line if its memory is needed.\n\
            - Memory free: 2.0 GB before, 7.0 GB now. Disk free: 4.0 GB before, 4.0 GB now. Processor 31% busy.\n\
            - Installed models no council AI uses (51.6 GB in all). Consilium does not delete models; if the human agrees, post the command in a command box:\n  \
            `ollama rm llama3.3:70b` frees 42.5 GB\n  \
            `ollama rm phi4:latest` frees 9.1 GB\n\
            - Using the most memory now: chrome (3.1 GB). Consilium never closes the human's apps; ask them if one can go.");
        assert!(Cleaned::default().report().contains("Nothing needed freeing"));
    }

    #[test]
    fn only_dead_temporary_files_of_an_interrupted_save_are_removed() {
        let dir = std::env::temp_dir().join(format!("consilium-health-{}", uuid::Uuid::new_v4()));
        let inner = dir.join("conversations");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(dir.join("chat.files")).unwrap();
        for name in [
            "council.json.4242-9f3a01bc.tmp", "conversations/a.jsonl.77-00ff00ff.tmp", "notes.tmp", "council.json",
            "draft.4242-xyz.tmp", "export.2024-ab.tmp", "chat.files/scan.11-0123abcd.tmp",
        ] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let mut stale = Vec::new();
        stale_temp_files(&dir, 2, SystemTime::now(), &mut stale);
        assert!(stale.is_empty(), "a save in progress is never touched");
        stale_temp_files(&dir, 2, SystemTime::now() + STALE_TEMP + Duration::from_secs(1), &mut stale);
        let mut names: Vec<String> = stale.iter().map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["a.jsonl.77-00ff00ff.tmp", "council.json.4242-9f3a01bc.tmp"], "only Consilium's own save names, never the person's files");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_model_at_work_is_left_alone_and_stop_ends_the_lines() {
        // A model answering in any conversation counts, not only one in this turn.
        assert!(!answering(&[], "health-test-qwen") && answering(&["health-test-qwen".into()], "health-test-qwen"));
        let at_work = crate::auto_power::global().busy("health-test-qwen");
        assert!(answering(&[], "health-test-qwen"));
        drop(at_work);
        assert!(!answering(&[], "health-test-qwen"));
        // It is not asked a test question behind the answer it is giving.
        let mut found = ollama("qwen");
        (found.test, found.at_work) = (None, true);
        let report = found.report("linux");
        assert!(report.contains("- Test question: not asked, because it is answering a request right now."), "{report}");
        assert!(report.ends_with("Qwen Coder is at work. Write `LOCAL_AI: check @qwen` when it has answered to test it."), "{report}");
        // A model that runs on a paired computer is not judged by this computer's memory and disk.
        let mut remote = entry("http://127.0.0.1:11434/v1".into(), "qwen2.5-coder:7b");
        assert_eq!(hosted_elsewhere(&remote), None);
        remote.host = Some("local".into());
        assert_eq!(hosted_elsewhere(&remote), None);
        remote.host = Some("node-7f".into());
        assert!(hosted_elsewhere(&remote).unwrap().contains("runs on a paired computer"));
        // The clean-up goes first whatever the order written, and after Stop nothing more is done.
        let data = std::env::temp_dir().join(format!("consilium-health-act-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let lines = || vec![Directive::Start { id: "health-test-none".into(), force: true }, Directive::Cleanup];
        let notes = act(lines(), "GPT", &data, &[], &|| false).await;
        assert_eq!(notes.len(), 2);
        assert!(notes[0].starts_with("GPT asked for a clean-up.\nLocal AI clean-up") && notes[1].contains("No forced start was performed"), "{notes:?}");
        assert!(act(lines(), "GPT", &data, &[], &|| true).await.is_empty());
        let asked = act(vec![Directive::Rules("health-test-none".into())], "GPT", &data, &[], &|| false).await;
        assert!(asked[0].contains("@health-test-none is not a local model"), "{asked:?}");
        std::fs::remove_dir_all(data).unwrap();
        // Registry names are compared as Ollama writes them.
        assert!(same_model("qwen2.5-coder", "Qwen2.5-Coder:latest") && same_model("localhost:5000/team/qwen", "localhost:5000/team/qwen:latest"));
        assert!(!same_model("localhost:5000/team/qwen", "localhost:5000/team/qwen:7b"));
    }

    #[test]
    fn the_same_trouble_is_reported_to_a_conversation_once_in_a_while() {
        let now = Instant::now();
        assert!(due("conv-health-test", "qwen", now));
        assert!(!due("conv-health-test", "qwen", now + Duration::from_secs(60)));
        assert!(due("conv-health-test", "llama", now), "another model is another matter");
        assert!(due("other-health-test", "qwen", now), "and so is another conversation");
        assert!(due("conv-health-test", "qwen", now + REPORT_EVERY));
        let care = for_council(&[("qwen".into(), "Qwen Coder".into())]);
        assert!(care.contains("Qwen Coder (@qwen)") && care.contains("Only the human can choose Start anyway") && care.contains("never closes the human's apps"));
    }
}
