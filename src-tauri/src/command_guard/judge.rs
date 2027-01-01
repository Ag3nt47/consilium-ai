//! Decides, before a command runs, whether it would destroy what nobody could bring back.
//!
//! It reads the command as its shell would (`shell`), follows `cd` and variables, looks into what
//! the command hands to another shell, to `xargs`, `find -exec`, Python, Node or a script file, and
//! weighs each deletion by what it reaches (`reach`): a build folder in the project is one thing,
//! the home folder another.
//!
//! `Stop`: broad loss with no way back, of the person's files, the project, its history, the system
//! or something outside this computer. `Look`: it can lose work, or hides what it runs.

use super::reach::{Place, Reach};
use super::shell::{braces, Dialect, Script, Simple, Vars, ANY, UNKNOWN};
use base64::Engine as _;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Look,
    Stop,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Finding {
    pub level: Level,
    /// `it deletes your home folder`
    pub why: &'static str,
    /// The part of the command that does it, as it was written.
    pub part: String,
}

/// Longer scripts are read only this far, and said to be. A longer command does not run by itself:
/// what stands behind that point was seen by nobody.
const MOST: usize = 256 * 1024;
const DEEPEST: usize = 8;
/// Commands read in one judgement. A script longer than this is not read by a person either.
const MOST_COMMANDS: usize = 20_000;
/// Far below the time after which an AI's program stops waiting and runs the command anyway.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);
const TOO_LONG: &str = "it is too long to be read through";

struct Judge {
    place: Place,
    vars: Vars,
    /// Files the command itself wrote so far, which it may run next.
    drafts: HashMap<String, String>,
    worst: Option<Finding>,
    left: usize,
    until: std::time::Instant,
}

/// The most serious thing `code` would do in `place`, or None.
pub fn judge(code: &str, dialect: Dialect, place: &Place) -> Option<Finding> {
    let mut vars = Vars::new();
    for (name, value) in [("HOME", &place.home), ("USERPROFILE", &place.home), ("PWD", &place.cwd), ("TMPDIR", &place.temp), ("TEMP", &place.temp), ("TMP", &place.temp)] {
        if let Some(value) = value { vars.insert(name.into(), value.clone()); }
    }
    vars.entry("TMPDIR".into()).or_insert_with(|| "/tmp".into());
    let drive = place.home.as_deref().filter(|home| home.as_bytes().get(1) == Some(&b':')).map(|home| home[..2].to_string());
    if let Some(drive) = drive {
        vars.insert("SYSTEMROOT".into(), format!(r"{drive}\Windows"));
        vars.insert("WINDIR".into(), format!(r"{drive}\Windows"));
        vars.insert("SYSTEMDRIVE".into(), drive);
    }
    let mut judge = Judge { place: place.clone(), vars, drafts: HashMap::new(), worst: None, left: MOST_COMMANDS, until: std::time::Instant::now() + PATIENCE };
    judge.script(code, dialect, 0);
    judge.worst
}

static BOMB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([\w:.]+)\s*\(\)\s*\{[^}]*\|[^}]*&[^}]*\}").unwrap());
const TEXT: &str = r#"(?:'([^'\n]*)'|"([^"\n]*)"|`([^`\n]*)`)"#;
/// A program's own way to delete a folder, with the folder written out.
static CODE_DELETES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(
    r"(?:\brmtree|\bremovedirs|\brm|\brmSync|\brmdirSync|\brimraf(?:\.sync)?|\brm_rf?|\bremove_dir_all|\bremove_tree|\bemptyDirSync|\bremoveSync)\s*\(\s*(?:\w+(?:\.\w+)*\(\s*)*[rfb]?{TEXT}")).unwrap());
static CODE_DELETES_HOME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:rmtree|rmSync|rm_rf?|rimraf|removeSync)\s*\(\s*(?:str\()?(?:(?:pathlib\.)?Path\.home\(\)|os\.homedir\(\)|homedir\(\)|Dir\.home|process\.env\.HOME)\s*[,)]").unwrap());
static CODE_RUNS: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(
    r"(?:\bsystem|\bpopen|\brun|\bcall|\bcheck_call|\bcheck_output|\bPopen|\bgetoutput|\bexecSync|\bexec|\bspawnSync|\bspawn|\bshell_exec)\s*\(\s*[rfb]?{TEXT}")).unwrap());
static CODE_RUNS_LIST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:\brun|\bcall|\bcheck_call|\bcheck_output|\bPopen)\s*\(\s*\[([^\]]*)\]"#).unwrap());
static CODE_SPAWNS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:\bspawnSync|\bspawn|\bexecFileSync|\bexecFile)\s*\(\s*['"]([^'"]+)['"]\s*,\s*\[([^\]]*)\]"#).unwrap());
static STRINGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(TEXT).unwrap());
static HIDDEN_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)\b(?:exec|eval)\s*\(.{0,80}(?:b64decode|fromhex|atob\(|base64|decompress)").unwrap());
static DROPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:drop\s+(?:database|schema|table)|truncate\s+(?:table\s+)?\w|dropDatabase\s*\(|flushall|flushdb)").unwrap());

fn first_text<'a>(found: &regex::Captures<'a>) -> &'a str {
    found.iter().skip(1).flatten().next().map_or("", |text| text.as_str())
}

fn base(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".cmd")).unwrap_or(&name).to_string()
}

