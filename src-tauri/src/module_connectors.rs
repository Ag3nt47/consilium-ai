//! Read-only status adapters for explicitly supported local applications.
//!
//! A module manifest may select one adapter by its fixed id, but it never supplies an executable,
//! arguments, or a process command. Controls remain normal module prompts, so the council's usual
//! permissions and approval gates still decide whether anything is run.

use serde::Serialize;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use sysinfo::System;

const ANGERONA: &str = "angerona";
const OPTIMUS: &str = "optimus";
const MAX_ANGERONA_LAUNCHER_BYTES: u64 = 8 * 1024;
const MAX_ANGERONA_METADATA_BYTES: u64 = 256 * 1024;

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
}

pub fn known(adapter: &str) -> bool {
    matches!(adapter, ANGERONA | OPTIMUS)
}

pub fn status(adapter: &str) -> Result<ConnectorStatus, String> {
    match adapter {
        ANGERONA => Ok(angerona_status()),
        OPTIMUS => Ok(optimus_status()),
        _ => Err(format!("unsupported module connector adapter `{adapter}`")),
    }
}

fn angerona_status() -> ConnectorStatus {
    let candidates = angerona_candidates();
    let runtime = candidates
        .iter()
        .find_map(|entry| angerona_installation(entry.clone(), std::env::consts::OS)?.runtime);
    let processes = process_inventory(runtime.as_deref());
    angerona_status_with(candidates, &processes, std::env::consts::OS)
}

fn angerona_status_with(
    mut candidates: Vec<PathBuf>,
    processes: &[ProcessObservation],
    platform: &str,
) -> ConnectorStatus {
    deduplicate_paths(&mut candidates);
    // Candidate roots are fixed in this adapter. The manifest cannot add a launcher, package root,
    // update endpoint, or process name.
    let installation = candidates
        .into_iter()
        .find_map(|entry| angerona_installation(entry, platform));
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
    let supported_updates = if platform == "windows" {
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
            "Controls are council workflows. Angerona retains its own STOP, update review, package custody, and activation safeguards."
        } else {
            "No supported Angerona installation entry was detected. Controls must not install Angerona or guess a launcher."
        }
        .into(),
    }
}

fn angerona_installation(entry: PathBuf, platform: &str) -> Option<AngeronaInstallation> {
    if platform == "windows" {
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
    })
}

fn angerona_running(
    installed: &AngeronaInstallation,
    processes: &[ProcessObservation],
    platform: &str,
) -> bool {
    if platform == "windows" {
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
    let text =
        String::from_utf8(bounded_regular_file(launcher, MAX_ANGERONA_LAUNCHER_BYTES)?).ok()?;
    let prefix = "exec ";
    let suffix = " -m angerona \"$@\"";
    let command = text
        .lines()
        .find_map(|line| line.strip_prefix(prefix)?.strip_suffix(suffix))?;
    let value = if command.starts_with('\'') && command.ends_with('\'') && command.len() >= 2 {
        let value = &command[1..command.len() - 1];
        (!value.contains('\'')).then_some(value)?
    } else {
        command
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'))
            .then_some(command)?
    };
    let runtime = PathBuf::from(value);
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

fn angerona_posix_version(runtime: &Path) -> Option<String> {
    let library = runtime.parent()?.parent()?.join("lib");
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
        let entries = match std::fs::read_dir(packages) {
            Ok(entries) => entries.collect::<Result<Vec<_>, _>>().ok()?,
            Err(_) => continue,
        };
        if entries.len() > 4096 {
            return None;
        }
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("angerona-")
                || !name.ends_with(".dist-info")
                || !entry.file_type().ok()?.is_dir()
            {
                continue;
            }
            if let Some(version) = angerona_metadata_version(&entry.path().join("METADATA")) {
                versions.push(version);
            }
        }
    }
    versions.sort();
    versions.dedup();
    (versions.len() == 1).then(|| versions.remove(0))
}

fn angerona_metadata_version(path: &Path) -> Option<String> {
    let text = String::from_utf8(bounded_regular_file(path, MAX_ANGERONA_METADATA_BYTES)?).ok()?;
    let mut name = None;
    let mut version = None;
    for line in text.lines().take_while(|line| !line.is_empty()) {
        if let Some(value) = line.strip_prefix("Name: ") {
            name = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("Version: ") {
            version = stable_version(value);
        }
    }
    (name?.eq_ignore_ascii_case("angerona")).then_some(version?)
}

fn angerona_release_version(path: &Path) -> Option<String> {
    let document: serde_json::Value =
        serde_json::from_slice(&bounded_regular_file(path, MAX_ANGERONA_METADATA_BYTES)?).ok()?;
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
        candidates.extend(windows_shortcut_targets());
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
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            candidates.push(PathBuf::from(home).join(".local/bin/angerona"));
        }
    }
    candidates
}

#[cfg(target_os = "windows")]
fn windows_shortcut_targets() -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;
    // Fixed read-only discovery: manifests cannot edit this script, its roots, or its arguments.
    let script = r#"$roots=@([Environment]::GetFolderPath('DesktopDirectory'),[Environment]::GetFolderPath('Programs'));$w=New-Object -ComObject WScript.Shell;foreach($r in $roots){if(!$r){continue};$p=Join-Path $r 'Optimus.lnk';if(Test-Path -LiteralPath $p -PathType Leaf){$s=$w.CreateShortcut($p);if($s.TargetPath){[Console]::Out.WriteLine($s.TargetPath)}}}"#;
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
        .filter(|path| managed_release_version(path).is_some())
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

    #[test]
    fn only_registered_adapter_ids_are_accepted() {
        assert!(known("optimus"));
        assert!(known("angerona"));
        assert!(!known("fixture"));
        assert!(status("fixture").unwrap_err().contains("unsupported"));
    }

    #[test]
    fn angerona_live_status_is_internally_consistent() {
        let result = status("angerona").unwrap();
        assert_eq!(result.adapter, "angerona");
        assert_eq!(result.installed, result.executable.is_some());
        assert_eq!(result.running, result.state == "running");
        assert_eq!(result.installed, result.state != "not_installed");
        assert!(result
            .supported_controls
            .iter()
            .any(|control| control == "safe-stop"));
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
