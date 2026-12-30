//! One desktop scheduler for GitHub sources. A check or review owns the profile lock
//! through verification and activation. Webviews send item IDs, never download URLs,
//! commands, signer identities, binary paths or replacement instructions.
mod catalogue;
mod content;
mod inventory;
mod releases;
mod remote;

use crate::{AppState, Engine};
use inventory::{Entry, Local, Settings};
use remote::Github;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EVERY: Duration = Duration::from_secs(6 * 3600);
const STALE: &str =
    "The installed item or proposed update changed. Check again and review the new version.";
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static LAST: Mutex<Option<View>> = Mutex::new(None);

#[derive(Clone, Debug, Default, Serialize)]
pub struct View {
    enabled: bool,
    checking: bool,
    checked: u64,
    items: Vec<Row>,
}

#[derive(Clone, Debug, Default, Serialize)]
struct Row {
    id: String,
    name: String,
    kind: String,
    installed: String,
    location: String,
    repo: String,
    path: String,
    latest: String,
    state: String,
    message: String,
    token: String,
    before: String,
    after: String,
    previous: u32,
    #[serde(skip)]
    restore_digests: Option<(String, String)>,
    wait_version: String,
    wait_until: u64,
    replaced: bool,
    reveal_only: bool,
}

fn hash(s: &str) -> String {
    crate::watchdog::hex_encode(&Sha256::digest(s.as_bytes()))
}
fn review_key(row: &Row, identity: &str) -> String {
    // A review button and a restore button may share this token. Preserve
    // existing keys for items without a restore, including parked installers.
    let identity = match &row.restore_digests {
        Some(pair) => serde_json::json!([identity, pair]),
        None => serde_json::json!(identity),
    };
    hash(
        &serde_json::json!([
            row.id,
            row.installed,
            row.repo,
            row.path,
            row.latest,
            row.previous,
            row.before,
            row.after,
            identity
        ])
        .to_string(),
    )
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Row {
    fn can_restore(&self, fresh: &Row, previous: u32) -> bool {
        previous != 0
            && self.previous == previous
            && fresh.previous == previous
            && self.restore_digests.is_some()
            && self.restore_digests == fresh.restore_digests
    }

    fn note(&mut self, state: &str, message: impl Into<String>) {
        self.state = state.into();
        self.message = message.into();
    }
    fn reset_review(&mut self) {
        self.before.clear();
        self.after.clear();
        self.token = if self.previous > 0 {
            review_key(self, "restore")
        } else {
            String::new()
        };
    }
}

fn version(s: &str) -> Result<Version, String> {
    let version = Version::parse(s.strip_prefix('v').unwrap_or(s))
        .map_err(|_| "Expected a semantic release version.")?;
    if !version.pre.is_empty() {
        return Err("Prerelease skipped.".into());
    }
    Ok(version)
}
fn newer(next: &Version, current: &Version) -> bool {
    next.cmp_precedence(current).is_gt()
}

fn render(settings: &Settings, entries: &[Entry]) -> View {
    View {
        enabled: !settings.paused,
        checking: false,
        checked: settings.checked,
        items: entries.iter().map(|e| e.row.clone()).collect(),
    }
}

fn remember(view: View) -> View {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(view.clone());
    view
}

fn last() -> Option<View> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[derive(PartialEq, Debug)]
enum Gate {
    Waiting,
    Review,
    Activate,
    Skip,
    Handled,
}
fn gate(signed: bool, installer: bool, timestamp: u64, at: u64, prior: Option<Gate>) -> Gate {
    if let Some(prev) = prior {
        return prev;
    }
    if !signed && at < timestamp.saturating_add(remote::HOLD) {
        return Gate::Waiting;
    }
    if installer {
        Gate::Review
    } else {
        Gate::Activate
    }
}

fn prior(settings: &Settings, id: &str, key: &str) -> Option<Gate> {
    if settings.skipped.get(id).is_some_and(|v| v == key) {
        Some(Gate::Skip)
    } else if settings.handled.get(id).is_some_and(|v| v == key) {
        Some(Gate::Handled)
    } else {
        None
    }
}

// An old button cannot approve a new proposal. Running the check again on approval
// also rejects a withdrawn release, an account transfer, or a concurrent local edit.
fn review(
    row: &mut Row,
    settings: &Settings,
    identity: &str,
    message: &str,
    approval: Option<&str>,
) -> Result<bool, String> {
    let token = review_key(row, identity);
    if let Some(answer) = approval {
        if answer != token || prior(settings, &row.id, &token).is_some() {
            return Err(STALE.into());
        }
        return Ok(true);
    }
    if prior(settings, &row.id, &token) == Some(Gate::Skip) {
        row.note("skipped", "Skipped this revision.");
        row.reset_review();
    } else {
        row.token = token;
        row.note("review", message);
    }
    Ok(false)
}

struct Check<'a> {
    data: &'a Path,
    github: &'a Github,
    settings: &'a mut Settings,
}
impl Check<'_> {
    async fn one(&mut self, entry: &mut Entry, approval: Option<&str>) -> Result<(), String> {
        let row = &mut entry.row;
        if matches!(entry.local, Local::Snapshot) {
            if approval.is_some() {
                return Err(STALE.into());
            }
            self.github.identify(&row.repo, None).await?;
            row.latest = self.github.head(&row.repo).await?;
            if row.installed == row.latest {
                row.note("current", "Inspection copy matches the default branch.");
            } else {
                row.note(
                    "pending",
                    "The default branch changed. Link a project release to follow verified files.",
                );
            }
            return Ok(());
        }
        let Some(source) = entry.source.as_ref() else {
            return if approval.is_some() {
                Err(STALE.into())
            } else {
                Ok(())
            };
        };
        if row.kind != "tool" {
            inventory::validate_path(&row.kind, &source.path)?
        }
        if let Local::Content(item) = &entry.local {
            if source.signer != item.identity {
                return Err("Installed publisher changed. Automatic update stopped.".into());
            }
            if row.kind == "skill" {
                let (commit, text) = self
                    .github
                    .skill(&row.repo, &source.path, source.pin)
                    .await?;
                row.latest = commit.clone();
                if item.text.as_ref() == Some(&text) {
                    if approval.is_some() {
                        return Err(STALE.into());
                    }
                    if let Some(link) = self.settings.links.get_mut(&row.id) {
                        link.revision = commit;
                    }
                    row.note("current", "The current text matches GitHub.");
                    row.reset_review();
                    return Ok(());
                }
                row.before = item
                    .text
                    .clone()
                    .ok_or("Cannot read the installed skill.")?;
                row.after = text;
                if review(
                    row,
                    self.settings,
                    &format!("skill:{}:{}", source.pin.0, source.pin.1),
                    "Read the changes before replacing the instructions used by your AIs.",
                    approval,
                )? {
                    self.github.identify(&row.repo, Some(source.pin)).await?;
                    content::apply_skill(self.data, item, &row.after)?;
                    if let Some(link) = self.settings.links.get_mut(&row.id) {
                        link.revision = commit;
                    }
                    row.note(
                        "updated",
                        "Skill updated. The previous version is available to restore.",
                    );
                }
                return Ok(());
            }
        }
        self.github.identify(&source.repo, Some(source.pin)).await?;
        let tool = match &entry.local {
            Local::Tool(t) => Some(t),
            _ => None,
        };
        let Some(releases::Candidate {
            tag,
            next,
            download,
        }) = self.candidate(row, tool, source).await?
        else {
            return if approval.is_some() {
                Err(STALE.into())
            } else {
                Ok(())
            };
        };
        let module = matches!(entry.local, Local::Content(_));
        let identity = format!(
            "{}:{}:{}:{}:{:?}",
            source.pin.0,
            source.pin.1,
            download.name,
            download.digest,
            tool.map(|t| &t.target)
        );
        let key = review_key(row, &identity);
        let status = gate(
            module,
            tool.is_some(),
            download.timestamp,
            now(),
            prior(self.settings, &row.id, &key),
        );
        if approval.is_some() && status != Gate::Review {
            return Err(STALE.into());
        }
        match status {
            Gate::Waiting => {
                row.note(
                    "waiting",
                    format!(
                        "Checksum only. The 72-hour wait ends in about {} h.",
                        (download
                            .timestamp
                            .saturating_add(remote::HOLD)
                            .saturating_sub(now()))
                        .div_ceil(3600)
                    ),
                );
                return Ok(());
            }
            Gate::Skip => {
                row.note("skipped", "Skipped this release.");
                return Ok(());
            }
            Gate::Handled => {
                if let Some(file) = self
                    .settings
                    .retained
                    .get(&row.id)
                    .filter(|f| f.matches_offer(&key, &download))
                {
                    if let Some(path) = file.verified_path(self.data).await {
                        row.note("pending", format!(
                            "Installer already offered for this version. Finish setup and check again. File saved at {}",
                            path.display()
                        ));
                        return Ok(());
                    }
                }
                // The process may have stopped after consuming approval but
                // before opening setup. Only a new review can launch it again.
                self.settings.handled.remove(&row.id);
            }
            _ => {}
        }
        let mut stage = Stage::new(self.data, &download.name)?;
        let parked = inventory::root(self.data).join(format!("review-{key}"));
        let path = if tool.is_some() && parked.is_file() {
            let dst = stage.folder.join(&download.name);
            std::fs::rename(&parked, &dst).map_err(|e| e.to_string())?;
            download.verify(&dst).await?;
            dst
        } else {
            let (free, total) = crate::resources::sample_disk(Some(self.data));
            if total > 0 && free < download.limit.saturating_add(512 * 1024 * 1024) {
                return Err(
                    "Not enough free space for this update. Free some space and check again."
                        .into(),
                );
            }
            self.github.fetch(&download, &stage.folder).await?
        };
        if let Some(tool) = tool {
            row.reveal_only =
                download.name.ends_with(".zip") || download.name.ends_with(".AppImage");
            let detail = if row.reveal_only {
                "Consilium will show the file in its folder. You choose whether to install it."
            } else if tool.id == "rea" {
                "npm will also resolve package dependencies with scripts disabled."
            } else {
                "This may require administrator approval in the operating system."
            };
            let message = format!(
                "{} • {}. Publisher signature unverified. {detail}",
                download.name, download.digest
            );
            if !catalogue::automatic(tool, &path)?
                && !review(row, self.settings, &identity, &message, approval)?
            {
                stage.park(self.data, &key)?;
                if let Some(old) = self.settings.parked.insert(row.id.clone(), key.clone()) {
                    if old != key {
                        discard_parked(self.data, &old);
                    }
                }
                return Ok(());
            }
            // Fresh bytes are verified on approval, including after a restart.
            discard_parked(self.data, &key);
            self.settings.parked.remove(&row.id);
        }
        // Never launch from a persistent cache path. The verified file lives in a unique, app-owned
        // directory. No executable is launched by the project or module paths.

        self.github.identify(&row.repo, Some(source.pin)).await?;
        // A network request separates staging from activation. Check the exact
        // file again after that request, including when reusing a reviewed file.
        if !download.digest.is_empty() {
            download.verify(&path).await?;
        }
        match &entry.local {
            Local::Content(item) => {
                content::apply_module(self.data, item, &path, &next.to_string())?;
                row.installed = next.to_string();
                row.note(
                    "updated",
                    "Installed the signed package from the trusted publisher.",
                );
            }
            Local::Project => {
                let current = self.settings.links.get_mut(&row.id).ok_or(STALE)?;
                let previous = current.clone();
                current.version = next.to_string();
                current.location = path.display().to_string();
                current.revision = download.digest;
                let old = inventory::Retained::from_path(
                    self.data,
                    Path::new(&previous.location),
                    &previous.revision,
                )
                .and_then(|file| self.settings.retained.insert(row.id.clone(), file));
                if let Err(error) = self.settings.save(self.data) {
                    self.settings.links.insert(row.id.clone(), previous);
                    if let Some(file) = old {
                        self.settings.retained.insert(row.id.clone(), file);
                    } else {
                        self.settings.retained.remove(&row.id);
                    }
                    return Err(error);
                }
                stage.keep = true;
                if let Some(file) = old {
                    file.prune(self.data).await;
                }
                row.installed = next.to_string();
                row.location = path.display().to_string();
                row.note("updated", "Verified download saved.");
            }
            Local::Tool(tool) => {
                let expected = tool.clone();
                let mut retained =
                    inventory::Retained::from_path(self.data, &path, &download.digest)
                        .ok_or(STALE)?;
                retained.offer.clone_from(&key);
                // Persist consumption before invoking a potentially long-lived OS installer.
                self.settings.handled.insert(row.id.clone(), key);
                self.settings.save(self.data)?;
                let outcome =
                    tokio::task::spawn_blocking(move || catalogue::install(&expected, &tag, &path))
                        .await
                        .map_err(|e| e.to_string())?;
                match outcome {
                    Ok(message) => {
                        if matches!(tool.id.as_str(), "rea" | "anonrouter") {
                            row.installed = next.to_string();
                            row.note("updated", message);
                        } else {
                            stage.keep = true;
                            let message = format!(
                                "{message} File saved at {}",
                                retained.path(self.data).display()
                            );
                            let old = self.settings.retained.insert(row.id.clone(), retained);
                            self.settings.save(self.data)?;
                            if let Some(file) = old {
                                file.prune(self.data).await;
                            }
                            row.note("pending", message);
                        }
                    }
                    Err(e) => {
                        self.settings.handled.remove(&row.id);
                        self.settings.save(self.data)?;
                        return Err(e);
                    }
                }
            }
            Local::Snapshot | Local::Unavailable => unreachable!(),
        }
        row.reset_review();
        Ok(())
    }
}

