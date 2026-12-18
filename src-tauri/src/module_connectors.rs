//! Read-only status adapters for explicitly supported local applications.
//!
//! A module manifest may select one adapter by its fixed id, but it never supplies an executable,
//! arguments, or a process command. Controls remain normal module prompts, so the council's usual
//! permissions and approval gates still decide whether anything is run.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use sysinfo::System;

const ANGERONA: &str = "angerona";
#[cfg(target_os = "windows")]
const FIXED_ANGERONA_WINDOWS_SOURCE_ROOT: &str = r"D:\local-security-ai\AngeronaSuite";
pub(crate) const ANGERONA_MINI_SCANNER: &str = "angerona-mini-scanner";
const MINI_SCANNER_WINDOWS_ASSET: &str = "Angerona-Mini-Scanner-windows-x64.exe";
// Published by Ag3nt47/Angerona-Mini-Scanner in mini-scanner-v1.1.3 (GitHub asset 876055458).
const MINI_SCANNER_WINDOWS_VERSION: &str = "1.1.3";
const MINI_SCANNER_WINDOWS_BYTES: u64 = 47_387_012;
const MINI_SCANNER_WINDOWS_SHA256: [u8; 32] = [
    0x19, 0x67, 0xa9, 0x95, 0x6f, 0x83, 0x8b, 0x6b, 0x1a, 0x33, 0x4c, 0xeb, 0x9e, 0xdb, 0x68, 0xb8,
    0x0c, 0x60, 0x57, 0x82, 0x3d, 0xa4, 0xe7, 0xbc, 0xd1, 0x24, 0x3e, 0x6e, 0x56, 0x05, 0x89, 0x8c,
];
const JARVIS: &str = "jarvis";
const FIXED_JARVIS_WINDOWS_ENTRY: &str = r"D:\J.A.R.V.I.S\App\JARVIS.exe";
const OPTIMUS: &str = "optimus";
const MAX_LAUNCHER_BYTES: u64 = 8 * 1024;
const MAX_METADATA_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConnectorStatus {
    pub adapter: String,
    pub state: String,
    pub installed: bool,
    pub running: bool,
    pub version: Option<String>,
    pub executable: Option<String>,
    pub supported_controls: Vec<String>,
    pub supported_updates: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
struct ProcessObservation {
    name: String,
    executable: Option<PathBuf>,
    command: Vec<String>,
}

#[derive(Debug, Clone)]
struct AngeronaInstallation {
    entry: PathBuf,
    runtime: Option<PathBuf>,
    process_paths: Vec<PathBuf>,
    version: Option<String>,
    source: Option<AngeronaSourceCheckout>,
}

#[derive(Debug, Clone)]
struct AngeronaSourceCheckout {
    root: PathBuf,
    runtime_version: Option<String>,
}

impl ConnectorStatus {
    pub(crate) fn angerona_source_only(&self) -> bool {
        self.adapter == ANGERONA && self.installed && self.executable.is_none()
    }
}

#[derive(Debug, Clone)]
struct JarvisInstallation {
    entry: PathBuf,
    runtime: Option<PathBuf>,
    process_paths: Vec<PathBuf>,
    version: Option<String>,
}

pub fn known(adapter: &str) -> bool {
    matches!(adapter, ANGERONA | ANGERONA_MINI_SCANNER | JARVIS | OPTIMUS)
}

pub fn status(adapter: &str) -> Result<ConnectorStatus, String> {
    match adapter {
        ANGERONA => Ok(angerona_status()),
        ANGERONA_MINI_SCANNER => Ok(mini_scanner_status()),
        JARVIS => Ok(jarvis_status()),
        OPTIMUS => Ok(optimus_status()),
        _ => Err(format!("unsupported module connector adapter `{adapter}`")),
    }
}

fn mini_scanner_status() -> ConnectorStatus {
    let platform = std::env::consts::OS;
    let staged = if platform == "windows" {
        std::env::var_os("LOCALAPPDATA").map(|base| {
            PathBuf::from(base)
                .join("Consilium")
                .join("tools")
                .join(ANGERONA_MINI_SCANNER)
                .join(MINI_SCANNER_WINDOWS_ASSET)
        })
    } else {
        None
    };
    let verified = staged.as_ref().filter(|path| {
        verified_portable_file(path, MINI_SCANNER_WINDOWS_BYTES, &MINI_SCANNER_WINDOWS_SHA256)
    });
    let running = verified.is_some_and(|entry| {
        process_inventory(None).iter().any(|process| {
            process.executable.as_ref().is_some_and(|path| same_path(path, entry))
        })
    });
    let (state, note) = if verified.is_some() {
        (
            if running { "running" } else { "portable_ready" },
            "The staged Windows portable release matches the GitHub asset checksum.",
        )
    } else if staged.as_ref().is_some_and(|path| path.exists()) {
        ("not_installed", "The staged Windows file does not match the v1.1.3 GitHub release.")
    } else if platform == "windows" {
        (
            "not_installed",
            r"To detect it, save the v1.1.3 Windows x64 EXE in %LOCALAPPDATA%\Consilium\tools\angerona-mini-scanner.",
        )
    } else {
        ("not_installed", "Open GitHub releases for this platform. Local detection is available on Windows.")
    };
    ConnectorStatus {
        adapter: ANGERONA_MINI_SCANNER.into(),
        state: state.into(),
        installed: verified.is_some(),
        running,
        version: verified.map(|_| MINI_SCANNER_WINDOWS_VERSION.into()),
        executable: verified.map(|entry| entry.display().to_string()),
        supported_controls: vec!["inspect-status".into()],
        supported_updates: vec!["Official Angerona Mini Scanner GitHub releases".into()],
        note: note.into(),
    }
}

fn verified_portable_file(path: &Path, expected_size: u64, expected_digest: &[u8]) -> bool {
    if !ordinary_file(path)
        || !std::fs::metadata(path).is_ok_and(|metadata| metadata.len() == expected_size)
    {
        return false;
    }
    let Ok(file) = File::open(path) else { return false };
    let mut bytes = file.take(expected_size + 1);
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut length = 0;
    loop {
        match bytes.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                digest.update(&buffer[..count]);
                length += count as u64;
            }
            Err(_) => return false,
        }
    }
    length == expected_size && &digest.finalize()[..] == expected_digest
}

fn angerona_status() -> ConnectorStatus {
    let installation = detect_angerona(angerona_candidates(), std::env::consts::OS);
    let processes = process_inventory(installation.as_ref().and_then(|installed| installed.runtime.as_deref()));
    angerona_status_for(installation, &processes, std::env::consts::OS)
}

#[cfg(test)]
fn angerona_status_with(
    candidates: Vec<PathBuf>,
    processes: &[ProcessObservation],
    platform: &str,
) -> ConnectorStatus {
    angerona_status_for(detect_angerona(candidates, platform), processes, platform)
}

fn detect_angerona(mut candidates: Vec<PathBuf>, platform: &str) -> Option<AngeronaInstallation> {
    deduplicate_paths(&mut candidates);
    // Candidate roots are fixed in this adapter. The manifest cannot add a launcher, package root,
    // update endpoint, or process name. Protected Windows entries always come before source evidence.
    candidates.into_iter().find_map(|entry| angerona_installation(entry, platform))
}

