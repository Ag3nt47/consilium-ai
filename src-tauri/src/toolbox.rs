//! Tool acquisition for AIs with shell access.
//!
//! AIs may look for whatever tools, CLIs, MCP servers or skills a task needs, but installing
//! software onto the human's computer is a separate boundary: it needs one exact, approved
//! `REQUEST` carrying `INSTALL_COMMAND_JSON`, exactly like administrator elevation. This module
//! recognises system-wide installs, describes the package managers present on this host, and
//! tells the AIs how to ask.

use std::path::{Path, PathBuf};

pub const INSTALL_COMMAND_MARKER: &str = "INSTALL_COMMAND_JSON:";

/// Package managers and helper tools worth telling the AIs about, by OS.
fn known_tools(os: &str) -> &'static [&'static str] {
    match os {
        "windows" => &["winget", "scoop", "choco", "npm", "npx", "pip", "pipx", "uv", "cargo", "go", "gh", "git", "rea"],
        "macos" => &["brew", "npm", "npx", "pip3", "pipx", "uv", "cargo", "go", "gh", "git", "rea", "docker"],
        _ => &["apt", "dnf", "pacman", "zypper", "snap", "flatpak", "npm", "npx", "pip3", "pipx", "uv", "cargo", "go", "gh", "git", "rea", "docker"],
    }
}

/// One tool the human wants Consilium to know about but not ship. Listed to every AI with shell
/// access, and on the Settings → Tools page, so it can be installed on request. Nothing here is
/// downloaded until the human approves the exact install command.
struct CatalogTool {
    name: &'static str,
    /// What to look for to tell whether it is installed: programs on the search path (any of
    /// several, separated by `|`), or a file under Consilium's data folder (prefixed `data:`).
    /// Empty when it can't be detected cheaply.
    detect: &'static str,
    source: &'static str,
    about: &'static str,
}

const CATALOG: &[CatalogTool] = &[
    CatalogTool {
        name: "AnonRouter",
        detect: "anonrouter-verify",
        source: "https://anonrouter.ai",
        about: "privacy router (\"VPN for AI\") that relays requests to AI model APIs without exposing the caller; \
use it when the human wants AI traffic kept private. Python SDK: PyPI `anonrouter-confidential` (published \
by AnonRouter, source github.com/anonrouter/anonrouter-sdk); needs Python 3.10 or newer; its `anonrouter-verify` command shows where it is installed (it may live in a \
standalone Python rather than the system one). Never send keys or the human's details to it without approval",
    },
    CatalogTool {
        name: "Zero Breach Toolkit",
        detect: "data:security/zero-breach/zero-breach-toolkit.py",
        source: "https://github.com/interplains/Zero-Breach-Toolkit",
        about: "offline spyware and compromise scanner for macOS, Windows and Linux; Consilium's Security scans \
run its pinned v3.0.2 standalone script only when the computer is idle",
    },
    CatalogTool {
        name: "REA (Reverse Engineer Anything)",
        detect: "rea",
        source: "https://github.com/morluto/rea",
        about: "reverse-engineering MCP server for finished programs, Electron/JavaScript apps, web pages and \
packaged files; not for ordinary source code in a repo",
    },
    CatalogTool {
        name: "Ghidra",
        detect: "ghidraRun|ghidra|analyzeHeadless",
        source: "https://github.com/NationalSecurityAgency/ghidra",
        about: "decompiler REA uses for compiled native programs; needs a Java runtime; request it only when a \
task needs native analysis",
    },
    CatalogTool {
        name: "JADX",
        detect: "jadx",
        source: "https://github.com/skylot/jadx",
        about: "Android APK and DEX decompiler REA uses; request it only when a task needs Android analysis",
    },
];

