//! GitHub repo ingest: a sandboxed shallow clone into Consilium's data folder, then a read-only
//! inspection (languages, size, licence, build files, risky spots). Nothing from the repo is
//! ever executed: git runs no hooks on clone, submodules, LFS smudging, local-file transports
//! and symlinks are switched off, and the walk below only reads metadata and a few small files.

use crate::one_shot::{self, End};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CLONE_TIMEOUT: Duration = Duration::from_secs(120);
/// Stop walking after this many files so a huge monorepo can't stall the app.
const MAX_FILES: usize = 50_000;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct LangCount {
    pub language: String,
    pub files: u32,
    pub bytes: u64,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct RepoReport {
    /// "owner/name".
    pub slug: String,
    pub path: String,
    pub commit: Option<String>,
    pub files: u32,
    pub bytes: u64,
    /// True when the walk stopped at MAX_FILES.
    pub truncated: bool,
    pub languages: Vec<LangCount>,
    pub license: Option<String>,
    pub build_files: Vec<String>,
    pub risks: Vec<String>,
}

/// Accepts only https://github.com/<owner>/<name>[.git][/], or "owner/name". Returns (owner, name).
pub fn parse_github(input: &str) -> Result<(String, String), String> {
    let s = input.trim();
    let rest = s
        .strip_prefix("https://github.com/")
        .or_else(|| s.strip_prefix("github.com/"))
        .unwrap_or(s);
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = rest.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err("Use a GitHub link like https://github.com/owner/repo".into());
    };
    let ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && !p.starts_with('.')
            && !p.starts_with('-')
            && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if !ok(owner) || !ok(name) || s.contains("://") && !s.starts_with("https://github.com/") {
        return Err("Only public github.com repositories over https are supported".into());
    }
    Ok((owner.to_string(), name.to_string()))
}

const MANAGED: &str = "github-repos";

fn key(owner: &str, name: &str) -> String {
    format!("{owner}__{name}").to_ascii_lowercase()
}

fn commit_id(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn current(base: &Path) -> Option<(PathBuf, String)> {
    let commit = fs::read_to_string(base.join("current")).ok()?;
    if !commit_id(&commit) {
        return None;
    }
    let path = base.join(&commit);
    (fs::symlink_metadata(&path).ok()?.is_dir() && fs::symlink_metadata(path.join(".git")).ok()?.is_dir())
        .then_some((path, commit))
}

pub(crate) fn checkout(data: &Path, owner: &str, name: &str) -> Option<PathBuf> {
    current(&data.join(MANAGED).join(key(owner, name))).map(|(path, _)| path)
        .or_else(|| {
            let legacy = data.join("repos").join(format!("{owner}__{name}"));
            fs::symlink_metadata(legacy.join(".git")).ok()?.is_dir().then_some(legacy)
        })
}

fn run_git(args: &[&str], dir: Option<&Path>) -> Result<String, String> {
    let mut cmd = Command::new("git");
    if let Some(d) = dir {
        cmd.arg("-C").arg(d);
    } else {
        cmd.current_dir(std::env::temp_dir());
    }
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().to_ascii_uppercase().starts_with("GIT_")) {
        cmd.env_remove(name);
    }
    cmd.args([
        "-c", "core.hooksPath=/dev/null",
        "-c", "core.symlinks=false",
        "-c", "protocol.allow=never",
        "-c", "protocol.https.allow=always",
        "-c", "http.followRedirects=false",
        "-c", "submodule.recurse=false",
        "-c", "credential.helper=",
    ])
    .args(args)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GCM_INTERACTIVE", "never")
    .env("GIT_LFS_SKIP_SMUDGE", "1")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "");
    let limits = one_shot::Limits { time: CLONE_TIMEOUT, keep: one_shot::ANSWER, stop: None };
    let out = one_shot::run_blocking(cmd, limits).map_err(|e| format!("git not available: {e}"))?;
    match out.end {
        End::Exited(status) if status.success() => Ok(out.stdout.text().trim().to_string()),
        End::Exited(_) => Err(crate::redact::scrub(out.stderr.text().lines().last().unwrap_or("git failed"))),
        End::TooMuch => Err("git printed far too much and was stopped".into()),
        End::OutOfTime | End::Stopped => Err("git took longer than 2 minutes and was stopped".into()),
    }
}

