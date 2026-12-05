//! Read-only status adapters for explicitly supported local applications.
//!
//! A module manifest may select one adapter by its fixed id, but it never supplies an executable,
//! arguments, or a process command. Controls remain normal module prompts, so the council's usual
//! permissions and approval gates still decide whether anything is run.

use serde::Serialize;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use sysinfo::System;

const OPTIMUS: &str = "optimus";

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
}

pub fn known(adapter: &str) -> bool {
    matches!(adapter, OPTIMUS)
}

pub fn status(adapter: &str) -> Result<ConnectorStatus, String> {
    match adapter {
        OPTIMUS => Ok(optimus_status()),
        _ => Err(format!("unsupported module connector adapter `{adapter}`")),
    }
}

fn optimus_status() -> ConnectorStatus {
    let processes = process_inventory();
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
                    .map_or(true, |path| same_path(path, installed))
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

fn process_inventory() -> Vec<ProcessObservation> {
    let Ok(system) = System::new_all() else {
        return Vec::new();
    };
    system
        .processes()
        .values()
        .map(|process| ProcessObservation {
            name: process.name().to_string_lossy().into_owned(),
            executable: process.exe().map(Path::to_path_buf),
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

#[cfg(target_os = "windows")]
fn windows_shortcut_targets() -> Vec<PathBuf> {
    use std::io::Read;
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
        .is_none_or(|mut stream| stream.take(4097).read_to_end(&mut stdout).is_err())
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

    #[test]
    fn only_registered_adapter_ids_are_accepted() {
        assert!(known("optimus"));
        assert!(!known("fixture"));
        assert!(status("fixture").unwrap_err().contains("unsupported"));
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
            }],
            "linux",
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result.state, "installed");
        assert!(!result.running);
    }
}
