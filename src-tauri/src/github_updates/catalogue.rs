//! GitHub release adapters for installed Settings → Tools entries. No publisher,
//! installer command or local version is supplied by a chat or by the webview.
use semver::Version;
use std::path::{Path, PathBuf};

mod inventory;
mod packages;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tool {
    pub id: String,
    pub name: String,
    pub repo: String,
    /// Canonical package destination or resolved launcher, bound to the review.
    pub target: PathBuf,
    /// Empty when detected but the version cannot be established safely.
    pub version: String,
}

fn publisher(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "Quant" => ("quant", "noqter/QUANT"),
        "AnonRouter" => ("anonrouter", "anonrouter/anonrouter-sdk"),
        "REA (Reverse Engineer Anything)" => ("rea", "morluto/rea"),
        "Ghidra" => ("ghidra", "NationalSecurityAgency/ghidra"),
        "JADX" => ("jadx", "skylot/jadx"),
        "Strata Local AI" => ("strata", "Niko1221/Strata"),
        "Sunshine" => ("sunshine", "SunshineStream/Sunshine"),
        "Virtual Display Driver" => ("virtual-display", "VirtualDrivers/Virtual-Display-Driver"),
        _ => return None,
    })
}

fn detected(entry: crate::toolbox::CatalogEntry) -> Option<(Tool, PathBuf)> {
    let (id, repo) = publisher(&entry.name)?;
    let path = inventory::path(id, entry.installed.map(PathBuf::from))?;
    let (target, raw) = if matches!(id, "rea" | "anonrouter") {
        packages::installed(id, &path).unwrap_or_else(|| (path.clone(), String::new()))
    } else {
        (
            path.clone(),
            inventory::read_version(id, &path).unwrap_or_default(),
        )
    };
    let target = target.canonicalize().ok()?;
    // A lossy string must never identify two different update destinations.
    target.to_str()?;
    let version = installed_version(id, &raw).map(|_| raw).unwrap_or_default();
    Some((
        Tool {
            id: id.into(),
            name: entry.name,
            repo: repo.into(),
            target,
            version,
        },
        path,
    ))
}

pub(super) fn installed() -> Vec<Tool> {
    crate::toolbox::catalog()
        .into_iter()
        .filter_map(detected)
        .map(|(tool, _)| tool)
        .collect()
}

// Release tags and installed metadata are different inputs. Check the tag
// grammar even when the release would appear older than the local copy.
fn release_number<'a>(id: &str, tag: &'a str) -> Option<&'a str> {
    match id {
        "ghidra" => tag.strip_prefix("Ghidra_")?.strip_suffix("_build"),
        "rea" => tag.strip_prefix("rea-agents-"),
        "virtual-display" => Some(tag),
        "anonrouter" | "jadx" | "quant" | "strata" | "sunshine" => tag.strip_prefix('v'),
        _ => None,
    }
}

