//! Reads a folder and works out what its files lead to. Nothing is run, no link is followed, and
//! nothing outside the folder is opened: it walks, reads text and looks for the lines with which
//! each language names another file or a package.
//!
//! It goes by the text of a file, not by a compiler. A name that is put together while a program
//! runs is not seen, and a language whose lines it does not know is counted and named as such.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// A project larger than this is mapped as far as this goes, and the map says so.
const MAX_FILES: usize = 4_000;
pub(super) const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_ALL_BYTES: u64 = 48 * 1024 * 1024;
const MAX_TIME: Duration = Duration::from_secs(20);
const MAX_DEPTH: usize = 24;

/// Folders that hold what a tool made or fetched, not what somebody wrote here.
const NOT_WRITTEN_HERE: &[&str] = &[
    "node_modules", "target", "dist", "build", "out", "vendor", "venv", "__pycache__", "coverage", "bower_components", "Pods", "DerivedData",
    "obj", "site-packages", "third_party", "reassembled",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FileFact {
    pub path: String,
    pub language: String,
    pub bytes: u64,
    pub lines: u32,
    /// The first half of its SHA-256: enough to see that a file is another one than it was.
    pub hash: String,
    /// Other files of the same folder it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    /// Packages from outside it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
    /// Neighbours it names that are not there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Files it names that are there and are not in the map: a picture, a file that is too large.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beside: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// npm, cargo, pip, go, gem or composer.
    pub kind: String,
    /// Needed to build or test it, not to run it.
    pub dev: bool,
    /// The file that asks for it.
    pub manifest: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Command {
    pub name: String,
    pub run: String,
    pub from: String,
}

/// What was passed over, so that the map does not look more complete than it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Skipped {
    /// Files whose names say that they hold a secret. They are never opened.
    pub secret: u32,
    pub too_big: u32,
    pub not_text: u32,
    pub links: u32,
    /// Folders passed over because of their name, such as node_modules or build.
    #[serde(default)]
    pub folders: Vec<String>,
    /// The limit that ended the walk early, if one did.
    pub stopped: Option<String>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<FileFact>,
    pub packages: Vec<Package>,
    pub commands: Vec<Command>,
    pub skipped: Skipped,
}

pub fn language(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "rs" => "Rust",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "vue" => "Vue",
        "svelte" => "Svelte",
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
        "lua" => "Lua",
        "dart" => "Dart",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" | "psm1" => "PowerShell",
        "html" | "htm" => "HTML",
        "css" | "scss" | "sass" | "less" => "CSS",
        "sql" => "SQL",
        "md" | "rst" | "txt" | "adoc" => "Text",
        "json" | "toml" | "yaml" | "yml" | "ini" | "cfg" | "xml" | "lock" => "Settings",
        _ if matches!(name, "Makefile" | "Dockerfile" | "Gemfile" | "Procfile" | "go.mod") => "Settings",
        _ if name.to_ascii_uppercase().starts_with("LICEN") => "Text",
        _ => "",
    }
}

/// Languages whose lines are read for what they lead to. The map names the others.
pub fn is_followed(language: &str) -> bool {
    matches!(language, "Rust" | "TypeScript" | "JavaScript" | "Vue" | "Svelte" | "Python" | "Go" | "Java" | "Kotlin" | "C" | "C++" | "Ruby" | "PHP" | "Dart" | "Lua" | "Shell" | "PowerShell" | "HTML" | "CSS")
}

/// A name that says a file holds a password or a key. Such a file is counted and never opened.
pub fn is_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let ending = [".pem", ".key", ".p12", ".pfx", ".p8", ".jks", ".keystore", ".kdbx", ".ppk", ".private", ".mobileprovision"];
    (name.starts_with(".env") && !name.ends_with(".example") && !name.ends_with(".sample")) || ending.iter().any(|end| name.ends_with(end))
        || ["id_rsa", "id_ed25519", "id_ecdsa", ".netrc", ".npmrc", ".pypirc", "auth.json", "api-keys.json"].contains(&name.as_str())
        || (name.starts_with("credentials") && name.ends_with(".json")) || (name.starts_with("secrets.") || name == "secrets")
}

/// One line of plain text out of what a project says: a name in it can hold line breaks, and a line
/// of its own could mean something to whoever reads the chat.
pub fn plain(text: &str, most: usize) -> String {
    text.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202A}'..='\u{202E}') { ' ' } else { c }).take(most).collect::<String>().trim().to_string()
}