fn remote_commit(output: &str) -> Result<&str, String> {
    output.lines()
        .find_map(|line| line.strip_suffix("\tHEAD").filter(|id| commit_id(id)))
        .ok_or_else(|| "GitHub has no readable default branch for this repository.".into())
}

fn refresh(data: &Path, owner: &str, name: &str, allowed: impl Fn() -> bool) -> Result<Option<(PathBuf, String, bool)>, String> {
    if !allowed() {
        return Ok(None);
    }
    let slug = format!("{owner}/{name}");
    if !crate::update_source::valid(&slug) {
        return Err("Use a public GitHub repository link.".into());
    }
    let base = data.join(MANAGED).join(key(owner, name));
    fs::create_dir_all(&base).map_err(|error| error.to_string())?;
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(base.join("refresh.lock")).map_err(|error| error.to_string())?;
    lock.lock().map_err(|error| error.to_string())?;
    if !allowed() {
        return Ok(None);
    }
    let remote = format!("https://github.com/{slug}.git");
    let head = run_git(&["ls-remote", "--exit-code", "--", &remote, "HEAD"], None)?;
    let commit = remote_commit(&head)?;
    if let Some((path, installed)) = current(&base).filter(|(_, installed)| installed == commit) {
        return Ok(Some((path, installed, false)));
    }
    let temporary = base.join(format!(".staging-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        run_git(
            &["clone", "--depth", "1", "--single-branch", "--no-recurse-submodules", "--template=", "--", &remote, temporary.to_str().ok_or("The data folder path is not UTF-8.")?],
            None,
        )?;
        // The branch can move during the download. Record the commit that was actually checked out.
        let checked_out = run_git(&["rev-parse", "--verify", "HEAD"], Some(&temporary))?;
        if !commit_id(&checked_out) {
            return Err("The downloaded repository has no valid commit.".into());
        }
        if !allowed() {
            return Ok(None);
        }
        publish_snapshot(&base, &temporary, &checked_out).map(|(path, id)| Some((path, id, true)))
    })();
    let _ = fs::remove_dir_all(&temporary);
    result
}

fn publish_snapshot(base: &Path, staged: &Path, commit: &str) -> Result<(PathBuf, String), String> {
    if !commit_id(commit) || !fs::symlink_metadata(staged.join(".git")).is_ok_and(|metadata| metadata.is_dir()) {
        return Err("The downloaded repository is incomplete.".into());
    }
    let snapshot = base.join(commit);
    if !snapshot.exists() {
        fs::rename(staged, &snapshot).map_err(|error| error.to_string())?;
    }
    if !fs::symlink_metadata(&snapshot).is_ok_and(|metadata| metadata.is_dir())
        || !fs::symlink_metadata(snapshot.join(".git")).is_ok_and(|metadata| metadata.is_dir()) {
        return Err("The managed snapshot folder is incomplete.".into());
    }
    crate::store::write_synced_with(&base.join("current"), commit.as_bytes(), crate::store::rename_into_place)
        .map_err(|error| error.to_string())?;
    Ok((snapshot, commit.to_owned()))
}

/// Download and inspect an app-owned snapshot. Project worktrees and older snapshots are separate.
pub fn ingest(data: &Path, url: &str) -> Result<RepoReport, String> {
    let (owner, name) = parse_github(url)?;
    let (path, commit, _) = refresh(data, &owner, &name, || true)?.ok_or("The repository was not downloaded.")?;
    let mut report = inspect(&path);
    report.slug = format!("{owner}/{name}");
    report.commit = Some(commit[..12].to_owned());
    Ok(report)
}

pub(crate) fn followed(data: &Path) -> Vec<(String, String)> {
    let mut repos = std::collections::BTreeMap::new();
    for folder in ["repos", MANAGED] {
        for entry in fs::read_dir(data.join(folder)).into_iter().flatten().flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let filename = entry.file_name();
            let Some((owner, name)) = filename.to_str().and_then(|value| value.split_once("__")) else { continue };
            let slug = format!("{owner}/{name}");
            if !crate::update_source::valid(&slug) {
                continue;
            }
            let path = entry.path();
            let tracked = if folder == MANAGED {
                current(&path).is_some()
            } else {
                // Old inspector clones used a flat folder. Require the matching, literal origin.
                let config = path.join(".git/config");
                config.to_str().and_then(|config| run_git(&["config", "--no-includes", "--file", config, "--get", "remote.origin.url"], None).ok())
                    .is_some_and(|origin| origin.eq_ignore_ascii_case(&format!("https://github.com/{slug}.git")))
            };
            if tracked {
                repos.insert(slug.to_ascii_lowercase(), (owner.to_owned(), name.to_owned()));
            }
        }
    }
    repos.into_values().collect()
}

