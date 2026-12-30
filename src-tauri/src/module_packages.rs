//! Signed module package verification, trusted publisher store, and safe install/update/remove.
//!
//! Packages are self-contained JSON envelopes signed with Ed25519 over a domain-separated
//! manifest digest. Consilium verifies the digest, manifest schema, signature, and publisher trust
//! before staging files into `<data>/modules/<id>`. No shell or child process is ever invoked.

use crate::modules::{self, ModuleCatalog, MANIFEST};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const PACKAGE_VERSION: u32 = 1;
const ALGORITHM: &str = "ed25519-sha256";
const MAX_PACKAGE_BYTES: u64 = 128 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_PUBLISHERS_BYTES: u64 = 256 * 1024;
const MAX_PUBLISHERS: usize = 128;
pub(crate) const PACKAGE_META_FILE: &str = ".package.json";
const TRUSTED_PUBLISHERS_FILE: &str = "trusted-publishers.json";

// Serialize automatic installs with manual changes to the target and the trust store.
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstalledModulePackage {
    pub publisher_id: String,
    pub key_id: String,
    /// Old installs have no proof of which public key the key ID referred to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    pub algorithm: String,
    pub manifest_sha256: String,
    pub installed_version: String,
    pub installed_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TrustedPublisher {
    pub publisher_id: String,
    pub key_id: String,
    pub public_key: String,
    pub fingerprint: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct TrustedPublisherStore {
    schema_version: u32,
    publishers: Vec<TrustedPublisher>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SignedModulePackage {
    package_version: u32,
    publisher_id: String,
    key_id: String,
    algorithm: String,
    manifest_json: String,
    manifest_sha256: String,
    signature: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InspectedPackageExpectation {
    pub module_id: String,
    pub module_version: String,
    pub publisher_id: String,
    pub key_id: String,
    pub key_fingerprint: String,
    pub manifest_sha256: String,
    pub install_action: String,
    pub existing_version: Option<String>,
    pub existing_publisher_id: Option<String>,
    pub existing_manifest_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ModulePackageInspection {
    pub package_path: String,
    pub module_id: String,
    pub module_name: String,
    pub module_version: String,
    pub description: String,
    pub connector_adapter: Option<String>,
    pub actions: Vec<String>,
    pub renderers: Vec<String>,
    pub publisher_id: String,
    pub key_id: String,
    pub key_fingerprint: Option<String>,
    pub manifest_sha256: String,
    pub signature_valid: bool,
    pub trusted: bool,
    pub trust_error: Option<String>,
    pub install_action: String,
    pub existing_version: Option<String>,
    pub existing_publisher_id: Option<String>,
    pub existing_manifest_sha256: Option<String>,
    pub can_install: bool,
    pub block_reason: Option<String>,
}

#[tauri::command]
pub fn module_publishers_list() -> Result<Vec<TrustedPublisher>, String> {
    let dir = modules::directory()?;
    list_publishers_in(&dir.join(TRUSTED_PUBLISHERS_FILE))
}

#[tauri::command]
pub fn module_publisher_add(
    publisher_id: String,
    key_id: String,
    public_key: String,
    note: String,
) -> Result<Vec<TrustedPublisher>, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = modules::directory()?;
    add_publisher_in(
        &dir.join(TRUSTED_PUBLISHERS_FILE),
        &publisher_id,
        &key_id,
        &public_key,
        &note,
    )
}

#[tauri::command]
pub fn module_publisher_remove(
    publisher_id: String,
    key_id: String,
) -> Result<Vec<TrustedPublisher>, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = modules::directory()?;
    remove_publisher_in(&dir.join(TRUSTED_PUBLISHERS_FILE), &publisher_id, &key_id)
}

#[tauri::command]
pub fn inspect_module_package(path: String) -> Result<ModulePackageInspection, String> {
    let dir = modules::directory()?;
    inspect_package_in(&dir, &dir.join(TRUSTED_PUBLISHERS_FILE), Path::new(&path))
}

#[tauri::command]
pub fn install_module_package(
    path: String,
    allow_replace: bool,
    expected: InspectedPackageExpectation,
) -> Result<ModuleCatalog, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = modules::directory()?;
    install_package_in(
        &dir,
        &dir.join(TRUSTED_PUBLISHERS_FILE),
        Path::new(&path),
        allow_replace,
        &expected,
    )
    .map(modules::with_builtin_modules)
}

#[tauri::command]
pub fn remove_module(id: String) -> Result<ModuleCatalog, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = modules::directory()?;
    remove_module_in(&dir, &id).map(modules::with_builtin_modules)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn canonical_signing_message(publisher_id: &str, key_id: &str, manifest_sha256: &str) -> String {
    format!("consilium-module-package-v1\n{publisher_id}\n{key_id}\n{manifest_sha256}")
}

fn decode_base64_flexible(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("base64 value is empty".into());
    }
    STANDARD
        .decode(trimmed)
        .or_else(|_| STANDARD_NO_PAD.decode(trimmed))
        .map_err(|_| "invalid base64 encoding".into())
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    let trimmed = input.trim();
    if !trimmed.len().is_multiple_of(2) || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..trimmed.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&trimmed[index..index + 2], 16).ok())
        .collect()
}

fn decode_public_key_32(input: &str) -> Result<[u8; 32], String> {
    let trimmed = input.trim();
    let bytes = if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        decode_hex(trimmed).ok_or_else(|| "invalid hex public key".to_string())?
    } else {
        decode_base64_flexible(trimmed)?
    };
    bytes
        .try_into()
        .map_err(|_| "Ed25519 public key must be exactly 32 bytes (base64 or 64 hex chars)".into())
}

fn decode_signature_64(input: &str) -> Result<[u8; 64], String> {
    let bytes = decode_base64_flexible(input)?;
    bytes
        .try_into()
        .map_err(|_| "Ed25519 signature must be exactly 64 bytes".into())
}

fn read_regular_bytes(path: &Path, limit: u64, label: &str) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!("{label} must be an ordinary regular file"));
    }
    if metadata.len() > limit {
        return Err(format!("{label} exceeds {limit} bytes"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("{label} exceeds {limit} bytes"));
    }
    Ok(bytes)
}

fn write_file_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "target path has no parent directory".to_string())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let tmp = parent.join(format!(".tmp-{}", uuid::Uuid::new_v4()));
    let write_result = (|| -> io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(error.to_string());
    }
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(error.to_string());
    }
    Ok(())
}

pub(crate) fn read_installed_metadata(
    module_dir: &Path,
) -> Result<Option<InstalledModulePackage>, String> {
    let meta_path = module_dir.join(PACKAGE_META_FILE);
    match fs::symlink_metadata(&meta_path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    }
    let bytes = read_regular_bytes(&meta_path, 8 * 1024, PACKAGE_META_FILE)?;
    let parsed = serde_json::from_slice::<InstalledModulePackage>(&bytes)
        .map_err(|error| format!("invalid {PACKAGE_META_FILE}: {error}"))?;
    if !modules::valid_id(&parsed.publisher_id) || !modules::valid_id(&parsed.key_id) {
        return Err(format!("invalid publisher metadata in {PACKAGE_META_FILE}"));
    }
    Ok(Some(parsed))
}

pub(crate) fn verified_installed_metadata(
    module_dir: &Path,
    manifest_version: &str,
    manifest: &[u8],
) -> Result<Option<InstalledModulePackage>, String> {
    let Some(metadata) = read_installed_metadata(module_dir)? else {
        return Ok(None);
    };
    let digest = sha256_hex(manifest);
    if metadata.algorithm != ALGORITHM
        || metadata.manifest_sha256 != digest
        || metadata.installed_version != manifest_version
    {
        return Err(format!(
            "installed signed module is modified: {MANIFEST} does not match {PACKAGE_META_FILE}"
        ));
    }
    Ok(Some(metadata))
}

fn list_publishers_in(store_path: &Path) -> Result<Vec<TrustedPublisher>, String> {
    match fs::symlink_metadata(store_path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    }
    let bytes = read_regular_bytes(store_path, MAX_PUBLISHERS_BYTES, TRUSTED_PUBLISHERS_FILE)?;
    let store = serde_json::from_slice::<TrustedPublisherStore>(&bytes)
        .map_err(|error| format!("invalid {TRUSTED_PUBLISHERS_FILE}: {error}"))?;
    if store.schema_version != 1 {
        return Err(format!(
            "unsupported trusted publisher schema_version {}",
            store.schema_version
        ));
    }
    let mut validated = Vec::with_capacity(store.publishers.len());
    for entry in store.publishers {
        let publisher_id = entry.publisher_id.trim().to_owned();
        let key_id = entry.key_id.trim().to_owned();
        if !modules::valid_id(&publisher_id) || !modules::valid_id(&key_id) {
            return Err("trusted publisher entry has an invalid publisher_id or key_id".into());
        }
        let raw_key = decode_public_key_32(&entry.public_key)?;
        let fingerprint = format!("sha256:{}", sha256_hex(&raw_key));
        let note = if entry.note.trim().is_empty() {
            String::new()
        } else {
            modules::text(&entry.note, "publisher note", 200, false)?
        };
        validated.push(TrustedPublisher {
            publisher_id,
            key_id,
            public_key: STANDARD.encode(raw_key),
            fingerprint,
            note,
        });
    }
    Ok(validated)
}