fn numeric_version(id: &str, number: &str) -> Option<Version> {
    if number.len() > 64 || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    // Ghidra omits the trailing zero. Virtual Display Driver uses YY.M.D.
    let v = if id == "ghidra" && number.matches('.').count() == 1 {
        Version::parse(&format!("{number}.0")).ok()?
    } else {
        Version::parse(number).ok()?
    };
    if id == "virtual-display" {
        let days = match v.minor {
            2 if v.major.is_multiple_of(4) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        if !(10..=99).contains(&v.major) || !(1..=days).contains(&v.patch) {
            return None;
        }
    }
    Some(v)
}

pub(super) fn release_version(id: &str, tag: &str) -> Option<Version> {
    numeric_version(id, release_number(id, tag)?)
}

pub(super) fn installed_version(id: &str, local: &str) -> Option<Version> {
    let number = match id {
        "ghidra" | "jadx" | "rea" | "quant" | "strata" | "sunshine" | "virtual-display" => local,
        // Only AnonRouter's installed Python package can be a .postN build.
        "anonrouter" => match local.split_once(".post") {
            Some((base, post)) if !post.is_empty() && post.bytes().all(|b| b.is_ascii_digit()) => {
                base
            }
            Some(_) => return None,
            None => local,
        },
        _ => return None,
    };
    numeric_version(id, number)
}

// Installer artifacts differ from debug, CLI, runtime, scripts and signature
// files in the same release. Never fall back to "first asset" or a fuzzy match.
fn matches_asset(id: &str, v: &str, name: &str, os: &str, arch: &str) -> bool {
    match (id, os, arch) {
        ("anonrouter", _, _) => name == format!("anonrouter_confidential-{v}-py3-none-any.whl"),
        ("rea", _, _) => name == format!("rea-agents-{v}.tgz"),
        ("ghidra", _, _) => name
            .strip_prefix(&format!("ghidra_{v}_PUBLIC_"))
            .and_then(|s| s.strip_suffix(".zip"))
            .is_some_and(|date| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit())),
        ("jadx", _, _) => name == format!("jadx-{v}.zip"),
        ("quant", "windows", "x86_64") => name == "QUANT-Setup.msi",
        ("quant", "macos", "aarch64") => name == "QUANT-macOS-arm64.zip",
        ("quant", "macos", "x86_64") => name == "QUANT-macOS-x86_64.zip",
        ("quant", "linux", "x86_64") => name == "QUANT-Linux-x86_64.AppImage",
        ("strata", "windows", "x86_64") => name == format!("Strata-{v}-windows-x64-setup.exe"),
        ("strata", "macos", "aarch64") => name == format!("Strata-{v}-macos-arm64.dmg"),
        ("strata", "linux", "x86_64") => name == format!("Strata-{v}-linux-x86_64.AppImage"),
        ("sunshine", "windows", "x86_64") => name == "Sunshine-Windows-AMD64-installer.msi",
        ("sunshine", "windows", "aarch64") => name == "Sunshine-Windows-ARM64-installer.msi",
        ("sunshine", "macos", "aarch64") => name == "Sunshine-macOS-arm64.dmg",
        ("sunshine", "macos", "x86_64") => name == "Sunshine-macOS-x86_64.dmg",
        ("sunshine", "linux", "aarch64" | "x86_64") => {
            name == format!("Sunshine_{v}_{arch}.AppImage")
        }
        // The driver has its own release number. Virtual Driver Control
        // has an independent version and is not the driver.
        ("virtual-display", "windows", "x86_64") => {
            name == "VirtualDisplayDriver-x64.Driver.Only.zip"
        }
        ("virtual-display", "windows", "aarch64") => {
            name == "VirtualDisplayDriver-ARM64.Driver.Only.zip"
        }
        _ => false,
    }
}

pub(super) fn select(tool: &Tool, tag: &str, names: &[String]) -> Result<String, String> {
    if publisher(&tool.name) != Some((&tool.id, &tool.repo)) {
        return Err("This publisher does not match the tool catalogue.".into());
    }
    let latest = release_version(&tool.id, tag).ok_or("Unrecognised release version.")?;
    let local = installed_version(&tool.id, &tool.version)
        .ok_or("Cannot establish the installed version.")?;
    if latest <= local {
        return Err("The release is not newer than the installed copy.".into());
    }
    let v = release_number(&tool.id, tag).ok_or("Unexpected release tag for this publisher.")?;
    let mut matches = names.iter().filter(|name| {
        matches_asset(
            &tool.id,
            v,
            name,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    });
    let name = matches
        .next()
        .ok_or("The publisher has no supported package for this platform.")?;
    if matches.next().is_some() {
        return Err("The release has multiple possible packages.".into());
    }
    Ok(name.clone())
}

fn check_file(tool: &Tool, path: &Path) -> Result<(), String> {
    if publisher(&tool.name) != Some((&tool.id, &tool.repo))
        || !path.is_absolute()
        || !path.symlink_metadata().is_ok_and(|meta| meta.is_file())
    {
        return Err("The selected package or publisher has changed. Check again.".into());
    }
    Ok(())
}

/// A checksum binds the download to a release. It does not authenticate the
/// publisher's signing key. All current adapters require interactive approval.
pub(super) fn automatic(tool: &Tool, path: &Path) -> Result<bool, String> {
    check_file(tool, path)?;
    Ok(false)
}

/// Called after Settings review and a fresh digest check. Leave archives
/// intact for the person to unpack, preserving their previous installation.
pub(super) fn install(tool: &Tool, tag: &str, path: &Path) -> Result<String, String> {
    check_file(tool, path)?;
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid package name.")?;
    select(tool, tag, &[filename.to_owned()])?;
    let (_, current) = crate::toolbox::catalog()
        .into_iter()
        .find(|entry| entry.name == tool.name)
        .and_then(detected)
        .filter(|(found, _)| found == tool)
        .ok_or("The local installation changed. Check again before updating.")?;

    match tool.id.as_str() {
        "rea" | "anonrouter" => packages::install(tool, tag, &current, path),
        _ if filename.ends_with(".zip") || filename.ends_with(".AppImage") => {
            tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())?;
            Ok(format!(
                "Opened the folder containing {filename}. Finish the installation there."
            ))
        }
        _ => {
            tauri_plugin_opener::open_path(path, None::<&str>).map_err(|e| e.to_string())?;
            Ok(format!(
                "Opened {filename}. Finish the installation and check again."
            ))
        }
    }
}