pub(crate) fn refresh_followed(data: &Path, owner: &str, name: &str, allowed: impl Fn() -> bool) -> Result<bool, String> {
    refresh(data, owner, name, allowed).map(|snapshot| snapshot.is_some_and(|(_, _, changed)| changed))
}

fn language(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "Rust",
        "ts" | "tsx" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "py" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "c" | "h" => "C",
        "cc" | "cpp" | "cxx" | "hpp" => "C++",
        "cs" => "C#",
        "rb" => "Ruby",
        "php" => "PHP",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" => "PowerShell",
        "html" | "htm" => "HTML",
        "css" | "scss" | "sass" => "CSS",
        "md" => "Markdown",
        "lua" => "Lua",
        "dart" => "Dart",
        "zig" => "Zig",
        _ => return None,
    })
}

const BUILD_FILES: &[&str] = &[
    "package.json", "Cargo.toml", "go.mod", "pyproject.toml", "setup.py", "requirements.txt",
    "Makefile", "CMakeLists.txt", "build.gradle", "build.gradle.kts", "pom.xml", "Gemfile",
    "composer.json", "Dockerfile", "docker-compose.yml", "build.rs", "Package.swift",
];

const BINARY_EXTS: &[&str] = &["exe", "dll", "so", "dylib", "bin", "msi", "dmg", "pkg", "jar", "deb", "rpm"];

/// Read-only walk. Never follows symlinks.
pub fn inspect(root: &Path) -> RepoReport {
    let mut r = RepoReport { path: root.to_string_lossy().to_string(), ..Default::default() };
    let mut langs: HashMap<&'static str, (u32, u64)> = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let fname = e.file_name().to_string_lossy().to_string();
            if ft.is_symlink() {
                r.risks.push(format!("Symlink: {rel}"));
                continue;
            }
            if ft.is_dir() {
                if fname == ".git" || fname == "node_modules" {
                    continue;
                }
                if rel == ".github/workflows" {
                    r.risks.push("GitHub Actions workflows (.github/workflows) run code in CI".into());
                }
                stack.push(path);
                continue;
            }
            if r.files as usize >= MAX_FILES {
                r.truncated = true;
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            r.files += 1;
            r.bytes += size;
            let ext = Path::new(&fname)
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if let Some(l) = language(&ext) {
                let c = langs.entry(l).or_default();
                c.0 += 1;
                c.1 += size;
            }
            let depth = rel.matches('/').count();
            if depth == 0 {
                let upper = fname.to_ascii_uppercase();
                if r.license.is_none() && (upper.starts_with("LICENSE") || upper.starts_with("LICENCE") || upper.starts_with("COPYING")) {
                    r.license = Some(license_name(&path).unwrap_or_else(|| fname.clone()));
                }
            }
            if depth <= 1 && BUILD_FILES.contains(&fname.as_str()) {
                r.build_files.push(rel.clone());
                if fname == "package.json" {
                    risky_npm_scripts(&path, &rel, &mut r.risks);
                }
                if fname == "setup.py" || fname == "build.rs" {
                    r.risks.push(format!("{rel} runs code at build/install time"));
                }
            }
            if BINARY_EXTS.contains(&ext.as_str()) {
                r.risks.push(format!("Prebuilt binary: {rel}"));
            }
            if size > 50 * 1024 * 1024 {
                r.risks.push(format!("Very large file ({} MB): {rel}", size / (1024 * 1024)));
            }
        }
    }
    let mut l: Vec<LangCount> = langs
        .into_iter()
        .map(|(k, (f, b))| LangCount { language: k.to_string(), files: f, bytes: b })
        .collect();
    l.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.language.cmp(&b.language)));
    r.languages = l;
    r.build_files.sort();
    r.risks.sort();
    r.risks.truncate(50);
    r
}