fn save_publishers_in(store_path: &Path, publishers: &[TrustedPublisher]) -> Result<(), String> {
    let store = TrustedPublisherStore {
        schema_version: 1,
        publishers: publishers.to_vec(),
    };
    let json = serde_json::to_vec_pretty(&store).map_err(|error| error.to_string())?;
    write_file_atomic(store_path, &json)
}

fn add_publisher_in(
    store_path: &Path,
    publisher_id: &str,
    key_id: &str,
    public_key: &str,
    note: &str,
) -> Result<Vec<TrustedPublisher>, String> {
    let publisher_id = publisher_id.trim();
    let key_id = key_id.trim();
    if !modules::valid_id(publisher_id) {
        return Err(
            "Publisher ID must use lowercase letters, digits, and interior hyphens.".into(),
        );
    }
    if !modules::valid_id(key_id) {
        return Err("Key ID must use lowercase letters, digits, and interior hyphens.".into());
    }
    let raw_key = decode_public_key_32(public_key)?;
    let canonical_key = STANDARD.encode(raw_key);
    let fingerprint = format!("sha256:{}", sha256_hex(&raw_key));
    let clean_note = if note.trim().is_empty() {
        String::new()
    } else {
        modules::text(note, "publisher note", 200, false)?
    };

    let mut publishers = list_publishers_in(store_path)?;
    if let Some(existing) = publishers
        .iter()
        .find(|item| item.publisher_id == publisher_id && item.key_id == key_id)
    {
        if existing.public_key == canonical_key {
            return Ok(publishers);
        }
        return Err(format!(
            "Publisher `{publisher_id}` already has a different key for `{key_id}`; remove the old key first."
        ));
    }
    if publishers.len() >= MAX_PUBLISHERS {
        return Err(format!(
            "Trusted publisher limit ({MAX_PUBLISHERS}) reached."
        ));
    }
    publishers.push(TrustedPublisher {
        publisher_id: publisher_id.to_owned(),
        key_id: key_id.to_owned(),
        public_key: canonical_key,
        fingerprint,
        note: clean_note,
    });
    publishers.sort_by(|a, b| {
        a.publisher_id
            .cmp(&b.publisher_id)
            .then_with(|| a.key_id.cmp(&b.key_id))
    });
    save_publishers_in(store_path, &publishers)?;
    Ok(publishers)
}

fn remove_publisher_in(
    store_path: &Path,
    publisher_id: &str,
    key_id: &str,
) -> Result<Vec<TrustedPublisher>, String> {
    let mut publishers = list_publishers_in(store_path)?;
    let before = publishers.len();
    publishers.retain(|item| !(item.publisher_id == publisher_id && item.key_id == key_id));
    if publishers.len() == before {
        return Err(format!(
            "Trusted publisher `{publisher_id}` (`{key_id}`) was not found."
        ));
    }
    save_publishers_in(store_path, &publishers)?;
    Ok(publishers)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SemVerPreIdent<'a> {
    Numeric(u64),
    Alpha(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer<'a> {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<Vec<SemVerPreIdent<'a>>>,
}

fn is_semver_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

fn parse_semver_u64(part: &str) -> Option<u64> {
    if part.is_empty()
        || !part.bytes().all(|byte| byte.is_ascii_digit())
        || (part.len() > 1 && part.starts_with('0'))
    {
        return None;
    }
    part.parse::<u64>().ok()
}

fn parse_semver(value: &str) -> Option<SemVer<'_>> {
    if value.is_empty() || value != value.trim() {
        return None;
    }
    let without_build = match value.split_once('+') {
        Some((rest, build)) => {
            if build.is_empty()
                || build
                    .split('.')
                    .any(|part| part.is_empty() || !part.bytes().all(is_semver_ident_char))
            {
                return None;
            }
            rest
        }
        None => value,
    };
    let (core, pre_str) = match without_build.split_once('-') {
        Some((core, pre)) => {
            if pre.is_empty() {
                return None;
            }
            (core, Some(pre))
        }
        None => (without_build, None),
    };
    let mut core_parts = core.split('.');
    let major = parse_semver_u64(core_parts.next()?)?;
    let minor = parse_semver_u64(core_parts.next()?)?;
    let patch = parse_semver_u64(core_parts.next()?)?;
    if core_parts.next().is_some() {
        return None;
    }
    let pre = match pre_str {
        None => None,
        Some(raw) => {
            let mut idents = Vec::new();
            for part in raw.split('.') {
                if part.is_empty() || !part.bytes().all(is_semver_ident_char) {
                    return None;
                }
                if part.bytes().all(|byte| byte.is_ascii_digit()) {
                    idents.push(SemVerPreIdent::Numeric(parse_semver_u64(part)?));
                } else {
                    idents.push(SemVerPreIdent::Alpha(part));
                }
            }
            Some(idents)
        }
    };
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

fn compare_semver(left: &str, right: &str) -> Option<Ordering> {
    let a = parse_semver(left)?;
    let b = parse_semver(right)?;
    match (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch)) {
        Ordering::Equal => {}
        non_eq => return Some(non_eq),
    }
    match (a.pre, b.pre) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(pa), Some(pb)) => {
            for (ia, ib) in pa.iter().zip(pb.iter()) {
                let ord = match (ia, ib) {
                    (SemVerPreIdent::Numeric(na), SemVerPreIdent::Numeric(nb)) => na.cmp(nb),
                    (SemVerPreIdent::Numeric(_), SemVerPreIdent::Alpha(_)) => Ordering::Less,
                    (SemVerPreIdent::Alpha(_), SemVerPreIdent::Numeric(_)) => Ordering::Greater,
                    (SemVerPreIdent::Alpha(sa), SemVerPreIdent::Alpha(sb)) => sa.cmp(sb),
                };
                if ord != Ordering::Equal {
                    return Some(ord);
                }
            }
            Some(pa.len().cmp(&pb.len()))
        }
    }
}

struct VerifiedPackageBytes {
    inspection: ModulePackageInspection,
    manifest_json: String,
    meta: InstalledModulePackage,
}

struct ExistingModuleClassification {
    existing_version: Option<String>,
    existing_publisher_id: Option<String>,
    existing_manifest_sha256: Option<String>,
    install_action: String,
    block_reason: Option<String>,
}

enum ExistingManifestRead {
    Missing,
    Regular {
        sha256: String,
        version: Result<String, String>,
    },
    Unreadable(String),
}

fn read_existing_manifest(existing_dir: &Path, module_id: &str) -> ExistingManifestRead {
    let manifest_path = existing_dir.join(MANIFEST);
    match fs::symlink_metadata(&manifest_path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return ExistingManifestRead::Missing;
        }
        Err(error) => return ExistingManifestRead::Unreadable(error.to_string()),
    }
    let bytes = match read_regular_bytes(&manifest_path, MAX_MANIFEST_BYTES as u64, MANIFEST) {
        Ok(bytes) => bytes,
        Err(error) => return ExistingManifestRead::Unreadable(error),
    };
    let sha256 = sha256_hex(&bytes);
    let version = modules::validate_manifest_bytes(&bytes).and_then(|parsed| {
        if parsed.id != module_id {
            return Err(format!(
                "installed manifest id `{}` does not match folder `{module_id}`",
                parsed.id
            ));
        }
        Ok(parsed.version)
    });
    ExistingManifestRead::Regular { sha256, version }
}

