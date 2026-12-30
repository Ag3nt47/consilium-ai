//! Only known installations can be updated. A link contains provenance, never a command or a local destination.
use super::*;
use std::collections::BTreeMap;
use std::fs;

#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Link {
    pub repo: String,
    pub path: String,
    pub pin: (u64, u64),
    pub signer: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub revision: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub paused: bool,
    pub links: BTreeMap<String, Link>,
    pub skipped: BTreeMap<String, String>,
    pub handled: BTreeMap<String, String>,
    pub observations: BTreeMap<String, super::releases::Observation>,
    pub parked: BTreeMap<String, String>,
    pub retained: BTreeMap<String, Retained>,
    pub checked: u64,
}

pub(super) fn root(data: &Path) -> PathBuf {
    data.join("github-updates")
}

// For projects retain one prior verified file, for installers retain the last
// offered file. Never delete a working checkout, an arbitrary path or an edited copy.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Retained {
    folder: [u8; 16],
    name: String,
    digest: String,
    #[serde(default)]
    pub offer: String,
}
impl Retained {
    pub fn from_path(data: &Path, path: &Path, digest: &str) -> Option<Self> {
        let dir = path.parent()?;
        let name = path.file_name()?.to_str()?;
        if dir.parent()? != root(data) || !remote::component(name) {
            return None;
        }
        let folder = uuid::Uuid::parse_str(dir.file_name()?.to_str()?)
            .ok()?
            .into_bytes();
        let file = Self {
            folder,
            name: name.into(),
            digest: digest.into(),
            offer: String::new(),
        };
        (file.path(data) == path).then_some(file)
    }
    pub fn path(&self, data: &Path) -> PathBuf {
        root(data)
            .join(uuid::Uuid::from_bytes(self.folder).to_string())
            .join(&self.name)
    }
    pub fn matches_offer(&self, key: &str, download: &remote::Download) -> bool {
        self.offer == key && self.digest == download.digest && self.name == download.name
    }
    pub async fn verified_path(&self, data: &Path) -> Option<PathBuf> {
        if !remote::component(&self.name) || !self.digest.starts_with("sha256:") {
            return None;
        }
        let path = self.path(data);
        if !fs::symlink_metadata(path.parent()?).is_ok_and(|m| m.is_dir()) {
            return None;
        }
        let file = remote::Download {
            name: self.name.clone(),
            url: String::new(),
            digest: self.digest.clone(),
            timestamp: 0,
            limit: remote::MAX_BYTES,
        };
        file.verify(&path).await.ok()?;
        Some(path)
    }
    pub async fn prune(self, data: &Path) {
        let Some(path) = self.verified_path(data).await else {
            return;
        };
        let Some(dir) = path.parent() else { return };
        if fs::remove_file(&path).is_ok() {
            let _ = fs::remove_dir(dir);
        }
    }
}
pub(super) struct ProfileLock(fs::File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // A process spawned during the check can briefly inherit the file.
        // Unlock before closing so the inherited handle cannot extend the lock.
        let _ = self.0.unlock();
    }
}

pub(super) fn lock(data: &Path) -> Result<ProfileLock, String> {
    let dir = root(data);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(dir.join("check.lock"))
        .map_err(|e| e.to_string())?;
    file.try_lock()
        .map_err(|_| "GitHub updates are busy. Try again when the check finishes.")?;
    Ok(ProfileLock(file))
}