fn small_read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.len() <= 256 * 1024).then(|| std::fs::read_to_string(path).ok()).flatten()
}

pub(crate) fn license_name(path: &Path) -> Option<String> {
    let text = small_read(path)?;
    let head: String = text.chars().take(2000).collect();
    for (needle, name) in [
        ("MIT License", "MIT"),
        ("Apache License", "Apache-2.0"),
        ("GNU AFFERO GENERAL PUBLIC LICENSE", "AGPL"),
        ("GNU LESSER GENERAL PUBLIC LICENSE", "LGPL"),
        ("GNU GENERAL PUBLIC LICENSE", "GPL"),
        ("Mozilla Public License", "MPL-2.0"),
        ("BSD 3-Clause", "BSD-3-Clause"),
        ("BSD 2-Clause", "BSD-2-Clause"),
        ("The Unlicense", "Unlicense"),
        ("ISC License", "ISC"),
    ] {
        if head.contains(needle) {
            return Some(name.to_string());
        }
    }
    None
}

fn risky_npm_scripts(path: &Path, rel: &str, risks: &mut Vec<String>) {
    let Some(text) = small_read(path) else { return };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    if let Some(scripts) = json.get("scripts").and_then(|s| s.as_object()) {
        for hook in ["preinstall", "install", "postinstall", "prepare"] {
            if scripts.contains_key(hook) {
                risks.push(format!("{rel} has an npm \"{hook}\" script that runs on install"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_github_https_links() {
        assert_eq!(parse_github("https://github.com/a-b/c.d.git").unwrap(), ("a-b".into(), "c.d".into()));
        assert_eq!(parse_github("owner/repo/").unwrap(), ("owner".into(), "repo".into()));
        assert!(parse_github("http://github.com/a/b").is_err());
        assert!(parse_github("https://evil.com/a/b").is_err());
        assert!(parse_github("file:///etc/a/b").is_err());
        assert!(parse_github("https://github.com/../b").is_err());
        assert!(parse_github("https://github.com/a/b/tree/main").is_err());
        assert!(parse_github("https://github.com/-a/b").is_err());
    }

    #[test]
    fn incomplete_downloads_leave_the_current_snapshot_available() {
        let data = crate::test_support::temp("github-snapshot");
        let managed = data.0.join(MANAGED).join("octo__cat");
        let download = managed.join(".staging-test");
        let first = "1".repeat(40);
        let second = "2".repeat(40);
        fs::create_dir_all(download.join(".git")).unwrap();
        let (original, _) = publish_snapshot(&managed, &download, &first).unwrap();
        assert!(publish_snapshot(&managed, &download, &second).is_err());
        assert_eq!(checkout(&data.0, "Octo", "cat"), Some(original.clone()));
        fs::create_dir_all(download.join(".git")).unwrap();
        let (updated, _) = publish_snapshot(&managed, &download, &second).unwrap();
        assert_eq!(checkout(&data.0, "octo", "cat"), Some(updated));
        assert!(original.is_dir());
        assert_eq!(remote_commit(&format!("{second}\tHEAD")).unwrap(), second);
        assert!(remote_commit("missing\tHEAD").is_err());
    }

    #[test]
    fn inspects_languages_licence_build_files_and_risks() {
        let dir = std::env::temp_dir().join(format!("consilium-repo-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".github/workflows")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join("index.ts"), "export {}").unwrap();
        std::fs::write(dir.join("LICENSE"), "MIT License\n...").unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        std::fs::write(dir.join("package.json"), r#"{"scripts":{"postinstall":"node x.js"}}"#).unwrap();
        std::fs::write(dir.join("tool.exe"), "MZ").unwrap();
        let r = inspect(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(r.files, 6);
        assert_eq!(r.license.as_deref(), Some("MIT"));
        assert_eq!(r.build_files, vec!["Cargo.toml", "package.json"]);
        assert!(r.languages.iter().any(|l| l.language == "Rust"));
        assert!(r.risks.iter().any(|x| x.contains("postinstall")));
        assert!(r.risks.iter().any(|x| x.contains("tool.exe")));
        assert!(r.risks.iter().any(|x| x.contains("workflows")));
    }
}
