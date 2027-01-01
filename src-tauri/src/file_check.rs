//! Reads the files a change touched for faults that need no opinion: a file that does not parse,
//! a page or module that asks for a file nobody wrote, a merge left half done, "the rest stays the
//! same" where the rest should be. It uses no AI, runs none of the project's code, and changes
//! nothing.
//!
//! Many projects have no tests of their own (a web page, a small game), and there this is all that
//! stands between "it is done" and a page that does not open. A wrong alarm costs the AIs a round,
//! so whatever is in doubt is left alone, and what was wrong before the change does not count.

use crate::one_shot::{self, End, Limits};
use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

const QUICK: Duration = Duration::from_secs(20);
const MOST_FILES: usize = 200;
const MOST_PROGRAMS: usize = 30;
const LARGEST: u64 = 1024 * 1024;
const MOST_SAID: usize = 12;

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a pattern that compiles"));
    };
}
pattern!(COMMENT, r"(?s)<!--.*?-->");
pattern!(SCRIPT, r"(?is)<script\b([^>]*)>(.*?)</script\s*>");
pattern!(STYLE, r"(?is)(<style\b[^>]*>).*?</style\s*>");
pattern!(ASKS, r#"(?is)<(script|img|source|audio|video|link|a|iframe)\b[^>]*?\s(?:src|href)\s*=\s*["']([^"'<>]+)["']"#);
pattern!(TYPE, r#"(?i)\btype\s*=\s*["']([^"']*)["']"#);
pattern!(IMPORT, r#"^\s*(?:import\s*|(?:import|export)\b[^"'`;()]*\bfrom\s*|\}\s*from\s*)["'](\.{1,2}/[^"']+)["']"#);
pattern!(LEFT_OUT, r"(?i)^\s*(?://|#|/\*|\*|<!--|--)\s*(?:\.{3}|…)\s*(?:\(?\s*)(?:the\s+)?(?:rest\b|existing\b|remaining\b|previous\b|other\b|same\b|unchanged\b|keep\b)");

/// What is wrong with the files changed since `base`, one line each. Err when there is nothing to
/// compare with. `python` is how Python is called on this computer.
pub fn faults(project: &Path, base: &str, python: &str) -> Result<Vec<String>, String> {
    let git = |args: &[&str]| crate::ci::run_with_timeout(Path::new("git"), project, args, QUICK);
    let mut changed: BTreeSet<String> = BTreeSet::new();
    for args in [["diff", "--name-only", "--relative", "-z", "--diff-filter=d", base].as_slice(), ["ls-files", "--others", "--exclude-standard", "-z"].as_slice()] {
        changed.extend(git(args)?.split('\0').filter(|path| !path.is_empty()).map(str::to_owned));
    }
    let mut said = look(project, changed, Some(base), python);
    if said.len() > MOST_SAID {
        let more = said.len() - MOST_SAID;
        said.truncate(MOST_SAID);
        said.push(format!("...and {more} more."));
    }
    Ok(said)
}

/// The faults in these files that they did not have in `base`; all of them without one.
pub(crate) fn look(project: &Path, changed: BTreeSet<String>, base: Option<&str>, python: &str) -> Vec<String> {
    let mut said = Vec::new();
    inspect(project, changed, base, python, |_, _, _, faults| said.extend(faults));
    said
}

/// Keep each path with the exact texts checked. A diagnostic can contain colons or a file
/// name of its own, so it cannot safely be parsed to decide who should receive it.
pub(crate) fn inspect(
    project: &Path, changed: BTreeSet<String>, base: Option<&str>, python: &str,
    mut report: impl FnMut(&str, Option<&str>, &str, Vec<String>),
) {
    let git = |args: &[&str]| crate::ci::run_with_timeout(Path::new("git"), project, args, QUICK);
    let mut programs = Programs::new(python);
    for path in changed.iter().filter(|path| ours(path)).take(MOST_FILES) {
        let file = project.join(path);
        // A link may lead out of the project.
        if !std::fs::symlink_metadata(&file).is_ok_and(|about| about.is_file() && about.len() <= LARGEST) { continue; }
        let Ok(now) = std::fs::read_to_string(&file) else { continue };
        let found = read(project, path, &now, &mut programs);
        if found.is_empty() && !now.trim().is_empty() { continue; }
        let before = base.and_then(|base| git(&["show", &format!("{base}:./{path}")]).ok());
        if now.trim().is_empty() {
            if is_code(path) && before.as_ref().is_some_and(|before| !before.trim().is_empty()) {
                report(path, before.as_deref(), &now, vec![format!("{path}: error: this file had content and is empty now")]);
            }
            continue;
        }
        let known: BTreeSet<String> = before.as_deref().map(|before| read(project, path, before, &mut programs).into_iter().map(|fault| fault.about).collect()).unwrap_or_default();
        let faults: Vec<String> = found.into_iter().filter(|fault| !known.contains(&fault.about)).map(|fault| match fault.line {
            0 => format!("{path}: error: {}", fault.about),
            line => format!("{path}:{line}: error: {}", fault.about),
        }).collect();
        if !faults.is_empty() { report(path, before.as_deref(), &now, faults); }
    }
}

struct Fault { line: usize, about: String }

fn extension(path: &str) -> String {
    Path::new(path).extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn is_code(path: &str) -> bool {
    matches!(extension(path).as_str(), "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "css" | "html" | "htm" | "json" | "rs" | "go" | "java" | "cs" | "c" | "cpp" | "h" | "rb" | "php" | "swift" | "kt" | "vue" | "svelte" | "sh" | "ps1")
        || (extension(path) == "py" && !path.ends_with("__init__.py"))
}

/// Not what a tool wrote or brought, nor files that are wrong on purpose for a test.
fn ours(path: &str) -> bool {
    const NOT: [&str; 14] = ["node_modules", "vendor", "dist", "build", "out", "target", "third_party", "fixtures", "__fixtures__", "testdata", "test-data", "snapshots", "templates", ".git"];
    let lower = path.to_lowercase();
    !lower.split('/').any(|part| NOT.contains(&part)) && !lower.contains(".min.") && !lower.contains("invalid") && !lower.contains("malformed") && !lower.contains("broken")
}

fn line_of(text: &str, at: usize) -> usize {
    text.as_bytes()[..at.min(text.len())].iter().filter(|byte| **byte == b'\n').count() + 1
}

/// Blanked and not cut, so that what follows keeps its line.
fn blank(text: &str, pattern: &Regex, keep: usize) -> String {
    pattern.replace_all(text, |found: &regex::Captures| {
        let kept = if keep == 0 { "" } else { found.get(keep).map_or("", |kept| kept.as_str()) };
        format!("{kept}{}", found[0][kept.len()..].chars().map(|ch| if ch == '\n' { '\n' } else { ' ' }).collect::<String>())
    }).into_owned()
}

fn read(project: &Path, path: &str, text: &str, programs: &mut Programs) -> Vec<Fault> {
    let mut found = Vec::new();
    let kind = extension(path);
    let ours_to_read = is_code(path) || kind == "py";
    let start = |mark: &str| text.lines().position(|line| line.starts_with(mark));
    if let (Some(line), Some(_), Some(_)) = (start("<<<<<<< "), text.lines().position(|line| line.trim_end() == "======="), start(">>>>>>> ")) {
        // Whatever else is said about such a file comes from this.
        return vec![Fault { line: line + 1, about: "a merge was left half done (its <<<<<<< and >>>>>>> marks are still here)".into() }];
    }
    if ours_to_read {
        for (at, line) in text.lines().enumerate().filter(|(_, line)| LEFT_OUT.is_match(line)) {
            found.push(Fault { line: at + 1, about: format!("part of the file seems to be left out: {}", short(line)) });
        }
    }
    match kind.as_str() {
        "json" => found.extend(json(path, text)),
        "css" => found.extend(braces(text)),
        "html" | "htm" => found.extend(page(project, path, text, programs)),
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" => {
            found.extend(imports(project, path, text));
            if matches!(kind.as_str(), "js" | "mjs" | "cjs") && !compiled(project) { found.extend(programs.script(text, 0)); }
        }
        "py" => found.extend(programs.python(text)),
        other => found.extend(programs.other(other, text)),
    }
    found
}

fn short(line: &str) -> String {
    let line = line.trim();
    if line.chars().count() > 100 { format!("{}…", line.chars().take(100).collect::<String>()) } else { line.to_owned() }
}

fn json(path: &str, text: &str) -> Option<Fault> {
    // These may hold comments, whatever their name says.
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let loose = name.starts_with("tsconfig") || name.starts_with("jsconfig") || name.starts_with('.') || name.starts_with("devcontainer")
        || path.split('/').any(|part| part.starts_with('.')) || text.lines().any(|line| { let line = line.trim_start(); line.starts_with("//") || line.starts_with("/*") });
    if loose { return None; }
    let error = serde_json::from_str::<serde::de::IgnoredAny>(text.trim_start_matches('\u{feff}')).err()?;
    // Several values one after the other: a log that is only called .json.
    if error.to_string().starts_with("trailing characters") { return None; }
    let about = error.to_string();
    Some(Fault { line: error.line(), about: format!("not valid JSON: {}", about.split(" at line ").next().unwrap_or(&about)) })
}

/// Braces of a style sheet that do not close, outside comments and strings.
fn braces(text: &str) -> Option<Fault> {
    let (mut open, mut line) = (Vec::new(), 1);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\n' => line += 1,
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for ch in chars.by_ref() {
                    if ch == '\n' { line += 1; }
                    if last == '*' && ch == '/' { break; }
                    last = ch;
                }
            }
            '\\' => { chars.next(); }
            '"' | '\'' => while let Some(inside) = chars.next() {
                match inside {
                    '\\' => { if chars.next() == Some('\n') { line += 1; } }
                    '\n' => { line += 1; break; }
                    inside if inside == ch => break,
                    _ => {}
                }
            },
            '{' => open.push(line),
            '}' if open.pop().is_none() => { return Some(Fault { line, about: "a } closes nothing".into() }); },
            _ => {}
        }
    }
    open.last().map(|line| Fault { line: *line, about: "this { is never closed".into() })
}

/// The project's scripts go through a compiler first, so they need not be plain JavaScript.
fn compiled(project: &Path) -> bool {
    ["react", "babel", "preact", "flow-bin", "solid-js", "\"vite\"", "webpack", "typescript"].iter()
        .any(|tool| std::fs::read_to_string(project.join("package.json")).is_ok_and(|text| text.contains(tool)))
}

/// Where a file asked for from `path` would be: only what is inside the project can be looked for.
fn beside(path: &str, asked: &str) -> Option<PathBuf> {
    let mut out: Vec<Component> = Path::new(path).parent()?.components().collect();
    for part in Path::new(asked).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => { out.pop()?; }
            Component::Normal(_) => out.push(part),
            _ => return None,
        }
    }
    Some(out.iter().collect())
}