fn angerona_status_for(
    installation: Option<AngeronaInstallation>,
    processes: &[ProcessObservation],
    platform: &str,
) -> ConnectorStatus {
    let running = installation
        .as_ref()
        .is_some_and(|installed| angerona_running(installed, processes, platform));
    let installed = installation.is_some();
    let state = if running {
        "running"
    } else if installed {
        "installed"
    } else {
        "not_installed"
    };
    let source = installation.as_ref().and_then(|installed| installed.source.as_ref());
    let supported_updates = if platform == "windows" && source.is_none() {
        vec![
            "Signed Angerona releases through the protected installed updater".into(),
            "Curated defensive tools through Angerona's governed updater".into(),
        ]
    } else {
        vec![
            "Reviewed Angerona source updates through staged in-app activation".into(),
            "Curated defensive tools through Angerona's governed updater".into(),
        ]
    };
    ConnectorStatus {
        adapter: ANGERONA.into(),
        state: state.into(),
        installed,
        running,
        version: installation
            .as_ref()
            .and_then(|installed| installed.version.clone()),
        executable: installation.as_ref().filter(|installed| installed.source.is_none())
            .map(|installed| installed.entry.display().to_string()),
        supported_controls: if source.is_some() {
            vec!["inspect-status".into()]
        } else {
            vec!["inspect-status".into(), "open".into(), "safe-stop".into(), "review-updates".into()]
        },
        supported_updates,
        note: if let Some(source) = source {
            let source_version = installation.as_ref().and_then(|installed| installed.version.as_deref());
            let runtime_evidence = match (source.runtime_version.as_deref(), source_version) {
                (Some(runtime), Some(source)) if runtime != source => format!("Runtime distribution metadata reports v{runtime}, which differs from source v{source}."),
                (Some(runtime), _) => format!("Runtime distribution metadata reports v{runtime}."),
                (None, _) => "Runtime distribution version could not be established.".into(),
            };
            format!("Detected the supported source checkout at {}. The displayed version is source metadata. {runtime_evidence} This is read-only discovery; opening, stopping and update workflows remain held. Running is reported only for the observed source Python interpreter invoking Angerona.", source.root.display())
        } else if installed {
            "Controls are council workflows. Angerona retains its own STOP, update review, package custody, and activation safeguards.".into()
        } else {
            "No supported Angerona installation entry was detected. Controls must not install Angerona or guess a launcher.".into()
        },
    }
}

fn angerona_installation(entry: PathBuf, platform: &str) -> Option<AngeronaInstallation> {
    if platform == "windows" {
        if entry.file_name().is_some_and(|name| name.eq_ignore_ascii_case(OsStr::new("start-angerona.bat"))) {
            return angerona_windows_source_installation(entry);
        }
        if !ordinary_angerona_windows_file(&entry)
            || !entry
                .parent()?
                .file_name()?
                .eq_ignore_ascii_case(OsStr::new("Angerona"))
        {
            return None;
        }
        let root = entry.parent()?;
        let process_paths = [
            "Angerona.exe",
            "AngeronaSafeStart.exe",
            "AngeronaStartup.exe",
            "AngeronaBlackBox.exe",
            "AngeronaReleaseVerifier.exe",
            "frz_watchdog_v2.exe",
        ]
        .into_iter()
        .map(|name| root.join(name))
        .collect();
        return Some(AngeronaInstallation {
            version: angerona_release_version(&root.join("release-authorization.json")),
            entry,
            runtime: None,
            process_paths,
            source: None,
        });
    }

    if !ordinary_file(&entry)
        || entry
            .file_name()
            .is_none_or(|name| name != OsStr::new("angerona"))
    {
        return None;
    }
    let runtime = angerona_posix_runtime(&entry)?;
    let version = angerona_posix_version(&runtime);
    Some(AngeronaInstallation {
        entry,
        runtime: Some(runtime),
        process_paths: Vec::new(),
        version,
        source: None,
    })
}

/// The source checkout is discovery evidence only. Its mutable batch and interpreter are never
/// returned as executable authority, and all inputs are fixed descendants of the adapter root.
fn angerona_windows_source_installation(entry: PathBuf) -> Option<AngeronaInstallation> {
    let root = entry.parent()?.to_path_buf();
    if !root.file_name()?.eq_ignore_ascii_case(OsStr::new("AngeronaSuite"))
        || !ordinary_source_path(&root, &entry, true)
    {
        return None;
    }
    let project = root.join("pyproject.toml");
    let package = root.join("src/angerona/__init__.py");
    let module = root.join("src/angerona/__main__.py");
    let runtime = root.join("venv").join("Scripts").join("pythonw.exe");
    if [&project, &package, &module, &runtime].into_iter().any(|path| !ordinary_source_path(&root, path, true)) {
        return None;
    }
    let version = angerona_source_version(&project)?;
    let runtime_version = angerona_windows_source_runtime_version(&root);
    Some(AngeronaInstallation {
        entry,
        runtime: Some(runtime),
        process_paths: Vec::new(),
        version: Some(version),
        source: Some(AngeronaSourceCheckout { root, runtime_version }),
    })
}

/// Refuse symlinks and reparse points throughout the source path, including its parents.
fn ordinary_source_path(root: &Path, path: &Path, file: bool) -> bool {
    if !root.is_absolute() || !path.starts_with(root) { return false; }
    let Ok(canonical_root) = std::fs::canonicalize(root) else { return false };
    let Ok(canonical_path) = std::fs::canonicalize(path) else { return false };
    if !canonical_path.starts_with(&canonical_root) { return false; }
    path.ancestors().enumerate().all(|(index, component)| {
        std::fs::symlink_metadata(component).is_ok_and(|metadata| {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                // FILE_ATTRIBUTE_REPARSE_POINT includes junctions and other redirects.
                if metadata.file_attributes() & 0x400 != 0 { return false; }
            }
            !metadata.file_type().is_symlink() && if index == 0 && file {
                metadata.is_file()
            } else {
                metadata.is_dir()
            }
        })
    })
}

/// The supported checkout has a static [project] name and version. Do not interpret TOML values
/// as code or accept version evidence from any other table or package.
fn angerona_source_version(project: &Path) -> Option<String> {
    let text = String::from_utf8(bounded_regular_file(project, MAX_METADATA_BYTES)?).ok()?;
    let mut in_project = false;
    let mut name = None;
    let mut version = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_project = line == "[project]";
        } else if in_project {
            let Some((key, value)) = line.split_once('=') else { continue };
            let slot = match key.trim() {
                "name" => &mut name,
                "version" => &mut version,
                _ => continue,
            };
            if slot.is_some() { return None; }
            *slot = Some(value.trim().strip_prefix('"')?.strip_suffix('"')?);
        }
    }
    if name != Some("angerona") { return None; }
    stable_version(version?)
}

fn angerona_windows_source_runtime_version(root: &Path) -> Option<String> {
    let packages = root.join("venv/Lib/site-packages");
    if !ordinary_source_path(root, &packages, false) { return None; }
    let entries = std::fs::read_dir(packages).ok()?.take(4097).collect::<Result<Vec<_>, _>>().ok()?;
    if entries.len() > 4096 { return None; }
    let mut versions = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("angerona-") || !name.ends_with(".dist-info") { continue; }
        let metadata = entry.path().join("METADATA");
        if !ordinary_source_path(root, &metadata, true) { continue; }
        if let Some(version) = dist_metadata_version(&metadata, "angerona") {
            versions.push(version);
        }
    }
    versions.sort();
    versions.dedup();
    (versions.len() == 1).then(|| versions.remove(0))
}

