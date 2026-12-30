//! Update the selected user package from the reviewed local artifact. Never
//! pass an installer command, arbitrary package identifier or tag to a shell.
use super::{inventory, release_number, Tool};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn installed(id: &str, launcher: &Path) -> Option<(PathBuf, String)> {
    match id {
        "rea" => rea(launcher),
        "anonrouter" => python(launcher),
        _ => None,
    }
}

/// npm's Windows shims live in the prefix. Unix symlinks live in prefix/bin.
pub(super) fn rea(launcher: &Path) -> Option<(PathBuf, String)> {
    let bin = launcher.parent()?;
    let (prefix, dir) = if cfg!(windows) {
        (bin, bin.join("node_modules/rea-agents"))
    } else {
        (
            bin.parent()?,
            bin.parent()?.join("lib/node_modules/rea-agents"),
        )
    };
    let manifest = inventory::text(&dir.join("package.json"))?;
    let package: serde_json::Value = serde_json::from_str(&manifest).ok()?;
    let url = package["repository"]["url"].as_str()?;
    if package["name"] != "rea-agents"
        || !matches!(
            url,
            "git+https://github.com/morluto/rea.git"
                | "https://github.com/morluto/rea.git"
                | "https://github.com/morluto/rea"
        )
        || !dir
            .canonicalize()
            .ok()?
            .starts_with(prefix.canonicalize().ok()?)
    {
        return None;
    }
    if cfg!(windows) {
        if !inventory::text(launcher)?
            .replace('\\', "/")
            .contains("/node_modules/rea-agents/")
        {
            return None;
        }
    } else if !launcher
        .canonicalize()
        .ok()?
        .starts_with(dir.canonicalize().ok()?)
    {
        return None;
    }
    Some((prefix.to_owned(), package["version"].as_str()?.into()))
}

/// Identify the package adjacent to the selected console script. Multiple
/// Python installations sharing a launcher are ambiguous, so require one.
pub(super) fn python(launcher: &Path) -> Option<(PathBuf, String)> {
    if !launcher.is_file() {
        return None;
    }
    let root = launcher.parent()?.parent()?;
    let mut sites = vec![root.join("site-packages"), root.join("Lib/site-packages")];
    if let Ok(dirs) = fs::read_dir(root.join("lib")) {
        sites.extend(
            dirs.flatten()
                .filter(|d| d.file_name().to_string_lossy().starts_with("python"))
                .map(|d| d.path().join("site-packages")),
        );
    }
    let mut found = None;
    for site in sites {
        let Ok(entries) = fs::read_dir(&site) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(v) = name
                .to_str()
                .and_then(|n| n.strip_prefix("anonrouter_confidential-"))
                .and_then(|s| s.strip_suffix(".dist-info"))
            else {
                continue;
            };
            let metadata = inventory::text(&entry.path().join("METADATA"))?;
            let headers = metadata.lines().take_while(|line| !line.is_empty());
            let unique = |name: &str| {
                inventory::unique(
                    headers
                        .clone()
                        .filter_map(move |line| line.strip_prefix(name).map(str::to_owned)),
                )
            };
            if found.is_some()
                || unique("Name: ").as_deref() != Some("anonrouter-confidential")
                || unique("Version: ").as_deref() != Some(v)
                || unique("Project-URL: Repository, ").as_deref()
                    != Some("https://github.com/anonrouter/anonrouter-sdk")
            {
                return None;
            }
            found = Some((site.clone(), v.into()));
        }
    }
    found
}

fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Do not run npm.cmd. Invoke the Node distribution's CLI directly so Windows
/// paths, including spaces and shell punctuation, remain individual arguments.
fn npm_command() -> Option<Command> {
    crate::searchpath::dirs()
        .into_iter()
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            let node = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
            let npm = if cfg!(windows) {
                dir.join("node_modules/npm/bin/npm-cli.js")
            } else {
                dir.join("npm").canonicalize().ok()?
            };
            if !node.is_file() || !npm.is_file() || !npm.ends_with("npm-cli.js") {
                return None;
            }
            let mut cmd = command(&node);
            cmd.env_remove("NODE_OPTIONS")
                .env_remove("NODE_PATH")
                .arg(npm);
            Some(cmd)
        })
}

fn python_command(site: &Path) -> Option<Command> {
    let site = site.canonicalize().ok()?;
    let program = if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    };
    let python = crate::searchpath::dirs()
        .into_iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|file| file.is_file())?;
    // Check Python's own user installation location before writing anything.
    let out = command(&python)
        .args([
            "-I",
            "-S",
            "-X",
            "utf8",
            "-c",
            "import site; print(site.getusersitepackages())",
        ])
        .stdout(Stdio::piped())
        .output()
        .ok()?;
    let location = PathBuf::from(std::str::from_utf8(&out.stdout).ok()?.trim());
    if !out.status.success() || !location.is_absolute() || location.canonicalize().ok()? != site {
        return None;
    }
    let mut cmd = command(&python);
    cmd.args(["-I", "-m", "pip"]);
    Some(cmd)
}

pub(super) fn arguments(
    cmd: &mut Command,
    id: &str,
    destination: &Path,
    path: &Path,
) -> Result<(), String> {
    match id {
        "rea" => cmd
            .args([
                "install",
                "--global",
                "--ignore-scripts",
                "--no-fund",
                "--no-audit",
                "--registry=https://registry.npmjs.org/",
                "--prefix",
            ])
            .arg(destination),
        "anonrouter" => cmd.args([
            "--isolated",
            "--disable-pip-version-check",
            "install",
            "--user",
            "--no-input",
            "--no-index",
            "--no-deps",
            "--only-binary=:all:",
        ]),
        _ => return Err("Unknown tool package.".into()),
    }
    .arg(path);
    Ok(())
}

pub(super) fn install(
    tool: &Tool,
    tag: &str,
    launcher: &Path,
    path: &Path,
) -> Result<String, String> {
    let (destination, current) =
        installed(&tool.id, launcher).ok_or("Could not identify the existing package.")?;
    let home = dirs::home_dir()
        .and_then(|d| d.canonicalize().ok())
        .ok_or("Cannot identify the home folder.")?;
    if current != tool.version
        || destination.canonicalize().ok().as_ref() != Some(&tool.target)
        || !tool.target.starts_with(&home)
    {
        return Err("Only the existing user installation can be updated here.".into());
    }
    let mut cmd = if tool.id == "rea" {
        npm_command().ok_or("Cannot locate Node.js with its npm CLI.")?
    } else {
        python_command(&destination).ok_or("Python does not target this user installation.")?
    };
    arguments(&mut cmd, &tool.id, &destination, path)?;
    let status = cmd
        .current_dir(path.parent().ok_or("Missing package folder.")?)
        .status()
        .map_err(|e| format!("Could not start the package manager: {e}"))?;
    if !status.success() {
        return Err(format!(
            "The package manager exited with {status}. Check the installation."
        ));
    }
    if !installed(&tool.id, launcher).is_some_and(|(dir, v)| {
        dir.canonicalize().ok().as_ref() == Some(&tool.target)
            && release_number(&tool.id, tag) == Some(v.as_str())
    }) {
        return Err(
            "The package manager finished but the selected version could not be confirmed.".into(),
        );
    }
    Ok(format!("Updated {} to {tag}.", tool.name))
}