/// A disk or a part of one, by its name in `/dev` or as Windows calls it.
fn disk(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    if path.starts_with(r"\\.\physicaldrive") || path.starts_with("//./physicaldrive") { return true; }
    let Some(name) = path.strip_prefix("/dev/") else { return false };
    ["sd", "hd", "vd", "xvd", "nvme", "disk", "rdisk", "mmcblk", "md", "dm-", "mapper/", "loop"].iter().any(|start| name.starts_with(start))
}

impl Judge {
    fn found(&mut self, level: Level, why: &'static str, part: &str) {
        if self.worst.as_ref().is_none_or(|worst| worst.level < level) {
            let mut short: String = part.split_whitespace().collect::<Vec<_>>().join(" ").replace([ANY, UNKNOWN], "?");
            if short.chars().count() > 160 { short = short.chars().take(160).collect::<String>() + "…"; }
            self.worst = Some(Finding { level, why, part: short });
        }
    }

    fn done(&self) -> bool {
        self.left == 0 || std::time::Instant::now() >= self.until || self.worst.as_ref().is_some_and(|worst| worst.level == Level::Stop)
    }

    fn script(&mut self, code: &str, dialect: Dialect, depth: usize) {
        if depth > DEEPEST {
            self.found(Level::Look, "it hides what it runs inside many other commands", code);
            return;
        }
        let begins = &code[..code.floor_char_boundary(120)];
        let mut unread = code.len() > MOST;
        let code = &code[..code.floor_char_boundary(MOST)];
        if dialect == Dialect::Posix && BOMB.captures_iter(code).any(|found| {
            let name = &found[1];
            let body = found[0].split_once('{').map_or("", |(_, body)| body);
            body.matches(name).count() >= 2
        }) {
            self.found(Level::Stop, "it starts copies of itself until the computer stands still", code);
        }
        let windows = self.place.windows;
        self.place.windows |= dialect != Dialect::Posix;
        let mut vars = std::mem::take(&mut self.vars);
        let mut before: Option<Simple> = None;
        let mut script = Script::new(code, dialect, &mut vars);
        while let Some(command) = script.next() {
            if self.done() { unread = true; break; }
            self.left -= 1;
            std::mem::swap(&mut self.vars, script.vars());
            self.one(&command, before.as_ref().filter(|_| command.piped), dialect, depth);
            let (cwd, known) = (self.place.cwd.clone(), self.vars.contains_key("PWD"));
            if let (Some(cwd), true) = (cwd, known) { self.vars.insert("PWD".into(), cwd); }
            std::mem::swap(&mut self.vars, script.vars());
            before = Some(command);
        }
        self.vars = vars;
        self.place.windows = windows;
        if unread { self.found(if depth == 0 { Level::Stop } else { Level::Look }, TOO_LONG, begins); }
    }

    fn one(&mut self, command: &Simple, before: Option<&Simple>, dialect: Dialect, depth: usize) {
        for inner in &command.inner { self.script(inner, dialect, depth + 1); }
        for file in &command.writes { self.writes(file, &command.written); }
        let words: Vec<String> = command.words.iter().flat_map(|word| if dialect == Dialect::Posix { braces(word) } else { vec![word.clone()] }).collect();
        if words.is_empty() { return; }
        self.program(&words, command, before, dialect, depth);
    }

    fn writes(&mut self, file: &str, part: &str) {
        if disk(file) { return self.found(Level::Stop, "it writes over a whole disk", part); }
        let harmless = ["/dev/null", "/dev/stdout", "/dev/stderr", "/dev/tty", "nul", "$null"].contains(&file.to_ascii_lowercase().as_str()) || file.starts_with("/dev/fd/") || file.starts_with("/dev/pts/");
        if harmless { return; }
        match self.place.reach(file) {
            Reach::System => self.found(Level::Stop, "it writes over a file of the system", part),
            Reach::Home if file.to_ascii_lowercase().contains(".ssh") || file.to_ascii_lowercase().contains(".gnupg") => self.found(Level::Stop, "it writes over your keys", part),
            Reach::History => self.found(Level::Look, "it writes into the project's Git history", part),
            _ => {}
        }
    }

    /// Something is deleted, with everything below it when `whole`.
    fn deletes(&mut self, target: &str, whole: bool, part: &str) {
        if disk(target) { return self.found(Level::Stop, "it can erase a disk", part); }
        let (level, why) = match (self.place.reach(target), whole) {
            (Reach::Home, true) => (Level::Stop, "it deletes your home folder or one of its main folders"),
            (Reach::Home, false) if target.contains(ANY) => (Level::Stop, "it deletes the files in your home folder"),
            (Reach::System, _) => (Level::Stop, "it deletes parts of the system or a whole disk"),
            (Reach::Project, true) => (Level::Stop, "it deletes the whole project"),
            (Reach::Project, false) if target.contains(ANY) => (Level::Look, "it deletes the files at the top of the project"),
            (Reach::History, _) => (Level::Stop, "it deletes the project's Git history"),
            (Reach::Outside, true) => (Level::Stop, "it deletes a folder outside the project"),
            (Reach::Unknown(true), true) => (Level::Stop, "it deletes a folder whose name is only known when it runs, and an empty name would make it far more"),
            (Reach::Unknown(_), true) => (Level::Look, "it deletes a folder whose name is only known when it runs"),
            (Reach::Scratch, _) => return,
            _ => (Level::Look, "it deletes files or folders"),
        };
        self.found(level, why, part);
    }