fn angerona_running(
    installed: &AngeronaInstallation,
    processes: &[ProcessObservation],
    platform: &str,
) -> bool {
    if platform == "windows" && installed.source.is_none() {
        return processes.iter().any(|process| {
            angerona_windows_process_name(&process.name)
                && process.executable.as_ref().is_some_and(|executable| {
                    installed
                        .process_paths
                        .iter()
                        .any(|path| same_path(path, executable))
                })
        });
    }
    let Some(runtime) = installed.runtime.as_ref() else {
        return false;
    };
    processes.iter().any(|process| {
        process
            .executable
            .as_ref()
            .is_some_and(|executable| same_path(executable, runtime))
            && process.command.first().is_some_and(|argument| {
                lexical_path_eq(Path::new(argument), runtime, platform == "windows")
            })
            && process
                .command
                .windows(2)
                .any(|arguments| arguments == ["-m", "angerona"])
    })
}

fn angerona_windows_process_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "angerona.exe"
            | "angeronasafestart.exe"
            | "angeronastartup.exe"
            | "angeronablackbox.exe"
            | "angeronareleaseverifier.exe"
            | "frz_watchdog_v2.exe"
    )
}

fn ordinary_angerona_windows_file(path: &Path) -> bool {
    ordinary_file(path)
        && path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case(OsStr::new("AngeronaSafeStart.exe"))
                || name.eq_ignore_ascii_case(OsStr::new("Angerona.exe"))
        })
}

fn bounded_regular_file(path: &Path, maximum: u64) -> Option<Vec<u8>> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.file_type().is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() > maximum
    {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(maximum + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= maximum).then_some(bytes)
}

fn angerona_posix_runtime(launcher: &Path) -> Option<PathBuf> {
    let text = String::from_utf8(bounded_regular_file(launcher, MAX_LAUNCHER_BYTES)?).ok()?;
    let prefix = "exec ";
    let suffix = " -m angerona \"$@\"";
    let command = text
        .lines()
        .find_map(|line| line.strip_prefix(prefix)?.strip_suffix(suffix))?;
    let runtime = PathBuf::from(parse_shell_path_token(command)?);
    if !runtime.is_absolute()
        || !ordinary_file_target(&runtime)
        || runtime.file_name()? != OsStr::new("python")
        || runtime.parent()?.file_name()? != OsStr::new("bin")
        || runtime.parent()?.parent()?.file_name()? != OsStr::new("venv")
    {
        return None;
    }
    Some(runtime)
}

fn parse_shell_path_token(token: &str) -> Option<&str> {
    if token.starts_with('\'') && token.ends_with('\'') && token.len() >= 2 {
        let value = &token[1..token.len() - 1];
        (!value.contains('\'')).then_some(value)
    } else {
        token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'))
            .then_some(token)
    }
}

fn angerona_posix_version(runtime: &Path) -> Option<String> {
    let env_root = runtime.parent()?.parent()?;
    posix_env_dist_info_version(env_root, &["angerona-"], "angerona")
}

fn posix_env_dist_info_version(
    env_root: &Path,
    package_prefixes: &[&str],
    package_name: &str,
) -> Option<String> {
    let library = env_root.join("lib");
    let python_directories = std::fs::read_dir(library)
        .ok()?
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if python_directories.len() > 16 {
        return None;
    }
    let mut versions = Vec::new();
    for python in python_directories {
        let name = python.file_name();
        if !name.to_string_lossy().starts_with("python") || !python.file_type().ok()?.is_dir() {
            continue;
        }
        let packages = python.path().join("site-packages");
        if let Some(version) = dist_info_version(&packages, package_prefixes, package_name) {
            versions.push(version);
        }
    }
    versions.sort();
    versions.dedup();
    (versions.len() == 1).then(|| versions.remove(0))
}

fn dist_info_version(
    site_packages: &Path,
    package_prefixes: &[&str],
    package_name: &str,
) -> Option<String> {
    let entries = std::fs::read_dir(site_packages)
        .ok()?
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if entries.len() > 4096 {
        return None;
    }
    let mut versions = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !package_prefixes
            .iter()
            .any(|prefix| name.starts_with(prefix))
            || !name.ends_with(".dist-info")
            || !entry.file_type().ok()?.is_dir()
        {
            continue;
        }
        if let Some(version) = dist_metadata_version(&entry.path().join("METADATA"), package_name) {
            versions.push(version);
        }
    }
    versions.sort();
    versions.dedup();
    (versions.len() == 1).then(|| versions.remove(0))
}

fn dist_metadata_version(path: &Path, expected_name: &str) -> Option<String> {
    let text = String::from_utf8(bounded_regular_file(path, MAX_METADATA_BYTES)?).ok()?;
    let mut name = None;
    let mut version = None;
    for line in text.lines().take_while(|line| !line.is_empty()) {
        if let Some(value) = line.strip_prefix("Name: ") {
            name = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("Version: ") {
            version = stable_version(value);
        }
    }
    (name?.eq_ignore_ascii_case(expected_name)).then_some(version?)
}

fn angerona_release_version(path: &Path) -> Option<String> {
    let document: serde_json::Value =
        serde_json::from_slice(&bounded_regular_file(path, MAX_METADATA_BYTES)?).ok()?;
    let statement = document.get("statement")?.as_object()?;
    if statement.get("schema")?.as_str()? != "angerona.release-authorization/v2"
        || statement.get("product")?.as_str()? != "Angerona"
    {
        return None;
    }
    stable_version(statement.get("version")?.as_str()?)
}

fn stable_version(value: &str) -> Option<String> {
    let value = value.trim().strip_prefix('v').unwrap_or(value.trim());
    let components = value.split('.').collect::<Vec<_>>();
    ((3..=4).contains(&components.len())
        && value.len() <= 32
        && components
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())))
    .then(|| value.to_owned())
}

fn jarvis_status() -> ConnectorStatus {
    let mut candidates = jarvis_candidates();
    deduplicate_paths(&mut candidates);
    let runtime = candidates
        .iter()
        .find_map(|entry| jarvis_installation(entry.clone(), std::env::consts::OS))
        .and_then(|installed| installed.runtime);
    let processes = process_inventory(runtime.as_deref());
    jarvis_status_with(candidates, &processes, std::env::consts::OS)
}

fn jarvis_status_with(
    mut candidates: Vec<PathBuf>,
    processes: &[ProcessObservation],
    platform: &str,
) -> ConnectorStatus {
    deduplicate_paths(&mut candidates);
    // Candidate roots are fixed in this adapter. The manifest cannot add a launcher, package root,
    // update endpoint, or process name.
    let installation = candidates
        .into_iter()
        .find_map(|entry| jarvis_installation(entry, platform));
    let running = installation
        .as_ref()
        .is_some_and(|installed| jarvis_running(installed, processes, platform));
    let installed = installation.is_some();
    let state = if running {
        "running"
    } else if installed {
        "installed"
    } else {
        "not_installed"
    };
    let supported_updates = if platform == "windows" {
        vec![
            "Packaged JARVIS Desktop builds via scripts/build_desktop.ps1 and scripts/install_desktop.ps1".into(),
            "Reviewed JARVIS Local source and dependency updates".into(),
        ]
    } else {
        vec![
            "Reviewed JARVIS Local source and dependency updates".into(),
            "Desktop bundle rebuilds when packaged locally".into(),
        ]
    };
    ConnectorStatus {
        adapter: JARVIS.into(),
        state: state.into(),
        installed,
        running,
        version: installation
            .as_ref()
            .and_then(|installed| installed.version.clone()),
        executable: installation
            .as_ref()
            .map(|installed| installed.entry.display().to_string()),
        supported_controls: vec![
            "inspect-status".into(),
            "open".into(),
            "safe-stop".into(),
            "review-updates".into(),
        ],
        supported_updates,
        note: if installed {
            "Controls are council workflows. JARVIS retains its own local-only binding, action approval queue, and shutdown cleanup."
        } else {
            "No supported JARVIS installation entry was detected. Controls must not install JARVIS or guess a launcher."
        }
        .into(),
    }
}

