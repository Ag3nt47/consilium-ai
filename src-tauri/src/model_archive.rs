//! Explicit, per-tag Ollama transfers. A model is a manifest plus its config and all referenced
//! blobs. Only Ollama may remove a tag, since other models can use the very same blobs.

use crate::ollama::{OllamaTagModel, DEFAULT_OLLAMA_URL};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    pub model: String,
    pub bytes: u64,
    pub folder: String,
    pub message: String,
}

const RECEIPTS: &str = ".consilium-archives";

/// A local reminder only. Listing these never opens the recorded drive, which may be unplugged.
#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Receipt {
    pub model: String,
    pub bytes: u64,
    pub folder: String,
    /// Derived from the tag and local configuration, never trusted from the receipt.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub red_team: Option<&'static str>,
}

impl Receipt {
    fn classify(&mut self, local: &[crate::customai::LocalModel]) {
        self.red_team = crate::red_team::private_local_tag(&self.model, local);
    }
}

fn local_store() -> Result<PathBuf, String> {
    std::env::var_os("OLLAMA_MODELS")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".ollama/models")))
        .ok_or_else(|| "Cannot locate the Ollama model store.".into())
}

fn receipt_path(model: &str) -> PathBuf {
    let key = crate::watchdog::hex_encode(&Sha256::digest(identity(model)));
    Path::new(RECEIPTS).join(format!("{key}.json"))
}

fn read_receipt(local: &Path, relative: &Path) -> Option<Receipt> {
    const MAX: u64 = 64 * 1024;
    let size = file_size(local, relative).ok()??;
    if !(1..=MAX).contains(&size) {
        return None;
    }
    let file = File::open(local.join(relative)).ok()?;
    let receipt: Receipt = serde_json::from_reader(file.take(MAX + 1)).ok()?;
    let folder = Path::new(&receipt.folder);
    if receipt_path(&receipt.model) != relative || !valid_folder(folder) || receipt.bytes == 0 {
        return None;
    }
    // A restore or a manual pull makes the model active again, even if the receipt remains.
    let manifest = manifest_path(&receipt.model).ok()?;
    if file_size(local, &manifest).ok()?.is_some() {
        return None;
    }
    Some(receipt)
}

pub(crate) fn is_archived(model: &str) -> bool {
    let Ok(local) = local_store() else { return false };
    let short = model.strip_prefix("registry.ollama.ai/").unwrap_or(model);
    manifest_path(short).is_ok() && read_receipt(&local, &receipt_path(short)).is_some()
}

pub(crate) fn local_ollama(entry: &crate::customai::CustomAi) -> bool {
    entry.local
        && entry
            .host
            .as_deref()
            .is_none_or(|host| host.is_empty() || host == "local")
        && !entry.model.trim().is_empty()
        && crate::localpower::loopback_port(&entry.base_url) == Some(11434)
}

pub(crate) fn archived_entry(entry: &crate::customai::CustomAi) -> bool {
    local_ollama(entry) && is_archived(&entry.model)
}

fn list_receipts(local: &Path) -> Result<Vec<Receipt>, String> {
    let dir = local.join(RECEIPTS);
    if metadata(&dir)?.is_none() {
        return Ok(vec![]);
    }
    let mut receipts = Vec::new();
    for entry in fs::read_dir(dir).map_err(io_error)? {
        let name = entry.map_err(io_error)?.file_name();
        let Some(key) = name.to_str().and_then(|s| s.strip_suffix(".json")) else {
            continue;
        };
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if let Some(receipt) = read_receipt(local, &Path::new(RECEIPTS).join(name)) {
            receipts.push(receipt);
        }
    }
    receipts.sort_by(|a, b| a.model.cmp(&b.model));
    Ok(receipts)
}

pub(crate) fn archived() -> Result<Vec<Receipt>, String> {
    let Ok(local) = local_store() else { return Ok(vec![]) };
    if metadata(&local)?.is_none() {
        return Ok(vec![]);
    }
    let mut receipts = list_receipts(&directory(&local)?)?;
    let local_models = crate::customai::local_models();
    for receipt in &mut receipts {
        receipt.classify(&local_models);
    }
    Ok(receipts)
}