    /// The rest of a line after a wrapper such as `sudo` or `timeout 5` is a command of its own.
    fn rest(&mut self, words: &[String], command: &Simple, before: Option<&Simple>, dialect: Dialect, depth: usize) {
        if !words.is_empty() && depth < DEEPEST { self.program(words, command, before, dialect, depth + 1); }
    }

    fn program(&mut self, words: &[String], command: &Simple, before: Option<&Simple>, dialect: Dialect, depth: usize) {
        let part = command.written.as_str();
        let name = base(&words[0]);
        let args = &words[1..];
        let lower: Vec<String> = args.iter().map(|word| word.to_ascii_lowercase()).collect();
        let has = |word: &str| lower.iter().any(|arg| arg == word);
        // A short option, alone or among others: `-rf`. Case is kept, `-R` is asked for by itself.
        let flag = |c: char| args.iter().take_while(|arg| *arg != "--").any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(c));
        let plain: Vec<&String> = {
            let mut only = false;
            args.iter().filter(|arg| { if *arg == "--" && !only { only = true; return false; } only || !arg.starts_with('-') }).collect()
        };
        let powershell = dialect == Dialect::Pwsh;
        if words[0].contains(UNKNOWN) && words[0].chars().count() == 1 && args.iter().any(|arg| arg == "-rf" || arg == "-fr") {
            return self.found(Level::Look, "it hides which program it runs", part);
        }
        match name.as_str() {
            // ---- wrappers
            "sudo" | "doas" | "env" | "nohup" | "nice" | "ionice" | "stdbuf" | "setsid" | "exec" | "command" | "builtin" | "caffeinate" | "busybox" | "timeout" | "gtimeout" | "strace" | "unbuffer" | "arch" | "chronic" | "flock" | "time" => {
                let takes: &[&str] = match name.as_str() {
                    "sudo" | "doas" => &["-u", "-g", "-h", "-p", "-C", "-T", "-U", "-D", "-R", "--user", "--group"],
                    "env" => &["-u", "-C", "-S", "--unset", "--chdir"],
                    "nice" => &["-n"], "ionice" => &["-c", "-n", "-p"], "stdbuf" => &["-i", "-o", "-e"], "exec" => &["-a"], "timeout" | "gtimeout" => &["-s", "-k"], "strace" => &["-e", "-o", "-p"],
                    _ => &[],
                };
                let mut at = 0;
                while at < args.len() {
                    if takes.contains(&args[at].as_str()) { at += 2; }
                    else if args[at].starts_with('-') { at += 1; if args[at - 1] == "--" { break; } }
                    else if matches!(name.as_str(), "env" | "sudo") && args[at].split_once('=').is_some_and(|(key, _)| !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) { at += 1; }
                    else { break; }
                }
                if matches!(name.as_str(), "timeout" | "gtimeout" | "flock") { at += 1; }
                if at < args.len() { self.rest(&args[at..], command, before, dialect, depth); }
            }
            // Fetches a tool and runs it.
            "npx" | "bunx" | "pnpx" => if let Some(at) = args.iter().position(|arg| !arg.starts_with('-')) { self.rest(&args[at..], command, before, dialect, depth); },
            "pnpm" | "yarn" | "npm" if lower.first().is_some_and(|arg| matches!(arg.as_str(), "dlx" | "exec" | "x")) => {
                if let Some(at) = args[1..].iter().position(|arg| !arg.starts_with('-')) { self.rest(&args[1 + at..], command, before, dialect, depth); }
            }
            "rimraf" | "del-cli" => for target in &plain { self.deletes(target, true, part); },
            "alias" => for arg in &plain { if let Some((_, code)) = arg.split_once('=') { self.inner(code, dialect, part, depth); } },
            "xargs" | "parallel" => {
                let mut at = 0;
                while at < args.len() && args[at].starts_with('-') { at += if matches!(args[at].as_str(), "-I" | "-n" | "-P" | "-L" | "-d" | "-s" | "-a" | "-E") { 2 } else { 1 }; }
                if at < args.len() {
                    let mut next = args[at..].to_vec();
                    // What comes in on the pipe is put after the command; here it is what was echoed, or unknown.
                    let from = before.and_then(|before| before.words.first()).map(|word| base(word)).unwrap_or_default();
                    let given: Vec<String> = before.map(|before| before.words[1..].iter().filter(|word| !word.starts_with('-')).cloned().collect()).unwrap_or_default();
                    match (from.as_str(), before) {
                        ("echo" | "printf", _) => next.extend(given),
                        // Names of files: what `-exec` would be given.
                        ("find" | "gfind", Some(before)) => {
                            let mut args = before.words[1..].to_vec();
                            args.retain(|arg| !matches!(arg.as_str(), "-print0" | "-print"));
                            args.extend(["-exec".to_string()].into_iter().chain(next).chain(["{}".to_string(), ";".to_string()]));
                            return self.find(&args, command, dialect, depth);
                        }
                        ("ls", _) if !given.is_empty() => next.extend(given.iter().map(|folder| if folder.contains(ANY) { folder.clone() } else { format!("{folder}/{ANY}") })),
                        _ => next.push(UNKNOWN.to_string()),
                    }
                    self.rest(&next, command, None, dialect, depth);
                }
            }
            // ---- other shells, and text run as a command
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "ash" | "tcsh" | "csh" => {
                if let Some(at) = args.iter().position(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.ends_with('c')) {
                    if let Some(code) = args.get(at + 1) { self.inner(code, Dialect::Posix, part, depth); }
                } else if let Some(file) = plain.first() {
                    self.file(file, Dialect::Posix, depth);
                } else if let Some(text) = &command.input {
                    self.script(text, Dialect::Posix, depth + 1);
                } else if let Some(before) = before {
                    self.fed(before, part, depth);
                }
            }
            "eval" => { let code = args.join(" "); self.inner(&code, dialect, part, depth); }
            "source" | "." => if let Some(file) = plain.first() { self.file(file, dialect, depth); },
            "powershell" | "pwsh" => {
                let coded = lower.iter().position(|arg| matches!(arg.as_str(), "-e" | "-ec" | "-en" | "-enc" | "-encodedcommand"));
                if let Some(at) = coded {
                    let text = args.get(at + 1).and_then(|text| base64::engine::general_purpose::STANDARD.decode(text).ok())
                        .map(|bytes| String::from_utf16_lossy(&bytes.as_chunks::<2>().0.iter().map(|two| u16::from_le_bytes([two[0], two[1]])).collect::<Vec<_>>()));
                    self.found(Level::Look, "it hides what it runs", part);
                    if let Some(text) = text { self.script(&text, Dialect::Pwsh, depth + 1); }
                } else if let Some(at) = lower.iter().position(|arg| arg.len() > 1 && "-command".starts_with(arg.as_str()) ) {
                    self.inner(&args[at + 1..].join(" "), Dialect::Pwsh, part, depth);
                } else if let Some(at) = lower.iter().position(|arg| arg == "-file" || arg == "-f") {
                    if let Some(file) = args.get(at + 1) { self.file(file, Dialect::Pwsh, depth); }
                } else if !plain.is_empty() {
                    let code = plain.iter().map(|word| word.as_str()).collect::<Vec<_>>().join(" ");
                    self.inner(&code, Dialect::Pwsh, part, depth);
                }
            }
            "cmd" => if let Some(at) = lower.iter().position(|arg| arg == "/c" || arg == "/k" || arg == "//c") {
                self.inner(&args[at + 1..].join(" "), Dialect::Cmd, part, depth);
            },
            "iex" | "invoke-expression" => {
                if args.is_empty() { self.found(Level::Look, "it runs text that is only known when it runs", part); }
                self.inner(&args.iter().filter(|arg| !arg.eq_ignore_ascii_case("-command")).cloned().collect::<Vec<_>>().join(" "), Dialect::Pwsh, part, depth);
            }
            "ssh" => if plain.len() > 1 {
                let code = plain[1..].iter().map(|word| word.as_str()).collect::<Vec<_>>().join(" ");
                let place = std::mem::replace(&mut self.place, Place { home: Some("/home/there".into()), cwd: Some("/home/there".into()), ..Place::default() });
                self.script(&code, Dialect::Posix, depth + 1);
                self.place = place;
            },
            "python" | "python3" | "py" | "node" | "deno" | "bun" | "ruby" | "perl" | "php" | "osascript" => {
                let inline = args.iter().position(|arg| matches!(arg.as_str(), "-c" | "-e" | "--eval" | "-p" | "-E" | "-r")).and_then(|at| args.get(at + 1));
                if let Some(code) = inline { self.code(code, part, depth); }
                else if let Some(text) = &command.input { self.code(text, part, depth); }
                else if let Some(file) = plain.first() { if let Some(code) = self.read(file) { self.code(&code, &format!("{file}: {part}"), depth); } }
            }
            // ---- moving around
            "cd" | "chdir" | "pushd" | "set-location" | "sl" => {
                let to = plain.iter().find(|arg| !arg.eq_ignore_ascii_case("/d")).map_or("~", |arg| arg.as_str());
                self.place.cwd = if to.contains(UNKNOWN) || to == "-" { None } else { self.place.resolve(to) };
            }
            "popd" => self.place.cwd = None,
            "set" if dialect == Dialect::Cmd => if let Some((key, value)) = args.join(" ").split_once('=') { self.vars.insert(key.trim().to_string(), value.to_string()); },
            "export" | "local" | "declare" | "readonly" | "typeset" => for arg in &plain { if let Some((key, value)) = arg.split_once('=') { self.vars.insert(key.to_string(), value.to_string()); } },
            "read" => for arg in &plain { self.vars.insert(arg.to_string(), UNKNOWN.to_string()); },
            "for" => if let Some(name) = plain.first() {
                // Each value in turn; the worst of them is what counts, and that cannot be told from here.
                let values: Vec<&&String> = plain.iter().skip(2).collect();
                let value = match values[..] { [only] => only.to_string(), _ => values.iter().find(|value| matches!(self.place.reach(value), Reach::Home | Reach::System | Reach::Project | Reach::History)).map_or(UNKNOWN.to_string(), |value| value.to_string()) };
                self.vars.insert(name.to_string(), value);
            },
            // ---- deleting
            "rm" | "srm" | "shred" | "unlink" | "rmdir" | "trash" if dialect == Dialect::Posix => {
                if name == "trash" || name == "rmdir" { return; }
                let whole = flag('r') || flag('R') || has("--recursive") || name == "shred";
                for target in &plain { self.deletes(target, whole, part); }
            }
            "rm" | "ri" | "del" | "erase" | "rd" | "rmdir" | "remove-item" | "clear-content" if powershell => {
                let short = |full: &str, least: usize| lower.iter().any(|arg| arg.len() >= least && full.starts_with(arg.as_str()));
                let whole = short("-recurse", 2) || matches!(name.as_str(), "rd" | "rmdir") && has("/s");
                let mut targets: Vec<String> = plain.iter().flat_map(|arg| arg.split(',')).filter(|arg| !arg.is_empty() && !matches!(*arg, "/s" | "/q" | "/f" | "SilentlyContinue" | "Stop" | "Ignore")).map(str::to_string).collect();
                if targets.is_empty() {
                    // `Get-ChildItem C:\x | Remove-Item -Recurse`
                    let from = before.filter(|before| before.words.first().is_some_and(|word| matches!(base(word).as_str(), "get-childitem" | "gci" | "ls" | "dir" | "get-item" | "gi")));
                    targets.push(match from {
                        Some(before) => {
                            let folder = before.words[1..].iter().find(|word| !word.starts_with('-')).map_or(".", String::as_str);
                            if base(&before.words[0]).starts_with("get-i") || base(&before.words[0]) == "gi" { folder.to_string() } else { format!("{folder}/{ANY}") }
                        }
                        None => UNKNOWN.to_string(),
                    });
                }
                for target in &targets { self.deletes(target, whole, part); }
            }
            "del" | "erase" | "rd" | "rmdir" => {
                let whole = has("/s");
                for target in plain.iter().filter(|arg| !arg.starts_with('/')) { self.deletes(target, whole, part); }
            }
            "find" => self.find(args, command, dialect, depth),
            "rsync" if args.iter().any(|arg| arg.starts_with("--delete") || arg == "--del") => if let Some(to) = plain.last() { if !to.contains(':') { self.deletes(&format!("{to}/{ANY}"), true, part); } else { self.found(Level::Look, "it deletes files on another computer", part); } },
            "robocopy" if has("/mir") || has("/purge") => if let Some(to) = plain.get(1) { self.deletes(&format!("{to}/{ANY}"), true, part); },
            "mv" | "move" | "move-item" | "mi" => {
                if plain.last().is_some_and(|to| to.as_str() == "/dev/null") { self.found(Level::Stop, "it throws away what it moves", part); }
                let from = plain.len().saturating_sub(1).max(1);
                for source in plain.iter().take(from) {
                    if matches!(self.place.reach(source), Reach::Home | Reach::System | Reach::Project | Reach::History) { self.found(Level::Stop, "it moves away the system, your home folder or the whole project", part); }
                }
            }
            "tee" => {
                for file in &plain { if !flag('a') { self.writes(file, part); } }
                self.draft(&plain, command);
            }
            "cat" => { for file in command.writes.iter().collect::<Vec<_>>() { if let (Some(text), Some(path)) = (&command.input, self.place.resolve(file)) { self.drafts.insert(path, text.clone()); } } }
            "cp" | "install" | "ditto" => if let Some(to) = plain.last().filter(|_| plain.len() > 1) { self.writes(to, part); },
            "truncate" => for file in &plain { self.writes(file, part); },
            // ---- disks
            "dd" => if let Some(to) = args.iter().find_map(|arg| arg.strip_prefix("of=")) { self.writes(to, part); },
            "mkfs" | "newfs" | "wipefs" | "blkdiscard" | "sgdisk" | "sfdisk" | "mkswap" | "lvremove" | "vgremove" | "pvremove" => if !args.is_empty() { self.found(Level::Stop, "it can erase a disk", part); },
            "fdisk" | "parted" | "gdisk" if !flag('l') && !plain.is_empty() => self.found(Level::Stop, "it can erase a disk", part),
            "diskpart" | "format-volume" | "clear-disk" | "initialize-disk" | "remove-partition" | "reset-physicaldisk" => self.found(Level::Stop, "it can erase a disk", part),
            "format" if dialect != Dialect::Posix && plain.first().is_some_and(|arg| arg.as_bytes().get(1) == Some(&b':')) => self.found(Level::Stop, "it can erase a disk", part),
            "diskutil" if lower.iter().any(|arg| arg.starts_with("erase") || arg.starts_with("partition") || matches!(arg.as_str(), "zerodisk" | "randomdisk" | "secureerase") || arg.starts_with("delete")) => self.found(Level::Stop, "it can erase a disk", part),
            "zpool" | "zfs" if has("destroy") => self.found(Level::Stop, "it can erase a disk", part),
            "cryptsetup" if lower.iter().any(|arg| matches!(arg.as_str(), "luksformat" | "erase" | "lukserase" | "reencrypt")) => self.found(Level::Stop, "it can erase a disk", part),
            "btrfs" if has("subvolume") && has("delete") => self.found(Level::Stop, "it can erase a disk", part),
            // ---- backups and protections
            "vssadmin" | "wmic" if has("delete") && lower.iter().any(|arg| arg.starts_with("shadow")) => self.found(Level::Stop, "it deletes the computer's backups", part),
            "wbadmin" if has("delete") => self.found(Level::Stop, "it deletes the computer's backups", part),
            "tmutil" if lower.iter().any(|arg| arg.starts_with("delete") || arg == "disable") => self.found(Level::Stop, "it deletes the computer's backups", part),
            "bcdedit" if !args.is_empty() && !has("/enum") => self.found(Level::Stop, "it changes how the computer starts", part),
            "cipher" if lower.iter().any(|arg| arg.starts_with("/w")) => self.found(Level::Stop, "it can erase a disk", part),
            "reg" if has("delete") && lower.iter().any(|arg| arg.starts_with("hklm") || arg.starts_with("hkey_local_machine")) => self.found(Level::Stop, "it deletes settings of the system", part),
            "csrutil" | "spctl" if has("disable") || has("--master-disable") || has("--global-disable") => self.found(Level::Stop, "it turns off a protection of the computer", part),
            "setenforce" if has("0") || has("permissive") => self.found(Level::Stop, "it turns off a protection of the computer", part),
            "ufw" if has("disable") || has("reset") => self.found(Level::Stop, "it turns off a protection of the computer", part),
            "iptables" | "nft" | "pfctl" if flag('F') || has("--flush") || has("flush") || name == "pfctl" && flag('d') => self.found(Level::Stop, "it turns off a protection of the computer", part),
            "set-mppreference" if lower.iter().any(|arg| arg.starts_with("-disable") || arg.starts_with("-exclusion")) => self.found(Level::Stop, "it turns off a protection of the computer", part),
            "netsh" if has("advfirewall") && has("off") => self.found(Level::Stop, "it turns off a protection of the computer", part),
            "crontab" if flag('r') => self.found(Level::Stop, "it deletes every scheduled task", part),
            // ---- programs and the computer
            "shutdown" | "reboot" | "halt" | "poweroff" | "restart-computer" | "stop-computer" => {
                if !has("-c") && !has("/a") && !has("--help") { self.found(Level::Stop, "it shuts down or restarts the computer", part); }
            }
            "systemctl" if lower.iter().any(|arg| matches!(arg.as_str(), "reboot" | "poweroff" | "halt" | "suspend" | "hibernate")) => self.found(Level::Stop, "it shuts down or restarts the computer", part),
            "kill" if args.iter().any(|arg| arg == "-1") && (args.len() == 1 || args.last().is_some_and(|arg| arg == "-1")) => self.found(Level::Stop, "it ends every program you have open", part),
            "killall" | "pkill" if flag('u') || has("-9") && plain.is_empty() => self.found(Level::Stop, "it ends every program you have open", part),
            // ---- rights
            "chmod" | "chown" | "chgrp" | "icacls" | "takeown" if flag('R') || has("--recursive") || has("/t") || has("/r") => {
                let targets: Vec<&String> = if matches!(name.as_str(), "icacls" | "takeown") { plain.iter().copied().filter(|arg| !arg.starts_with('/')).collect() } else { plain.iter().copied().skip(1).collect() };
                for target in targets {
                    match self.place.reach(target) {
                        Reach::Home | Reach::System | Reach::Unknown(true) => self.found(Level::Stop, "it changes who may use the system or your whole home folder", part),
                        Reach::Scratch => {}
                        _ => self.found(Level::Look, "it changes permissions across a whole folder", part),
                    }
                }
            }
            // ---- the project's history
            "git" => self.git(args, part),
            // ---- things that are not on this computer
            "gh" if has("api") && lower.iter().any(|arg| matches!(arg.as_str(), "delete" | "-xdelete" | "--method=delete")) => self.found(Level::Stop, "it deletes something on GitHub", part),
            "gh" if has("delete") && lower.iter().any(|arg| matches!(arg.as_str(), "repo" | "release" | "secret")) => self.found(Level::Stop, "it deletes something on GitHub", part),
            "terraform" | "tofu" | "pulumi" if has("destroy") => self.found(Level::Stop, "it takes down servers or services", part),
            "kubectl" | "oc" if has("delete") && !lower.iter().any(|arg| arg.starts_with("--dry-run")) => self.found(Level::Stop, "it takes down servers or services", part),
            "helm" if has("uninstall") || has("delete") => self.found(Level::Stop, "it takes down servers or services", part),
            "aws" | "gcloud" | "az" | "gsutil" | "heroku" | "fly" | "flyctl" | "vercel" | "netlify" | "doctl" | "wrangler" | "supabase"
                if !has("--dryrun") && !has("--dry-run") && lower.iter().any(|arg| matches!(arg.as_str(), "rm" | "rb" | "delete" | "destroy" | "remove" | "terminate-instances" | "apps:destroy" | "purge") || arg.starts_with("delete-")) => self.found(Level::Stop, "it deletes something in the cloud", part),
            "npm" | "cargo" | "gem" if has("unpublish") || has("yank") => self.found(Level::Stop, "it takes back something published", part),
            "docker" | "podman" => {
                if has("prune") && (has("--volumes") || has("volume")) || has("volume") && (has("rm") || has("remove")) || has("down") && (has("-v") || has("--volumes")) { self.found(Level::Stop, "it deletes the data of containers", part); }
                else if has("prune") || has("rm") || has("rmi") { self.found(Level::Look, "it deletes containers or images", part); }
            }
            // ---- databases
            "dropdb" | "dropuser" => self.found(Level::Stop, "it deletes a database", part),
            "psql" | "mysql" | "mariadb" | "sqlite3" | "sqlcmd" | "mongosh" | "mongo" | "redis-cli" | "cockroach" | "clickhouse-client" | "duckdb" => {
                let fed = before.filter(|before| base(&before.words[0]) == "echo").map(|before| before.words.join(" "));
                if args.iter().chain(command.input.iter()).chain(fed.iter()).any(|text| DROPS.is_match(text)) || name == "redis-cli" && (has("flushall") || has("flushdb")) { self.found(Level::Stop, "it deletes a database or a table", part); }
            }
            _ => {
                if name.starts_with("mkfs.") || name.starts_with("newfs_") { self.found(Level::Stop, "it can erase a disk", part); }
                else if words[0].contains(['/', '\\']) { self.file(&words[0], if words[0].to_ascii_lowercase().ends_with(".ps1") { Dialect::Pwsh } else if name.ends_with(".bat") { Dialect::Cmd } else { Dialect::Posix }, depth); }
            }
        }
        // `cd` in a shell of its own ends with it; here the folder stays, which only makes it stricter.
        if lower.iter().any(|arg| arg == "--no-preserve-root") { self.found(Level::Stop, "it deletes parts of the system or a whole disk", part); }
    }

    fn draft(&mut self, files: &[&String], command: &Simple) {
        if let (Some(text), Some(path)) = (&command.input, files.first().and_then(|file| self.place.resolve(file))) { self.drafts.insert(path, text.clone()); }
    }

    /// Text given to a shell as its script. What is not known of it is not guessed.
    fn inner(&mut self, code: &str, dialect: Dialect, part: &str, depth: usize) {
        if code.trim() == UNKNOWN.to_string() { return self.found(Level::Look, "it runs text that is only known when it runs", part); }
        // Quoted once already, so what is known by now is written out again as plain text.
        self.script(&code.replace(ANY, "*").replace(UNKNOWN, "$consilium_unknown"), dialect, depth + 1);
    }

    /// `before | sh`
    fn fed(&mut self, before: &Simple, part: &str, depth: usize) {
        let first = before.words.first().map(|word| base(word)).unwrap_or_default();
        match first.as_str() {
            "echo" | "printf" => { let code = before.words[1..].iter().filter(|word| !matches!(word.as_str(), "-e" | "-n" | "-en")).cloned().collect::<Vec<_>>().join(" ").replace("\\n", "\n"); self.inner(&code, Dialect::Posix, part, depth); }
            "cat" => match (&before.input, before.words.get(1)) {
                (Some(text), _) => self.script(text, Dialect::Posix, depth + 1),
                (None, Some(file)) => self.file(file, Dialect::Posix, depth),
                _ => {}
            },
            "curl" | "wget" | "fetch" | "iwr" | "irm" => self.found(Level::Stop, "it downloads and executes an unreviewed script straight away", part),
            "base64" | "xxd" | "openssl" | "gunzip" | "rev" | "tr" | "gzip" => {
                self.found(Level::Look, "it hides what it runs", part);
                if let Some(text) = before.input.as_deref().and_then(|text| base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()) {
                    self.script(&String::from_utf8_lossy(&text), Dialect::Posix, depth + 1);
                }
            }
            _ => self.found(Level::Look, "it runs what another program prints", part),
        }
    }

    fn read(&self, file: &str) -> Option<String> {
        if file.contains([UNKNOWN, ANY]) { return None; }
        let path = self.place.resolve(file)?;
        if let Some(text) = self.drafts.get(&path) { return Some(text.clone()); }
        let about = std::fs::metadata(&path).ok().filter(|about| about.is_file() && about.len() <= MOST as u64)?;
        let bytes = std::fs::read(&path).ok().filter(|bytes| !bytes[..bytes.len().min(1024)].contains(&0) && about.is_file())?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A script file that is about to be run.
    fn file(&mut self, file: &str, dialect: Dialect, depth: usize) {
        let Some(text) = self.read(file) else { return };
        match text.lines().next().filter(|line| line.starts_with("#!")) {
            Some(first) if !["sh", "bash", "zsh", "dash", "ksh"].iter().any(|shell| first.trim_end().ends_with(shell) || first.contains(&format!("{shell} "))) => self.code(&text, file, depth),
            _ => self.script(&text, dialect, depth + 1),
        }
    }

    /// Another language's source, read only for the plain ways to delete or to start a command.
    fn code(&mut self, code: &str, part: &str, depth: usize) {
        if CODE_DELETES_HOME.is_match(code) { self.found(Level::Stop, "it deletes your home folder or one of its main folders", part); }
        for found in CODE_DELETES.captures_iter(code).take(200) { self.deletes(first_text(&found), true, &found[0]); }
        for found in CODE_RUNS.captures_iter(code).take(200) { self.script(first_text(&found), Dialect::Posix, depth + 1); }
        let list = |text: &str| STRINGS.captures_iter(text).map(|found| first_text(&found).to_string()).collect::<Vec<_>>();
        let mut lists: Vec<Vec<String>> = CODE_RUNS_LIST.captures_iter(code).take(200).map(|found| list(&found[1])).collect();
        lists.extend(CODE_SPAWNS.captures_iter(code).take(200).map(|found| std::iter::once(found[1].to_string()).chain(list(&found[2])).collect()));
        for words in lists.into_iter().filter(|words| !words.is_empty()) {
            let command = Simple { written: words.join(" "), words: words.clone(), ..Simple::default() };
            self.rest(&words, &command, None, Dialect::Posix, depth);
        }
        if HIDDEN_CODE.is_match(code) { self.found(Level::Look, "it hides what it runs", part); }
    }

    fn find(&mut self, args: &[String], command: &Simple, dialect: Dialect, depth: usize) {
        let part = command.written.as_str();
        let roots: Vec<String> = { let roots: Vec<String> = args.iter().take_while(|arg| !arg.starts_with('-') && *arg != "(" && *arg != "!").cloned().collect(); if roots.is_empty() { vec![".".into()] } else { roots } };
        // With a test on the name it takes some of the files, without one all of them.
        let picks = args.iter().any(|arg| matches!(arg.as_str(), "-name" | "-iname" | "-path" | "-ipath" | "-regex" | "-newer" | "-size" | "-empty") || arg.ends_with("time"));
        // A plain name after `-name` says what `{}` will be.
        let named = args.iter().position(|arg| arg == "-name").and_then(|at| args.get(at + 1)).filter(|name| !name.contains([ANY, UNKNOWN, '*', '?', '['])).map_or("x", String::as_str);
        let runs = args.iter().position(|arg| matches!(arg.as_str(), "-exec" | "-execdir" | "-ok"));
        for root in &roots {
            let inside = matches!(self.place.reach(root), Reach::Project | Reach::Inside | Reach::Scratch);
            if args.iter().any(|arg| arg == "-delete") {
                if picks && inside { self.found(Level::Look, "it deletes the files it finds", part); } else { self.deletes(root, true, part); }
            }
            if let Some(at) = runs {
                let inner: Vec<String> = args[at + 1..].iter().take_while(|arg| *arg != ";" && *arg != "+").map(|arg| if arg == "{}" { if picks && inside { format!("{}/{named}", root.trim_end_matches('/')) } else { root.clone() } } else { arg.clone() }).collect();
                // One file at a time is all of them in the end.
                if !(picks && inside) && args.get(at + 1).is_some_and(|word| matches!(base(word).as_str(), "rm" | "unlink" | "shred" | "srm")) { self.deletes(root, true, part); }
                self.rest(&inner, command, None, dialect, depth);
            }
        }
    }

    fn git(&mut self, args: &[String], part: &str) {
        let mut at = 0;
        while at < args.len() && args[at].starts_with('-') { at += if matches!(args[at].as_str(), "-C" | "-c" | "--git-dir" | "--work-tree") { 2 } else { 1 }; }
        let Some(verb) = args.get(at) else { return };
        let rest = &args[at + 1..];
        let has = |word: &str| rest.iter().any(|arg| arg == word);
        let flag = |c: char| rest.iter().any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(c));
        let plain: Vec<&String> = rest.iter().filter(|arg| !arg.starts_with('-')).collect();
        match verb.as_str() {
            "reset" if has("--hard") => self.found(Level::Stop, "it throws away uncommitted work (git reset --hard)", part),
            "clean" if (flag('f') || has("--force")) && !flag('n') && !has("--dry-run") => self.found(Level::Stop, "it deletes files Git does not know yet (git clean)", part),
            "push" => {
                let main = plain.iter().any(|arg| matches!(arg.trim_start_matches('+').rsplit(':').next(), Some("main" | "master" | "trunk" | "release" | "production")));
                let forced = flag('f') || has("--force") || rest.iter().any(|arg| arg.starts_with("--force-with-lease") || arg.starts_with('+'));
                if has("--mirror") || forced && (main || has("--all")) || (has("--delete") || flag('d') || plain.iter().any(|arg| arg.starts_with(':'))) && main {
                    self.found(Level::Stop, "it rewrites or deletes the main history on the server", part);
                } else if forced || has("--delete") || flag('d') || plain.iter().any(|arg| arg.starts_with(':')) {
                    self.found(Level::Look, "it rewrites or deletes a branch on the server", part);
                }
            }
            "filter-branch" | "filter-repo" => self.found(Level::Stop, "it rewrites the project's whole history", part),
            "reflog" if has("expire") || has("delete") => self.found(Level::Stop, "it removes Git's own safety net", part),
            "gc" if rest.iter().any(|arg| arg.starts_with("--prune=now") || arg.starts_with("--prune=all")) => self.found(Level::Look, "it removes Git's own safety net", part),
            "stash" if has("clear") => self.found(Level::Stop, "it throws away all stashed work", part),
            "stash" if has("drop") => self.found(Level::Look, "it throws away stashed work", part),
            "checkout" | "switch" if has(".") || flag('f') || has("--force") || has("--discard-changes") => self.found(Level::Look, "it overwrites uncommitted changes", part),
            "restore" if !has("--staged") || has("--worktree") => self.found(Level::Look, "it overwrites uncommitted changes", part),
            "branch" if flag('D') || flag('d') || has("--delete") => self.found(Level::Look, "it deletes a branch", part),
            "update-ref" if flag('d') => self.found(Level::Look, "it deletes a Git reference", part),
            "worktree" if has("remove") && (flag('f') || has("--force")) => self.found(Level::Look, "it deletes a copy of the project with its unsaved work", part),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