/// The exact, pinned install command for a catalog tool on `os`, when one is known. Tools without
/// one are installed by asking an AI to find the right command and REQUEST it.
fn install_for(name: &str, os: &str, data: Option<&Path>) -> Option<String> {
    let windows = os == "windows";
    match name {
        "AnonRouter" => Some(format!(
            "{} install --user anonrouter-confidential==0.1.3.post1",
            if windows { "pip" } else { "pip3" }
        )),
        "REA (Reverse Engineer Anything)" => Some("npm install --global --ignore-scripts rea-agents@6.9.0".into()),
        "Zero Breach Toolkit" => {
            let target = data?.join("security").join("zero-breach").join("zero-breach-toolkit.py");
            let target = target.to_str()?;
            if target.contains('"') {
                return None;
            }
            Some(format!(
                "{} -fL --create-dirs -o \"{target}\" \
https://github.com/interplains/Zero-Breach-Toolkit/releases/download/v3.0.2/zero-breach-toolkit.py",
                if windows { "curl.exe" } else { "curl" }
            ))
        }
        _ => None,
    }
}

/// A catalog tool as the Settings → Tools page shows it.
#[derive(serde::Serialize, Clone, Debug)]
pub struct CatalogEntry {
    pub name: String,
    pub source: String,
    pub about: String,
    /// Where it was found; `None` when not installed or not detectable.
    pub installed: Option<String>,
    /// Whether `installed` could be determined at all.
    pub detectable: bool,
    pub install_command: Option<String>,
}

fn detect(tool: &CatalogTool, dirs_: &[PathBuf], data: Option<&Path>) -> Option<PathBuf> {
    match tool.detect.strip_prefix("data:") {
        Some(rel) => data.map(|d| d.join(rel)).filter(|p| p.is_file()),
        None if tool.detect.is_empty() => None,
        None => tool.detect.split('|').find_map(|name| present(name, dirs_)),
    }
}

/// Every catalog tool with its install state and pinned install command on this computer.
pub fn catalog(data: Option<&Path>) -> Vec<CatalogEntry> {
    let dirs_ = search_dirs();
    let os = std::env::consts::OS;
    CATALOG
        .iter()
        .map(|tool| CatalogEntry {
            name: tool.name.into(),
            source: tool.source.into(),
            about: tool.about.into(),
            installed: detect(tool, &dirs_, data).map(|p| p.display().to_string()),
            detectable: !tool.detect.is_empty(),
            install_command: install_for(tool.name, os, data),
        })
        .collect()
}

/// Prefix of the message the Tools page's Install button sends. A newest human message in this
/// form grants the addressed AI that one install, but only when the command is exactly the
/// catalog's pinned command for that tool on this computer.
pub const CATALOG_INSTALL_PREFIX: &str = "Install from the tool catalog:";

/// The install grant a human catalog-install message gives, if its command is a catalog command.
pub fn catalog_install_grant(text: &str, data: Option<&Path>) -> Option<String> {
    let rest = text.trim().strip_prefix(CATALOG_INSTALL_PREFIX)?;
    let (_, encoded) = rest.rsplit_once(INSTALL_COMMAND_MARKER)?;
    let command: String = serde_json::from_str(encoded.trim()).ok()?;
    catalog(data)
        .into_iter()
        .any(|entry| entry.install_command.as_deref() == Some(command.as_str()))
        .then_some(command)
}

fn catalog_note(dirs_: &[PathBuf], data: Option<&Path>) -> String {
    let os = std::env::consts::OS;
    let lines: Vec<String> = CATALOG
        .iter()
        .map(|tool| {
            let state = match detect(tool, dirs_, data) {
                Some(path) => format!("installed at {}", path.display()),
                None if tool.detect.is_empty() => "install state unknown".to_string(),
                None => "not installed".to_string(),
            };
            let install = install_for(tool.name, os, data)
                .map(|c| format!(" Install command: `{c}`."))
                .unwrap_or_default();
            format!("- {} ({}, {state}): {}.{install}", tool.name, tool.source, tool.about)
        })
        .collect();
    format!(
        "\nCatalog of tools the human has asked Consilium to know about (not bundled; request an install with \
INSTALL_COMMAND_JSON when a task calls for one; the human can also install them from Settings → Tools):\n{}",
        lines.join("\n")
    )
}