#[derive(Deserialize)]
struct Manifest {
    config: Layer,
    layers: Vec<Layer>,
    #[serde(default)]
    manifests: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Layer {
    digest: String,
    size: u64,
    #[serde(rename = "mediaType")]
    media_type: String,
}

struct Item {
    relative: PathBuf,
    size: u64,
    digest: String,
}

struct Plan {
    source: PathBuf,
    target: PathBuf,
    manifest: Item,
    blobs: Vec<Item>,
    report: Report,
}

/// Relative to the local Ollama model store. Only default-registry model tags are accepted.
pub(crate) fn manifest_path(model: &str) -> Result<PathBuf, String> {
    let (namespace, name) = model.split_once('/').unwrap_or(("library", model));
    let (name, tag) = name.split_once(':').unwrap_or((name, "latest"));
    let mut path = Path::new("manifests").join("registry.ollama.ai");
    for part in [namespace, name, tag] {
        let stem = part.split('.').next().unwrap_or_default().to_ascii_uppercase();
        if part.len() > 128
            || !part.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            || part.ends_with('.')
            || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || matches!(stem.as_str(), "CON" | "AUX" | "PRN" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
        {
            return Err("Choose an installed Ollama model using [namespace/]name[:tag].".into());
        }
        path.push(part);
    }
    Ok(path)
}

fn io_error(error: io::Error) -> String {
    format!("Model storage: {error}")
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(e)),
    };
    #[cfg(windows)]
    let linked = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let linked = meta.is_symlink();
    if linked {
        return Err(format!("Refusing a link or junction at {}.", path.display()));
    }
    Ok(Some(meta))
}

fn valid_folder(path: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return false;
    }
    path.is_absolute() && !path.components().any(|c| c == Component::ParentDir)
}

fn directory(path: &Path) -> Result<PathBuf, String> {
    if !valid_folder(path) || !metadata(path)?.is_some_and(|m| m.is_dir()) {
        return Err(format!(
            "Choose an existing folder using its full path: {}",
            path.display()
        ));
    }
    let path = path.canonicalize().map_err(io_error)?;
    if !valid_folder(&path) {
        return Err("Choose a folder on a local drive.".into());
    }
    Ok(path)
}

/// Resolve only validated relative names below a fixed root. Never follow a link in either tree.
fn file_size(root: &Path, relative: &Path) -> Result<Option<u64>, String> {
    let mut path = root.to_owned();
    let mut parts = relative.iter().peekable();
    loop {
        match metadata(&path)? {
            None => return Ok(None),
            Some(m) if parts.peek().is_none() && m.is_file() => return Ok(Some(m.len())),
            Some(m) if parts.peek().is_some() && m.is_dir() => path.push(parts.next().unwrap()),
            _ => return Err(format!("Unexpected file or folder at {}.", path.display())),
        }
    }
}

fn read_manifest(root: &Path, relative: PathBuf) -> Result<(Item, Vec<Item>), String> {
    const MAX: u64 = 2 * 1024 * 1024;
    let path = root.join(&relative);
    let size = file_size(root, &relative)?
        .filter(|&n| (1..=MAX).contains(&n))
        .ok_or_else(|| format!("Missing or oversized Ollama manifest at {}.", path.display()))?;
    let mut raw = Vec::new();
    File::open(&path)
        .map_err(io_error)?
        .take(MAX + 1)
        .read_to_end(&mut raw)
        .map_err(io_error)?;
    let manifest: Manifest = serde_json::from_slice(&raw).map_err(|e| format!("Unsupported Ollama manifest: {e}"))?;
    if raw.len() as u64 != size
        || !manifest.manifests.is_empty()
        || !manifest
            .layers
            .iter()
            .any(|l| l.media_type == "application/vnd.ollama.image.model" && l.size > 0)
    {
        return Err("Choose a local Ollama model with a single manifest and model weights.".into());
    }
    let mut blobs = BTreeMap::new();
    for layer in manifest.layers.into_iter().chain([manifest.config]) {
        let digest = layer.digest.strip_prefix("sha256:").unwrap_or_default();
        if digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || blobs
                .insert(digest.to_owned(), layer.size)
                .is_some_and(|prev| prev != layer.size)
        {
            return Err("Invalid or conflicting Ollama layer metadata.".into());
        }
    }
    let blobs: Vec<Item> = blobs
        .into_iter()
        .map(|(digest, size)| Item {
            relative: Path::new("blobs").join(format!("sha256-{digest}")),
            size,
            digest,
        })
        .collect();
    for item in &blobs {
        if file_size(root, &item.relative)? != Some(item.size) {
            return Err(format!("Missing or damaged model file: {}", item.relative.display()));
        }
    }
    Ok((
        Item {
            relative,
            size,
            digest: crate::watchdog::hex_encode(&Sha256::digest(raw)),
        },
        blobs,
    ))
}