fn jarvis_installation(entry: PathBuf, platform: &str) -> Option<JarvisInstallation> {
    if !ordinary_file(&entry) {
        return None;
    }
    if platform == "windows" {
        let name = entry.file_name()?;
        let scripts = entry.parent()?;
        if (name.eq_ignore_ascii_case(OsStr::new("jarvis-desktop.exe"))
            || name.eq_ignore_ascii_case(OsStr::new("jarvis.exe")))
            && scripts
                .file_name()?
                .eq_ignore_ascii_case(OsStr::new("Scripts"))
        {
            let venv = scripts.parent()?;
            let version = dist_info_version(
                &venv.join("Lib/site-packages"),
                &["jarvis_local-", "jarvis-local-"],
                "jarvis-local",
            )?;
            let python = scripts.join("python.exe");
            let runtime = ordinary_file_target(&python).then_some(python);
            return Some(JarvisInstallation {
                process_paths: vec![entry.clone()],
                entry,
                runtime,
                version: Some(version),
            });
        }
        if ordinary_jarvis_windows_file(&entry) {
            let version = dist_info_version(
                &entry.parent()?.join("_internal"),
                &["jarvis_local-", "jarvis-local-"],
                "jarvis-local",
            );
            // Existing installs at the product's fixed legacy path predate bundled Python
            // metadata. Keep that one exact location detectable, but never extend the exception
            // to shortcut, environment-derived, or arbitrary same-name executables.
            if version.is_none() && !fixed_jarvis_windows_entry(&entry) {
                return None;
            }
            return Some(JarvisInstallation {
                process_paths: vec![entry.clone()],
                entry,
                runtime: None,
                version,
            });
        }
        return None;
    }

    if platform == "macos"
        && entry.file_name() == Some(OsStr::new("JARVIS"))
        && entry.parent().and_then(Path::file_name) == Some(OsStr::new("MacOS"))
        && entry
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            == Some(OsStr::new("Contents"))
    {
        let contents = entry.parent()?.parent()?;
        let version = dist_info_version(
            &contents.join("Resources"),
            &["jarvis_local-", "jarvis-local-"],
            "jarvis-local",
        )
        .or_else(|| {
            dist_info_version(
                &contents.join("Frameworks"),
                &["jarvis_local-", "jarvis-local-"],
                "jarvis-local",
            )
        });
        return Some(JarvisInstallation {
            process_paths: vec![entry.clone()],
            entry,
            runtime: None,
            version,
        });
    }

    let name = entry.file_name()?;
    if name != OsStr::new("jarvis-desktop") && name != OsStr::new("jarvis") {
        return None;
    }
    let runtime = jarvis_posix_runtime(&entry)?;
    let env_root = runtime.parent()?.parent()?;
    let version = posix_env_dist_info_version(
        env_root,
        &["jarvis_local-", "jarvis-local-"],
        "jarvis-local",
    )?;
    Some(JarvisInstallation {
        process_paths: vec![entry.clone()],
        entry,
        runtime: Some(runtime),
        version: Some(version),
    })
}

fn jarvis_posix_runtime(launcher: &Path) -> Option<PathBuf> {
    let text = String::from_utf8(bounded_regular_file(launcher, MAX_LAUNCHER_BYTES)?).ok()?;
    let token = text
        .lines()
        .find_map(|line| {
            let line = line.trim();
            line.strip_prefix("exec ")
                .and_then(|rest| {
                    rest.strip_suffix(" -m jarvis \"$@\"")
                        .or_else(|| rest.strip_suffix(" -m jarvis.desktop \"$@\""))
                })
                .and_then(parse_shell_path_token)
        })
        .or_else(|| {
            let first = text.lines().next()?.trim();
            let shebang = first.strip_prefix("#!")?.trim();
            let has_jarvis_entry = text.contains("from jarvis.cli import main")
                || text.contains("from jarvis.desktop import main");
            has_jarvis_entry.then_some(shebang)
        })?;
    let runtime = PathBuf::from(token);
    let file_name = runtime.file_name()?.to_str()?;
    if !runtime.is_absolute()
        || !ordinary_file_target(&runtime)
        || !file_name.starts_with("python")
        || runtime.parent()?.file_name()? != OsStr::new("bin")
    {
        return None;
    }
    Some(runtime)
}

fn jarvis_running(
    installed: &JarvisInstallation,
    processes: &[ProcessObservation],
    platform: &str,
) -> bool {
    if platform == "windows" {
        return processes.iter().any(|process| {
            let matches_exe = jarvis_windows_process_name(&process.name)
                && process.executable.as_ref().is_some_and(|executable| {
                    installed
                        .process_paths
                        .iter()
                        .any(|path| same_path(path, executable))
                });
            let matches_runtime =
                installed.runtime.as_ref().is_some_and(|runtime| {
                    process
                        .executable
                        .as_ref()
                        .is_some_and(|executable| same_path(executable, runtime))
                        && (process.command.windows(2).any(|args| {
                            args == ["-m", "jarvis"] || args == ["-m", "jarvis.desktop"]
                        }) || process.command.get(1).is_some_and(|arg| {
                            lexical_path_eq(Path::new(arg), &installed.entry, true)
                        }))
                });
            matches_exe || matches_runtime
        });
    }
    let Some(runtime) = installed.runtime.as_ref() else {
        return processes.iter().any(|process| {
            process
                .executable
                .as_ref()
                .is_some_and(|executable| same_path(executable, &installed.entry))
        });
    };
    processes.iter().any(|process| {
        process
            .executable
            .as_ref()
            .is_some_and(|executable| same_path(executable, runtime))
            && process
                .command
                .first()
                .is_some_and(|argument| lexical_path_eq(Path::new(argument), runtime, false))
            && (process
                .command
                .windows(2)
                .any(|args| args == ["-m", "jarvis"] || args == ["-m", "jarvis.desktop"])
                || process
                    .command
                    .get(1)
                    .is_some_and(|arg| lexical_path_eq(Path::new(arg), &installed.entry, false)))
    })
}

fn jarvis_windows_process_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "jarvis.exe" | "jarvis-desktop.exe"
    )
}

fn ordinary_jarvis_windows_file(path: &Path) -> bool {
    ordinary_file(path)
        && path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(OsStr::new("JARVIS.exe")))
}

fn fixed_jarvis_windows_entry(path: &Path) -> bool {
    path.as_os_str().to_str().is_some_and(|value| {
        value
            .replace('/', "\\")
            .eq_ignore_ascii_case(FIXED_JARVIS_WINDOWS_ENTRY)
    })
}

fn optimus_status() -> ConnectorStatus {
    let processes = process_inventory(None);
    optimus_status_with(optimus_candidates(), &processes, std::env::consts::OS)
}