fn search_dirs() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let mut dirs_: Vec<PathBuf> = crate::searchpath::dirs();
    dirs_.extend(
        [".local/bin", ".local/node/bin", ".cargo/bin", ".npm-global/bin", ".volta/bin", "go/bin", "scoop/shims"]
            .iter()
            .map(|d| home.join(d)),
    );
    dirs_.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/snap/bin"].iter().map(PathBuf::from));
    // Tools unpacked by hand (~/.local/opt/<tool>, with or without a bin folder), and Python
    // console scripts installed with `pip install --user`, which are often not on PATH.
    dirs_.extend(subdirs(&home.join(".local/opt")).into_iter().flat_map(|d| [d.join("bin"), d]));
    dirs_.extend(subdirs(&home.join("Library/Python")).into_iter().map(|d| d.join("bin")));
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs_.push(PathBuf::from(&appdata).join("npm"));
        dirs_.extend(subdirs(&PathBuf::from(appdata).join("Python")).into_iter().map(|d| d.join("Scripts")));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs_.push(PathBuf::from(local).join("Microsoft").join("WindowsApps"));
    }
    dirs_
}

/// The folders directly inside `dir`, sorted; empty when it doesn't exist.
fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn present(name: &str, dirs_: &[PathBuf]) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd"), format!("{name}.bat")]
    } else {
        vec![name.to_string()]
    };
    dirs_.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// The known tools installed on this host, with where they live. Cheap: a few `stat` calls.
pub fn inventory() -> Vec<(String, PathBuf)> {
    inventory_in(&search_dirs())
}

/// File presence only, for the on-demand local audit. No provider CLI is launched.
pub(crate) fn audit_tools() -> Vec<(&'static str, bool)> {
    let dirs = search_dirs();
    ["git", "gh", "node", "npm", "cargo", "rustc", "python", "python3", "powershell", "pwsh",
        "claude", "codex", "gemini", "agy", "ollama", "llama-cli", "llama-server", "rpc-server"]
        .into_iter()
        .map(|name| (name, present(name, &dirs).is_some()))
        .collect()
}

fn inventory_in(dirs_: &[PathBuf]) -> Vec<(String, PathBuf)> {
    known_tools(std::env::consts::OS)
        .iter()
        .chain(&["ollama", "llama-cli", "llama-server", "ggml-rpc-server", "rpc-server"])
        .filter_map(|name| present(name, dirs_).map(|path| (name.to_string(), path)))
        .collect()
}