fn imports(project: &Path, path: &str, text: &str) -> Vec<Fault> {
    const ENDS: [&str; 15] = ["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "d.ts", "d.mts", "json", "css", "vue", "svelte", "node"];
    let mut fenced = false;
    text.lines().enumerate().filter_map(|(at, line)| {
        // Lines of a text in backticks are not this file's own.
        let inside = fenced;
        if line.matches('`').count() % 2 == 1 { fenced = !fenced; }
        if inside { return None; }
        let asked = IMPORT.captures(line)?.get(1)?.as_str();
        let place = beside(path, asked.split(['?', '#']).next()?)?;
        let shown = place.to_string_lossy().replace('\\', "/");
        if !ours(&shown) || shown.contains("generated") { return None; }
        let place = project.join(&place);
        let there = place.exists() || ENDS.iter().any(|end| {
            let mut name = place.as_os_str().to_owned();
            name.push(format!(".{end}"));
            Path::new(&name).is_file() || place.with_extension(end).is_file()
        });
        (!there).then(|| Fault { line: at + 1, about: format!("imports {asked}, but there is no {shown}") })
    }).collect()
}

fn page(project: &Path, path: &str, text: &str, programs: &mut Programs) -> Vec<Fault> {
    // A template: what it asks for is filled in later.
    if ["{{", "{%", "<%", "<?"].iter().any(|mark| text.contains(mark)) { return Vec::new(); }
    let mut found = Vec::new();
    let text = blank(text, &COMMENT, 0);
    for script in SCRIPT.captures_iter(&text) {
        let kind = TYPE.captures(&script[1]).map(|kind| kind[1].to_lowercase()).unwrap_or_default();
        let Some(body) = script.get(2).filter(|body| !body.as_str().trim().is_empty()) else { continue };
        if matches!(kind.as_str(), "" | "module" | "text/javascript" | "application/javascript") {
            found.extend(programs.script(body.as_str(), line_of(&text, body.start()) - 1));
        }
    }
    // Pages written inside a script or a style ask for nothing themselves.
    let tags = SCRIPT.replace_all(&text, |script: &regex::Captures| {
        let body = script.get(2).map_or("", |body| body.as_str());
        script[0].replacen(body, &body.chars().map(|ch| if ch == '\n' { '\n' } else { ' ' }).collect::<String>(), 1)
    }).into_owned();
    let tags = blank(&tags, &STYLE, 1);
    for tag in ASKS.captures_iter(&tags) {
        let (kind, asked) = (tag[1].to_lowercase(), tag[2].trim());
        let plain = asked.split(['?', '#']).next().unwrap_or_default();
        // An address, a place on this page, one from the site's root, or one worked out later.
        if plain.is_empty() || asked.starts_with('/') || plain.contains(':') || plain.contains(['$', '{', '%', '*']) { continue; }
        // A link without an ending may be a route.
        if kind == "a" && !matches!(extension(plain).as_str(), "html" | "htm") { continue; }
        if kind == "iframe" && extension(plain).is_empty() { continue; }
        let Some(place) = beside(path, plain) else { continue };
        let shown = place.to_string_lossy().replace('\\', "/");
        if !ours(&shown) || project.join(&place).exists() || project.join("public").join(&place).exists() || project.join("static").join(&place).exists() { continue; }
        // What a build writes is told to Git as something to leave out.
        if crate::ci::run_with_timeout(Path::new("git"), project, &["check-ignore", "--quiet", &shown], QUICK).is_ok() { continue; }
        let at = tag.get(2).map_or(0, |asked| asked.start());
        found.push(Fault { line: line_of(&tags, at), about: format!("the page asks for {plain}, but there is no {shown}") });
    }
    found
}

/// What Node says is wrong with a script, empty when nothing is; None when it could not tell.
fn complaints(node: &Path, folder: &Path, file: &Path) -> Option<String> {
    let mut command = std::process::Command::new(node);
    command.current_dir(folder).arg("--check").arg(file).env("NO_COLOR", "1").env_remove("NODE_OPTIONS");
    let out = one_shot::run_blocking(command, Limits { time: QUICK, keep: one_shot::ANSWER, stop: None }).ok()?;
    match out.end {
        End::Exited(status) if status.success() => Some(String::new()),
        End::Exited(_) => Some(out.stderr.text()),
        _ => None,
    }
}

/// Node and Python say whether a file parses, without running it.
struct Programs {
    node: Option<PathBuf>,
    python: String,
    no_python: bool,
    left: usize,
    folder: PathBuf,
}

impl Drop for Programs {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.folder); }
}