fn classify_existing(
    existing_dir: &Path,
    module_id: &str,
    publisher_id: &str,
    package_version: &str,
    package_manifest_sha256: &str,
) -> Result<ExistingModuleClassification, String> {
    let meta = match fs::symlink_metadata(existing_dir) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ExistingModuleClassification {
                existing_version: None,
                existing_publisher_id: None,
                existing_manifest_sha256: None,
                install_action: "install".to_string(),
                block_reason: None,
            });
        }
        Err(error) => return Err(error.to_string()),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(ExistingModuleClassification {
            existing_version: None,
            existing_publisher_id: None,
            existing_manifest_sha256: None,
            install_action: "blocked".to_string(),
            block_reason: Some("Existing module path is not an ordinary directory.".into()),
        });
    }

    let manifest_state = read_existing_manifest(existing_dir, module_id);
    let (existing_version, existing_manifest_sha256) = match &manifest_state {
        ExistingManifestRead::Missing | ExistingManifestRead::Unreadable(_) => (None, None),
        ExistingManifestRead::Regular { sha256, version } => {
            (version.as_ref().ok().cloned(), Some(sha256.clone()))
        }
    };
    let existing_meta = match read_installed_metadata(existing_dir) {
        Ok(installed) => installed,
        Err(error) => {
            return Ok(ExistingModuleClassification {
                existing_version,
                existing_publisher_id: None,
                existing_manifest_sha256,
                install_action: "blocked".to_string(),
                block_reason: Some(format!("Installed package metadata is unreadable: {error}")),
            });
        }
    };

    let Some(installed_meta) = existing_meta else {
        if let ExistingManifestRead::Unreadable(error) = manifest_state {
            return Ok(ExistingModuleClassification {
                existing_version: None,
                existing_publisher_id: None,
                existing_manifest_sha256: None,
                install_action: "blocked".to_string(),
                block_reason: Some(format!(
                    "Existing local module manifest cannot be inspected: {error}"
                )),
            });
        }
        return Ok(ExistingModuleClassification {
            existing_version,
            existing_publisher_id: None,
            existing_manifest_sha256,
            install_action: "replace_local".to_string(),
            block_reason: None,
        });
    };

    let owner = installed_meta.publisher_id;
    let recorded_version = installed_meta.installed_version;
    let manifest_integrity_error = match &manifest_state {
        ExistingManifestRead::Missing => Some(
            "Installed signed module is missing module.json; remove the installed module first."
                .into(),
        ),
        ExistingManifestRead::Unreadable(error) => Some(format!(
            "Installed signed module manifest is unreadable ({error}); remove the installed module first."
        )),
        ExistingManifestRead::Regular { sha256, version } => match version {
            Err(error) => Some(format!(
                "Installed module.json is invalid ({error}); remove the installed module first."
            )),
            Ok(parsed_version) => {
                if sha256 != &installed_meta.manifest_sha256 || parsed_version != &recorded_version
                {
                    Some(
                        "Installed module.json does not match its signed package metadata; remove the installed module first."
                            .into(),
                    )
                } else {
                    None
                }
            }
        },
    };
    if let Some(reason) = manifest_integrity_error {
        return Ok(ExistingModuleClassification {
            existing_version: Some(recorded_version),
            existing_publisher_id: Some(owner),
            existing_manifest_sha256,
            install_action: "blocked".to_string(),
            block_reason: Some(reason),
        });
    }

    if owner != publisher_id {
        let reason = format!(
            "Installed module belongs to publisher `{owner}`. Remove it before installing from `{publisher_id}`."
        );
        return Ok(ExistingModuleClassification {
            existing_version: Some(recorded_version),
            existing_publisher_id: Some(owner),
            existing_manifest_sha256,
            install_action: "blocked".to_string(),
            block_reason: Some(reason),
        });
    }

    match compare_semver(package_version, &recorded_version) {
        Some(Ordering::Less) => {
            let reason = format!(
                "Package version {package_version} is older than installed version {recorded_version}. Remove the installed module first to downgrade."
            );
            Ok(ExistingModuleClassification {
                existing_version: Some(recorded_version),
                existing_publisher_id: Some(owner),
                existing_manifest_sha256,
                install_action: "blocked".to_string(),
                block_reason: Some(reason),
            })
        }
        Some(Ordering::Equal)
            if existing_manifest_sha256.as_deref() != Some(package_manifest_sha256) =>
        {
            Ok(ExistingModuleClassification {
                existing_version: Some(recorded_version),
                existing_publisher_id: Some(owner),
                existing_manifest_sha256,
                install_action: "blocked".to_string(),
                block_reason: Some(format!(
                    "Package version {package_version} has the same SemVer precedence as the installed version but different signed content. Publish a higher version or remove the installed module first."
                )),
            })
        }
        Some(Ordering::Equal) => Ok(ExistingModuleClassification {
            existing_version: Some(recorded_version),
            existing_publisher_id: Some(owner),
            existing_manifest_sha256,
            install_action: "reinstall".to_string(),
            block_reason: None,
        }),
        Some(Ordering::Greater) => Ok(ExistingModuleClassification {
            existing_version: Some(recorded_version),
            existing_publisher_id: Some(owner),
            existing_manifest_sha256,
            install_action: "update".to_string(),
            block_reason: None,
        }),
        None => {
            let reason = format!(
                "Cannot compare package version `{package_version}` against installed version `{recorded_version}`; remove the installed module first."
            );
            Ok(ExistingModuleClassification {
                existing_version: Some(recorded_version),
                existing_publisher_id: Some(owner),
                existing_manifest_sha256,
                install_action: "blocked".to_string(),
                block_reason: Some(reason),
            })
        }
    }
}

fn verifies(entry: &TrustedPublisher, digest: &str, signature: &[u8; 64]) -> Result<bool, String> {
    let raw_key = decode_public_key_32(&entry.public_key)?;
    let message = canonical_signing_message(&entry.publisher_id, &entry.key_id, digest);
    Ok(UnparsedPublicKey::new(&ED25519, &raw_key)
        .verify(message.as_bytes(), signature)
        .is_ok())
}

fn inspect_and_prepare(
    modules_dir: &Path,
    store_path: &Path,
    package_path: &Path,
) -> Result<VerifiedPackageBytes, String> {
    let bytes = read_regular_bytes(package_path, MAX_PACKAGE_BYTES, "module package")?;
    let pkg = serde_json::from_slice::<SignedModulePackage>(&bytes)
        .map_err(|error| format!("invalid module package JSON: {error}"))?;
    if pkg.package_version != PACKAGE_VERSION {
        return Err(format!(
            "unsupported package_version {}; expected {PACKAGE_VERSION}",
            pkg.package_version
        ));
    }
    if pkg.algorithm != ALGORITHM {
        return Err(format!(
            "unsupported package algorithm `{}`; expected {ALGORITHM}",
            pkg.algorithm
        ));
    }
    if !modules::valid_id(&pkg.publisher_id) || !modules::valid_id(&pkg.key_id) {
        return Err("package publisher_id and key_id must be valid identifiers".into());
    }
    if pkg.manifest_json.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "embedded module manifest exceeds {MAX_MANIFEST_BYTES} bytes"
        ));
    }
    let actual_sha256 = sha256_hex(pkg.manifest_json.as_bytes());
    if pkg.manifest_sha256 != actual_sha256 {
        return Err("manifest_sha256 does not match embedded manifest_json".into());
    }
    let signature = decode_signature_64(&pkg.signature)?;
    let module = modules::validate_manifest_bytes(pkg.manifest_json.as_bytes())?;
    if parse_semver(&module.version).is_none() {
        return Err(format!(
            "Signed module package version `{}` must be valid SemVer (for example 1.0.0 or 1.0.0-rc.1).",
            module.version
        ));
    }

    let publishers = list_publishers_in(store_path)?;
    let trusted_entry = publishers
        .into_iter()
        .find(|item| item.publisher_id == pkg.publisher_id && item.key_id == pkg.key_id);

    let (trusted, signature_valid, key_fingerprint, trust_error) = match trusted_entry {
        None => (
            false,
            false,
            None,
            Some(format!(
                "Publisher `{}` (`{}`) is not in Trusted Publishers.",
                pkg.publisher_id, pkg.key_id
            )),
        ),
        Some(entry) => {
            let verified = verifies(&entry, &pkg.manifest_sha256, &signature)?;
            let err = if verified {
                None
            } else {
                Some("Ed25519 signature verification failed for this trusted key.".into())
            };
            (true, verified, Some(entry.fingerprint), err)
        }
    };

    let existing_dir = modules_dir.join(&module.id);
    let ExistingModuleClassification {
        existing_version,
        existing_publisher_id,
        existing_manifest_sha256,
        install_action,
        block_reason: existing_block,
    } = classify_existing(
        &existing_dir,
        &module.id,
        &pkg.publisher_id,
        &module.version,
        &pkg.manifest_sha256,
    )?;

    let block_reason = trust_error.clone().or(existing_block);
    let can_install = trusted && signature_valid && block_reason.is_none();

    let installed_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);

    let meta = InstalledModulePackage {
        publisher_id: pkg.publisher_id.clone(),
        key_id: pkg.key_id.clone(),
        signature: Some(STANDARD.encode(signature)),
        algorithm: pkg.algorithm.clone(),
        manifest_sha256: pkg.manifest_sha256.clone(),
        installed_version: module.version.clone(),
        installed_at_ms,
    };

    let inspection = ModulePackageInspection {
        package_path: package_path.display().to_string(),
        module_id: module.id.clone(),
        module_name: module.name.clone(),
        module_version: module.version.clone(),
        description: module.description.clone(),
        connector_adapter: module.connector.map(|connector| connector.adapter),
        actions: module
            .actions
            .into_iter()
            .map(|action| action.name)
            .collect(),
        renderers: module
            .renderers
            .into_iter()
            .map(|renderer| renderer.name)
            .collect(),
        publisher_id: pkg.publisher_id,
        key_id: pkg.key_id,
        key_fingerprint,
        manifest_sha256: pkg.manifest_sha256,
        signature_valid,
        trusted,
        trust_error,
        install_action,
        existing_version,
        existing_publisher_id,
        existing_manifest_sha256,
        can_install,
        block_reason,
    };

    Ok(VerifiedPackageBytes {
        inspection,
        manifest_json: pkg.manifest_json,
        meta,
    })
}

fn inspect_package_in(
    modules_dir: &Path,
    store_path: &Path,
    package_path: &Path,
) -> Result<ModulePackageInspection, String> {
    inspect_and_prepare(modules_dir, store_path, package_path).map(|prepared| prepared.inspection)
}

/// Revalidate the installed manifest and its retained signature against today's trust store.
/// A publisher can remove a key and reuse its ID. A match on those IDs alone is insufficient.
pub(crate) fn signed_modules(
    modules_dir: &Path,
) -> Result<Vec<(modules::InstalledModule, String)>, String> {
    let publishers = list_publishers_in(&modules_dir.join(TRUSTED_PUBLISHERS_FILE))?;
    if publishers.is_empty() {
        return Ok(Vec::new());
    }
    let mut signed = Vec::new();
    for module in modules::manifest_catalog_in(modules_dir)?.modules {
        let Some(meta) = &module.package else {
            continue;
        };
        let Some(entry) = publishers
            .iter()
            .find(|p| p.publisher_id == meta.publisher_id && p.key_id == meta.key_id)
        else {
            continue;
        };
        let Some(signature) = meta
            .signature
            .as_deref()
            .and_then(|s| decode_signature_64(s).ok())
        else {
            continue;
        };
        if verifies(entry, &meta.manifest_sha256, &signature)? {
            signed.push((module, entry.fingerprint.clone()));
        }
    }
    Ok(signed)
}