pub fn hash(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// Everything in `root`, with what each file leads to.
pub fn folder(root: &Path) -> Result<Scan, String> {
    let mut found = walk(root)?;
    let mut scan = Scan { skipped: std::mem::take(&mut found.skipped), ..Scan::default() };
    for (path, text) in &found.texts {
        read_manifest(path, text, &mut scan);
    }
    scan.packages.sort_by(|a, b| (&a.kind, &a.name, a.dev, &a.manifest).cmp(&(&b.kind, &b.name, b.dev, &b.manifest)));
    scan.packages.dedup_by(|a, b| a.kind == b.kind && a.name == b.name && a.manifest == b.manifest);
    let known = Known::new(&found.texts, &found.others, &scan.packages);
    for (path, text) in &found.texts {
        let mut fact = FileFact {
            path: path.clone(), language: language(path).into(), bytes: text.len() as u64,
            lines: text.lines().count() as u32, hash: hash(text.as_bytes()), ..FileFact::default()
        };
        let mut leads = Leads::default();
        if is_followed(&fact.language) {
            known.follow(path, &fact.language, text, &mut leads);
        }
        leads.files.remove(path);
        fact.uses = leads.files.into_iter().collect();
        fact.packages = leads.packages.into_iter().map(|name| plain(&name, 120)).filter(|name| !name.is_empty()).collect();
        fact.beside = leads.beside.into_iter().collect();
        fact.missing = leads.missing.into_iter().map(|name| plain(&name, 160)).collect();
        scan.files.push(fact);
    }
    Ok(scan)
}

#[derive(Default)]
struct Walked {
    texts: BTreeMap<String, String>,
    /// Files that are there and were not read, so that a file that names one is not told it is missing.
    others: BTreeSet<String>,
    skipped: Skipped,
}

/// So many files that are not read are remembered by name.
const MAX_OTHERS: usize = 20_000;

fn walk(root: &Path) -> Result<Walked, String> {
    let started = Instant::now();
    let mut out = Walked::default();
    let mut read = 0u64;
    // By name and one folder level after the other, so that a stopped walk has the top of the
    // project, and the same folder always gives the same map.
    let mut folders = std::collections::VecDeque::from([(root.to_path_buf(), 0usize)]);
    std::fs::read_dir(root).map_err(|e| format!("The folder could not be read: {e}"))?;
    while let Some((dir, depth)) = folders.pop_front() {
        // A folder tree without a single text would never reach the check below.
        if started.elapsed() > MAX_TIME {
            out.skipped.stopped = Some(format!("{} seconds", MAX_TIME.as_secs()));
            return Ok(out);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = || entry.path().strip_prefix(root).unwrap_or(&entry.path()).to_string_lossy().replace('\\', "/");
            let beside = |out: &mut Walked| if out.others.len() < MAX_OTHERS { out.others.insert(rel()); };
            if kind.is_symlink() {
                beside(&mut out);
                out.skipped.links += 1;
                continue;
            }
            if kind.is_dir() {
                if name.chars().any(char::is_control) || name.starts_with('.') {
                    continue;
                }
                if NOT_WRITTEN_HERE.contains(&name.as_str()) {
                    if !out.skipped.folders.contains(&name) { out.skipped.folders.push(name); }
                } else if depth < MAX_DEPTH {
                    folders.push_back((entry.path(), depth + 1));
                } else {
                    out.skipped.stopped = Some(format!("{MAX_DEPTH} folders deep"));
                }
                continue;
            }
            if name.chars().any(char::is_control) {
                out.skipped.not_text += 1;
                continue;
            }
            if is_secret(&name) {
                beside(&mut out);
                out.skipped.secret += 1;
                continue;
            }
            if !kind.is_file() || name.starts_with('.') {
                continue;
            }
            if language(&name).is_empty() {
                beside(&mut out);
                out.skipped.not_text += 1;
                continue;
            }
            let stopped = if out.texts.len() >= MAX_FILES {
                Some(format!("{MAX_FILES} files"))
            } else if read >= MAX_ALL_BYTES {
                Some(format!("{} MB of text", MAX_ALL_BYTES / (1024 * 1024)))
            } else if started.elapsed() > MAX_TIME {
                Some(format!("{} seconds", MAX_TIME.as_secs()))
            } else {
                None
            };
            if stopped.is_some() {
                out.skipped.stopped = stopped;
                return Ok(out);
            }
            if entry.metadata().map_or(true, |meta| meta.len() > MAX_FILE_BYTES) {
                beside(&mut out);
                out.skipped.too_big += 1;
                continue;
            }
            let path = entry.path();
            let Some(text) = std::fs::read(&path).ok().filter(|bytes| !bytes.contains(&0)).and_then(|bytes| String::from_utf8(bytes).ok()) else {
                beside(&mut out);
                out.skipped.not_text += 1;
                continue;
            };
            read += text.len() as u64;
            out.texts.insert(rel(), text);
        }
    }
    Ok(out)
}

// ---- What a project asks for, and what can be run in it ----

fn read_manifest(path: &str, text: &str, scan: &mut Scan) {
    match path.rsplit('/').next().unwrap_or(path) {
        "package.json" => npm(path, text, scan),
        "Cargo.toml" => cargo(path, text, scan),
        "pyproject.toml" => pyproject(path, text, scan),
        "go.mod" => go_mod(path, text, scan),
        "Gemfile" => {
            static GEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*gem\s+['"]([^'"]+)['"](?:\s*,\s*['"]([^'"]+)['"])?"#).expect("a fixed pattern"));
            for found in GEM.captures_iter(text) {
                package(scan, path, "gem", &found[1], found.get(2).map_or("", |v| v.as_str()), false);
            }
        }
        "composer.json" => {
            let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
            for (field, dev) in [("require", false), ("require-dev", true)] {
                for (name, version) in json[field].as_object().into_iter().flatten().filter(|(name, _)| name.contains('/')) {
                    package(scan, path, "composer", name, version.as_str().unwrap_or(""), dev);
                }
            }
        }
        "Makefile" => {
            static TARGET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^([A-Za-z0-9][A-Za-z0-9_-]*)\s*:(?:[^=]|$)").expect("a fixed pattern"));
            for found in TARGET.captures_iter(text) {
                command(scan, path, &found[1], &format!("make {}", &found[1]));
            }
        }
        name if name.starts_with("requirements") && name.ends_with(".txt") => {
            for line in text.lines() {
                if let Some((name, version)) = requirement(line) {
                    package(scan, path, "pip", &name, &version, path.contains("dev") || path.contains("test"));
                }
            }
        }
        _ => {}
    }
}

fn package(scan: &mut Scan, manifest: &str, kind: &str, name: &str, version: &str, dev: bool) {
    scan.packages.push(Package {
        // An address of a package can hold a token too.
        name: plain(name, 120), version: plain(&crate::redact::scrub(&without_login(version)), 80), kind: kind.into(), dev, manifest: manifest.into(),
    });
}

/// An address without the name and password in it.
fn without_login(text: &str) -> String {
    static LOGIN: LazyLock<Regex> = LazyLock::new(|| pattern(r"://[^/@\s]+@"));
    LOGIN.replace_all(text, "://").into_owned()
}

fn command(scan: &mut Scan, from: &str, name: &str, run: &str) {
    if scan.commands.len() < 200 && !scan.commands.iter().any(|known| known.from == from && known.name == plain(name, 80)) {
        // A script can hold a token that somebody pasted into it.
        scan.commands.push(Command { name: plain(name, 80), run: plain(&crate::redact::scrub(&without_login(run)), 300), from: from.into() });
    }
}

fn npm(path: &str, text: &str, scan: &mut Scan) {
    let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    for (field, dev) in [("dependencies", false), ("peerDependencies", false), ("optionalDependencies", false), ("devDependencies", true)] {
        for (name, version) in json[field].as_object().into_iter().flatten() {
            package(scan, path, "npm", name, version.as_str().unwrap_or(""), dev);
        }
    }
    for (name, run) in json["scripts"].as_object().into_iter().flatten() {
        command(scan, path, name, run.as_str().unwrap_or(""));
    }
    match &json["bin"] {
        serde_json::Value::String(file) => command(scan, path, json["name"].as_str().unwrap_or("bin"), &format!("node {file}")),
        serde_json::Value::Object(bins) => for (name, file) in bins {
            command(scan, path, name, &format!("node {}", file.as_str().unwrap_or("")));
        },
        _ => {}
    }
}

/// The lines of a TOML file with the table each stands in. Enough for a list of dependencies; a
/// value that spans lines is joined to one.
fn toml_lines(text: &str) -> Vec<(String, String, String)> {
    let mut table = String::new();
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut open: Option<(String, String)> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some((key, value)) = &mut open {
            value.push(' ');
            value.push_str(line);
            if value.matches('[').count() <= value.matches(']').count() {
                out.push((table.clone(), key.clone(), value.clone()));
                open = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            table = line.trim_matches(['[', ']', ' ']).trim().to_string();
            out.push((table.clone(), String::new(), String::new()));
        } else if let Some((key, value)) = line.split_once('=') {
            let (key, value) = (key.trim().trim_matches('"').to_string(), value.trim().to_string());
            if value.starts_with('[') && value.matches('[').count() > value.matches(']').count() {
                open = Some((key, value));
            } else {
                out.push((table.clone(), key, value));
            }
        }
    }
    out
}

fn quoted(text: &str) -> Vec<String> {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]*)"|'([^']*)'"#).expect("a fixed pattern"));
    QUOTED.captures_iter(text).filter_map(|found| found.get(1).or(found.get(2))).map(|found| found.as_str().to_string()).collect()
}