fn optimus_status_with(
    mut candidates: Vec<PathBuf>,
    processes: &[ProcessObservation],
    platform: &str,
) -> ConnectorStatus {
    deduplicate_paths(&mut candidates);
    // Prefer a known launcher location. A running process supplies a fallback only when no known
    // installation is present, so a similarly named process cannot replace a valid installation.
    let executable = candidates
        .into_iter()
        .find(|path| ordinary_optimus_file(path))
        .or_else(|| {
            processes.iter().find_map(|process| {
                (optimus_process_name(&process.name))
                    .then_some(process.executable.as_ref())
                    .flatten()
                    .filter(|path| {
                        ordinary_optimus_file(path) && managed_release_version(path).is_some()
                    })
                    .cloned()
            })
        });
    let running = executable.as_ref().is_some_and(|installed| {
        processes.iter().any(|process| {
            optimus_process_name(&process.name)
                && process
                    .executable
                    .as_ref()
                    .is_none_or(|path| same_path(path, installed))
        })
    });
    let installed = executable.is_some();
    let state = if running {
        "running"
    } else if installed {
        "installed"
    } else {
        "not_installed"
    };
    let mut supported_updates = vec!["Saved-approved application updates".to_string()];
    if platform == "windows" {
        supported_updates.push("Saved-approved Windows driver updates".to_string());
    }
    ConnectorStatus {
        adapter: OPTIMUS.into(),
        state: state.into(),
        installed,
        running,
        version: executable.as_deref().and_then(managed_release_version),
        executable: executable.map(|path| path.display().to_string()),
        supported_controls: vec![
            "inspect-status".into(),
            "open".into(),
            "safe-stop".into(),
            "run-approved-updates".into(),
        ],
        supported_updates,
        note: if installed {
            "Controls are council workflows. Optimus revalidates its saved scope and native safety barriers before applying updates."
        } else {
            "No supported Optimus executable was detected. Controls must not install or guess an executable."
        }
        .into(),
    }
}

fn process_inventory(command_executable: Option<&Path>) -> Vec<ProcessObservation> {
    let Ok(system) = System::new_all() else {
        return Vec::new();
    };
    system
        .processes()
        .values()
        .map(|process| {
            let executable = process.exe().map(Path::to_path_buf);
            let command = if command_executable.is_some_and(|expected| {
                executable
                    .as_ref()
                    .is_some_and(|observed| same_path(expected, observed))
            }) {
                process
                    .cmd()
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned())
                    .collect()
            } else {
                Vec::new()
            };
            ProcessObservation {
                name: process.name().to_string_lossy().into_owned(),
                executable,
                command,
            }
        })
        .collect()
}

fn optimus_process_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "optimus" | "optimus.exe"
    )
}

fn ordinary_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.file_type().is_file() && !metadata.file_type().is_symlink())
}

fn ordinary_file_target(path: &Path) -> bool {
    std::fs::canonicalize(path)
        .ok()
        .is_some_and(|target| ordinary_file(&target))
}

fn ordinary_optimus_file(path: &Path) -> bool {
    ordinary_file(path)
        && path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case(OsStr::new("Optimus"))
                || name.eq_ignore_ascii_case(OsStr::new("Optimus.exe"))
        })
}

fn same_path(first: &Path, second: &Path) -> bool {
    let normalize = |path: &Path| {
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .trim_end_matches(['/', '\\'])
            .to_string()
    };
    let (first, second) = (normalize(first), normalize(second));
    if cfg!(windows) {
        first.eq_ignore_ascii_case(&second)
    } else {
        first == second
    }
}

fn lexical_path_eq(first: &Path, second: &Path, case_insensitive: bool) -> bool {
    let normalize = |path: &Path| {
        path.to_string_lossy()
            .trim_end_matches(['/', '\\'])
            .to_string()
    };
    let (first, second) = (normalize(first), normalize(second));
    if case_insensitive {
        first.eq_ignore_ascii_case(&second)
    } else {
        first == second
    }
}

fn managed_release_version(executable: &Path) -> Option<String> {
    let release = executable.parent()?;
    if !release
        .parent()?
        .file_name()?
        .eq_ignore_ascii_case(OsStr::new("Releases"))
    {
        return None;
    }
    let version = release.file_name()?.to_str()?;
    ((1..=32).contains(&version.len())
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')))
    .then(|| version.to_string())
}

fn deduplicate_paths(paths: &mut Vec<PathBuf>) {
    let mut seen = HashSet::new();
    paths.retain(|path| {
        let mut value = path.to_string_lossy().trim().to_string();
        if cfg!(windows) {
            value.make_ascii_lowercase();
        }
        !value.is_empty() && seen.insert(value)
    });
}

fn optimus_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for variable in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
                let root = PathBuf::from(root);
                candidates.push(root.join("Programs/Optimus/Optimus.exe"));
                candidates.push(root.join("Optimus/Optimus.exe"));
            }
        }
        candidates.extend(
            windows_shortcut_targets("Optimus.lnk")
                .into_iter()
                .filter(|path| managed_release_version(path).is_some()),
        );
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/Optimus.app/Contents/MacOS/Optimus",
        ));
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            let home = PathBuf::from(home);
            candidates.push(home.join("Applications/Optimus.app/Contents/MacOS/Optimus"));
            candidates.push(home.join(".local/bin/optimus"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        candidates.extend([
            PathBuf::from("/usr/bin/optimus"),
            PathBuf::from("/usr/local/bin/optimus"),
        ]);
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            candidates.push(PathBuf::from(home).join(".local/bin/optimus"));
        }
    }
    candidates
}

fn angerona_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for variable in ["ProgramFiles", "ProgramW6432"] {
            if let Some(root) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
                let root = PathBuf::from(root).join("Angerona");
                candidates.push(root.join("AngeronaSafeStart.exe"));
                candidates.push(root.join("Angerona.exe"));
            }
        }
        candidates.push(PathBuf::from(FIXED_ANGERONA_WINDOWS_SOURCE_ROOT).join("start-angerona.bat"));
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            candidates.push(PathBuf::from(home).join(".local/bin/angerona"));
        }
    }
    candidates
}

fn jarvis_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(target_os = "windows")]
    {
        candidates.push(PathBuf::from(r"D:\J.A.R.V.I.S\App\JARVIS.exe"));
        for variable in [
            "LOCALAPPDATA",
            "ProgramFiles",
            "ProgramW6432",
            "ProgramFiles(x86)",
        ] {
            if let Some(root) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
                let root = PathBuf::from(root);
                candidates.push(root.join("Programs/JARVIS/JARVIS.exe"));
                candidates.push(root.join("JARVIS/JARVIS.exe"));
            }
        }
        candidates.extend(
            windows_shortcut_targets("JARVIS.lnk")
                .into_iter()
                .filter(|path| ordinary_jarvis_windows_file(path)),
        );
        candidates.push(PathBuf::from(
            r"D:\J.A.R.V.I.S\Source\.venv\Scripts\jarvis-desktop.exe",
        ));
        candidates.push(PathBuf::from(
            r"D:\J.A.R.V.I.S\Source\.venv\Scripts\jarvis.exe",
        ));
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/JARVIS.app/Contents/MacOS/JARVIS",
        ));
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            let home = PathBuf::from(home);
            candidates.push(home.join("Applications/JARVIS.app/Contents/MacOS/JARVIS"));
            candidates.push(home.join(".local/bin/jarvis-desktop"));
            candidates.push(home.join(".local/bin/jarvis"));
            candidates.push(home.join("Projects/JARVIS-Local/.venv/bin/jarvis-desktop"));
            candidates.push(home.join("Projects/JARVIS-Local/.venv/bin/jarvis"));
        }
        candidates.push(PathBuf::from("/usr/local/bin/jarvis-desktop"));
        candidates.push(PathBuf::from("/usr/local/bin/jarvis"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            let home = PathBuf::from(home);
            candidates.push(home.join(".local/bin/jarvis-desktop"));
            candidates.push(home.join(".local/bin/jarvis"));
            candidates.push(home.join("Projects/JARVIS-Local/.venv/bin/jarvis-desktop"));
            candidates.push(home.join("Projects/JARVIS-Local/.venv/bin/jarvis"));
        }
        candidates.extend([
            PathBuf::from("/usr/local/bin/jarvis-desktop"),
            PathBuf::from("/usr/local/bin/jarvis"),
            PathBuf::from("/usr/bin/jarvis-desktop"),
            PathBuf::from("/usr/bin/jarvis"),
        ]);
    }
    candidates
}