/// Automatic updates may change content. New actions, connectors, file access or renderer
/// associations need a manual review in Modules.
fn within_scope(old: &modules::InstalledModule, new: &modules::InstalledModule) -> bool {
    // Removing an adapter can also remove its source-only launch restrictions.
    if old.connector.as_ref().map(|c| &c.adapter) != new.connector.as_ref().map(|c| &c.adapter) {
        return false;
    }
    new.actions.iter().all(|next| {
        old.actions
            .iter()
            .any(|prev| prev.id == next.id && prev.files == next.files)
    }) && new.renderers.iter().all(|next| {
        old.renderers.iter().any(|prev| {
            prev.id == next.id
                && prev.format == next.format
                && next
                    .extensions
                    .iter()
                    .all(|ext| prev.extensions.contains(ext))
        })
    })
}

/// Reuse the manual installer's digest, signature, SemVer and target checks and staged swap.
pub(crate) fn install_update(
    modules_dir: &Path,
    package: &Path,
    id: &str,
    installed_version: &str,
    fingerprint: &str,
    release_version: &str,
) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let store = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
    let prepared = inspect_and_prepare(modules_dir, &store, package)?;
    let next = &prepared.inspection;
    if !next.can_install {
        return Err(next
            .block_reason
            .clone()
            .unwrap_or_else(|| "Invalid module package.".into()));
    }
    let (old, _) = signed_modules(modules_dir)?
        .into_iter()
        .find(|(m, key)| m.id == id && m.version == installed_version && key == fingerprint)
        .ok_or("The installed module or trusted signing key changed. Check again.")?;
    let meta = old
        .package
        .as_ref()
        .ok_or("Missing installed package metadata.")?;
    if next.module_id != id
        || next.module_version != release_version
        || next.install_action != "update"
        || next.publisher_id != meta.publisher_id
        || next.key_id != meta.key_id
        || next.key_fingerprint.as_deref() != Some(fingerprint)
        || next.existing_manifest_sha256.as_ref() != Some(&meta.manifest_sha256)
    {
        return Err("Expected a newer release of this module signed by the same key.".into());
    }
    let new = modules::validate_manifest_bytes(prepared.manifest_json.as_bytes())?;
    if !within_scope(&old, &new) {
        return Err("This release changes module permissions. Review it in Modules.".into());
    }
    check_update_folder(&modules_dir.join(id), meta)?;
    install_package_in_with_hook(
        modules_dir,
        &store,
        package,
        true,
        &expectation_for(next),
        Some(meta),
        || {},
    )
    .map(|_| ())
}

/// The two signed files are the only files an unattended swap may replace.
fn check_update_folder(dir: &Path, expected: &InstalledModulePackage) -> Result<(), String> {
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err("Expected an ordinary module folder.".into());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        if name != MANIFEST && name != PACKAGE_META_FILE {
            return Err(
                "The module folder contains additional files. Review it in Modules.".into(),
            );
        }
    }
    let bytes = read_regular_bytes(&dir.join(MANIFEST), MAX_MANIFEST_BYTES as u64, MANIFEST)?;
    if verified_installed_metadata(dir, &expected.installed_version, &bytes)?.as_ref()
        != Some(expected)
    {
        return Err("The module signature or metadata changed. Check again.".into());
    }
    Ok(())
}

fn expectation_for(inspection: &ModulePackageInspection) -> InspectedPackageExpectation {
    InspectedPackageExpectation {
        module_id: inspection.module_id.clone(),
        module_version: inspection.module_version.clone(),
        publisher_id: inspection.publisher_id.clone(),
        key_id: inspection.key_id.clone(),
        key_fingerprint: inspection.key_fingerprint.clone().unwrap_or_default(),
        manifest_sha256: inspection.manifest_sha256.clone(),
        install_action: inspection.install_action.clone(),
        existing_version: inspection.existing_version.clone(),
        existing_publisher_id: inspection.existing_publisher_id.clone(),
        existing_manifest_sha256: inspection.existing_manifest_sha256.clone(),
    }
}

fn install_package_in(
    modules_dir: &Path,
    store_path: &Path,
    package_path: &Path,
    allow_replace: bool,
    expected: &InspectedPackageExpectation,
) -> Result<ModuleCatalog, String> {
    install_package_in_with_hook(
        modules_dir,
        store_path,
        package_path,
        allow_replace,
        expected,
        None,
        || {},
    )
}

fn install_package_in_with_hook(
    modules_dir: &Path,
    store_path: &Path,
    package_path: &Path,
    allow_replace: bool,
    expected: &InspectedPackageExpectation,
    automatic: Option<&InstalledModulePackage>,
    before_target_commit: impl FnOnce(),
) -> Result<ModuleCatalog, String> {
    let prepared = inspect_and_prepare(modules_dir, store_path, package_path)?;
    if prepared.inspection.manifest_sha256 != expected.manifest_sha256
        || prepared.inspection.module_id != expected.module_id
        || prepared.inspection.module_version != expected.module_version
        || prepared.inspection.publisher_id != expected.publisher_id
        || prepared.inspection.key_id != expected.key_id
    {
        return Err(
            "Package contents changed since inspection; inspect the package again before installing."
                .into(),
        );
    }
    if prepared.inspection.install_action != expected.install_action
        || prepared.inspection.existing_version != expected.existing_version
        || prepared.inspection.existing_publisher_id != expected.existing_publisher_id
        || prepared.inspection.existing_manifest_sha256 != expected.existing_manifest_sha256
    {
        return Err(
            "Installed module target changed since inspection; inspect the package again before installing."
                .into(),
        );
    }
    if !prepared.inspection.can_install {
        return Err(prepared
            .inspection
            .block_reason
            .unwrap_or_else(|| "Module package cannot be installed.".into()));
    }
    if prepared.inspection.key_fingerprint.as_deref() != Some(expected.key_fingerprint.as_str()) {
        return Err(
            "Trusted publisher key fingerprint changed since inspection; inspect the package again before installing."
                .into(),
        );
    }
    if prepared.inspection.install_action != "install" && !allow_replace {
        return Err(format!(
            "Module `{}` is already installed; confirm the update or replacement to continue.",
            prepared.inspection.module_id
        ));
    }

    fs::create_dir_all(modules_dir).map_err(|error| error.to_string())?;
    let staging = modules_dir.join(format!(".staging-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
    let write_stage = (|| -> Result<(), String> {
        fs::write(staging.join(MANIFEST), prepared.manifest_json.as_bytes())
            .map_err(|error| error.to_string())?;
        let meta_bytes =
            serde_json::to_vec_pretty(&prepared.meta).map_err(|error| error.to_string())?;
        fs::write(staging.join(PACKAGE_META_FILE), meta_bytes)
            .map_err(|error| error.to_string())?;
        Ok(())
    })();
    if let Err(error) = write_stage {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }

    let target = modules_dir.join(&prepared.inspection.module_id);
    before_target_commit();
    let final_target = match classify_existing(
        &target,
        &prepared.inspection.module_id,
        &prepared.inspection.publisher_id,
        &prepared.inspection.module_version,
        &prepared.inspection.manifest_sha256,
    ) {
        Ok(classification) => classification,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    if final_target.install_action != prepared.inspection.install_action
        || final_target.existing_version != prepared.inspection.existing_version
        || final_target.existing_publisher_id != prepared.inspection.existing_publisher_id
        || final_target.existing_manifest_sha256 != prepared.inspection.existing_manifest_sha256
    {
        let _ = fs::remove_dir_all(&staging);
        return Err(
            "Installed module target changed while installation was being prepared; inspect the package again before installing."
                .into(),
        );
    }
    let target_exists = match fs::symlink_metadata(&target) {
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error.to_string());
        }
    };
    if prepared.inspection.install_action == "install" && target_exists {
        let _ = fs::remove_dir_all(&staging);
        return Err(
            "Installed module target changed since inspection; inspect the package again before installing."
                .into(),
        );
    }
    if prepared.inspection.install_action != "install" && !target_exists {
        let _ = fs::remove_dir_all(&staging);
        return Err(
            "Installed module target changed since inspection; inspect the package again before installing."
                .into(),
        );
    }
    let mut backup_warning = None;
    if target_exists {
        let target_meta = match fs::symlink_metadata(&target) {
            Ok(meta) => meta,
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(error.to_string());
            }
        };
        if target_meta.file_type().is_symlink() || !target_meta.is_dir() {
            let _ = fs::remove_dir_all(&staging);
            return Err("Refusing to replace a non-directory module path.".into());
        }
        let backup = modules_dir.join(format!(".backup-{}", uuid::Uuid::new_v4()));
        backup_warning = replace_module_dir(&staging, &target, &backup, || {
            if let Some(previous) = automatic {
                // Check the actual directory we would discard. Changes made while staging
                // must roll back, including changes outside the manifest itself.
                check_update_folder(&backup, previous)?;
                check_update_folder(&staging, &prepared.meta)?;
                let publishers = list_publishers_in(store_path)?;
                let trusted = publishers.iter().find(|p| {
                    p.publisher_id == expected.publisher_id && p.key_id == expected.key_id
                });
                if trusted.map(|p| &p.fingerprint) != Some(&expected.key_fingerprint) {
                    return Err("The trusted signing key changed. Check again.".into());
                }
            }
            Ok(())
        })?;
    } else if let Err(error) = fs::rename(&staging, &target) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Failed to install staged module: {error}"));
    }

    let mut catalog = modules::catalog_in(modules_dir)?;
    if let Some(warning) = backup_warning {
        catalog.issues.push(warning);
    }
    Ok(catalog)
}