impl Programs {
    fn new(python: &str) -> Self {
        let name = format!("node{}", std::env::consts::EXE_SUFFIX);
        let node = crate::searchpath::dirs().into_iter().map(|dir| dir.join(&name)).find(|node| node.is_file());
        Self { node, python: python.into(), no_python: false, left: MOST_PROGRAMS, folder: std::env::temp_dir().join(format!("consilium-reads-{}", uuid::Uuid::new_v4())) }
    }

    fn put(&mut self, name: &str, text: &str) -> Option<PathBuf> {
        std::fs::create_dir_all(&self.folder).ok()?;
        let file = self.folder.join(name);
        std::fs::write(&file, text).ok()?;
        Some(file)
    }

    /// Wrong only when it is wrong both as a module and as a plain script: nothing in the file
    /// says which it is.
    fn script(&mut self, text: &str, lines_before: usize) -> Option<Fault> {
        let node = self.node.clone()?;
        if self.left == 0 { return None; }
        self.left -= 1;
        let mut said = None;
        for name in ["script.mjs", "script.cjs"] {
            let file = self.put(name, text)?;
            match complaints(&node, &self.folder, &file)? {
                why if why.is_empty() => return None,
                why => {
                    let about = why.lines().find(|line| line.contains("SyntaxError"))?.trim().to_owned();
                    let line = why.lines().find_map(|line| line.trim_end().rsplit_once(&format!("{name}:"))?.1.parse::<usize>().ok()).unwrap_or(0);
                    said = Some(Fault { line: if line == 0 { 0 } else { line + lines_before }, about });
                }
            }
        }
        said
    }