/// Confirm the pull landed in this model store. Ollama verifies the downloaded layers. Here we
/// match its manifest digest and require every referenced blob to be present at the expected size.
pub(crate) fn verify_installed(model: &str, digest: &str) -> Result<(), String> {
    let local = directory(&local_store()?)?;
    let (item, _) = read_manifest(&local, manifest_path(model)?)?;
    if item.digest != digest.strip_prefix("sha256:").unwrap_or(digest) {
        return Err("The local manifest differs from the model Ollama reports. Check OLLAMA_MODELS.".into());
    }
    Ok(())
}

fn verify(path: &Path, item: &Item) -> Result<(), String> {
    let mut file = File::open(path).map_err(io_error)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    let mut total = 0;
    loop {
        let n = file.read(&mut buf).map_err(io_error)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > item.size {
            break;
        }
        hasher.update(&buf[..n]);
    }
    if total != item.size || crate::watchdog::hex_encode(&hasher.finalize()) != item.digest {
        return Err(format!(
            "SHA-256 verification failed for {}. No model was removed.",
            item.relative.display()
        ));
    }
    Ok(())
}

// Publish only complete files. A concurrent transfer cannot overwrite another model's tag.
#[cfg(windows)]
fn publish(temp: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(temp), wide(target));
    // SAFETY: both buffers hold NUL-terminated absolute paths and live through this call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish(temp: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(temp, target)?;
    File::open(target.parent().unwrap())?.sync_all()
}

