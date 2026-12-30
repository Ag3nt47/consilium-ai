//! Read local package metadata without launching catalogue executables.
use super::installed_version;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(super) fn path(id: &str, found: Option<PathBuf>) -> Option<PathBuf> {
    // The Strata CLI under terminal/current/bin follows a separate signed
    // terminal feed. Its version must never select a desktop replacement.
    let desktop = match (id, std::env::consts::OS) {
        ("strata", "windows") => std::env::var_os("LOCALAPPDATA").and_then(|base| {
            ["Programs/Strata/strata-desktop.exe", "Strata/Strata.exe"]
                .iter()
                .map(|name| Path::new(&base).join(name))
                .find(|p| p.is_file())
        }),
        ("strata", "macos") => Some(PathBuf::from("/Applications/Strata.app")),
        ("quant", "macos") => Some(PathBuf::from("/Applications/QUANT.app")),
        _ => None,
    };
    desktop
        .filter(|p| p.exists())
        .or(found)
        .filter(|p| p.is_absolute())
}

pub(super) fn text(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut data = String::new();
    file.take(256 * 1024).read_to_string(&mut data).ok()?;
    Some(data)
}

pub(super) fn unique(mut values: impl Iterator<Item = String>) -> Option<String> {
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

pub(super) fn read_version(id: &str, path: &Path) -> Option<String> {
    match id {
        "ghidra" => {
            let launcher = path.canonicalize().ok()?;
            // ghidraRun is at the root and analyzeHeadless under support/.
            launcher.parent()?.ancestors().take(2).find_map(|root| {
                let data = text(&root.join("Ghidra/application.properties"))?;
                unique(data.lines().filter_map(|line| {
                    line.strip_prefix("application.version=")
                        .map(|v| v.trim().into())
                }))
            })
        }
        "jadx" => {
            let launcher = path.canonicalize().ok()?;
            let jars = fs::read_dir(launcher.parent()?.parent()?.join("lib")).ok()?;
            unique(jars.flatten().filter_map(|jar| {
                let file = jar.file_name();
                let v = file
                    .to_str()?
                    .strip_prefix("jadx-")?
                    .strip_suffix("-all.jar")?;
                installed_version(id, v)
                    .filter(|_| jar.path().is_file())
                    .map(|_| v.into())
            }))
        }
        _ => desktop_version(id, path),
    }
}

// DriverVer in the publisher's MttVDD.inf is not a release tag, and
// some releases reuse drivers. Identify only known builds, using the
// latest release carrying the same build. Never infer from Control's version.
#[cfg(any(windows, test))]
pub(super) fn driver_release(arch: &str, driver: &str) -> Option<&'static str> {
    Some(match (arch, driver) {
        ("aarch64", "11.34.52.718") => "24.12.24",
        ("x86_64", "11.30.4.434") | ("aarch64", "23.36.44.587") => "25.7.23",
        ("x86_64" | "aarch64", "26.12.3.88") => "26.12.2",
        ("x86_64", "26.12.3.103") | ("aarch64", "26.12.3.105") => "26.12.3",
        _ => return None,
    })
}

#[cfg(windows)]
fn desktop_version(id: &str, path: &Path) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let program = match id {
        "quant" => path.parent()?.parent()?.join("QUANT.exe"),
        "strata" if path.parent()?.file_name()?.eq_ignore_ascii_case("Strata") => path.to_owned(),
        "sunshine" | "virtual-display" => path.to_owned(),
        _ => return None,
    };
    // The XML settings file only establishes presence. Portable packages
    // have no uninstall entry. Require a single matching display driver.
    let script = if id == "virtual-display" {
        r#"Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\[0-9][0-9][0-9][0-9]' -ErrorAction Stop |
           Where-Object { $_.MatchingDeviceId -eq 'Root\MttVDD' -and $_.ProviderName -eq 'MikeTheTech' -and $_.DriverDesc -eq 'Virtual Display Driver' } |
           Select-Object -ExpandProperty DriverVersion"#
    } else {
        "[System.Diagnostics.FileVersionInfo]::GetVersionInfo($env:CONSILIUM_TOOL_FILE).ProductVersion"
    };
    let powershell = PathBuf::from(std::env::var_os("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    if !powershell.is_absolute() {
        return None;
    }
    let output = std::process::Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CONSILIUM_TOOL_FILE", program)
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    let raw = std::str::from_utf8(&output.stdout).ok()?.trim();
    if !output.status.success() {
        return None;
    }
    if id == "virtual-display" {
        return driver_release(std::env::consts::ARCH, raw).map(str::to_owned);
    }
    let v = raw
        .strip_suffix(".0")
        .filter(|_| raw.matches('.').count() == 3)
        .unwrap_or(raw);
    Some(v.into())
}

#[cfg(target_os = "macos")]
fn desktop_version(_id: &str, path: &Path) -> Option<String> {
    let plist = path.join("Contents/Info.plist");
    if !plist.is_file() {
        return None;
    }
    let output = std::process::Command::new("/usr/bin/plutil")
        .args([
            "-extract",
            "CFBundleShortVersionString",
            "raw",
            "-o",
            "-",
            "--",
        ])
        .arg(plist)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().into())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn desktop_version(id: &str, path: &Path) -> Option<String> {
    let real = path.canonicalize().ok()?;
    let file = real.file_name()?.to_str()?;
    let v = match id {
        "strata" => file
            .strip_prefix("Strata-")?
            .strip_suffix("-linux-x86_64.AppImage")?,
        "sunshine" => file
            .strip_prefix("Sunshine_")?
            .strip_suffix(&format!("_{}.AppImage", std::env::consts::ARCH))?,
        _ => return None,
    };
    Some(v.into())
}