struct Stage {
    folder: PathBuf,
    file: Option<PathBuf>,
    keep: bool,
}
impl Stage {
    fn new(data: &Path, name: &str) -> Result<Self, String> {
        let folder = inventory::root(data).join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
        let file = Some(folder.join(name));
        Ok(Self {
            folder,
            file,
            keep: false,
        })
    }
    fn park(&self, data: &Path, key: &str) -> Result<(), String> {
        let dst = inventory::root(data).join(format!("review-{key}"));
        if !dst.exists() {
            std::fs::rename(self.file.as_ref().unwrap(), dst).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
fn discard_parked(data: &Path, key: &str) {
    if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
        let _ = std::fs::remove_file(inventory::root(data).join(format!("review-{key}")));
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.keep {
            if let Some(file) = &self.file {
                let _ = std::fs::remove_file(file);
            }
            let _ = std::fs::remove_dir(&self.folder);
        }
    }
}

async fn refresh(data: &Path, library: &Path, settings: &mut Settings) -> Result<View, String> {
    let github = Github::new()?;
    let mut entries = inventory::inventory(data, library, settings).await?;
    remember(render(settings, &entries));
    for n in 0..entries.len() {
        let entry = &mut entries[n];
        let mut check = Check {
            data,
            github: &github,
            settings,
        };
        if let Err(why) = check.one(entry, None).await {
            entry.row.note("error", why);
            entry.row.reset_review();
        }
        remember(render(settings, &entries));
    }
    settings.checked = now();
    settings.save(data)?;
    Ok(remember(render(settings, &entries)))
}

fn begin(
    data: &Path,
) -> Result<
    (
        tokio::sync::MutexGuard<'static, ()>,
        inventory::ProfileLock,
        Settings,
    ),
    String,
> {
    let guard = BUSY
        .try_lock()
        .map_err(|_| "A GitHub check is in progress.")?;
    let lock = inventory::lock(data)?;
    Ok((guard, lock, Settings::load(data)?))
}

fn report_error(mut view: View, why: String) {
    let mut row = Row {
        id: "status".into(),
        name: "GitHub updates".into(),
        kind: "tool".into(),
        ..Default::default()
    };
    row.note("error", why);
    view.items.retain(|r| r.id != row.id);
    view.items.push(row);
    remember(view);
}

async fn schedule(data: &Path, library: &Path, manual: bool) -> Result<View, String> {
    let (guard, lock, mut settings) = if manual {
        begin(data)?
    } else {
        // Opening Settings can be scanning the local inventory at startup.
        // Queue behind that read and recheck the saved preference under lock.
        let guard = BUSY.lock().await;
        (guard, inventory::lock(data)?, Settings::load(data)?)
    };
    if settings.paused && !manual {
        return Ok(View::default());
    }
    let mut view = last().unwrap_or_else(|| render(&settings, &[]));
    view.checking = true;
    let dir = data.to_owned();
    let library = library.to_owned();
    tauri::async_runtime::spawn(async move {
        let (_guard, _lock) = (guard, lock);
        if let Err(why) = refresh(&dir, &library, &mut settings).await {
            report_error(last().unwrap_or_else(|| render(&settings, &[])), why);
        }
    });
    Ok(view)
}

pub fn start(engine: Arc<Engine>) {
    tauri::async_runtime::spawn(async move {
        loop {
            let delay = match schedule(&engine.data, &engine.skill_library, false).await {
                Ok(_) => EVERY,
                Err(why) => {
                    // A second process can temporarily own the profile lock.
                    report_error(last().unwrap_or_default(), why);
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(delay).await;
        }
    });
}

// A web pane can share the main OS window. Restrict even read access to the
// app's own webview, since the view can contain pending skill instructions.
fn from_main(label: &str) -> Result<(), String> {
    if label != "main" {
        return Err("Manage GitHub updates in the main Consilium window.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn github_updates_view(
    window: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<View, String> {
    from_main(window.label())?;
    if let Some(mut view) = last() {
        view.checking = BUSY.try_lock().is_err();
        return Ok(view);
    }
    let Ok(_guard) = BUSY.try_lock() else {
        return Ok(View {
            checking: true,
            ..Default::default()
        });
    };
    if let Some(view) = last() {
        return Ok(view);
    }
    let data = &state.engine.data;
    let settings = Settings::load(data)?;
    let entries = inventory::inventory(data, &state.engine.skill_library, &settings).await?;
    Ok(remember(render(&settings, &entries)))
}

#[tauri::command]
pub async fn github_updates_check(
    window: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<View, String> {
    from_main(window.label())?;
    schedule(&state.engine.data, &state.engine.skill_library, true).await
}

#[tauri::command]
pub async fn github_updates_enable(
    window: tauri::Webview,
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<View, String> {
    from_main(window.label())?;
    let data = &state.engine.data;
    let (_guard, _lock, mut settings) = begin(data)?;
    settings.paused = !enabled;
    settings.save(data)?;
    let mut view = if let Some(view) = last() {
        view
    } else {
        let entries = inventory::inventory(data, &state.engine.skill_library, &settings).await?;
        render(&settings, &entries)
    };
    view.enabled = enabled;
    Ok(remember(view))
}

#[tauri::command]
pub async fn github_updates_link(
    window: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
    repo: String,
    path: String,
) -> Result<View, String> {
    from_main(window.label())?;
    let data = &state.engine.data;
    {
        let (_guard, _lock, mut settings) = begin(data)?;
        inventory::link(
            data,
            &state.engine.skill_library,
            &mut settings,
            id,
            repo,
            path,
        )
        .await?;
        let entries = inventory::inventory(data, &state.engine.skill_library, &settings).await?;
        remember(render(&settings, &entries));
        if settings.paused {
            return Ok(render(&settings, &entries));
        }
    }
    schedule(data, &state.engine.skill_library, false).await
}

#[tauri::command]
pub async fn github_updates_decide(
    window: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
    token: String,
    action: String,
    previous: u32,
) -> Result<View, String> {
    from_main(window.label())?;
    let engine = state.engine.clone();
    let data = &engine.data;
    let (_guard, _lock, mut settings) = begin(data)?;
    let mut view = last().ok_or(STALE)?;
    let shown = view
        .items
        .iter_mut()
        .find(|row| row.id == id && !token.is_empty() && row.token == token)
        .ok_or(STALE)?;
    let mut entry = inventory::inventory(data, &engine.skill_library, &settings)
        .await?
        .into_iter()
        .find(|entry| entry.row.id == id)
        .ok_or(STALE)?;
    if shown.installed != entry.row.installed
        || shown.repo != entry.row.repo
        || shown.path != entry.row.path
    {
        return Err(STALE.into());
    }
    match action.as_str() {
        "skip" if shown.state == "review" => {
            discard_parked(data, &token);
            settings.parked.remove(&id);
            settings.skipped.insert(id.clone(), token);
            shown.note("skipped", "Skipped this revision.");
            shown.reset_review();
        }
        "approve" if shown.state == "review" => {
            let github = Github::new()?;
            Check {
                data,
                github: &github,
                settings: &mut settings,
            }
            .one(&mut entry, Some(&token))
            .await?;
            *shown = entry.row;
        }
        "restore" if shown.can_restore(&entry.row, previous) => {
            let Local::Content(item) = &entry.local else {
                return Err(STALE.into());
            };
            if item.kind != "skill" {
                return Err(STALE.into());
            }
            content::restore(data, item, previous)?;
            shown.note("updated", "Restored the earlier skill text.");
        }
        _ => return Err(STALE.into()),
    }
    settings.save(data)?;
    if shown.kind == "skill" && action != "skip" {
        crate::skill_vault::changed(&engine);
        let fresh = inventory::inventory(data, &engine.skill_library, &settings)
            .await?
            .into_iter()
            .find(|e| e.row.id == id)
            .ok_or(STALE)?;
        shown.installed = fresh.row.installed;
        shown.previous = fresh.row.previous;
        shown.restore_digests = fresh.row.restore_digests;
        shown.reset_review();
    }
    Ok(remember(view))
}

#[cfg(test)]
mod tests;