impl Plan {
    fn record_archive(&self) -> Result<(), String> {
        let relative = receipt_path(&self.report.model);
        // Check both the marker directory and any old marker before replacing it.
        file_size(&self.source, &relative)?;
        fs::create_dir_all(self.source.join(RECEIPTS)).map_err(io_error)?;
        let receipt = Receipt {
            model: self.report.model.clone(),
            red_team: None,
            bytes: self.report.bytes,
            folder: self
                .target
                .parent()
                .unwrap()
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_owned(),
        };
        let bytes = serde_json::to_vec(&receipt).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&self.source.join(relative), &bytes).map_err(io_error)
    }

    fn prepare(model: String, local: &Path, folder: &Path, restore: bool) -> Result<Self, String> {
        let local = directory(local)?;
        let archive = directory(folder)?.join("Consilium-models");
        if archive.starts_with(&local) || local.starts_with(&archive) {
            return Err("Choose an archive outside the active Ollama model folder.".into());
        }
        let folder = archive.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
        let (source, target) = if restore { (archive, local) } else { (local, archive) };
        let (manifest, blobs) = read_manifest(&source, manifest_path(&model)?)?;
        let mut bytes = 0u64;
        let mut needed = 0u64;
        for item in blobs.iter().chain([&manifest]) {
            bytes = bytes.checked_add(item.size).ok_or("Invalid model size.")?;
            if let Some(actual) = file_size(&target, &item.relative)? {
                if actual != item.size
                    || same_file::is_same_file(source.join(&item.relative), target.join(&item.relative))
                        .map_err(io_error)?
                {
                    return Err(format!("Conflicting destination file: {}", item.relative.display()));
                }
                if item.relative == manifest.relative {
                    verify(&target.join(&item.relative), item)?;
                }
            } else {
                needed += item.size;
            }
        }
        let disks =
            sysinfo::Disks::new_with_refreshed_list().map_err(|e| format!("Cannot check available space: {e}"))?;
        let disk = |path: &Path| {
            disks
                .iter()
                .filter(|d| {
                    path.starts_with(d.mount_point())
                        || (cfg!(windows)
                            && d.mount_point()
                                .canonicalize()
                                .is_ok_and(|mount| path.starts_with(mount)))
                })
                .max_by_key(|d| d.mount_point().as_os_str().len())
        };
        let dest = disk(&target).ok_or("Cannot check available space on the selected drive.")?;
        if dest.available_space() < needed {
            return Err(format!(
                "The destination needs {needed} free bytes but only {} are available.",
                dest.available_space()
            ));
        }
        let mut message = if restore {
            "Restore a verified copy to Ollama and keep the archive.".to_string()
        } else {
            "Verify the archive, then remove this tag through Ollama. Shared files stay on this computer.".to_string()
        };
        if !restore && disk(&source).is_some_and(|d| d.mount_point() == dest.mount_point()) {
            message.push_str(" Both folders are on the same volume. Choose another drive to free space.");
        }
        Ok(Self {
            source,
            target,
            manifest,
            blobs,
            report: Report {
                model,
                folder,
                bytes,
                message,
            },
        })
    }

    fn copy(&self) -> Result<(), String> {
        // A failed transfer may leave verified content-addressed blobs for a retry, never a
        // partial file or a new tag pointing at incomplete data.
        for item in self.blobs.iter().chain([&self.manifest]) {
            let from = self.source.join(&item.relative);
            let to = self.target.join(&item.relative);
            if file_size(&self.source, &item.relative)? != Some(item.size) {
                return Err("A source file changed. Check the model and try again.".into());
            }
            if file_size(&self.target, &item.relative)?.is_some() {
                verify(&to, item)?;
                continue;
            }
            fs::create_dir_all(to.parent().unwrap()).map_err(io_error)?;
            let temp = to.with_file_name(format!(".consilium-{}.part", uuid::Uuid::new_v4()));
            let mut output = File::create_new(&temp).map_err(io_error)?;
            let result = (|| {
                let input = File::open(&from).map_err(io_error)?;
                io::copy(&mut input.take(item.size), &mut output).map_err(io_error)?;
                output.sync_all().map_err(io_error)?;
                drop(output);
                verify(&temp, item)?;
                publish(&temp, &to).map_err(io_error)
            })();
            let _ = fs::remove_file(&temp);
            result?;
        }
        for item in &self.blobs {
            if file_size(&self.target, &item.relative)? != Some(item.size) {
                return Err("The destination changed during verification. No model was removed.".into());
            }
        }
        verify(&self.source.join(&self.manifest.relative), &self.manifest)?;
        verify(&self.target.join(&self.manifest.relative), &self.manifest)?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct Inventory {
    models: Vec<OllamaTagModel>,
}

pub(crate) async fn inventory(client: &reqwest::Client, route: &str) -> Result<Vec<OllamaTagModel>, String> {
    if !matches!(route, "tags" | "ps") {
        return Err("Unknown Ollama inventory.".into());
    }
    let response = client
        .get(format!("{DEFAULT_OLLAMA_URL}/api/{route}"))
        .send()
        .await
        .map_err(|e| format!("Start local Ollama and try again: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Local Ollama could not confirm {route}: HTTP {}.",
            response.status()
        ));
    }
    crate::web_answer::json::<Inventory>(response)
        .await
        .map(|i| i.models)
        .map_err(|e| format!("Invalid Ollama inventory: {e}"))
}

// Ollama may abbreviate the default registry, library namespace and latest tag.
pub(crate) fn identity(name: &str) -> String {
    let canonical = crate::local_scout::canonical(name);
    let short = canonical.strip_prefix("registry.ollama.ai/").unwrap_or(&canonical);
    short.strip_prefix("library/").unwrap_or(short).to_owned()
}

pub(crate) fn installed<'a>(model: &str, tags: &'a [OllamaTagModel]) -> Result<Option<&'a OllamaTagModel>, String> {
    let wanted = identity(model);
    let mut found = None;
    for tag in tags {
        let name_matches = identity(&tag.name) == wanted;
        if tag.name.trim().is_empty() || (!tag.model.is_empty() && name_matches != (identity(&tag.model) == wanted)) {
            return Err("Ollama returned an inconsistent model list. Refresh it and try again.".into());
        }
        if name_matches && found.replace(tag).is_some() {
            return Err("More than one installed model matches this tag.".into());
        }
    }
    Ok(found)
}