fn cargo(path: &str, text: &str, scan: &mut Scan) {
    let mut package_name = String::new();
    for (table, key, value) in toml_lines(text) {
        let version = || {
            if value.starts_with('{') {
                static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:version|path|git)\s*=\s*"([^"]*)""#).expect("a fixed pattern"));
                VERSION.captures(&value).map(|found| found[1].to_string()).unwrap_or_default()
            } else {
                quoted(&value).into_iter().next().unwrap_or_default()
            }
        };
        if table == "package" && key == "name" {
            package_name = quoted(&value).into_iter().next().unwrap_or_default();
        } else if table == "bin" && key == "name" {
            if let Some(name) = quoted(&value).into_iter().next() {
                command(scan, path, &name, &format!("cargo run --bin {name}"));
            }
        } else if let Some(section) = table.rsplit('.').next().filter(|section| section.ends_with("dependencies") && !key.is_empty()) {
            // `serde.workspace = true` asks for serde.
            package(scan, path, "cargo", key.split('.').next().unwrap_or(&key), &version(), section != "dependencies");
        } else if let Some((before, name)) = table.rsplit_once('.').filter(|(before, _)| key.is_empty() && before.ends_with("dependencies")) {
            package(scan, path, "cargo", name, "", !before.ends_with("dependencies") || before.contains("dev-") || before.contains("build-"));
        }
    }
    if !package_name.is_empty() {
        command(scan, path, &package_name, "cargo run");
    }
}