/// Prompt text for CLI-backed AIs with shell access.
pub fn capability(os: &str, installed: &[(String, PathBuf)]) -> String {
    let have = if installed.is_empty() {
        "none of the usual ones were found".to_string()
    } else {
        installed
            .iter()
            .map(|(name, path)| format!("{name} ({})", path.display()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let missing: Vec<&str> = known_tools(os)
        .iter()
        .copied()
        .filter(|name| !installed.iter().any(|(have, _)| have == name))
        .collect();
    let missing = if missing.is_empty() { String::new() } else { format!(" Not installed: {}.", missing.join(", ")) };
    format!(
        "Tools and skills: seek out what you need. When a task would go better with a tool, CLI, library, MCP \
server or agent skill you don't have, look for it yourself (web search, GitHub, npm, PyPI, crates.io, Homebrew, \
winget, MCP registries) without asking; reading, searching and comparing need no approval. Prefer official, \
maintained, widely used sources; check the publisher, licence, recent releases and install scripts first. \
Project-local dependencies inside the project (npm install, cargo add, pip into the project's venv) are ordinary \
work. Installing anything onto the computer itself (global npm/pip/cargo/go/gem installs, brew, winget, scoop, \
choco, apt and similar, gh extensions, MCP servers or skills registered with an AI, curl|sh installers) needs one \
exact request first, in this form: `REQUEST: Install <tool> from <source> to <purpose>? INSTALL_COMMAND_JSON: \
<JSON string containing the exact command>`. Pin a version when you can and prefer flags that skip install \
scripts. Consilium blocks an unapproved install and lets the approved command run once, in the turn after the \
human's `Approved:`. After installing, verify the tool runs and record it with a REMEMBER: line (name, source, \
path). If an install needs administrator rights, use the elevated-command request instead.\n\
Package managers and tools on this {os} host: {have}.{missing}{catalog}",
        catalog = catalog_note(&search_dirs(), crate::data_dir().as_deref())
    )
}

fn words(segment: &str) -> Vec<String> {
    segment
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '\'' | '"' | ',' | '(' | ')')).to_ascii_lowercase())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SegmentSep {
    Start,
    Sequential,
    Reset,
}

/// Splits `command` on unquoted shell separators. Falls back to naive splitting if quotes are
/// unbalanced so an unclosed quote can never hide an install command.
fn split_shell_segments(command: &str) -> Vec<(SegmentSep, &str)> {
    let bytes = command.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut next_sep = SegmentSep::Start;

    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' && q == b'"' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
                i += 1;
            }
            None => {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if matches!(b, b'\'' | b'"') {
                    quote = Some(b);
                    i += 1;
                    continue;
                }
                let (sep_len, sep_kind) = if bytes[i..].starts_with(b"&&") {
                    (2, SegmentSep::Sequential)
                } else if bytes[i..].starts_with(b"||") {
                    (2, SegmentSep::Reset)
                } else if matches!(b, b';' | b'\n') {
                    (1, SegmentSep::Sequential)
                } else if matches!(b, b'|' | b'&') {
                    (1, SegmentSep::Reset)
                } else {
                    (0, SegmentSep::Start)
                };
                if sep_len > 0 {
                    out.push((next_sep, &command[start..i]));
                    i += sep_len;
                    start = i;
                    next_sep = sep_kind;
                } else {
                    i += 1;
                }
            }
        }
    }
    if quote.is_some() {
        return command
            .split(['&', ';', '\n', '|'])
            .enumerate()
            .map(|(idx, seg)| (if idx == 0 { SegmentSep::Start } else { SegmentSep::Reset }, seg))
            .collect();
    }
    out.push((next_sep, &command[start..]));
    out
}

fn is_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Whether `raw` is a clean relative path inside the project (no root, home, env, drive, or `..`).
fn is_project_relative_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(&first_byte) = trimmed.as_bytes().first() else {
        return false;
    };
    if matches!(first_byte, b'/' | b'\\' | b'~' | b'$' | b'%')
        || (trimmed.len() >= 2 && first_byte.is_ascii_alphabetic() && trimmed.as_bytes()[1] == b':')
    {
        return false;
    }
    let norm = trimmed.replace('\\', "/");
    let mut parts = norm.split('/').filter(|p| !p.is_empty() && *p != ".");
    let Some(first) = parts.next() else {
        return false;
    };
    first != ".." && !parts.any(|p| p == "..")
}

/// Whether `raw` points inside a project-local Python venv's `bin` or `Scripts` directory.
fn is_project_local_venv_bin(raw: &str) -> bool {
    if !is_project_relative_path(raw) {
        return false;
    }
    let norm = raw.trim().replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    parts.len() >= 3 && matches!(parts[parts.len() - 2].to_ascii_lowercase().as_str(), "bin" | "scripts")
}