    fn other(&mut self, kind: &str, text: &str) -> Option<Fault> {
        if self.left == 0 || !crate::syntax_programs::reads(kind) { return None; }
        self.left -= 1;
        let name = format!("read.{kind}");
        self.put(&name, text)?;
        crate::syntax_programs::fault(kind, text, &self.folder, &name).map(|(line, about)| Fault { line, about })
    }

    fn python(&mut self, text: &str) -> Option<Fault> {
        const READ: &str = "import ast,sys\ntry:\n ast.parse(open(sys.argv[1],'rb').read())\nexcept SyntaxError as e:\n print('FAULT',e.lineno or 0,type(e).__name__+': '+str(e.msg))\nelse:\n print('FINE')";
        if self.no_python || self.left == 0 { return None; }
        self.left -= 1;
        let file = self.put("read.py", text)?;
        let said = crate::ci::run_with_timeout(Path::new(&self.python), &self.folder, &["-I", "-c", READ, &file.to_string_lossy()], QUICK).unwrap_or_default();
        if said.trim() == "FINE" { return None; }
        let Some(rest) = said.trim().strip_prefix("FAULT ") else { self.no_python = true; return None };
        let (line, about) = rest.split_once(' ')?;
        // Python 2 is not wrong, only old.
        if about.contains("parentheses in call to 'print'") { return None; }
        Some(Fault { line: line.parse().unwrap_or(0), about: about.to_owned() })
    }
}