fn requirement(line: &str) -> Option<(String, String)> {
    let line = line.split('#').next().unwrap_or("").split(';').next().unwrap_or("").trim();
    if line.is_empty() || line.starts_with('-') || line.contains("://") {
        return None;
    }
    let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c))).unwrap_or(line.len());
    let rest = line[end..].trim();
    let rest = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')).map_or(rest, |(_, rest)| rest);
    (end > 0).then(|| (line[..end].to_string(), rest.trim().to_string()))
}

fn pyproject(path: &str, text: &str, scan: &mut Scan) {
    for (table, key, value) in toml_lines(text) {
        match (table.as_str(), key.as_str()) {
            ("project", "dependencies") => for item in quoted(&value) {
                if let Some((name, version)) = requirement(&item) { package(scan, path, "pip", &name, &version, false); }
            },
            ("project.optional-dependencies" | "dependency-groups", key) if !key.is_empty() => for item in quoted(&value) {
                if let Some((name, version)) = requirement(&item) { package(scan, path, "pip", &name, &version, true); }
            },
            ("tool.poetry.dependencies", key) if !key.is_empty() && key != "python" => package(scan, path, "pip", key, quoted(&value).first().map_or("", String::as_str), false),
            ("project.scripts" | "tool.poetry.scripts", key) if !key.is_empty() => command(scan, path, key, quoted(&value).first().map_or("", String::as_str)),
            _ => {}
        }
    }
}

fn go_mod(path: &str, text: &str, scan: &mut Scan) {
    static NEED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*(?:require\s+)?([a-z0-9.-]+\.[a-z]+/[^\s]+)\s+(v[^\s]+)").expect("a fixed pattern"));
    for found in NEED.captures_iter(text) {
        package(scan, path, "go", &found[1], &found[2], false);
    }
}

// ---- What a file leads to ----

#[derive(Default)]
struct Leads {
    files: BTreeSet<String>,
    packages: BTreeSet<String>,
    missing: BTreeSet<String>,
    beside: BTreeSet<String>,
}