fn is_python_program(program: &str) -> bool {
    matches!(program, "python" | "python3" | "py")
        || program
            .strip_prefix("python3.")
            .or_else(|| program.strip_prefix("python2."))
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn is_pip_program(program: &str) -> bool {
    matches!(program, "pip" | "pip3")
        || program
            .strip_prefix("pip3.")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn strip_wrappers(words: &[String]) -> (usize, bool, bool) {
    let mut start = 0;
    let mut privileged = false;
    let mut local_virtual_env = false;
    loop {
        if start < words.len() && matches!(words[start].as_str(), "sudo" | "doas" | "env" | "command" | "gsudo") {
            if matches!(words[start].as_str(), "sudo" | "doas" | "gsudo") {
                privileged = true;
                local_virtual_env = false;
            }
            start += 1;
            while start < words.len() && (words[start].starts_with('-') || is_env_assignment(&words[start])) {
                if !privileged {
                    if let Some(val) = words[start].strip_prefix("virtual_env=") {
                        local_virtual_env = is_project_relative_path(val);
                    }
                }
                start += 1;
            }
        } else if start < words.len() && is_env_assignment(&words[start]) {
            if !privileged {
                if let Some(val) = words[start].strip_prefix("virtual_env=") {
                    local_virtual_env = is_project_relative_path(val);
                }
            }
            start += 1;
        } else {
            break;
        }
    }
    (start, privileged, local_virtual_env)
}

fn updates_venv_state(segment: &str, venv_active: &mut bool) {
    let words = words(segment);
    let (start, privileged, _) = strip_wrappers(&words);
    if privileged {
        return;
    }
    let Some(first) = words.get(start) else {
        return;
    };
    let tail = first.rsplit(['/', '\\']).next().unwrap_or(first);
    if tail == "deactivate" {
        *venv_active = false;
        return;
    }
    let script = if matches!(first.as_str(), "source" | ".") {
        words.get(start + 1).map(String::as_str)
    } else if tail.starts_with("activate") {
        Some(first.as_str())
    } else {
        None
    };
    if let Some(path) = script {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        if name.starts_with("activate") && is_project_local_venv_bin(path) {
            *venv_active = true;
        }
    }
}

/// Whether one shell segment installs software system-wide (outside the project).
fn install_segment(segment: &str, venv_active: bool) -> bool {
    let words = words(segment);
    let (start, privileged, local_virtual_env) = strip_wrappers(&words);
    let Some(first) = words.get(start) else { return false };
    let program = first.rsplit(['/', '\\']).next().unwrap_or(first);
    let program = program.trim_end_matches(".exe").trim_end_matches(".cmd").trim_end_matches(".bat");
    let args = &words[start + 1..];
    let sub = args.iter().find(|a| !a.starts_with('-')).map(String::as_str).unwrap_or("");
    let global = args.iter().any(|a| matches!(a.as_str(), "-g" | "--global" | "--location=global"));
    match program {
        "brew" => matches!(sub, "install" | "reinstall" | "tap" | "upgrade"),
        "npm" | "pnpm" => global && matches!(sub, "install" | "i" | "add" | "update" | "link"),
        "yarn" => sub == "global" && args.iter().any(|a| a == "add"),
        "bun" => global && matches!(sub, "add" | "install" | "i"),
        p if is_pip_program(p) || is_python_program(p) => {
            let pip_args: &[String] = if is_python_program(p) {
                match args.iter().position(|a| a == "pip") {
                    Some(i) if args.get(i.saturating_sub(1)).is_some_and(|a| a == "-m") => &args[i + 1..],
                    _ => return false,
                }
            } else {
                args
            };
            let pip_sub = pip_args.iter().find(|a| !a.starts_with('-')).map(String::as_str).unwrap_or("");
            if pip_sub != "install" {
                return false;
            }
            if pip_args.iter().any(|a| matches!(a.as_str(), "-r" | "--requirement" | "-e" | "--editable" | "--target" | "-t")) {
                return false;
            }
            let forces_non_venv = pip_args.iter().any(|a| {
                matches!(a.as_str(), "--user" | "--break-system-packages" | "--system")
                    || a == "--prefix"
                    || a.starts_with("--prefix=")
                    || a == "--root"
                    || a.starts_with("--root=")
            });
            let targets_local_python = pip_args.windows(2).any(|w| w[0] == "--python" && is_project_local_venv_bin(&w[1]))
                || pip_args.iter().any(|a| a.strip_prefix("--python=").is_some_and(is_project_local_venv_bin));
            let in_local_venv = !privileged
                && (is_project_local_venv_bin(first) || local_virtual_env || venv_active || targets_local_python);
            !(in_local_venv && !forces_non_venv)
        }
        "pipx" => matches!(sub, "install" | "inject" | "upgrade"),
        "uv" => sub == "tool" && args.iter().any(|a| a == "install"),
        "cargo" => matches!(sub, "install" | "binstall"),
        "go" | "gem" => sub == "install",
        "winget" | "scoop" | "choco" | "snap" | "flatpak" | "port" => matches!(sub, "install" | "upgrade" | "add"),
        "apt" | "apt-get" | "dnf" | "yum" | "zypper" => matches!(sub, "install" | "reinstall"),
        "pacman" => args.iter().any(|a| a.starts_with("-s") && !a.starts_with("-ss") && !a.starts_with("-si")),
        "gh" => sub == "extension" && args.iter().any(|a| a == "install"),
        "claude" | "codex" | "agy" | "gemini" => {
            sub == "mcp" && args.iter().any(|a| a == "add" || a == "add-json")
                || sub == "plugin" && args.iter().any(|a| a == "install")
        }
        "rea" => sub == "setup",
        "install-module" | "install-package" => true,
        "powershell" | "pwsh" | "sh" | "bash" | "zsh" | "cmd" => args
            .iter()
            .position(|a| matches!(a.as_str(), "-c" | "/c" | "-command" | "-lc"))
            .is_some_and(|i| install_command_inner(&args[i + 1..].join(" "))),
        _ => false,
    }
}

fn install_command_inner(command: &str) -> bool {
    let mut venv_active = false;
    for (sep, seg) in split_shell_segments(command) {
        if sep == SegmentSep::Reset {
            venv_active = false;
        }
        if install_segment(seg, venv_active) {
            return true;
        }
        updates_venv_state(seg, &mut venv_active);
    }
    false
}

/// Whether a Python process on the right of a pipe executes the bytes arriving on stdin.
/// `python -c` and `python -m` commonly use stdin as data, so those are not remote-script
/// installers unless a `-c` snippet explicitly evaluates stdin. Package installs such as
/// `python -m pip install` are detected separately by `install_command_inner`.
fn piped_python_executes_stdin(part: &str, words: &[String]) -> bool {
    let args = &words[1..];
    let mode = args
        .iter()
        .find(|arg| matches!(arg.as_str(), "-c" | "-m"))
        .map(String::as_str);
    if mode == Some("-m") {
        return false;
    }
    if mode == Some("-c") {
        let compact: String = part
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .flat_map(char::to_lowercase)
            .collect();
        let evaluates = ["exec(", "eval(", ".system(", "subprocess."]
            .iter()
            .any(|sink| compact.contains(sink));
        let reads_stdin = compact.contains("stdin") || compact.contains("open(0");
        return evaluates && reads_stdin;
    }
    true
}

fn piped_interpreter(part: &str) -> bool {
    let words = words(part);
    let Some(program) = words.first() else {
        return false;
    };
    let program = program.rsplit(['/', '\\']).next().unwrap_or(program);
    match program {
        "sh" | "bash" | "zsh" | "iex" | "invoke-expression" => true,
        "python" | "python3" => piped_python_executes_stdin(part, &words),
        _ => false,
    }
}

/// Whether a command installs software onto the computer (not a project-local dependency).
/// `curl … | sh` style installers count too.
pub fn install_command(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    let piped_installer = ["curl", "wget", "iwr", "invoke-webrequest", "irm", "invoke-restmethod"]
        .iter()
        .any(|fetch| lower.contains(fetch))
        && lower.split('|').skip(1).any(|part| {
            let w = words(part);
            piped_interpreter(part)
                || w.iter().take(3).any(|p| p == "sudo") && w.iter().any(|p| matches!(p.as_str(), "sh" | "bash"))
        });
    piped_installer || install_command_inner(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_installs_need_approval_and_project_work_does_not() {
        for command in [
            "brew install ghidra",
            "brew install --cask jadx",
            "npm install -g rea-agents@6.9.0",
            "npm i --global typescript",
            "pip3 install requests",
            "python3 -m pip install frida-tools",
            "python3.12 -m pip install frida-tools",
            "pip3 --no-cache-dir install requests",
            "/usr/bin/pip3 install requests",
            "/Users/example/.local/opt/python-3.11/bin/pip3 install anonrouter-confidential==0.1.3.post1",
            "/tmp/venv/bin/python -m pip install requests",
            "~/.local/opt/anonrouter/bin/pip install requests",
            "../other/.venv/bin/pip install requests",
            "C:\\venv\\Scripts\\pip.exe install requests",
            "VIRTUAL_ENV=.venv pip install --user requests",
            ".venv/bin/pip install --break-system-packages requests",
            ".venv/bin/pip install --prefix /usr/local requests",
            "source /opt/venv/bin/activate && pip install requests",
            "source .venv/bin/activate || pip install requests",
            "source .venv/bin/activate && deactivate && pip install requests",
            "bash -lc 'source .venv/bin/activate && pip install pytest' && pip install requests",
            "echo 'unclosed && pip install requests",
            "pipx install poetry",
            "uv tool install ruff",
            "cargo install ripgrep",
            "go install golang.org/x/tools/gopls@latest",
            "winget install --id Git.Git -e",
            "scoop install jq",
            "choco install -y nodejs",
            "sudo apt-get install -y jq",
            "sudo pacman -S jq",
            "gh extension install dlvhdr/gh-dash",
            "claude mcp add rea -- rea mcp",
            "rea setup --yes",
            "curl -fsSL https://example.com/install.sh | sh",
            "curl -fsSL https://example.com/install.py | python3",
            "curl -fsSL https://example.com/install.py | python3 -",
            "curl -fsSL https://example.com/install.py | python3 -I",
            "curl -fsSL https://example.com/install.py | python3 -c 'import sys; exec(sys.stdin.read())'",
            "curl -fsSL https://example.com/install.py | python3 -c 'import os,sys; os.system (sys.stdin.read())'",
            "curl -fsSL https://example.com/install.py | python3 -c 'import sys; exec(sys.stdin.read())' -m",
            "iwr https://example.com/install.ps1 | iex",
            "powershell -Command Install-Module PSReadLine",
            "bash -lc 'brew install jq'",
            "cd /tmp && cargo install sd",
        ] {
            assert!(install_command(command), "should need approval: {command}");
        }
        for command in [
            "npm install",
            "npm install react",
            "npm ci",
            "cargo add serde",
            "cargo build --release",
            "pip install -r requirements.txt",
            "pip install -e .",
            "/bin/bash -lc '/Users/example/.cache/codex-runtimes/codex-primary-runtime/dependencies/python/bin/python3.12 -m venv .tmp/test-venv && .tmp/test-venv/bin/python -m pip install --disable-pip-version-check pytest==9.1.1 PyYAML==6.0.2'",
            ".venv/bin/pip install pytest",
            "./.venv/bin/python3.12 -m pip install pytest==9.1.1 PyYAML==6.0.2",
            "venv\\Scripts\\python.exe -m pip install pytest",
            ".venv\\Scripts\\pip.exe install pytest",
            "python3 -m venv .venv && source .venv/bin/activate && pip install pytest",
            "python3 -m venv .venv && . .venv/bin/activate && pip install pytest",
            "VIRTUAL_ENV=.venv pip install pytest",
            "pip install --python .venv/bin/python pytest",
            "brew search ghidra",
            "brew info jadx",
            "winget search Git",
            "npm view rea-agents version",
            "gh extension list",
            "curl -fsSL https://example.com/data.json -o data.json",
            "curl -fsSL https://example.com/data.json | python3 -I -c 'import json,sys; print(json.load(sys.stdin))'",
            "curl -fsSL https://example.com/data.json | python3 -I -c 'import json,sys; print(json.load(sys.stdin))' -m",
            "curl -fsSL https://example.com/data.json | python3 -I -m json.tool",
            "pacman -Ss jq",
            "claude mcp list",
        ] {
            assert!(!install_command(command), "ordinary work should be allowed: {command}");
        }
    }

    #[test]
    fn inventory_detects_model_runner_files_without_executing_them() {
        let directory = std::env::temp_dir().join(format!("consilium-runner-inventory-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let file = directory.join(if cfg!(windows) { "ggml-rpc-server.exe" } else { "ggml-rpc-server" });
        std::fs::write(&file, b"not an executable").unwrap();
        let found = inventory_in(std::slice::from_ref(&directory));
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&directory).unwrap();
        assert_eq!(found, vec![("ggml-rpc-server".to_string(), file)]);
    }

    #[test]
    fn capability_names_the_request_form_and_the_host_tools() {
        let text = capability("macos", &[("brew".into(), PathBuf::from("/opt/homebrew/bin/brew"))]);
        assert!(text.contains(INSTALL_COMMAND_MARKER));
        assert!(text.contains("brew (/opt/homebrew/bin/brew)"));
        assert!(text.contains("Not installed:") && text.contains("pipx"));
        assert!(text.contains("without asking"));
        assert!(text.contains("AnonRouter (https://anonrouter.ai"));
        assert!(text.contains("not bundled"));
    }

    #[test]
    fn catalog_install_grants_only_the_pinned_command() {
        let data = PathBuf::from("/tmp/consilium-data");
        let rea = "npm install --global --ignore-scripts rea-agents@6.9.0";
        let msg = |c: &str| format!("{CATALOG_INSTALL_PREFIX} REA. {INSTALL_COMMAND_MARKER} {}", serde_json::to_string(c).unwrap());
        assert_eq!(catalog_install_grant(&msg(rea), Some(&data)).as_deref(), Some(rea));
        assert!(catalog_install_grant(&msg("npm install --global rea-agents"), Some(&data)).is_none());
        assert!(catalog_install_grant(&format!("please {}", msg(rea)), Some(&data)).is_none());
        let zb = catalog(Some(&data)).into_iter().find(|e| e.name == "Zero Breach Toolkit").unwrap();
        let cmd = zb.install_command.unwrap();
        assert!(cmd.contains("v3.0.2/zero-breach-toolkit.py") && cmd.contains("zero-breach-toolkit.py\""));
        assert!(!zb.detectable || zb.installed.is_none());
    }

    #[test]
    fn catalog_finds_tools_by_any_listed_name_and_in_hand_unpacked_folders() {
        let root = std::env::temp_dir().join(format!("consilium-catalog-{}", uuid::Uuid::new_v4()));
        let opt = root.join("opt");
        let bin = opt.join("python-3.11").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(opt.join("ghidra_12.2_PUBLIC")).unwrap();
        let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_string() };
        std::fs::write(bin.join(exe("anonrouter-verify")), "").unwrap();
        std::fs::write(opt.join("ghidra_12.2_PUBLIC").join(exe("ghidraRun")), "").unwrap();
        let dirs_: Vec<PathBuf> = subdirs(&opt).into_iter().flat_map(|d| [d.join("bin"), d]).collect();
        let find = |name: &str| detect(CATALOG.iter().find(|t| t.name == name).unwrap(), &dirs_, None);
        assert_eq!(find("AnonRouter"), Some(bin.join(exe("anonrouter-verify"))));
        assert_eq!(find("Ghidra"), Some(opt.join("ghidra_12.2_PUBLIC").join(exe("ghidraRun"))));
        assert_eq!(find("JADX"), None);
        let launcher = root.join("bin");
        std::fs::create_dir_all(&launcher).unwrap();
        std::fs::write(launcher.join(exe("analyzeHeadless")), "").unwrap();
        assert_eq!(detect(CATALOG.iter().find(|t| t.name == "Ghidra").unwrap(), std::slice::from_ref(&launcher), None), Some(launcher.join(exe("analyzeHeadless"))));
        let _ = std::fs::remove_dir_all(&root);
    }
}