#[cfg(target_os = "windows")]
fn windows_shortcut_targets(shortcut_name: &str) -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;
    // Fixed read-only discovery: manifests cannot edit this script, its roots, or its arguments.
    let script = match shortcut_name {
        "Optimus.lnk" => {
            r#"$roots=@([Environment]::GetFolderPath('DesktopDirectory'),[Environment]::GetFolderPath('Programs'));$w=New-Object -ComObject WScript.Shell;foreach($r in $roots){if(!$r){continue};$p=Join-Path $r 'Optimus.lnk';if(Test-Path -LiteralPath $p -PathType Leaf){$s=$w.CreateShortcut($p);if($s.TargetPath){[Console]::Out.WriteLine($s.TargetPath)}}}"#
        }
        "JARVIS.lnk" => {
            r#"$roots=@([Environment]::GetFolderPath('DesktopDirectory'),[Environment]::GetFolderPath('Programs'));$w=New-Object -ComObject WScript.Shell;foreach($r in $roots){if(!$r){continue};$p=Join-Path $r 'JARVIS.lnk';if(Test-Path -LiteralPath $p -PathType Leaf){$s=$w.CreateShortcut($p);if($s.TargetPath){[Console]::Out.WriteLine($s.TargetPath)}}}"#
        }
        _ => return Vec::new(),
    };
    let child = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Vec::new();
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    if !status.is_some_and(|status| status.success()) {
        return Vec::new();
    }
    let mut stdout = Vec::new();
    if child
        .stdout
        .take()
        .is_none_or(|stream| stream.take(4097).read_to_end(&mut stdout).is_err())
        || stdout.len() > 4096
    {
        return Vec::new();
    }
    String::from_utf8_lossy(&stdout)
        .lines()
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 1024)
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_directory() -> PathBuf {
        std::env::temp_dir().join(format!(
            "consilium-optimus-connector-{}",
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn mini_scanner_requires_the_exact_release_bytes() {
        let directory = temp_directory();
        std::fs::create_dir_all(&directory).unwrap();
        let asset = directory.join(MINI_SCANNER_WINDOWS_ASSET);
        let contents = b"test portable release";
        let digest = Sha256::digest(contents);
        std::fs::write(&asset, contents).unwrap();
        assert!(verified_portable_file(&asset, contents.len() as u64, &digest[..]));
        assert!(!verified_portable_file(&asset, contents.len() as u64 + 1, &digest[..]));
        assert!(!verified_portable_file(
            &asset,
            contents.len() as u64,
            &MINI_SCANNER_WINDOWS_SHA256,
        ));
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn packaged(root: &Path, version: &str) -> PathBuf {
        let executable = root.join("Releases").join(version).join(if cfg!(windows) {
            "Optimus.exe"
        } else {
            "Optimus"
        });
        std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
        std::fs::write(&executable, b"fixture executable").unwrap();
        executable
    }

    fn packaged_angerona_windows(root: &Path, version: &str) -> PathBuf {
        let installation = root.join("Angerona");
        std::fs::create_dir_all(&installation).unwrap();
        let entry = installation.join("AngeronaSafeStart.exe");
        std::fs::write(&entry, b"fixture executable").unwrap();
        std::fs::write(installation.join("Angerona.exe"), b"fixture executable").unwrap();
        std::fs::write(
            installation.join("release-authorization.json"),
            format!(
                r#"{{"statement":{{"schema":"angerona.release-authorization/v2","product":"Angerona","version":"{version}"}}}}"#
            ),
        )
        .unwrap();
        entry
    }

    fn packaged_angerona_posix(root: &Path, version: &str) -> (PathBuf, PathBuf) {
        let launcher = root.join(".local/bin/angerona");
        let runtime = root.join("runtime/install.fixture/venv/bin/python");
        let metadata = root
            .join("runtime/install.fixture/venv/lib/python3.12/site-packages")
            .join(format!("angerona-{version}.dist-info/METADATA"));
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        std::fs::create_dir_all(runtime.parent().unwrap()).unwrap();
        std::fs::create_dir_all(metadata.parent().unwrap()).unwrap();
        std::fs::write(&runtime, b"fixture interpreter").unwrap();
        std::fs::write(
            &launcher,
            format!(
                "#!/bin/sh\nexec '{}' -m angerona \"$@\"\n",
                runtime.display()
            ),
        )
        .unwrap();
        std::fs::write(
            metadata,
            format!("Metadata-Version: 2.4\nName: angerona\nVersion: {version}\n\n"),
        )
        .unwrap();
        (launcher, runtime)
    }

    fn packaged_angerona_windows_source(root: &Path) -> (PathBuf, PathBuf) {
        std::fs::create_dir_all(root).unwrap();
        let checkout = std::fs::canonicalize(root).unwrap().join("AngeronaSuite");
        let launcher = checkout.join("start-angerona.bat");
        let runtime = checkout.join("venv").join("Scripts").join("pythonw.exe");
        let package = checkout.join("src/angerona");
        let metadata = checkout.join("venv/Lib/site-packages/angerona-1.15.1.dist-info/METADATA");
        for dir in [runtime.parent().unwrap(), &package, metadata.parent().unwrap()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(&launcher, b"fixture launcher, never executed").unwrap();
        std::fs::write(&runtime, b"fixture interpreter, never executed").unwrap();
        std::fs::write(package.join("__init__.py"), b"__version__ = '1.16.1'").unwrap();
        std::fs::write(package.join("__main__.py"), b"fixture module").unwrap();
        std::fs::write(checkout.join("pyproject.toml"), b"[project]\nname = \"angerona\"\nversion = \"1.16.1\"\n").unwrap();
        std::fs::write(metadata, b"Metadata-Version: 2.4\nName: angerona\nVersion: 1.15.1\n\n").unwrap();
        (launcher, runtime)
    }

    #[test]
    fn only_registered_adapter_ids_are_accepted() {
        assert!(known("optimus"));
        assert!(known("jarvis"));
        assert!(known("angerona"));
        assert!(!known("fixture"));
        assert!(status("fixture").unwrap_err().contains("unsupported"));
    }

    fn packaged_jarvis_windows(root: &Path, version: &str) -> PathBuf {
        let app = root.join("App");
        let metadata = app.join(format!(
            "_internal/jarvis_local-{version}.dist-info/METADATA"
        ));
        std::fs::create_dir_all(metadata.parent().unwrap()).unwrap();
        let entry = app.join("JARVIS.exe");
        std::fs::write(&entry, b"fixture executable").unwrap();
        std::fs::write(
            metadata,
            format!("Metadata-Version: 2.4\nName: jarvis-local\nVersion: {version}\n\n"),
        )
        .unwrap();
        entry
    }

    fn packaged_jarvis_posix(root: &Path, version: &str) -> (PathBuf, PathBuf) {
        let launcher = root.join(".local/bin/jarvis-desktop");
        let runtime = root.join(".venv/bin/python3");
        let metadata = root
            .join(".venv/lib/python3.12/site-packages")
            .join(format!("jarvis_local-{version}.dist-info/METADATA"));
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        std::fs::create_dir_all(runtime.parent().unwrap()).unwrap();
        std::fs::create_dir_all(metadata.parent().unwrap()).unwrap();
        std::fs::write(&runtime, b"fixture interpreter").unwrap();
        std::fs::write(
            &launcher,
            format!(
                "#!{}\nimport sys\nfrom jarvis.desktop import main\nsys.exit(main())\n",
                runtime.display()
            ),
        )
        .unwrap();
        std::fs::write(
            metadata,
            format!("Metadata-Version: 2.4\nName: jarvis-local\nVersion: {version}\n\n"),
        )
        .unwrap();
        (launcher, runtime)
    }

    #[test]
    fn jarvis_live_status_is_internally_consistent() {
        let result = status("jarvis").unwrap();
        assert_eq!(result.adapter, "jarvis");
        assert_eq!(result.installed, result.executable.is_some());
        assert_eq!(result.running, result.state == "running");
        assert_eq!(result.installed, result.state != "not_installed");
        assert_eq!(
            result.supported_controls,
            ["inspect-status", "open", "safe-stop", "review-updates"]
        );
        println!("JARVIS connector live status: {result:?}");
    }

    #[test]
    fn detects_packaged_windows_jarvis_version_and_process() {
        let directory = temp_directory();
        let entry = packaged_jarvis_windows(&directory, "0.4.0");
        let result = jarvis_status_with(
            vec![entry.clone()],
            &[ProcessObservation {
                name: "JARVIS.exe".into(),
                executable: Some(entry.clone()),
                command: Vec::new(),
            }],
            "windows",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "running");
        assert_eq!(result.version.as_deref(), Some("0.4.0"));
        assert_eq!(result.executable, Some(entry.display().to_string()));
        assert!(result
            .supported_updates
            .iter()
            .any(|scope| scope.contains("install_desktop.ps1")));
    }

    #[test]
    fn detects_posix_jarvis_launcher_runtime_and_version() {
        let directory = temp_directory();
        let (launcher, runtime) = packaged_jarvis_posix(&directory, "0.4.0");
        let result = jarvis_status_with(
            vec![launcher.clone()],
            &[ProcessObservation {
                name: "python3".into(),
                executable: Some(runtime.clone()),
                command: vec![
                    runtime.display().to_string(),
                    launcher.display().to_string(),
                ],
            }],
            "macos",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "running");
        assert_eq!(result.version.as_deref(), Some("0.4.0"));
        assert_eq!(result.executable, Some(launcher.display().to_string()));
        assert!(result
            .supported_updates
            .iter()
            .any(|scope| scope.contains("source and dependency updates")));
    }

    #[test]
    fn rejects_broken_jarvis_launcher_and_unrelated_python_process() {
        let directory = temp_directory();
        let (launcher, runtime) = packaged_jarvis_posix(&directory, "0.4.0");
        let unrelated = directory.join("other/bin/python3");
        std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
        std::fs::write(&unrelated, b"fixture interpreter").unwrap();
        let installed = jarvis_status_with(
            vec![launcher.clone()],
            &[
                ProcessObservation {
                    name: "python3".into(),
                    executable: Some(unrelated),
                    command: vec![
                        runtime.display().to_string(),
                        launcher.display().to_string(),
                    ],
                },
                ProcessObservation {
                    name: "python3".into(),
                    executable: Some(runtime.clone()),
                    command: vec![
                        runtime.display().to_string(),
                        "-m".into(),
                        "http.server".into(),
                    ],
                },
            ],
            "linux",
        );
        assert_eq!(installed.state, "installed");
        assert!(!installed.running);

        std::fs::write(
            &launcher,
            format!("#!/bin/sh\nexec '{}' -m http.server\n", runtime.display()),
        )
        .unwrap();
        let broken = jarvis_status_with(vec![launcher], &[], "linux");
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(broken.state, "not_installed");
        assert!(!broken.installed);
    }

    #[test]
    fn detects_windows_venv_jarvis_scripts_and_module_runtime() {
        let directory = temp_directory();
        let scripts = directory.join(".venv/Scripts");
        let python = directory.join(".venv/Scripts/python.exe");
        let metadata =
            directory.join(".venv/Lib/site-packages/jarvis_local-0.4.0.dist-info/METADATA");
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::create_dir_all(metadata.parent().unwrap()).unwrap();
        std::fs::write(&python, b"fixture python").unwrap();
        std::fs::write(
            metadata,
            "Metadata-Version: 2.4\nName: jarvis-local\nVersion: 0.4.0\n\n",
        )
        .unwrap();

        for launcher in ["jarvis-desktop.exe", "jarvis.exe"] {
            let entry = scripts.join(launcher);
            std::fs::write(&entry, b"fixture launcher").unwrap();
            let result = jarvis_status_with(
                vec![entry.clone()],
                &[ProcessObservation {
                    name: "python.exe".into(),
                    executable: Some(python.clone()),
                    command: vec!["python.exe".into(), "-m".into(), "jarvis".into()],
                }],
                "windows",
            );
            assert_eq!(result.state, "running", "launcher: {launcher}");
            assert_eq!(result.version.as_deref(), Some("0.4.0"));
            assert_eq!(result.executable, Some(entry.display().to_string()));
        }
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn rejects_unverified_windows_jarvis_executable() {
        let directory = temp_directory();
        std::fs::create_dir_all(&directory).unwrap();
        let entry = directory.join("JARVIS.exe");
        std::fs::write(&entry, b"unverified executable").unwrap();
        let result = jarvis_status_with(
            vec![entry.clone()],
            &[ProcessObservation {
                name: "JARVIS.exe".into(),
                executable: Some(entry),
                command: Vec::new(),
            }],
            "windows",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "not_installed");
        assert!(!result.installed);
        assert!(!result.running);
    }

    #[test]
    fn limits_legacy_jarvis_metadata_exception_to_fixed_windows_path() {
        assert!(fixed_jarvis_windows_entry(Path::new(
            r"D:\J.A.R.V.I.S\App\JARVIS.exe"
        )));
        assert!(fixed_jarvis_windows_entry(Path::new(
            "d:/j.a.r.v.i.s/app/jarvis.exe"
        )));
        assert!(!fixed_jarvis_windows_entry(Path::new(
            r"D:\J.A.R.V.I.S\Source\JARVIS.exe"
        )));
        assert!(!fixed_jarvis_windows_entry(Path::new(
            r"C:\Program Files\JARVIS\JARVIS.exe"
        )));
        assert!(!fixed_jarvis_windows_entry(Path::new(
            r"D:\J.A.R.V.I.S\App\JARVIS.exe.bak"
        )));
    }

    #[test]
    fn angerona_live_status_is_internally_consistent() {
        let result = status("angerona").unwrap();
        assert_eq!(result.adapter, "angerona");
        assert_eq!(result.installed, result.executable.is_some() || result.angerona_source_only());
        assert_eq!(result.running, result.state == "running");
        assert_eq!(result.installed, result.state != "not_installed");
        if result.angerona_source_only() {
            assert_eq!(result.supported_controls, ["inspect-status"]);
        } else {
            assert!(result.supported_controls.iter().any(|control| control == "safe-stop"));
        }
        println!("Angerona connector live status: {result:?}");
    }

    #[test]
    fn detects_protected_windows_angerona_version_and_process() {
        let directory = temp_directory();
        let entry = packaged_angerona_windows(&directory, "1.16.1");
        let process = entry.parent().unwrap().join("Angerona.exe");
        let result = angerona_status_with(
            vec![entry.clone()],
            &[ProcessObservation {
                name: "Angerona.exe".into(),
                executable: Some(process),
                command: Vec::new(),
            }],
            "windows",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "running");
        assert_eq!(result.version.as_deref(), Some("1.16.1"));
        assert_eq!(result.executable, Some(entry.display().to_string()));
        assert!(result
            .supported_updates
            .iter()
            .any(|scope| scope.contains("Signed Angerona releases")));
    }

    #[test]
    fn windows_angerona_source_is_status_only_and_reports_distinct_versions() {
        let directory = temp_directory();
        let (entry, runtime) = packaged_angerona_windows_source(&directory);
        let source = angerona_status_with(vec![entry.clone()], &[], "windows");
        assert_eq!(source.state, "installed");
        assert_eq!(source.version.as_deref(), Some("1.16.1"));
        assert!(source.angerona_source_only());
        assert_eq!(source.executable, None);
        assert_eq!(source.supported_controls, ["inspect-status"]);
        assert!(source.note.contains("v1.15.1, which differs from source v1.16.1"));
        assert!(source.note.contains("source checkout"));
        assert!(source.supported_updates.iter().any(|scope| scope.contains("source updates")));

        let mut process = ProcessObservation {
            name: "pythonw.exe".into(), executable: Some(runtime.clone()),
            command: vec![runtime.display().to_string(), "-m".into(), "unrelated".into()],
        };
        assert!(!angerona_status_with(vec![entry.clone()], &[process.clone()], "windows").running);
        process.command[2] = "angerona".into();
        let running = angerona_status_with(vec![entry.clone()], &[process.clone()], "windows");
        assert_eq!(running.state, "running");
        assert!(running.angerona_source_only());
        process.executable = Some(directory.join("foreign-pythonw.exe"));
        assert!(!angerona_status_with(vec![entry.clone()], &[process], "windows").running);

        let protected = packaged_angerona_windows(&directory, "1.17.0");
        let installed = angerona_status_with(vec![protected.clone(), entry.clone()], &[], "windows");
        assert_eq!(installed.executable, Some(protected.display().to_string()));
        assert_eq!(installed.version.as_deref(), Some("1.17.0"));
        assert!(installed.supported_controls.iter().any(|control| control == "open"));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn windows_angerona_source_rejects_wrong_project_or_missing_runtime() {
        let directory = temp_directory();
        let (entry, runtime) = packaged_angerona_windows_source(&directory);
        let project = entry.parent().unwrap().join("pyproject.toml");
        std::fs::write(&project, b"[project]\nname = \"other\"\nversion = \"1.16.1\"\n").unwrap();
        assert!(!angerona_status_with(vec![entry.clone()], &[], "windows").installed);
        std::fs::write(&project, b"[project]\nname = \"angerona\"\nversion = \"1.16.1\"\n").unwrap();
        std::fs::remove_file(runtime).unwrap();
        assert!(!angerona_status_with(vec![entry], &[], "windows").installed);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn windows_angerona_source_rejects_linked_runtime_even_in_same_filesystem() {
        let directory = temp_directory();
        let (entry, runtime) = packaged_angerona_windows_source(&directory);
        let foreign = directory.join("foreign-pythonw.exe");
        std::fs::write(&foreign, b"fixture interpreter").unwrap();
        std::fs::remove_file(&runtime).unwrap();
        std::os::unix::fs::symlink(&foreign, runtime).unwrap();
        assert!(!angerona_status_with(vec![entry], &[], "windows").installed);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn detects_posix_angerona_launcher_runtime_and_version() {
        let directory = temp_directory();
        let (launcher, runtime) = packaged_angerona_posix(&directory, "1.15.1");
        let result = angerona_status_with(
            vec![launcher.clone()],
            &[ProcessObservation {
                name: "python".into(),
                executable: Some(runtime.clone()),
                command: vec![
                    runtime.display().to_string(),
                    "-m".into(),
                    "angerona".into(),
                ],
            }],
            "macos",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "running");
        assert_eq!(result.version.as_deref(), Some("1.15.1"));
        assert_eq!(result.executable, Some(launcher.display().to_string()));
        assert!(result
            .supported_updates
            .iter()
            .any(|scope| scope.contains("source updates")));
    }

    #[test]
    fn rejects_broken_angerona_launcher_and_unrelated_runtime_process() {
        let directory = temp_directory();
        let (launcher, runtime) = packaged_angerona_posix(&directory, "1.15.1");
        let unrelated = directory.join("other/venv/bin/python");
        std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
        std::fs::write(&unrelated, b"fixture interpreter").unwrap();
        let installed = angerona_status_with(
            vec![launcher.clone()],
            &[ProcessObservation {
                name: "python".into(),
                executable: Some(unrelated),
                command: vec![
                    runtime.display().to_string(),
                    "-m".into(),
                    "angerona".into(),
                ],
            }],
            "linux",
        );
        assert_eq!(installed.state, "installed");
        assert!(!installed.running);

        std::fs::write(
            &launcher,
            format!("#!/bin/sh\nexec '{}' --version\n", runtime.display()),
        )
        .unwrap();
        let broken = angerona_status_with(vec![launcher], &[], "linux");
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(broken.state, "not_installed");
        assert!(!broken.installed);
    }

    #[test]
    fn live_status_is_internally_consistent() {
        let result = status("optimus").unwrap();
        assert_eq!(result.adapter, "optimus");
        assert_eq!(result.installed, result.executable.is_some());
        assert_eq!(result.running, result.state == "running");
        assert_eq!(result.installed, result.state != "not_installed");
        if let Some(executable) = result.executable.as_deref() {
            assert!(ordinary_optimus_file(Path::new(executable)));
        }
        println!("Optimus connector live status: {result:?}");
    }

    #[test]
    fn detects_managed_installation_version_and_exact_running_process() {
        let directory = temp_directory();
        let executable = packaged(&directory, "0.12.58");
        let processes = vec![ProcessObservation {
            name: if cfg!(windows) {
                "Optimus.exe"
            } else {
                "Optimus"
            }
            .into(),
            executable: Some(executable.clone()),
            command: Vec::new(),
        }];
        let result = optimus_status_with(vec![executable.clone()], &processes, "windows");
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "running");
        assert!(result.installed && result.running);
        assert_eq!(result.version.as_deref(), Some("0.12.58"));
        assert_eq!(result.executable, Some(executable.display().to_string()));
        assert!(result
            .supported_updates
            .iter()
            .any(|value| value.contains("driver")));
    }

    #[test]
    fn stale_and_indirect_candidates_are_not_reported_as_installed() {
        let directory = temp_directory();
        std::fs::create_dir_all(&directory).unwrap();
        let missing = directory.join("missing/Optimus");
        let result = optimus_status_with(vec![missing], &[], "macos");
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "not_installed");
        assert!(!result.installed && !result.running);
        assert!(result.executable.is_none());
        assert_eq!(
            result.supported_updates,
            ["Saved-approved application updates"]
        );
    }

    #[test]
    fn similarly_named_process_at_another_path_is_not_running_installation() {
        let directory = temp_directory();
        let installed = packaged(&directory.join("one"), "0.12.58");
        let other = packaged(&directory.join("two"), "0.12.58");
        let result = optimus_status_with(
            vec![installed],
            &[ProcessObservation {
                name: "Optimus".into(),
                executable: Some(other),
                command: Vec::new(),
            }],
            "linux",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "installed");
        assert!(!result.running);
    }
}