fn check_model(plan: &Plan, tags: &[OllamaTagModel], loaded: &[OllamaTagModel]) -> Result<(), String> {
    let model = &plan.report.model;
    let same_digest =
        |tag: &OllamaTagModel| tag.digest.strip_prefix("sha256:").unwrap_or(&tag.digest) == plan.manifest.digest;
    if !installed(model, tags)?.is_some_and(same_digest) {
        return Err("The local Ollama tag and its manifest do not match. Check OLLAMA_MODELS and scan again.".into());
    }
    if installed(model, loaded)?.is_some() || loaded.iter().any(same_digest) {
        return Err("This model is loaded. Stop it in Ollama before moving it.".into());
    }
    Ok(())
}

async fn check_idle(client: &reqwest::Client, plan: &Plan) -> Result<(), String> {
    check_model(plan, &inventory(client, "tags").await?, &inventory(client, "ps").await?)
}

/// Don't let the only remaining copy land on a volume Windows says needs repair.
/// The drive letter comes from the canonical disk prefix, never from a shell argument.
#[cfg(windows)]
fn check_destination(target: &Path) -> Result<(), String> {
    use std::path::Prefix;
    let Some(Component::Prefix(prefix)) = target.components().next() else {
        return Err("Choose a local drive.".into());
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return Err("Choose a local drive.".into());
    };
    let letter = char::from(drive);
    if !letter.is_ascii_alphabetic() {
        return Err("Invalid drive letter.".into());
    }
    let root = std::env::var_os("SystemRoot").ok_or("Cannot locate Windows.")?;
    let program = PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let query = format!(
        "$v = @(Get-Volume -DriveLetter {letter} -ErrorAction Stop); \
         if ($v.Count -eq 1 -and $v[0].HealthStatus -eq 'Healthy' -and ($v[0].OperationalStatus -join ',') -eq 'OK') \
         {{ 'VOLUME_HEALTHY' }} else {{ $v.HealthStatus; $v.OperationalStatus }}"
    );
    let status = crate::ci::run_with_timeout(
        &program,
        &std::env::temp_dir(),
        &["-NoProfile", "-NonInteractive", "-Command", &query],
        Duration::from_secs(20),
    )
    .map_err(|_| format!("Could not verify the health of drive {letter}:. Choose a healthy local drive."))?;
    if status.trim() != "VOLUME_HEALTHY" {
        return Err(format!(
            "Drive {letter}: did not pass the Windows volume health check ({}). Choose another drive.",
            status.trim()
        ));
    }
    Ok(())
}

pub(crate) async fn transfer(model: String, folder: PathBuf, restore: bool, apply: bool) -> Result<Report, String> {
    let mut plan = tokio::task::spawn_blocking(move || {
        let plan = Plan::prepare(model, &local_store()?, &folder, restore)?;
        #[cfg(windows)]
        check_destination(&plan.target)?;
        Ok::<_, String>(plan)
    })
    .await
    .map_err(|e| e.to_string())??;
    if !apply {
        return Ok(plan.report);
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    if !restore {
        check_idle(&client, &plan).await?;
    }
    plan = tokio::task::spawn_blocking(move || {
        plan.copy()?;
        if !restore {
            #[cfg(windows)]
            check_destination(&plan.target)?;
            plan.record_archive()?;
        }
        Ok::<_, String>(plan)
    })
    .await
    .map_err(|e| e.to_string())??;
    if restore {
        plan.report.message = "Restored and verified in Ollama. The archive is unchanged.".into();
    } else {
        check_idle(&client, &plan)
            .await
            .map_err(|e| format!("Archive verified. {e}"))?;
        let response = client
            .delete(format!("{DEFAULT_OLLAMA_URL}/api/delete"))
            .json(&serde_json::json!({ "model": plan.report.model }))
            .send()
            .await
            .map_err(|e| format!("Archive verified. Check whether Ollama removed the original: {e}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "Archive verified. Ollama could not confirm removal: HTTP {}.",
                response.status()
            ));
        }
        let local = plan.source;
        let relative = plan.manifest.relative;
        if tokio::task::spawn_blocking(move || file_size(&local, &relative))
            .await
            .map_err(|e| e.to_string())??
            .is_some()
        {
            return Err(
                "Archive verified, but the local tag is still present. Check OLLAMA_MODELS and scan again.".into(),
            );
        }
        plan.report.message =
            "Archive verified and the local Ollama tag removed. Shared files stay on this computer.".into();
    }
    Ok(plan.report)
}

#[cfg(test)]
#[path = "model_archive_tests.rs"]
mod tests;