fn replace_module_dir(
    staging: &Path,
    target: &Path,
    backup: &Path,
    validate_swap: impl FnOnce() -> Result<(), String>,
) -> Result<Option<String>, String> {
    replace_module_dir_with(
        staging,
        target,
        backup,
        validate_swap,
        |from, to| fs::rename(from, to),
        |dir| fs::remove_dir_all(dir),
    )
}

fn replace_module_dir_with(
    staging: &Path,
    target: &Path,
    backup: &Path,
    validate_swap: impl FnOnce() -> Result<(), String>,
    mut rename_dir: impl FnMut(&Path, &Path) -> io::Result<()>,
    mut remove_dir: impl FnMut(&Path) -> io::Result<()>,
) -> Result<Option<String>, String> {
    if let Err(error) = rename_dir(target, backup) {
        let _ = remove_dir(staging);
        return Err(format!(
            "Failed to move existing module aside before update: {error}"
        ));
    }
    let install =
        validate_swap().and_then(|()| rename_dir(staging, target).map_err(|e| e.to_string()));
    if let Err(install_error) = install {
        let rollback_result = rename_dir(backup, target);
        let _ = remove_dir(staging);
        return match rollback_result {
            Ok(()) => Err(format!(
                "Failed to install staged module ({install_error}); restored the previous module."
            )),
            Err(rollback_error) => Err(format!(
                "Failed to install staged module ({install_error}) and failed to restore the previous module from `{}` ({rollback_error}).",
                backup.display()
            )),
        };
    }
    if let Err(error) = remove_dir(backup) {
        return Ok(Some(format!(
            "Installed updated module, but could not remove backup folder `{}`: {error}",
            backup.display()
        )));
    }
    Ok(None)
}