/// `a/b/../c` as `a/c`. None when it leaves the folder.
fn joined(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => { parts.pop()?; }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The deepest entry of `roots` that `path` is in, by the folder it stands for.
fn nearest<'a, T>(roots: &'a BTreeMap<String, T>, path: &str) -> Option<(&'a str, &'a T)> {
    roots.iter().filter(|(root, _)| root.is_empty() || path.strip_prefix(root.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .max_by_key(|(root, _)| root.len()).map(|(root, value)| (root.as_str(), value))
}

struct Known<'a> {
    texts: &'a BTreeMap<String, String>,
    others: &'a BTreeSet<String>,
    /// Folders that hold a Cargo.toml, with the names of its dependencies as code writes them.
    crates: BTreeMap<String, HashMap<String, String>>,
    /// Folders that hold a go.mod, with the module's own name.
    go: BTreeMap<String, String>,
    go_packages: Vec<String>,
    pip: HashMap<String, String>,
    /// `paths` of a tsconfig: the folder it stands in, what the name starts with, where it leads.
    aliases: Vec<(String, String, String)>,
    /// The last word of a path to the paths that end in it.
    by_name: HashMap<&'a str, Vec<&'a str>>,
}

const SCRIPT_ENDINGS: &[&str] = &["", ".ts", ".tsx", ".mts", ".js", ".jsx", ".mjs", ".cjs", ".d.ts", ".d.mts", ".json", ".css", ".vue", ".svelte",
    "/index.ts", "/index.tsx", "/index.js", "/index.jsx", "/index.mjs"];

fn pattern(text: &'static str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

static SCRIPT: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?:(?:^|[;\n}])\s*(?:import|export)\b[^'"`;]*?\bfrom\s*|(?:^|[;\n}])\s*import\s*|\brequire\(\s*|\bimport\(\s*|new URL\(\s*)['"]([^'"\n]+)['"]"#));
static RUST_MOD: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)(?:^\s*#\[path\s*=\s*"([^"]+)"\]\s*(?:\n\s*#\[[^\n]*\]\s*)*)?^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([a-z_][a-z0-9_]*)\s*;"#));
static RUST_CRATE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\bcrate::((?:[a-z_][a-z0-9_]*::)*)(?:([a-z_][a-z0-9_]*)|\{([^}]*)\})?"));
static RUST_WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b([a-z_][a-z0-9_]*)::"));
static RUST_INCLUDE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\binclude(?:_str|_bytes)?!\(\s*"([^"]+)"\s*\)"#));
static PY_FROM: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*from\s+(\.*)([A-Za-z_][\w.]*)?\s+import\s+(\([^)]*\)|[^\n]+)"));
static PY_IMPORT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*import\s+([A-Za-z_][\w., \t]*)"));
static GO_ONE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)^\s*import\s+(?:[\w.]+\s+)?"([^"]+)""#));
static GO_MANY: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?ms)^\s*import\s*\((.*?)^\s*\)"));
static JAVA: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*import\s+(?:static\s+)?([\w.]+)"));
static C_NEAR: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)^\s*#\s*include\s*"([^"]+)""#));
static RUBY: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)^\s*require(_relative)?\s*\(?['"]([^'"]+)['"]"#));
static PHP: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\b(?:require|include)(?:_once)?\s*\(?\s*(?:__DIR__\s*\.\s*)?['"]([^'"]+)['"]"#));
static DART: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)^\s*(?:import|export|part)\s+['"]([^'"]+)['"]"#));
static LUA: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\brequire\s*\(?\s*['"]([\w./-]+)['"]"#));
static SHELL: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)(?:^|[;&|]\s*)\s*(?:source|\.|bash|sh|node|python3?|&)\s+["']?(?:\$\{?[A-Za-z_]+\}?/|\$\([^)]*\)/|\$PSScriptRoot[/\\])?([\w./\\-]+\.(?:sh|bash|mjs|cjs|js|py|ps1))\b"#));
static MARKUP: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?i)<(?:script|link|img|iframe|source)\b[^>]*?\b(?:src|href)\s*=\s*["']([^"'#?]+)["'?#]"#));
static STYLE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"@(?:import|use|forward)\s+(?:url\()?\s*["']([^"']+)["']"#));

/// The text without lines that are only a comment, so that an example in one is no link.
fn without_comments(text: &str, hash_comments: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let start = line.trim_start();
        let comment = if hash_comments { start.starts_with('#') } else { start.starts_with("//") || start.starts_with("/*") || start.starts_with("* ") || start == "*" };
        if !comment {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

const PY_STANDARD: &str = " __future__ abc argparse array ast asyncio atexit base64 bdb binascii bisect builtins bz2 calendar cmath cmd code codecs collections colorsys compileall concurrent configparser contextlib contextvars copy copyreg csv ctypes curses dataclasses datetime decimal difflib dis doctest email encodings enum errno faulthandler fcntl filecmp fileinput fnmatch fractions ftplib functools gc getopt getpass gettext glob graphlib grp gzip hashlib heapq hmac html http imaplib importlib inspect io ipaddress itertools json keyword linecache locale logging lzma mailbox marshal math mimetypes mmap modulefinder msvcrt multiprocessing netrc ntpath numbers opcode operator optparse os pathlib pdb pickle pickletools pkgutil platform plistlib poplib posix posixpath pprint profile pstats pty pwd py_compile pyclbr pydoc queue quopri random re readline reprlib resource rlcompleter runpy sched secrets select selectors shelve shlex shutil signal site smtplib socket socketserver sqlite3 ssl stat statistics string stringprep struct subprocess symtable sys sysconfig syslog tabnanny tarfile tempfile termios test textwrap threading time timeit tkinter token tokenize tomllib trace traceback tracemalloc tty turtle types typing unicodedata unittest urllib uuid venv warnings wave weakref webbrowser winreg winsound wsgiref xml xmlrpc zipapp zipfile zipimport zlib zoneinfo ";

const NODE_STANDARD: &str = " assert async_hooks buffer child_process cluster console constants crypto dgram diagnostics_channel dns domain events fs http http2 https inspector module net os path perf_hooks process punycode querystring readline repl stream string_decoder sys timers tls trace_events tty url util v8 vm wasi worker_threads zlib ";

impl<'a> Known<'a> {
    fn new(texts: &'a BTreeMap<String, String>, others: &'a BTreeSet<String>, packages: &[Package]) -> Self {
        let mut known = Known {
            texts, others, crates: BTreeMap::new(), go: BTreeMap::new(), go_packages: Vec::new(), pip: HashMap::new(), aliases: Vec::new(), by_name: HashMap::new(),
        };
        for (path, text) in texts {
            let dir = folder_of(path).to_string();
            let name = path.rsplit('/').next().unwrap_or(path);
            known.by_name.entry(name).or_default().push(path);
            match name {
                "Cargo.toml" => { known.crates.entry(dir).or_default(); }
                "go.mod" => if let Some(module) = text.lines().find_map(|line| line.trim().strip_prefix("module ")) {
                    known.go.insert(dir, module.trim().to_string());
                },
                "tsconfig.json" | "jsconfig.json" => known.read_aliases(&dir, text),
                _ => {}
            }
        }
        for package in packages {
            match package.kind.as_str() {
                "cargo" => { known.crates.entry(folder_of(&package.manifest).to_string()).or_default().insert(package.name.replace('-', "_"), package.name.clone()); }
                "go" => known.go_packages.push(package.name.clone()),
                "pip" => { known.pip.insert(package.name.to_ascii_lowercase().replace(['-', '.'], "_"), package.name.clone()); }
                _ => {}
            }
        }
        known
    }

    fn read_aliases(&mut self, dir: &str, text: &str) {
        let bare: String = text.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&bare) else { return };
        let options = &json["compilerOptions"];
        let base = joined(dir, options["baseUrl"].as_str().unwrap_or(".")).unwrap_or_default();
        for (name, to) in options["paths"].as_object().into_iter().flatten() {
            if let Some(to) = to[0].as_str().and_then(|to| joined(&base, to.trim_end_matches('*'))) {
                self.aliases.push((dir.to_string(), name.trim_end_matches('*').to_string(), to));
            }
        }
    }

    fn one_of(&self, base: &str, endings: &[&str]) -> Option<String> {
        endings.iter().map(|ending| format!("{base}{ending}")).find(|path| self.texts.contains_key(path))
    }

    fn is_there(&self, path: &str) -> bool {
        self.texts.contains_key(path) || self.others.contains(path)
    }

    /// The one file whose path ends in `rel`. Two that do are no answer.
    fn ending_in(&self, rel: &str) -> Option<String> {
        let name = rel.rsplit('/').next()?;
        let mut found = self.by_name.get(name)?.iter().filter(|path| **path == rel || path.strip_suffix(rel).is_some_and(|before| before.ends_with('/')));
        let first = found.next()?;
        found.next().is_none().then(|| first.to_string())
    }

    fn follow(&self, path: &str, language: &str, text: &str, leads: &mut Leads) {
        let dir = folder_of(path);
        match language {
            "TypeScript" | "JavaScript" | "Vue" | "Svelte" => {
                let text = without_comments(text, false);
                for found in SCRIPT.captures_iter(&text) {
                    self.script(dir, path, &found[1], leads);
                }
            }
            "Rust" => self.rust(path, &without_comments(text, false), leads),
            "Python" => self.python(dir, &without_comments(text, true), leads),
            "Go" => {
                let mut names: Vec<String> = GO_ONE.captures_iter(text).map(|found| found[1].to_string()).collect();
                names.extend(GO_MANY.captures_iter(text).flat_map(|found| quoted(&found[1])));
                for name in names {
                    self.go_import(path, &name, leads);
                }
            }
            "Java" | "Kotlin" => for found in JAVA.captures_iter(text) {
                let rel = found[1].replace('.', "/");
                // `import a.b.C.method` names a member of C.
                let there = [rel.as_str(), folder_of(&rel)].iter().filter(|rel| !rel.is_empty())
                    .find_map(|rel| self.ending_in(&format!("{rel}.java")).or_else(|| self.ending_in(&format!("{rel}.kt"))));
                if let Some(file) = there {
                    leads.files.insert(file);
                } else if !["java", "javax", "kotlin", "kotlinx", "jdk"].contains(&found[1].split('.').next().unwrap_or("")) {
                    leads.packages.insert(found[1].split('.').take(2).collect::<Vec<_>>().join("."));
                }
            },
            "C" | "C++" => for found in C_NEAR.captures_iter(text) {
                self.near(dir, &found[1], &[""], true, leads);
            },
            "Ruby" => for found in RUBY.captures_iter(text) {
                if found.get(1).is_some() {
                    self.near(dir, &found[2], &["", ".rb"], false, leads);
                } else if let Some(file) = self.ending_in(&format!("{}.rb", &found[2])) {
                    leads.files.insert(file);
                } else {
                    leads.packages.insert(found[2].split('/').next().unwrap_or("").to_string());
                }
            },
            "PHP" => for found in PHP.captures_iter(text) {
                self.near(dir, found[1].trim_start_matches('/'), &[""], true, leads);
            },
            "Dart" => for found in DART.captures_iter(text) {
                match found[1].split_once(':') {
                    Some(("package", rest)) => match rest.split_once('/').and_then(|(_, rel)| self.ending_in(&format!("lib/{rel}"))) {
                        Some(file) => { leads.files.insert(file); }
                        None => { leads.packages.insert(rest.split('/').next().unwrap_or("").to_string()); }
                    },
                    Some(_) => {}
                    None => self.near(dir, &found[1], &[""], false, leads),
                }
            },
            "Lua" => for found in LUA.captures_iter(text) {
                let rel = found[1].replace('.', "/");
                match self.ending_in(&format!("{rel}.lua")).or_else(|| self.ending_in(&format!("{rel}/init.lua"))) {
                    Some(file) => { leads.files.insert(file); }
                    None => { leads.packages.insert(found[1].split(['.', '/']).next().unwrap_or("").to_string()); }
                }
            },
            "Shell" | "PowerShell" => for found in SHELL.captures_iter(&without_comments(text, true)) {
                let rel = found[1].replace('\\', "/");
                // A script is run from the project folder as often as from its own.
                if let Some(file) = [joined(dir, &rel), joined("", &rel)].into_iter().flatten().find(|file| self.texts.contains_key(file)) {
                    leads.files.insert(file);
                }
            },
            "HTML" => for found in MARKUP.captures_iter(text).filter(|found| !found[1].contains(':') && !found[1].starts_with("//")) {
                let rel = &found[1];
                // From the server's root, which is the page's folder or the project's.
                let there = joined(dir, rel).filter(|file| !rel.starts_with('/') || self.is_there(file)).or_else(|| joined("", rel));
                match there {
                    Some(file) if self.texts.contains_key(&file) => { leads.files.insert(file); }
                    Some(file) if self.others.contains(&file) => { leads.beside.insert(file); }
                    // Pictures and what a build makes are not text here, so only pages and code count.
                    Some(file) if is_followed(super::scan::language(&file)) => { leads.missing.insert(rel.to_string()); }
                    _ => {}
                }
            },
            "CSS" => for found in STYLE.captures_iter(text).filter(|found| !found[1].contains(':')) {
                let name = found[1].trim_start_matches('~');
                let hidden = name.rsplit_once('/').map_or(format!("_{name}"), |(dir, file)| format!("{dir}/_{file}"));
                let there = [name, &hidden].iter().filter_map(|rel| joined(dir, rel)).find_map(|base| self.one_of(&base, &["", ".css", ".scss", ".sass", ".less"]));
                match there {
                    Some(file) => { leads.files.insert(file); }
                    None if name.starts_with('.') => { leads.missing.insert(name.to_string()); }
                    None => { leads.packages.insert(npm_name(name)); }
                }
            },
            _ => {}
        }
    }

    /// A file named by its place next to this one.
    fn near(&self, dir: &str, rel: &str, endings: &[&str], anywhere: bool, leads: &mut Leads) {
        let there = joined(dir, rel).and_then(|base| self.one_of(&base, endings)).or_else(|| anywhere.then(|| self.ending_in(rel.trim_start_matches("./"))).flatten());
        match there {
            Some(file) => { leads.files.insert(file); }
            None => match joined(dir, rel).filter(|file| self.others.contains(file)) {
                Some(file) => { leads.beside.insert(file); }
                None => { leads.missing.insert(rel.chars().take(160).collect()); }
            },
        }
    }

    fn script(&self, dir: &str, path: &str, name: &str, leads: &mut Leads) {
        let name = name.split(['?', '#']).next().unwrap_or(name).trim();
        if name.is_empty() || name.contains("${") {
            return;
        }
        let alias = self.aliases.iter().filter(|(root, start, _)| !start.is_empty() && name.starts_with(start.as_str()) && (root.is_empty() || path.starts_with(&format!("{root}/"))))
            .max_by_key(|(root, start, _)| (root.len(), start.len()));
        let base = if name.starts_with('.') {
            joined(dir, name)
        } else if let Some((_, start, to)) = alias {
            joined(to, &name[start.len()..])
        } else if name.starts_with('/') || name.contains(':') {
            // `node:fs`, `virtual:thing`, a web address or a path from the server's root.
            return;
        } else {
            let package = npm_name(name);
            if !NODE_STANDARD.contains(&format!(" {package} ")) {
                leads.packages.insert(package);
            }
            return;
        };
        let there = base.as_deref().and_then(|base| self.one_of(base, SCRIPT_ENDINGS).or_else(|| {
            // TypeScript names the file it becomes: `./thing.js` is thing.ts.
            let bare = [".js", ".mjs", ".jsx"].iter().find_map(|ending| base.strip_suffix(ending))?;
            self.one_of(bare, &[".ts", ".tsx", ".mts", ".d.mts"])
        }));
        match there {
            Some(file) => { leads.files.insert(file); }
            None if base.as_deref().is_some_and(|base| self.others.contains(base)) => leads.beside.extend(base),
            // A picture or a sound that a build makes is no mistake.
            None if base.as_deref().is_none_or(|base| base.rsplit('/').next().is_none_or(|last| !last.contains('.')) || is_followed(language(base))) => {
                leads.missing.insert(name.chars().take(160).collect());
            }
            None => {}
        }
    }

    fn rust(&self, path: &str, text: &str, leads: &mut Leads) {
        let dir = folder_of(path);
        let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".rs");
        // Where the modules of this file stand: beside main.rs, lib.rs and mod.rs, else in a folder of its name.
        let own = if ["main", "lib", "mod", "build"].contains(&stem) { dir.to_string() } else { format!("{dir}/{stem}").trim_start_matches('/').to_string() };
        for found in RUST_MOD.captures_iter(text) {
            let there = match found.get(1) {
                Some(place) => joined(dir, place.as_str()).filter(|file| self.texts.contains_key(file)),
                None => [&own, dir].into_iter().find_map(|base| self.one_of(joined(base, &found[2])?.as_str(), &[".rs", "/mod.rs"])),
            };
            match there {
                Some(file) => { leads.files.insert(file); }
                None => { leads.missing.insert(format!("mod {}", &found[2])); }
            }
        }
        for found in RUST_INCLUDE.captures_iter(text) {
            match joined(dir, &found[1]) {
                Some(file) if self.texts.contains_key(&file) => { leads.files.insert(file); }
                Some(file) if self.others.contains(&file) => { leads.beside.insert(file); }
                _ => {}
            }
        }
        let Some((root, needs)) = nearest(&self.crates, path) else { return };
        let src = format!("{root}/src").trim_start_matches('/').to_string();
        for found in RUST_CRATE.captures_iter(text) {
            let before: Vec<&str> = found[1].split("::").filter(|part| !part.is_empty()).collect();
            let last: Vec<&str> = match (found.get(2), found.get(3)) {
                (Some(one), _) => vec![one.as_str()],
                (None, Some(many)) => many.as_str().split(',').filter_map(|item| item.trim().split("::").next()).collect(),
                _ => vec![""],
            };
            for last in last {
                let mut names = before.clone();
                names.push(last);
                names.retain(|name| !name.is_empty() && *name != "self");
                // The longest start of the path that is a file: what follows it is a name inside.
                while !names.is_empty() {
                    if let Some(file) = self.one_of(&format!("{src}/{}", names.join("/")), &[".rs", "/mod.rs"]) {
                        leads.files.insert(file);
                        break;
                    }
                    names.pop();
                }
            }
        }
        for found in RUST_WORD.captures_iter(text) {
            if let Some(name) = needs.get(&found[1]) {
                leads.packages.insert(name.clone());
            }
        }
    }

    fn python(&self, dir: &str, text: &str, leads: &mut Leads) {
        let module = |base: &str| self.one_of(base, &[".py", "/__init__.py"]);
        for found in PY_FROM.captures_iter(text) {
            let dots = found[1].len();
            let name = found.get(2).map_or("", |name| name.as_str());
            let names: Vec<&str> = found[3].trim_matches(['(', ')']).split(',').filter_map(|item| item.split_whitespace().next()).collect();
            if dots == 0 {
                if !self.python_absolute(dir, name, &names, leads) {
                    self.python_package(name, leads);
                }
                continue;
            }
            let base = joined(dir, &"../".repeat(dots - 1)).and_then(|base| joined(&base, &name.replace('.', "/")));
            let Some(base) = base else { leads.missing.insert(format!("{}{name}", ".".repeat(dots))); continue };
            let inside: Vec<String> = names.iter().filter_map(|item| module(joined(&base, item)?.as_str())).collect();
            match (module(&base), inside.is_empty()) {
                (None, true) => { leads.missing.insert(format!("{}{name}", ".".repeat(dots))); }
                (itself, _) => leads.files.extend(itself.into_iter().chain(inside)),
            }
        }
        for found in PY_IMPORT.captures_iter(text) {
            for name in found[1].split(',').filter_map(|item| item.split_whitespace().next()) {
                if !self.python_absolute(dir, name, &[], leads) {
                    self.python_package(name, leads);
                }
            }
        }
    }

    /// `import a.b` where a stands beside this file, in the project folder or in its `src`.
    fn python_absolute(&self, dir: &str, name: &str, names: &[&str], leads: &mut Leads) -> bool {
        let rel = name.replace('.', "/");
        let first = rel.split('/').next().unwrap_or("");
        let mut roots = vec![dir.to_string(), String::new(), "src".to_string()];
        // A project below the folder that was picked: any folder above this file can be its root.
        let mut above = dir;
        while !above.is_empty() {
            above = folder_of(above);
            roots.push(above.to_string());
        }
        for root in roots {
            let Some(base) = joined(&root, &rel) else { continue };
            let ours = joined(&root, first).is_some_and(|first| self.texts.contains_key(&format!("{first}.py")) || self.texts.range(format!("{first}/")..).next().is_some_and(|(path, _)| path.starts_with(&format!("{first}/")) && !first.is_empty()));
            if !ours {
                continue;
            }
            let module = self.one_of(&base, &[".py", "/__init__.py"]);
            let inside: Vec<String> = names.iter().filter_map(|item| self.one_of(joined(&base, item)?.as_str(), &[".py", "/__init__.py"])).collect();
            if module.is_some() || !inside.is_empty() {
                leads.files.extend(module.into_iter().chain(inside));
                return true;
            }
            // A folder without __init__.py that holds Python is a package all the same.
            if self.texts.range(format!("{base}/")..).take_while(|(path, _)| path.starts_with(&format!("{base}/"))).any(|(path, _)| path.ends_with(".py")) {
                return true;
            }
        }
        false
    }

    fn python_package(&self, name: &str, leads: &mut Leads) {
        let first = name.split('.').next().unwrap_or("");
        if first.is_empty() || PY_STANDARD.contains(&format!(" {first} ")) {
            return;
        }
        leads.packages.insert(self.pip.get(&first.to_ascii_lowercase()).cloned().unwrap_or_else(|| first.to_string()));
    }

    fn go_import(&self, path: &str, name: &str, leads: &mut Leads) {
        if let Some((root, module)) = nearest(&self.go, path) {
            if let Some(rest) = name.strip_prefix(module.as_str()).filter(|rest| rest.is_empty() || rest.starts_with('/')) {
                let dir = joined(root, rest).unwrap_or_default();
                let start = if dir.is_empty() { String::new() } else { format!("{dir}/") };
                let mut any = false;
                for (file, _) in self.texts.range(start.clone()..).take_while(|(file, _)| file.starts_with(&start)) {
                    if file.ends_with(".go") && !file.ends_with("_test.go") && folder_of(file) == dir {
                        leads.files.insert(file.clone());
                        any = true;
                    }
                }
                if !any {
                    leads.missing.insert(name.to_string());
                }
                return;
            }
        }
        // The standard library's names have no dot in their first word.
        if name.split('/').next().is_some_and(|first| first.contains('.')) {
            let listed = self.go_packages.iter().filter(|known| name == known.as_str() || name.starts_with(&format!("{known}/"))).max_by_key(|known| known.len());
            leads.packages.insert(listed.cloned().unwrap_or_else(|| name.to_string()));
        }
    }
}

/// `@scope/name/part` is the package `@scope/name`, `name/part` is `name`.
fn npm_name(name: &str) -> String {
    name.split('/').take(if name.starts_with('@') { 2 } else { 1 }).collect::<Vec<_>>().join("/")
}