#[cfg(test)]
#[test]
fn closing_the_profile_lock_releases_it_while_a_duplicate_is_open() {
    let data = crate::test_support::temp("github-update-lock");
    let held = lock(&data.0).unwrap();
    let inherited = held.0.try_clone().unwrap();
    assert!(lock(&data.0).is_err());

    drop(held);
    assert!(lock(&data.0).is_ok());
    drop(inherited);
}
impl Settings {
    pub fn load(data: &Path) -> Result<Self, String> {
        match fs::read(root(data).join("sources.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "Unreadable GitHub sources. Updates stopped.".into()),
        }
    }
    pub fn save(&self, data: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::store::write_synced_with(
            &root(data).join("sources.json"),
            &bytes,
            crate::store::rename_into_place,
        )
        .map_err(|e| e.to_string())
    }
}

// Immutable repository and owner IDs prevent a new account taking over a familiar name.
pub(super) fn catalogue_pin(id: &str) -> Result<(u64, u64), String> {
    Ok(match id {
        "quant" => (1497954808, 329698766),
        "anonrouter" => (1358260189, 317149145),
        "rea" => (1209966933, 76467478),
        "ghidra" => (173228436, 11298292),
        "jadx" => (8859474, 118523),
        "strata" => (1385946301, 86886444),
        // LizardByte transferred this repository to SunshineStream in November 2026.
        "sunshine" => (438803890, 96252163),
        "virtual-display" => (704889202, 190232074),
        _ => return Err("No trusted publisher for this catalogue item.".into()),
    })
}
pub(super) fn validate_path(kind: &str, path: &str) -> Result<(), String> {
    let ok = if kind == "skill" {
        path.len() <= 320 && path.split('/').all(remote::component)
    } else {
        path.matches("{version}").count() <= 1
            && remote::component(&path.replace("{version}", "1.0.0"))
    };
    if ok {
        Ok(())
    } else {
        Err(
            "Use a repository file path for skills or a single release filename with optional {version} for packages."
                .into(),
        )
    }
}

pub(super) enum Local {
    Tool(catalogue::Tool),
    Content(content::Item),
    Project,
    Snapshot,
    Unavailable,
}

pub(super) struct Entry {
    pub row: Row,
    pub local: Local,
    pub source: Option<Link>,
}
impl Entry {
    pub fn new(mut row: Row, local: Local, source: Option<Link>) -> Self {
        if let Some(link) = &source {
            row.repo.clone_from(&link.repo);
            row.path.clone_from(&link.path);
            row.state = "pending".into();
            row.message = "Ready to check.".into();
            let restore = match &local {
                Local::Content(item) => item.previous.as_ref().zip(item.text.as_deref()),
                _ => None,
            };
            if let Some(((version, digest), current)) = restore {
                row.previous = *version;
                row.restore_digests = Some((hash(current), digest.clone()));
                row.token = review_key(&row, "restore");
            }
        } else if !matches!(local, Local::Snapshot) {
            row.state = "unlinked".into();
            row.message = "Choose the original GitHub source to check for updates.".into();
            row.previous = 0;
        }
        Self { row, local, source }
    }
}

fn small(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.len() > 8192 || !meta.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

// These are inspection copies from repo::ingest, not app installations. Never run a
// command from a checkout or invoke Git against an untrusted local configuration.
fn snapshots(data: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let Ok(dirs) = fs::read_dir(data.join("repos")) else {
        return entries;
    };
    for dir in dirs
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
    {
        let Some(name) = dir.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some((owner, repo)) = name.split_once("__") else {
            continue;
        };
        let repo = format!("{owner}/{repo}");
        if !crate::update_source::valid(&repo) {
            continue;
        }
        let git = dir.path().join(".git");
        let Some(config) = small(&git.join("config")) else {
            continue;
        };
        if !config
            .lines()
            .any(|line| line.trim() == format!("url = https://github.com/{repo}.git"))
        {
            continue;
        }
        let Some(head) = small(&git.join("HEAD")) else {
            continue;
        };
        let installed = match head.trim().strip_prefix("ref: ") {
            Some(reference)
                if reference.starts_with("refs/heads/")
                    && reference.split('/').all(remote::component) =>
            {
                small(&git.join(reference))
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            }
            Some(_) => continue,
            None => head.trim().to_string(),
        };
        if installed.len() != 40 || !installed.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let row = Row {
            id: format!("snapshot:{repo}"),
            kind: "project".into(),
            name: repo.clone(),
            repo,
            installed,
            state: "pending".into(),
            message: "Inspection copy. Checking upstream revision.".into(),
            ..Default::default()
        };
        entries.push(Entry::new(row, Local::Snapshot, None));
    }
    entries
}

fn scan(data: &Path, library: &Path, settings: &Settings) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for tool in catalogue::installed() {
        let row = Row {
            id: format!("tool:{}", tool.id),
            name: tool.name.clone(),
            installed: tool.version.clone(),
            kind: "tool".into(),
            ..Default::default()
        };
        let link = Link {
            repo: tool.repo.clone(),
            pin: catalogue_pin(&tool.id)?,
            ..Default::default()
        };
        entries.push(Entry::new(row, Local::Tool(tool), Some(link)));
    }
    // Never offer a module when its publishers cannot be verified. Keep the
    // failure visible without disabling checks for unrelated installations.
    let modules = content::modules(data).unwrap_or_else(|why| {
        entries.push(Entry {
            row: Row {
                id: "status:modules".into(),
                kind: "module".into(),
                name: "Installed modules".into(),
                state: "error".into(),
                message: format!("Module updates stopped. {why}"),
                ..Default::default()
            },
            local: Local::Unavailable,
            source: None,
        });
        Vec::new()
    });
    for item in modules.into_iter().chain(content::skills(data, library)) {
        let id = item.update_id();
        let link = settings.links.get(&id).cloned();
        let row = Row {
            id,
            name: item.name.clone(),
            kind: item.kind.clone(),
            installed: item.version.clone(),
            ..Default::default()
        };
        entries.push(Entry::new(row, Local::Content(item), link));
    }
    for (id, source) in &settings.links {
        if id.starts_with("project:") {
            let row = Row {
                id: id.clone(),
                name: source.repo.clone(),
                kind: "project".into(),
                installed: source.version.clone(),
                location: Retained::from_path(data, Path::new(&source.location), &source.revision)
                    .map(|file| file.path(data).display().to_string())
                    .unwrap_or_default(),
                ..Default::default()
            };
            entries.push(Entry::new(row, Local::Project, Some(source.clone())));
        }
    }
    entries.extend(snapshots(data));
    Ok(entries)
}

pub(super) async fn inventory(
    data: &Path,
    library: &Path,
    settings: &Settings,
) -> Result<Vec<Entry>, String> {
    let dir = data.to_owned();
    let library = library.to_owned();
    let sources = Settings {
        links: settings.links.clone(),
        ..Default::default()
    };
    tokio::task::spawn_blocking(move || scan(&dir, &library, &sources))
        .await
        .map_err(|e| e.to_string())?
}

fn forget_previous_instances(settings: &mut Settings, id: &str) {
    let Some((base, _)) = id.rsplit_once(':') else {
        return;
    };
    if !base.starts_with("skill:") {
        return;
    }
    // Re-linking a reused name must not accumulate unreachable source slots.
    let prefix = format!("{base}:");
    let obsolete = |key: &str| key == base || (key != id && key.starts_with(&prefix));
    settings.links.retain(|key, _| !obsolete(key));
    settings.skipped.retain(|key, _| !obsolete(key));
}

pub(super) async fn link(
    data: &Path,
    library: &Path,
    settings: &mut Settings,
    mut id: String,
    repo: String,
    path: String,
) -> Result<(), String> {
    let mut signer = String::new();
    let kind = if id == "project" {
        id = format!(
            "project:{}",
            hash(&format!("{}:{path}", repo.to_lowercase()))
        );
        if settings.links.contains_key(&id) {
            return Err("Already following this release.".into());
        }
        "project".to_owned()
    } else {
        let entry = inventory(data, library, settings)
            .await?
            .into_iter()
            .find(|e| e.row.id == id)
            .ok_or("Unknown installation.")?;
        match entry.local {
            Local::Content(item) => signer = item.identity,
            Local::Project if repo.is_empty() => {}
            _ => return Err("This source is fixed.".into()),
        }
        entry.row.kind
    };
    if repo.is_empty() && path.is_empty() && settings.links.contains_key(&id) {
        settings.links.remove(&id);
        settings.retained.remove(&id);
    } else {
        validate_path(&kind, &path)?;
        let pin = remote::Github::new()?.identify(&repo, None).await?;
        forget_previous_instances(settings, &id);
        if settings.links.len() >= 256 && !settings.links.contains_key(&id) {
            return Err("Too many update sources.".into());
        }
        settings.links.insert(
            id.clone(),
            Link {
                repo,
                path,
                pin,
                signer,
                ..Default::default()
            },
        );
    }
    settings.skipped.remove(&id);
    settings.handled.remove(&id);
    settings.save(data)
}

#[test]
fn a_broken_publisher_list_stops_only_modules_and_keeps_the_engine_library() {
    let profile = crate::test_support::temp("github-inventory");
    let data = &profile.0;
    let _lock = lock(data).unwrap();
    let active = data.join("selected-library");
    let fallback = data.join("skills");
    for dir in [&active, &fallback] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("notes.md"), "Original.\n").unwrap();
    }
    let modules = data.join("modules");
    fs::create_dir(&modules).unwrap();
    let publishers = modules.join("trusted-publishers.json");
    fs::write(&publishers, "broken").unwrap();
    let mut saved = Settings {
        paused: true,
        ..Default::default()
    };
    let location = root(data)
        .join(uuid::Uuid::new_v4().to_string())
        .join("guide.zip");
    saved.links.insert(
        "project:guide".into(),
        Link {
            repo: "alice/guide".into(),
            path: "guide.zip".into(),
            location: location.display().to_string(),
            version: "1.0.0".into(),
            ..Default::default()
        },
    );
    saved.links.insert("module:notes".into(), Link::default());
    saved.save(data).unwrap();
    let settings = Settings::load(data).unwrap();
    let entries = scan(data, &active, &settings).unwrap();
    let view = render(&settings, &entries);
    assert!(!view.enabled);
    let project = view
        .items
        .iter()
        .find(|item| item.id == "project:guide")
        .unwrap();
    assert_eq!(Path::new(&project.location), location);
    let failures: Vec<_> = entries.iter().filter(|e| e.row.kind == "module").collect();
    assert_eq!(failures.len(), 1);
    let failure = failures[0];
    assert_eq!(failure.row.state, "error");
    assert!(failure.row.message.contains("trusted-publishers.json"));
    assert!(failure.source.is_none() && failure.row.token.is_empty());
    let notes = entries
        .iter()
        .find(|entry| entry.row.name == "notes.md")
        .unwrap();
    let Local::Content(item) = &notes.local else {
        panic!("Missing personal runbook")
    };
    content::apply_skill(data, item, "Updated.\n").unwrap();
    assert_eq!(
        fs::read_to_string(active.join("notes.md")).unwrap(),
        "Updated.\n"
    );
    assert_eq!(
        fs::read_to_string(fallback.join("notes.md")).unwrap(),
        "Original.\n"
    );
    assert_eq!(fs::read_to_string(publishers).unwrap(), "broken");
    // A later startup using the fallback must never reuse the other folder's approval.
    let other = content::skills(data, &fallback).pop().unwrap();
    assert_ne!(other.update_id(), notes.row.id);
    assert_eq!(other.previous, None);
}

#[test]
fn relinking_reclaims_only_the_reused_vault_name() {
    let mut settings = Settings::default();
    for key in [
        "skill:job",
        "skill:job:old",
        "skill:job:new",
        "skill:jobs:old",
        "module:job",
    ] {
        settings.links.insert(key.into(), Link::default());
        settings.skipped.insert(key.into(), "skip".into());
    }
    forget_previous_instances(&mut settings, "skill:job:new");
    for key in ["skill:job", "skill:job:old"] {
        assert!(!settings.links.contains_key(key) && !settings.skipped.contains_key(key));
    }
    for key in ["skill:job:new", "skill:jobs:old", "module:job"] {
        assert!(settings.links.contains_key(key) && settings.skipped.contains_key(key));
    }
}