fn remove_module_in(modules_dir: &Path, id: &str) -> Result<ModuleCatalog, String> {
    if !modules::valid_id(id) {
        return Err("Invalid module identifier.".into());
    }
    let target = modules_dir.join(id);
    let metadata = fs::symlink_metadata(&target).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("Module `{id}` is not installed."),
        _ => error.to_string(),
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(format!(
            "Refusing to remove `{id}` because it is not an ordinary module folder."
        ));
    }
    fs::remove_dir_all(&target).map_err(|error| error.to_string())?;
    modules::catalog_in(modules_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::path::PathBuf;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("consilium-pkg-test-{}", uuid::Uuid::new_v4()))
    }

    fn generate_keypair() -> (Ed25519KeyPair, String) {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = STANDARD.encode(pair.public_key().as_ref());
        (pair, pub_b64)
    }

    fn manifest_json(id: &str, version: &str) -> String {
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{id}",
  "name": "Release readiness",
  "version": "{version}",
  "description": "Review a release candidate with the council.",
  "actions": [{{
    "id": "review",
    "name": "Review release",
    "description": "Check attached notes.",
    "prompt": "Review the attached release notes."
  }}]
}}"#
        )
    }

    fn write_signed_package(
        path: &Path,
        pair: &Ed25519KeyPair,
        publisher_id: &str,
        key_id: &str,
        manifest: &str,
    ) {
        let digest = sha256_hex(manifest.as_bytes());
        let msg = canonical_signing_message(publisher_id, key_id, &digest);
        let sig = pair.sign(msg.as_bytes());
        let pkg = SignedModulePackage {
            package_version: PACKAGE_VERSION,
            publisher_id: publisher_id.to_owned(),
            key_id: key_id.to_owned(),
            algorithm: ALGORITHM.to_owned(),
            manifest_json: manifest.to_owned(),
            manifest_sha256: digest,
            signature: STANDARD.encode(sig.as_ref()),
        };
        fs::write(path, serde_json::to_vec_pretty(&pkg).unwrap()).unwrap();
    }

    #[test]
    fn automatic_updates_require_the_same_module_key_and_permissions() {
        let root = crate::test_support::temp("github-module");
        let dir = root.0.join("modules");
        let store = dir.join(TRUSTED_PUBLISHERS_FILE);
        let package = root.0.join("package.json");
        let (key, public) = generate_keypair();
        let (other, other_public) = generate_keypair();
        add_publisher_in(&store, "pub-a", "key", &public, "").unwrap();
        add_publisher_in(&store, "pub-a", "other", &other_public, "").unwrap();
        let original = manifest_json("demo", "1.0.0");
        write_signed_package(&package, &key, "pub-a", "key", &original);
        let inspected = inspect_package_in(&dir, &store, &package).unwrap();
        install_package_in(&dir, &store, &package, false, &expectation_for(&inspected)).unwrap();
        let fingerprint = inspected.key_fingerprint.unwrap();
        let update =
            |version: &str| install_update(&dir, &package, "demo", "1.0.0", &fingerprint, version);
        assert!(update("1.0.0").is_err());
        let newer = manifest_json("demo", "1.1.0");
        for manifest in [
            manifest_json("different", "1.1.0"),
            manifest_json("demo", "1.0.1"),
            newer.replace("\"prompt\":", "\"files\": {}, \"prompt\":"),
            newer.replace("\"review\"", "\"new-action\""),
        ] {
            write_signed_package(&package, &key, "pub-a", "key", &manifest);
            assert!(update("1.1.0").is_err());
        }
        write_signed_package(&package, &other, "pub-a", "other", &newer);
        assert!(update("1.1.0").is_err());
        write_signed_package(&package, &other, "pub-a", "key", &newer);
        assert!(update("1.1.0").is_err());
        remove_publisher_in(&store, "pub-a", "key").unwrap();
        add_publisher_in(&store, "pub-a", "key", &other_public, "").unwrap();
        assert!(signed_modules(&dir).unwrap().is_empty());
        assert!(update("1.1.0").is_err());
        remove_publisher_in(&store, "pub-a", "key").unwrap();
        add_publisher_in(&store, "pub-a", "key", &public, "").unwrap();
        let manifest = dir.join("demo").join(MANIFEST);
        assert_eq!(fs::read_to_string(&manifest).unwrap(), original);
        assert!(!dir.join("different").exists());
        write_signed_package(&package, &key, "pub-a", "key", &newer);
        let extra = dir.join("demo").join("local.txt");
        fs::write(&extra, "keep").unwrap();
        assert!(update("1.1.0").is_err());
        assert_eq!(fs::read_to_string(&extra).unwrap(), "keep");
        fs::remove_file(extra).unwrap();
        update("1.1.0").unwrap();
        assert_eq!(fs::read_to_string(&manifest).unwrap(), newer);
        assert_eq!(signed_modules(&dir).unwrap()[0].1, fingerprint);
        let mut legacy = read_installed_metadata(&dir.join("demo")).unwrap().unwrap();
        legacy.signature = None;
        fs::write(
            dir.join("demo").join(PACKAGE_META_FILE),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        assert!(signed_modules(&dir).unwrap().is_empty());
    }

    #[test]
    fn automatic_scope_preserves_angerona_guard_and_declared_actions() {
        let root = crate::test_support::temp("github-module-scope");
        let dir = root.0.join("modules");
        let store = dir.join(TRUSTED_PUBLISHERS_FILE);
        let package = root.0.join("angerona.consilium-module.json");
        let (key, public) = generate_keypair();
        add_publisher_in(&store, "pub-a", "key", &public, "").unwrap();
        let manifest = include_str!("../../examples/modules/angerona/module.json");
        write_signed_package(&package, &key, "pub-a", "key", manifest);
        let inspected = inspect_package_in(&dir, &store, &package).unwrap();
        install_package_in(&dir, &store, &package, false, &expectation_for(&inspected)).unwrap();

        let (mut old, _) = signed_modules(&dir).unwrap().pop().unwrap();
        let mut new = modules::validate_manifest_bytes(manifest.as_bytes()).unwrap();
        assert!(old.actions.iter().any(|action| action.id == "open"));
        let source = old.connector.as_mut().unwrap();
        source.installed = true;
        source.executable = None;
        assert!(source.angerona_source_only());
        new.version = "1.0.0".into();
        assert!(within_scope(&old, &new));
        new.connector.as_mut().unwrap().adapter = "jarvis".into();
        assert!(!within_scope(&old, &new));
        new.connector = None;
        new.actions.retain(|action| action.id == "inspect-status");
        assert!(!within_scope(&old, &new));
    }

    #[test]
    fn automatic_swap_preserves_local_files_and_requires_unchanged_signatures_and_trust() {
        let root = crate::test_support::temp("github-module-swap");
        let dir = root.0.join("modules");
        let store = dir.join(TRUSTED_PUBLISHERS_FILE);
        let package = root.0.join("demo.consilium-module.json");
        let (key, public) = generate_keypair();
        add_publisher_in(&store, "pub-a", "key", &public, "").unwrap();
        let original = manifest_json("demo", "1.0.0");
        write_signed_package(&package, &key, "pub-a", "key", &original);
        let inspected = inspect_package_in(&dir, &store, &package).unwrap();
        install_package_in(&dir, &store, &package, false, &expectation_for(&inspected)).unwrap();
        let target = dir.join("demo");
        let previous = read_installed_metadata(&target).unwrap().unwrap();
        write_signed_package(
            &package,
            &key,
            "pub-a",
            "key",
            &manifest_json("demo", "2.0.0"),
        );
        let update = inspect_package_in(&dir, &store, &package).unwrap();
        let attempt = |change: &dyn Fn()| {
            let err = install_package_in_with_hook(
                &dir,
                &store,
                &package,
                true,
                &expectation_for(&update),
                Some(&previous),
                change,
            )
            .unwrap_err();
            assert!(err.contains("restored the previous module"), "{err}");
            assert_eq!(fs::read_to_string(target.join(MANIFEST)).unwrap(), original);
        };

        let extra = target.join("local.txt");
        attempt(&|| fs::write(&extra, "keep").unwrap());
        assert_eq!(fs::read_to_string(&extra).unwrap(), "keep");
        fs::remove_file(extra).unwrap();

        let metadata = target.join(PACKAGE_META_FILE);
        let mut changed = previous.clone();
        changed.signature = None;
        attempt(&|| fs::write(&metadata, serde_json::to_vec(&changed).unwrap()).unwrap());
        assert_eq!(read_installed_metadata(&target).unwrap(), Some(changed));
        fs::write(&metadata, serde_json::to_vec(&previous).unwrap()).unwrap();

        attempt(&|| {
            let staging = fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .find(|e| e.file_name().to_string_lossy().starts_with(".staging-"))
                .unwrap();
            fs::write(staging.path().join(MANIFEST), "changed").unwrap();
        });
        attempt(&|| {
            remove_publisher_in(&store, "pub-a", "key").unwrap();
        });
        assert!(signed_modules(&dir).unwrap().is_empty());
    }

    #[test]
    fn verifies_cross_language_ed25519_package_from_node_cli() {
        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        fs::create_dir_all(&modules_dir).unwrap();

        add_publisher_in(
            &store_path,
            "example-publisher",
            "k1",
            "ICIrb+xIeoC4AWUg/91hfkEfvh/wE/JioPBeWQ+8ZNI=",
            "Cross-language fixture",
        )
        .unwrap();

        let pkg_path = root.join("release-readiness.consilium-module.json");
        fs::write(
            &pkg_path,
            r#"{
  "package_version": 1,
  "publisher_id": "example-publisher",
  "key_id": "k1",
  "algorithm": "ed25519-sha256",
  "manifest_json": "{\"schema_version\":1,\"id\":\"release-readiness\",\"name\":\"Release Readiness\",\"version\":\"0.2.0\",\"description\":\"Verify release checklist.\",\"actions\":[{\"id\":\"review\",\"name\":\"Review\",\"prompt\":\"Check release evidence.\"}]}",
  "manifest_sha256": "7419b5a3e564b53e754bd3849640ceaf1846e84dc76c019d29df5399a2c8fe9c",
  "signature": "bss5m4iRWvxl+WR2aBExdavfVaLLy9cSER9CO/jvCjRqwTuPm/8LkVWVJIXFVHedDBFpFMC51WeeP87tDlkVDQ=="
}"#,
        )
        .unwrap();

        let inspection = inspect_package_in(&modules_dir, &store_path, &pkg_path).unwrap();
        assert!(inspection.signature_valid);
        assert!(inspection.trusted);
        assert!(inspection.can_install);
        assert_eq!(inspection.install_action, "install");
        assert_eq!(
            inspection.key_fingerprint.as_deref(),
            Some("sha256:2d04736f025efd203b853d7ebbc61f1ecfeece9e2732f98c8cc8ceb8d79106f5")
        );

        let catalog = install_package_in(
            &modules_dir,
            &store_path,
            &pkg_path,
            false,
            &expectation_for(&inspection),
        )
        .unwrap();
        assert_eq!(catalog.modules.len(), 1);
        assert_eq!(catalog.modules[0].version, "0.2.0");
        assert_eq!(
            catalog.modules[0]
                .package
                .as_ref()
                .map(|pkg| pkg.publisher_id.as_str()),
            Some("example-publisher")
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_untrusted_tampered_downgrade_and_cross_publisher_installs() {
        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        fs::create_dir_all(&modules_dir).unwrap();

        let (pair_a, pub_a) = generate_keypair();
        let (pair_b, pub_b) = generate_keypair();
        let pkg_v2 = root.join("v2.consilium-module.json");
        write_signed_package(
            &pkg_v2,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-x", "0.2.0"),
        );

        let untrusted = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        assert!(!untrusted.trusted);
        assert!(!untrusted.can_install);
        assert!(install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v2,
            false,
            &expectation_for(&untrusted)
        )
        .is_err());

        add_publisher_in(&store_path, "pub-a", "k1", &pub_a, "").unwrap();
        add_publisher_in(&store_path, "pub-b", "k1", &pub_b, "").unwrap();

        let trusted_v2 = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        let catalog = install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v2,
            false,
            &expectation_for(&trusted_v2),
        )
        .unwrap();
        assert_eq!(catalog.modules[0].version, "0.2.0");

        let pkg_v1 = root.join("v1.consilium-module.json");
        write_signed_package(
            &pkg_v1,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-x", "0.1.0"),
        );
        let downgrade = inspect_package_in(&modules_dir, &store_path, &pkg_v1).unwrap();
        assert_eq!(downgrade.install_action, "blocked");
        assert!(!downgrade.can_install);

        let pkg_pre = root.join("v2pre.consilium-module.json");
        write_signed_package(
            &pkg_pre,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-x", "0.2.0-rc.1"),
        );
        let pre_downgrade = inspect_package_in(&modules_dir, &store_path, &pkg_pre).unwrap();
        assert_eq!(pre_downgrade.install_action, "blocked");
        assert!(!pre_downgrade.can_install);

        let pkg_b = root.join("b.consilium-module.json");
        write_signed_package(
            &pkg_b,
            &pair_b,
            "pub-b",
            "k1",
            &manifest_json("mod-x", "0.3.0"),
        );
        let hijack = inspect_package_in(&modules_dir, &store_path, &pkg_b).unwrap();
        assert_eq!(hijack.install_action, "blocked");
        assert!(!hijack.can_install);

        let tampered_raw = fs::read_to_string(&pkg_v2)
            .unwrap()
            .replace("0.2.0", "0.9.0");
        let pkg_tampered = root.join("tampered.consilium-module.json");
        fs::write(&pkg_tampered, tampered_raw).unwrap();
        assert!(inspect_package_in(&modules_dir, &store_path, &pkg_tampered).is_err());

        let pkg_v3 = root.join("v3.consilium-module.json");
        write_signed_package(
            &pkg_v3,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-x", "0.3.0"),
        );
        let update_check = inspect_package_in(&modules_dir, &store_path, &pkg_v3).unwrap();
        assert_eq!(update_check.install_action, "update");
        assert!(update_check.can_install);
        assert!(install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v3,
            false,
            &expectation_for(&update_check)
        )
        .is_err());
        let updated = install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v3,
            true,
            &expectation_for(&update_check),
        )
        .unwrap();
        assert_eq!(updated.modules[0].version, "0.3.0");

        let after_remove = remove_module_in(&modules_dir, "mod-x").unwrap();
        assert!(after_remove.modules.is_empty());
        assert!(after_remove.issues.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn replaces_local_folder_only_with_confirmation_and_rejects_bad_keys() {
        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        let local_mod = modules_dir.join("mod-local");
        fs::create_dir_all(&local_mod).unwrap();
        fs::write(
            local_mod.join(MANIFEST),
            manifest_json("mod-local", "0.1.0"),
        )
        .unwrap();

        let (pair, pub_b64) = generate_keypair();
        assert!(add_publisher_in(&store_path, "pub-a", "k1", "not-base64", "").is_err());
        add_publisher_in(&store_path, "pub-a", "k1", &pub_b64, "Primary key").unwrap();

        let pkg = root.join("mod-local.consilium-module.json");
        write_signed_package(
            &pkg,
            &pair,
            "pub-a",
            "k1",
            &manifest_json("mod-local", "0.2.0"),
        );
        let check = inspect_package_in(&modules_dir, &store_path, &pkg).unwrap();
        assert_eq!(check.install_action, "replace_local");
        assert!(check.can_install);
        assert!(install_package_in(
            &modules_dir,
            &store_path,
            &pkg,
            false,
            &expectation_for(&check)
        )
        .is_err());

        let replaced = install_package_in(
            &modules_dir,
            &store_path,
            &pkg,
            true,
            &expectation_for(&check),
        )
        .unwrap();
        assert_eq!(replaced.modules.len(), 1);
        assert_eq!(replaced.modules[0].version, "0.2.0");
        assert_eq!(
            replaced.modules[0]
                .package
                .as_ref()
                .map(|meta| meta.publisher_id.as_str()),
            Some("pub-a")
        );

        assert!(remove_publisher_in(&store_path, "pub-a", "k1")
            .unwrap()
            .is_empty());

        fs::write(
            modules_dir.join("mod-local").join(PACKAGE_META_FILE),
            "{corrupt",
        )
        .unwrap();
        let corrupt = inspect_package_in(&modules_dir, &store_path, &pkg).unwrap();
        assert_eq!(corrupt.install_action, "blocked");
        assert!(!corrupt.can_install);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_package_swap_or_key_change_after_inspection() {
        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        fs::create_dir_all(&modules_dir).unwrap();

        let (pair_a, pub_a) = generate_keypair();
        let (pair_a_rotated, pub_a_rotated) = generate_keypair();
        let (pair_b, pub_b) = generate_keypair();
        add_publisher_in(&store_path, "pub-a", "k1", &pub_a, "").unwrap();
        add_publisher_in(&store_path, "pub-b", "k1", &pub_b, "").unwrap();

        let pkg_path = root.join("candidate.consilium-module.json");
        let initial_manifest = manifest_json("mod-a", "0.1.0");
        write_signed_package(&pkg_path, &pair_a, "pub-a", "k1", &initial_manifest);
        let initial = inspect_package_in(&modules_dir, &store_path, &pkg_path).unwrap();
        install_package_in(
            &modules_dir,
            &store_path,
            &pkg_path,
            false,
            &expectation_for(&initial),
        )
        .unwrap();
        let original_installed_manifest =
            fs::read_to_string(modules_dir.join("mod-a").join(MANIFEST)).unwrap();

        // Inspect v0.2.0 from pub-a, then swap the file on disk to a different trusted package.
        let v2_manifest = manifest_json("mod-a", "0.2.0");
        write_signed_package(&pkg_path, &pair_a, "pub-a", "k1", &v2_manifest);
        let preview = inspect_package_in(&modules_dir, &store_path, &pkg_path).unwrap();
        assert!(preview.can_install);
        let expected = expectation_for(&preview);

        write_signed_package(
            &pkg_path,
            &pair_b,
            "pub-b",
            "k1",
            &manifest_json("mod-b", "1.0.0"),
        );
        let swap_err =
            install_package_in(&modules_dir, &store_path, &pkg_path, true, &expected).unwrap_err();
        assert!(swap_err.contains("changed since inspection"), "{swap_err}");
        assert!(!modules_dir.join("mod-b").exists());
        assert_eq!(
            fs::read_to_string(modules_dir.join("mod-a").join(MANIFEST)).unwrap(),
            original_installed_manifest
        );

        // Same module/version/publisher/key_id, but manifest actions changed -> manifest_sha256 mismatch.
        let mutated_manifest = v2_manifest.replace(
            "Review the attached release notes.",
            "Different action prompt after preview.",
        );
        write_signed_package(&pkg_path, &pair_a, "pub-a", "k1", &mutated_manifest);
        let prompt_swap_err =
            install_package_in(&modules_dir, &store_path, &pkg_path, true, &expected).unwrap_err();
        assert!(
            prompt_swap_err.contains("changed since inspection"),
            "{prompt_swap_err}"
        );
        assert_eq!(
            fs::read_to_string(modules_dir.join("mod-a").join(MANIFEST)).unwrap(),
            original_installed_manifest
        );

        // Same manifest/publisher/key_id, but trusted key rotated and file re-signed -> fingerprint mismatch.
        remove_publisher_in(&store_path, "pub-a", "k1").unwrap();
        add_publisher_in(&store_path, "pub-a", "k1", &pub_a_rotated, "").unwrap();
        write_signed_package(&pkg_path, &pair_a_rotated, "pub-a", "k1", &v2_manifest);
        let key_err =
            install_package_in(&modules_dir, &store_path, &pkg_path, true, &expected).unwrap_err();
        assert!(
            key_err.contains("fingerprint changed since inspection"),
            "{key_err}"
        );
        assert_eq!(
            fs::read_to_string(modules_dir.join("mod-a").join(MANIFEST)).unwrap(),
            original_installed_manifest
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_target_state_or_digest_change_after_inspection() {
        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        fs::create_dir_all(&modules_dir).unwrap();

        let (pair_a, pub_a) = generate_keypair();
        add_publisher_in(&store_path, "pub-a", "k1", &pub_a, "").unwrap();

        let pkg_v1_a = root.join("v1-a.consilium-module.json");
        let v1_a_manifest = manifest_json("mod-target", "0.1.0");
        write_signed_package(&pkg_v1_a, &pair_a, "pub-a", "k1", &v1_a_manifest);
        let check_v1_a = inspect_package_in(&modules_dir, &store_path, &pkg_v1_a).unwrap();
        assert_eq!(check_v1_a.existing_manifest_sha256, None);
        install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v1_a,
            false,
            &expectation_for(&check_v1_a),
        )
        .unwrap();

        let pkg_v2 = root.join("v2.consilium-module.json");
        write_signed_package(
            &pkg_v2,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-target", "0.2.0"),
        );

        // 1. Inspect update over signed v0.1.0 (content A), then simulate another verified
        //    installer replacing the target with v0.1.0 (content B). The saved target digest must
        //    reject the stale update preview.
        let update_preview = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        assert_eq!(update_preview.install_action, "update");
        assert_eq!(
            update_preview.existing_manifest_sha256.as_deref(),
            Some(sha256_hex(v1_a_manifest.as_bytes()).as_str())
        );
        let expected_v1_a = expectation_for(&update_preview);

        let v1_b_manifest = v1_a_manifest.replace(
            "Review the attached release notes.",
            "Same version, different installed content.",
        );
        let pkg_v1_b = root.join("v1-b.consilium-module.json");
        write_signed_package(&pkg_v1_b, &pair_a, "pub-a", "k1", &v1_b_manifest);
        let check_v1_b = inspect_package_in(&modules_dir, &store_path, &pkg_v1_b).unwrap();
        assert_eq!(check_v1_b.install_action, "blocked");
        assert!(!check_v1_b.can_install);
        let target = modules_dir.join("mod-target");
        fs::write(target.join(MANIFEST), &v1_b_manifest).unwrap();
        let mut replaced_meta = read_installed_metadata(&target).unwrap().unwrap();
        replaced_meta.manifest_sha256 = sha256_hex(v1_b_manifest.as_bytes());
        fs::write(
            target.join(PACKAGE_META_FILE),
            serde_json::to_vec_pretty(&replaced_meta).unwrap(),
        )
        .unwrap();

        let same_ver_swap_err =
            install_package_in(&modules_dir, &store_path, &pkg_v2, true, &expected_v1_a)
                .unwrap_err();
        assert!(
            same_ver_swap_err.contains("target changed since inspection"),
            "{same_ver_swap_err}"
        );
        assert_eq!(
            fs::read_to_string(modules_dir.join("mod-target").join(MANIFEST)).unwrap(),
            v1_b_manifest
        );

        // 2. Inspect update over signed v0.1.0 (content B), then turn the target into a local folder
        //    by removing .package.json -> install_action changed from update to replace_local.
        let update_b_preview = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        let expected_v1_b = expectation_for(&update_b_preview);
        fs::remove_file(modules_dir.join("mod-target").join(PACKAGE_META_FILE)).unwrap();

        let local_swap_err =
            install_package_in(&modules_dir, &store_path, &pkg_v2, true, &expected_v1_b)
                .unwrap_err();
        assert!(
            local_swap_err.contains("target changed since inspection"),
            "{local_swap_err}"
        );
        assert_eq!(
            fs::read_to_string(modules_dir.join("mod-target").join(MANIFEST)).unwrap(),
            v1_b_manifest
        );

        // 3. Inspect replace_local, then mutate local module.json on disk -> existing_manifest_sha256 mismatch.
        let local_preview = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        assert_eq!(local_preview.install_action, "replace_local");
        let expected_local = expectation_for(&local_preview);
        let mutated_local = v1_b_manifest.replace("Same version", "Locally edited");
        fs::write(
            modules_dir.join("mod-target").join(MANIFEST),
            &mutated_local,
        )
        .unwrap();

        let local_edit_err =
            install_package_in(&modules_dir, &store_path, &pkg_v2, true, &expected_local)
                .unwrap_err();
        assert!(
            local_edit_err.contains("target changed since inspection"),
            "{local_edit_err}"
        );
        assert_eq!(
            fs::read_to_string(modules_dir.join("mod-target").join(MANIFEST)).unwrap(),
            mutated_local
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_target_change_while_installation_is_staged() {
        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        fs::create_dir_all(&modules_dir).unwrap();

        let (pair, public_key) = generate_keypair();
        add_publisher_in(&store_path, "pub-a", "k1", &public_key, "").unwrap();

        let package_v1 = root.join("v1.consilium-module.json");
        write_signed_package(
            &package_v1,
            &pair,
            "pub-a",
            "k1",
            &manifest_json("mod-race", "1.0.0"),
        );
        let v1 = inspect_package_in(&modules_dir, &store_path, &package_v1).unwrap();
        install_package_in(
            &modules_dir,
            &store_path,
            &package_v1,
            false,
            &expectation_for(&v1),
        )
        .unwrap();

        let package_v2 = root.join("v2.consilium-module.json");
        write_signed_package(
            &package_v2,
            &pair,
            "pub-a",
            "k1",
            &manifest_json("mod-race", "2.0.0"),
        );
        let update = inspect_package_in(&modules_dir, &store_path, &package_v2).unwrap();
        let expected = expectation_for(&update);
        let target_manifest = modules_dir.join("mod-race").join(MANIFEST);
        let changed_manifest = manifest_json("mod-race", "1.0.1");

        let error = install_package_in_with_hook(
            &modules_dir,
            &store_path,
            &package_v2,
            true,
            &expected,
            None,
            || fs::write(&target_manifest, &changed_manifest).unwrap(),
        )
        .unwrap_err();

        assert!(
            error.contains("while installation was being prepared"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(&target_manifest).unwrap(),
            changed_manifest
        );
        assert!(fs::read_dir(&modules_dir).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".staging-")));

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn enforces_strict_semver_for_signed_packages_and_downgrade_checks() {
        assert_eq!(compare_semver("0.2.0-2", "0.2.0-10"), Some(Ordering::Less));
        assert_eq!(
            compare_semver("0.2.0-10", "0.2.0-rc.1"),
            Some(Ordering::Less)
        );
        assert_eq!(compare_semver("0.2.0-rc.1", "0.2.0"), Some(Ordering::Less));
        assert_eq!(
            compare_semver("0.2.0+build.1", "0.2.0+build.2"),
            Some(Ordering::Equal)
        );

        for invalid in [
            "latest",
            "1.0",
            "v1.0.0",
            "01.0.0",
            "1.02.0",
            "1.0.00",
            "1.0.0-01",
            "1.0.0-",
            "1.0.0+",
            "1.0.0+a+b",
            "18446744073709551616.0.0",
            "1.0.0-18446744073709551616",
        ] {
            assert_eq!(parse_semver(invalid), None, "{invalid}");
        }

        let root = temp_dir();
        let modules_dir = root.join("modules");
        let store_path = modules_dir.join(TRUSTED_PUBLISHERS_FILE);
        fs::create_dir_all(&modules_dir).unwrap();

        let (pair_a, pub_a) = generate_keypair();
        add_publisher_in(&store_path, "pub-a", "k1", &pub_a, "").unwrap();

        let pkg_bad = root.join("bad-ver.consilium-module.json");
        for bad_version in [
            "latest",
            "01.2.3",
            "v0.2.0",
            "1.0.0-01",
            "18446744073709551616.0.0",
            "1.0.0-18446744073709551616",
        ] {
            write_signed_package(
                &pkg_bad,
                &pair_a,
                "pub-a",
                "k1",
                &manifest_json("mod-ver", bad_version),
            );
            let err = inspect_package_in(&modules_dir, &store_path, &pkg_bad).unwrap_err();
            assert!(err.contains("SemVer"), "{bad_version}: {err}");
        }

        let pkg_v2 = root.join("v2.consilium-module.json");
        let v2_manifest = manifest_json("mod-ver", "2.0.0");
        write_signed_package(&pkg_v2, &pair_a, "pub-a", "k1", &v2_manifest);
        let check_v2 = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v2,
            false,
            &expectation_for(&check_v2),
        )
        .unwrap();

        let exact_reinstall = inspect_package_in(&modules_dir, &store_path, &pkg_v2).unwrap();
        assert_eq!(exact_reinstall.install_action, "reinstall");
        assert!(exact_reinstall.can_install);

        let pkg_same_version = root.join("same-version-different-content.consilium-module.json");
        let same_version_manifest = v2_manifest.replace(
            "Review the attached release notes.",
            "Different content cannot replay the same version.",
        );
        write_signed_package(
            &pkg_same_version,
            &pair_a,
            "pub-a",
            "k1",
            &same_version_manifest,
        );
        let same_version =
            inspect_package_in(&modules_dir, &store_path, &pkg_same_version).unwrap();
        assert_eq!(same_version.install_action, "blocked");
        assert!(!same_version.can_install);
        assert!(same_version
            .block_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("different signed content")));

        let pkg_build_replay = root.join("build-metadata-replay.consilium-module.json");
        write_signed_package(
            &pkg_build_replay,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-ver", "2.0.0+replay"),
        );
        let build_replay =
            inspect_package_in(&modules_dir, &store_path, &pkg_build_replay).unwrap();
        assert_eq!(build_replay.install_action, "blocked");
        assert!(!build_replay.can_install);

        // Editing installed module.json from 2.0.0 down to 0.1.0 without matching .package.json
        // must block installing 1.0.0 rather than bypassing downgrade protection.
        let installed_manifest = modules_dir.join("mod-ver").join(MANIFEST);
        let tampered_downgrade_manifest = manifest_json("mod-ver", "0.1.0");
        fs::write(&installed_manifest, &tampered_downgrade_manifest).unwrap();
        let pkg_v1 = root.join("v1.consilium-module.json");
        write_signed_package(
            &pkg_v1,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-ver", "1.0.0"),
        );
        let tampered_check = inspect_package_in(&modules_dir, &store_path, &pkg_v1).unwrap();
        assert_eq!(tampered_check.install_action, "blocked");
        assert!(!tampered_check.can_install);
        assert!(tampered_check
            .block_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("does not match")));
        assert!(install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v1,
            true,
            &expectation_for(&tampered_check),
        )
        .is_err());
        assert_eq!(
            fs::read_to_string(&installed_manifest).unwrap(),
            tampered_downgrade_manifest
        );

        // Consistent pre-SemVer signed install (digest and installed_version both match disk) must
        // still block rather than silently bypassing downgrade protection.
        let legacy_manifest = manifest_json("mod-ver", "legacy-custom");
        fs::write(&installed_manifest, &legacy_manifest).unwrap();
        let legacy_meta = InstalledModulePackage {
            publisher_id: "pub-a".into(),
            key_id: "k1".into(),
            signature: None,
            algorithm: ALGORITHM.into(),
            manifest_sha256: sha256_hex(legacy_manifest.as_bytes()),
            installed_version: "legacy-custom".into(),
            installed_at_ms: 1,
        };
        fs::write(
            modules_dir.join("mod-ver").join(PACKAGE_META_FILE),
            serde_json::to_vec_pretty(&legacy_meta).unwrap(),
        )
        .unwrap();
        let pkg_v3 = root.join("v3.consilium-module.json");
        write_signed_package(
            &pkg_v3,
            &pair_a,
            "pub-a",
            "k1",
            &manifest_json("mod-ver", "3.0.0"),
        );
        let incomparable = inspect_package_in(&modules_dir, &store_path, &pkg_v3).unwrap();
        assert_eq!(incomparable.install_action, "blocked");
        assert!(!incomparable.can_install);
        assert!(incomparable
            .block_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("Cannot compare")));
        assert!(install_package_in(
            &modules_dir,
            &store_path,
            &pkg_v3,
            true,
            &expectation_for(&incomparable),
        )
        .is_err());
        assert_eq!(
            fs::read_to_string(&installed_manifest).unwrap(),
            legacy_manifest
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn replace_module_dir_handles_backup_install_and_rollback_errors() {
        let root = temp_dir();
        let staging = root.join(".staging-1");
        let target = root.join("demo");
        let backup = root.join(".backup-1");

        // Moving target to backup fails: staging is cleaned up and target stays untouched.
        let mut removed = Vec::new();
        let err = replace_module_dir_with(
            &staging,
            &target,
            &backup,
            || Ok(()),
            |from, _| {
                assert_eq!(from, target);
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "busy"))
            },
            |dir| {
                removed.push(dir.to_path_buf());
                Ok(())
            },
        )
        .unwrap_err();
        assert!(err.contains("move existing module aside"), "{err}");
        assert!(err.contains("busy"), "{err}");
        assert_eq!(removed, vec![staging.clone()]);

        // Staging rename fails, rollback succeeds: staging is removed and error notes restore.
        let mut removed = Vec::new();
        let mut calls = Vec::new();
        let err = replace_module_dir_with(
            &staging,
            &target,
            &backup,
            || Ok(()),
            |from, to| {
                calls.push((from.to_path_buf(), to.to_path_buf()));
                if from == staging && to == target {
                    Err(io::Error::other("swap failed"))
                } else {
                    Ok(())
                }
            },
            |dir| {
                removed.push(dir.to_path_buf());
                Ok(())
            },
        )
        .unwrap_err();
        assert!(err.contains("swap failed"), "{err}");
        assert!(err.contains("restored the previous module"), "{err}");
        assert_eq!(
            calls,
            vec![
                (target.clone(), backup.clone()),
                (staging.clone(), target.clone()),
                (backup.clone(), target.clone()),
            ]
        );
        assert_eq!(removed, vec![staging.clone()]);

        // Staging rename fails AND rollback fails: error surfaces both causes and backup path.
        let mut removed = Vec::new();
        let err = replace_module_dir_with(
            &staging,
            &target,
            &backup,
            || Ok(()),
            |from, to| {
                if from == staging && to == target {
                    Err(io::Error::other("swap failed"))
                } else if from == backup && to == target {
                    Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked"))
                } else {
                    Ok(())
                }
            },
            |dir| {
                removed.push(dir.to_path_buf());
                Ok(())
            },
        )
        .unwrap_err();
        assert!(err.contains("swap failed"), "{err}");
        assert!(err.contains("failed to restore"), "{err}");
        assert!(err.contains("locked"), "{err}");
        assert!(err.contains(&backup.display().to_string()), "{err}");
        assert_eq!(removed, vec![staging.clone()]);

        // Replacement succeeds, backup removal fails: succeeds with non-fatal warning.
        let warning = replace_module_dir_with(
            &staging,
            &target,
            &backup,
            || Ok(()),
            |_, _| Ok(()),
            |dir| {
                assert_eq!(dir, backup);
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "in use"))
            },
        )
        .unwrap()
        .expect("expected backup cleanup warning");
        assert!(
            warning.contains("could not remove backup folder"),
            "{warning}"
        );
        assert!(warning.contains(&backup.display().to_string()), "{warning}");
        assert!(warning.contains("in use"), "{warning}");
    }
}
