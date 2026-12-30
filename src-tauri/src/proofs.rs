//! Checks a proof with the Lean or Coq that is installed on this computer (Coq is called Rocq in
//! its newer versions). The person picks a proof an AI wrote, or writes one, reads it, and lets it
//! be checked once.
//!
//! A proof is a program for its checker, and both checkers can be told to run other code. A text
//! that asks for that is refused, by the words such a thing needs, before anything starts. What is
//! left is only read by the checker, in a folder of its own that is deleted afterwards.
//!
//! "No error" is not yet a proof: a gap (`sorry`, `Admitted`) and an axiom made up for the purpose
//! are both accepted by the checkers. So each theorem is asked what it rests on, and what it says
//! is shown in the checker's own words, because a proof of the wrong statement is worth nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::one_shot::{self, End, Keep, Limits};
use crate::store::Event;

pub const SWITCH: &str = "proof_check";
const TIME: Duration = Duration::from_secs(120);
const MAX_TEXT: usize = 200_000;
const MAX_THEOREMS: usize = 40;
const MAX_NOTES: usize = 40;
const HISTORY: usize = 100;
/// A proof that was shown and not answered is forgotten with the hour.
const WAITS: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Lean,
    Coq,
}

impl Language {
    fn of(tag: &str) -> Option<Self> {
        match tag {
            "lean" | "lean4" => Some(Language::Lean),
            "coq" | "rocq" | "gallina" => Some(Language::Coq),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self { Language::Lean => "Lean 4", Language::Coq => "Coq" }
    }
}

/// A checker that is installed.
#[derive(Clone, Debug, PartialEq)]
struct Checker {
    program: PathBuf,
    /// What goes before the options: `rocq` is one program for many jobs.
    first: Vec<String>,
}

/// The file a Lean toolchain manager keeps a version under: `leanprover/lean4:v4.20.0`.
fn toolchain_folder(name: &str) -> String {
    name.trim().replace('/', "--").replace(':', "---")
}

/// Lean, straight from its own folder. The `lean` that the toolchain manager puts on the search
/// path is passed over: it downloads a missing version by itself, which nobody asked for.
fn lean(home: Option<&Path>, on_path: Option<PathBuf>, wanted: Option<&str>) -> Option<Checker> {
    let file = format!("lean{}", std::env::consts::EXE_SUFFIX);
    let toolchains = home.map(|home| home.join(".elan/toolchains"));
    let mut found: Vec<PathBuf> = toolchains.iter().filter_map(|dir| std::fs::read_dir(dir).ok()).flatten().flatten()
        .map(|entry| entry.path()).filter(|dir| dir.join("bin").join(&file).is_file()).collect();
    found.sort_by_key(|dir| (version_order(&dir.file_name().unwrap_or_default().to_string_lossy()), dir.clone()));
    let wanted = wanted.map(toolchain_folder);
    let own = found.iter().find(|dir| dir.file_name().is_some_and(|name| Some(name.to_string_lossy().as_ref()) == wanted.as_deref())).or(found.last());
    let managed = |path: &Path| {
        let real = path.canonicalize().unwrap_or_else(|_| path.into());
        path.components().any(|part| part.as_os_str() == ".elan") || real.file_stem().is_some_and(|name| name == "elan")
    };
    let program = own.map(|dir| dir.join("bin").join(&file)).or_else(|| on_path.filter(|path| !managed(path)))?;
    Some(Checker { program, first: vec![] })
}

/// The numbers of a version in order, a release after its own candidates.
fn version_order(name: &str) -> (Vec<u32>, bool) {
    let version = name.rsplit('v').next().unwrap_or(name);
    let (numbers, candidate) = version.split_once("-rc").map_or((version, false), |(numbers, _)| (numbers, true));
    (numbers.split('.').filter_map(|part| part.parse().ok()).collect(), !candidate)
}

fn checker(language: Language, workspace: Option<&Path>) -> Option<Checker> {
    let on_path = crate::local_health::installed;
    match language {
        Language::Lean => {
            let wanted = workspace.and_then(|dir| std::fs::read_to_string(dir.join("lean-toolchain")).ok());
            lean(dirs::home_dir().as_deref(), on_path("lean"), wanted.as_deref())
        }
        Language::Coq => on_path("coqc").map(|program| Checker { program, first: vec![] })
            .or_else(|| on_path("rocq").map(|program| Checker { program, first: vec!["compile".into()] })),
    }
}

async fn version(checker: &Checker) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(&checker.program);
    cmd.arg("--version").current_dir(std::env::temp_dir());
    let limits = Limits { time: Duration::from_secs(20), keep: Keep::Ends(4_000), stop: None };
    let done = one_shot::run(cmd, None, limits).await.map_err(|error| format!("{} could not be started: {error}", checker.program.display()))?;
    let said = done.stdout.text();
    let line = said.lines().next().unwrap_or_default().trim();
    if !done.success() || line.is_empty() {
        return Err(format!("{} did not say which version it is", checker.program.display()));
    }
    Ok(short_version(line))
}

fn short_version(line: &str) -> String {
    let line = line.trim_start_matches("The ");
    match line.strip_prefix("Lean (version ") {
        Some(rest) => format!("Lean {}", rest.split([',', ')']).next().unwrap_or(rest)),
        None => line.into(),
    }
}

/// Words with which a proof has its checker run code, load a program or touch other files. In Lean,
/// code for the checker itself is written with the names under `Lean`, and all that reaches a file or
/// a program is under `IO`; a proof needs neither.
const LEAN_REFUSED: &[&str] = &[
    "#eval", "#eval!", "run_cmd", "run_elab", "run_meta", "run_tac", "by_elab", "elab", "elab_rules", "macro", "macro_rules", "syntax", "declare_syntax_cat",
    "initialize", "builtin_initialize", "init", "simproc", "dsimproc", "simproc_decl", "dsimproc_decl", "unsafe", "implemented_by", "extern", "export_c",
    "command_elab", "term_elab", "tactic", "command_parser", "term_parser", "tactic_parser", "MetaM", "TacticM", "CommandElabM", "TermElabM", "CoreM",
    "MacroM", "IO", "EIO", "BaseIO", "Lean", "Lake", "delab", "app_delab", "app_unexpander", "category_formatter", "formatter", "parenthesizer", "include_str", "load_dynlib", "decreasing_by_code", "csimp", "#guard_msgs", "#exit", "debug.skipKernelTC",
];
const COQ_REFUSED: &[&str] = &[
    "Declare ML Module", "Redirect", "Extraction Library", "Extraction \"", "Separate Extraction", "Load", "Cd", "Add LoadPath", "Add Rec LoadPath", "Add ML Path",
    "Drop", "Write State", "Restore State", "native_compute", "Guard Checking", "Positivity Checking", "Universe Checking", "bypass_check", "Fail Declare",
    "Back", "BackTo", "Reset", "Quit", "Print Universes", "Print Sorted Universes", "Extraction TestCompile", "native_cast_no_check", "Tactic Notation", "Elpi", "MetaCoq", "MetaRocq",
];

/// The text to look for such words in: without its comments, so a remark about a tactic does not
/// have a proof refused. Only where it is certain what a comment is. A text with quotes, or with a
/// comment mark that touches something before it, may be read otherwise by the checker, and what is
/// taken for a comment here could be code there; of such a text every word counts.
fn searched(language: Language, text: &str) -> std::borrow::Cow<'_, str> {
    let opens: &[&str] = match language { Language::Lean => &["--", "/-"], Language::Coq => &["(*"] };
    let certain = !text.contains(['"', '«']) && {
        let left = without_comments(language, text);
        // Only what stands outside the comments found has to be looked at again.
        let marks = |line: &str| opens.iter().any(|open| line.match_indices(open).any(|(at, _)| line[..at].chars().next_back().is_some_and(|c| !c.is_whitespace())));
        !text.lines().zip(left.lines()).any(|(line, left)| left.trim() != "" && marks(line))
    };
    if certain { without_comments(language, text).into() } else { text.into() }
}

/// The word that has this proof refused, and its line.
fn refused(language: Language, text: &str) -> Option<(usize, &'static str)> {
    let text = &*searched(language, text);
    let list = match language { Language::Lean => LEAN_REFUSED, Language::Coq => COQ_REFUSED };
    let part_of_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\'');
    // White space of any kind stands for one space, so a command split over two lines is found.
    let lines: Vec<usize> = text.char_indices().filter(|(_, c)| *c == '\n').map(|(at, _)| at).collect();
    list.iter().filter_map(|word| {
        let parts: Vec<&str> = word.split(' ').collect();
        text.match_indices(parts[0]).find_map(|(at, first)| {
            let mut rest = &text[at + first.len()..];
            for part in &parts[1..] {
                rest = rest.trim_start().strip_prefix(part)?;
            }
            let before = text[..at].chars().next_back().is_none_or(|c| !part_of_word(c) || !first.starts_with(part_of_word));
            let after = rest.chars().next().is_none_or(|c| !part_of_word(c)) || word.ends_with('"');
            (before && after).then(|| (lines.partition_point(|end| *end < at) + 1, *word))
        })
    }).min()
}

/// Whether the text gives signs a meaning of its own. What a theorem says is printed with them, so
/// `2 + 2 = 5` may then stand for something else.
fn own_signs(language: Language, text: &str) -> bool {
    let words: &[&str] = match language {
        Language::Lean => &["notation", "notation3", "infix", "infixl", "infixr", "prefix", "postfix"],
        Language::Coq => &["Notation", "Infix"],
    };
    without_comments(language, text).split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| words.contains(&word))
}

/// The text without its comments, each letter of them a space, so places stay the same.
fn without_comments(language: Language, text: &str) -> String {
    let (open, close) = match language { Language::Lean => ("/-", "-/"), Language::Coq => ("(*", "*)") };
    let (mut out, mut rest, mut depth) = (String::with_capacity(text.len()), text, 0usize);
    let mut line_comment = false;
    while let Some(c) = rest.chars().next() {
        let taken = if line_comment {
            line_comment = c != '\n';
            out.push(if c == '\n' { '\n' } else { ' ' });
            c.len_utf8()
        } else if rest.starts_with(open) {
            depth += 1;
            out.push_str("  ");
            2
        } else if depth > 0 && rest.starts_with(close) {
            depth -= 1;
            out.push_str("  ");
            2
        } else if depth == 0 && language == Language::Lean && rest.starts_with("--") {
            line_comment = true;
            out.push_str("  ");
            2
        } else {
            out.push(if depth > 0 && c != '\n' { ' ' } else { c });
            c.len_utf8()
        };
        rest = &rest[taken..];
    }
    out
}

/// The full names of the theorems a proof declares, in order.
fn theorems(language: Language, text: &str) -> Vec<String> {
    let text = without_comments(language, text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let name = |at: usize| words.get(at).map(|word| word.split([':', '(', '{', '[', '⦃', ';']).next().unwrap_or_default().trim_end_matches('.')).filter(|name| !name.is_empty());
    let mut scopes: Vec<Option<&str>> = Vec::new();
    let mut found: Vec<String> = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let starts = match language { Language::Lean => matches!(*word, "theorem" | "lemma"), Language::Coq => matches!(*word, "Theorem" | "Lemma" | "Corollary" | "Proposition" | "Fact" | "Remark" | "Example" | "Property") };
        if starts {
            let Some(name) = name(at + 1) else { continue };
            let full = match name.strip_prefix("_root_.") {
                Some(name) => name.to_string(),
                None => scopes.iter().flatten().copied().chain([name]).collect::<Vec<_>>().join("."),
            };
            if !found.contains(&full) {
                found.push(full);
            }
            continue;
        }
        match (language, *word) {
            (Language::Lean, "namespace") => scopes.push(name(at + 1)),
            (Language::Lean, "section" | "mutual") => scopes.push(None),
            (Language::Lean, "end") => { scopes.pop(); }
            (Language::Coq, "Section") => scopes.push(None),
            (Language::Coq, "Module") if words.get(at + 1).is_some_and(|name| name.ends_with('.')) => scopes.push(name(at + 1)),
            (Language::Coq, "End") => { scopes.pop(); }
            _ => {}
        }
    }
    found.truncate(MAX_THEOREMS);
    found
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Every theorem is proved, from the checker's own logic alone.
    Proved,
    /// Proved, but only if something the text or a library takes for granted is true.
    Assumes,
    /// The checker found nothing wrong, and there is no named theorem to ask about.
    Accepted,
    /// What a theorem rests on could not be read.
    Unclear,
    /// A proof has a gap in it.
    Gap,
    Failed,
    OutOfTime,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theorem {
    pub name: String,
    /// What it says, in the checker's words. Empty when that could not be read.
    pub says: String,
    /// What it takes for granted beyond the checker's logic.
    pub assumes: Vec<String>,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// 0 when it belongs to no line.
    pub line: usize,
    pub error: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub verdict: Verdict,
    pub language: Language,
    pub checker: String,
    pub at_ms: u64,
    pub took_ms: u64,
    pub theorems: Vec<Theorem>,
    pub notes: Vec<Note>,
}

/// The three axioms of Lean's own logic, which its standard library uses throughout.
const LEAN_OWN: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];

/// What is added after a proof, so the checker says what each theorem states and rests on.
/// `mark` is made up for this run, so the proof cannot print it.
fn questions(language: Language, names: &[String], mark: &str) -> String {
    let mut out = String::from("\n");
    for (at, name) in names.iter().enumerate() {
        match language {
            Language::Lean => out.push_str(&format!("#check @_root_.{name}\n#print axioms _root_.{name}\n")),
            Language::Coq => out.push_str(&format!(
                "Goal True. idtac \"{mark} {at} says\". exact I. Qed.\nCheck {name}.\nGoal True. idtac \"{mark} {at} rests\". exact I. Qed.\nPrint Assumptions {name}.\n")),
        }
    }
    if language == Language::Coq && !names.is_empty() {
        out.push_str(&format!("Goal True. idtac \"{mark} end\". exact I. Qed.\n"));
    }
    out
}

fn verdict_of(gap: bool, assumes: &[String]) -> Verdict {
    if gap { Verdict::Gap } else if assumes.is_empty() { Verdict::Proved } else { Verdict::Assumes }
}

fn together(theorems: &[Theorem], notes: &[Note], gap: bool) -> Verdict {
    if notes.iter().any(|note| note.error) {
        return Verdict::Failed;
    }
    theorems.iter().map(|theorem| theorem.verdict).chain(gap.then_some(Verdict::Gap)).max().unwrap_or(Verdict::Accepted)
}

/// Lean's messages, one JSON object on each line. Lines after `last` are answers to `questions`.
fn read_lean(said: &str, names: &[String], last: usize) -> (Verdict, Vec<Theorem>, Vec<Note>) {
    let mut theorems: Vec<Theorem> = names.iter().map(|name| Theorem { name: name.clone(), says: String::new(), assumes: vec![], verdict: Verdict::Unclear }).collect();
    let (mut notes, mut gap) = (Vec::new(), false);
    for line in said.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            if !line.trim().is_empty() && !line.starts_with('[') {
                notes.push(Note { line: 0, error: false, text: line.trim().into() });
            }
            continue;
        };
        let text = message["data"].as_str().unwrap_or_default().trim().to_string();
        let error = message["severity"] == "error";
        let at = message["pos"]["line"].as_u64().unwrap_or(0) as usize;
        if at <= last {
            gap |= message["severity"] == "warning" && text.contains("declaration uses") && text.contains("sorry");
            notes.push(Note { line: at, error, text });
            continue;
        }
        let asked = at - last - 1;
        let Some(theorem) = theorems.get_mut(asked / 2).filter(|_| !error) else {
            // An unfinished comment or block swallows the questions: the text itself is not whole.
            if error && names.get(asked / 2).is_none() {
                notes.push(Note { line: last, error, text });
            }
            continue;
        };
        if asked.is_multiple_of(2) {
            theorem.says = text;
        } else if let Some(axioms) = text.split_once("depends on axioms: [").map(|(_, rest)| rest.trim_end().trim_end_matches(']')) {
            let axioms: Vec<&str> = axioms.split(',').map(str::trim).collect();
            theorem.assumes = axioms.iter().filter(|one| !LEAN_OWN.contains(one) && **one != "sorryAx").map(|one| one.to_string()).collect();
            theorem.verdict = verdict_of(axioms.contains(&"sorryAx"), &theorem.assumes);
        } else if text.contains("does not depend on any axioms") {
            theorem.verdict = Verdict::Proved;
        }
    }
    (together(&theorems, &notes, gap), theorems, notes)
}

/// Coq's answers stand between the marks of `questions`; its complaints name a line.
fn read_coq(said: &str, complained: &str, names: &[String], last: usize, mark: &str) -> (Verdict, Vec<Theorem>, Vec<Note>) {
    let answer = |at: usize, what: &str| -> Option<String> {
        let start = format!("{mark} {at} {what}\n");
        let from = said.find(&start)? + start.len();
        let to = said[from..].find(mark)? + from;
        Some(said[from..to].trim().to_string())
    };
    let theorems: Vec<Theorem> = names.iter().enumerate().map(|(at, name)| {
        let says = answer(at, "says").map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let Some(rests) = answer(at, "rests") else {
            return Theorem { name: name.clone(), says, assumes: vec![], verdict: Verdict::Unclear };
        };
        // One axiom starts at the edge; the lines of a long statement are set in.
        let mut axioms: Vec<String> = Vec::new();
        for line in rests.lines().skip(1).filter(|line| !line.trim().is_empty()) {
            match axioms.last_mut() {
                Some(axiom) if line.starts_with(' ') => axiom.push_str(&format!(" {}", line.trim())),
                _ => axioms.push(line.trim().into()),
            }
        }
        if !rests.starts_with("Closed under the global context") && axioms.is_empty() {
            return Theorem { name: name.clone(), says, assumes: vec![], verdict: Verdict::Unclear };
        }
        let short = name.rsplit('.').next().unwrap_or(name);
        let own = |axiom: &str| axiom.split([' ', ':']).next().is_some_and(|found| found == name || found.rsplit('.').next() == Some(short) && name.ends_with(found));
        let gap = axioms.iter().any(|axiom| own(axiom));
        axioms.retain(|axiom| !own(axiom));
        Theorem { name: name.clone(), says, verdict: verdict_of(gap, &axioms), assumes: axioms }
    }).collect();
    let mut notes: Vec<Note> = Vec::new();
    for line in complained.lines() {
        if let Some(place) = line.strip_prefix("File ").and_then(|rest| rest.split_once(", line ")).map(|(_, rest)| rest) {
            let line = place.split(|c: char| !c.is_ascii_digit()).next().and_then(|digits| digits.parse().ok()).unwrap_or(0);
            notes.push(Note { line, error: false, text: String::new() });
        } else if let Some(note) = notes.last_mut() {
            note.error |= note.text.is_empty() && line.starts_with("Error");
            note.text.push_str(line);
            note.text.push('\n');
        } else if !line.trim().is_empty() {
            notes.push(Note { line: 0, error: line.starts_with("Error"), text: line.into() });
        }
    }
    notes.iter_mut().for_each(|note| note.text = note.text.trim().trim_start_matches("Error:").trim().to_string());
    // A theorem that is not there to ask about shows as unclear; the error about it is about our own line.
    let past_the_end = notes.iter().any(|note| note.error && note.line > last);
    notes.retain(|note| note.line <= last);
    if past_the_end && !said.contains(mark) && !notes.iter().any(|note| note.error) {
        // Not even the first question was answered: the proof is still open where our lines begin.
        notes.push(Note { line: last, error: true, text: "The text ends in the middle of something: a proof, a sentence or a comment is still open.".into() });
    }
    (together(&theorems, &notes, false), theorems, notes)
}

/// The built libraries of a project, for proofs that import them. They are the project's own
/// programs: Lean runs the start-up code of what it imports, so they are only used when asked for.
fn project_libraries(language: Language, workspace: &Path) -> Vec<PathBuf> {
    match language {
        Language::Lean => {
            let packages = std::fs::read_dir(workspace.join(".lake/packages")).into_iter().flatten().flatten().map(|entry| entry.path());
            let mut found: Vec<PathBuf> = packages.chain([workspace.to_path_buf()])
                .flat_map(|package| [".lake/build/lib/lean", ".lake/build/lib"].map(|end| package.join(end)))
                .filter(|dir| dir.is_dir()).collect();
            // The newer place is inside the older one.
            let all = found.clone();
            found.retain(|dir| !all.contains(&dir.join("lean")));
            found.sort();
            found
        }
        Language::Coq => Some(workspace.join("_CoqProject")).filter(|file| file.is_file()).into_iter().collect(),
    }
}

/// `-Q` and `-R` of a `_CoqProject`, for folders inside the project only.
fn coq_folders(file: &Path) -> Vec<std::ffi::OsString> {
    let (text, root) = (std::fs::read_to_string(file).unwrap_or_default(), file.parent().unwrap_or(file));
    let words: Vec<&str> = text.lines().filter(|line| !line.trim_start().starts_with('#')).flat_map(str::split_whitespace).collect();
    words.windows(3).filter(|part| matches!(part[0], "-Q" | "-R")).filter_map(|part| {
        let dir = root.join(part[1]).canonicalize().ok()?;
        dir.starts_with(root.canonicalize().ok()?).then(|| [part[0].into(), crate::worktree::plain(&dir).into_os_string(), part[2].trim_matches('"').into()])
    }).flatten().collect()
}

/// A proof that was shown to the person and may be checked once.
#[derive(Clone)]
struct Prepared {
    language: Language,
    text: String,
    checker: Checker,
    version: String,
    libraries: Vec<PathBuf>,
    made: Instant,
}

/// Runs the checker over a prepared proof.
async fn check(folder: &Path, proof: &Prepared, time: Duration, stop: &CancellationToken) -> Result<Report, String> {
    let names = theorems(proof.language, &proof.text);
    let mark = format!("consilium-{}", uuid::Uuid::new_v4().simple());
    let last = proof.text.split('\n').count();
    std::fs::create_dir_all(folder).map_err(|error| format!("no folder for the proof could be made: {error}"))?;
    let file = match proof.language { Language::Lean => "Proof.lean", Language::Coq => "Proof.v" };
    let started = Instant::now();
    let done = async {
        std::fs::write(folder.join(file), format!("{}{}", proof.text, questions(proof.language, &names, &mark))).map_err(|error| format!("the proof could not be written: {error}"))?;
        let mut cmd = tokio::process::Command::new(&proof.checker.program);
        cmd.args(&proof.checker.first).current_dir(folder);
        match proof.language {
            Language::Lean => {
                cmd.arg("--json").arg(file).env_remove("LEAN_PATH");
                if let Some(path) = (!proof.libraries.is_empty()).then(|| std::env::join_paths(&proof.libraries).ok()).flatten() {
                    cmd.env("LEAN_PATH", path);
                }
            }
            Language::Coq => {
                cmd.arg("-q").args(proof.libraries.iter().flat_map(|file| coq_folders(file))).arg(file).env_remove("COQPATH").env_remove("ROCQPATH");
            }
        }
        one_shot::run(cmd, None, Limits { time, keep: Keep::Whole(4 * 1024 * 1024), stop: Some(stop) }).await
            .map_err(|error| format!("{} could not be started: {error}", proof.checker.program.display()))
    }.await;
    let _ = std::fs::remove_dir_all(folder);
    let done = done?;
    let (said, complained) = (done.stdout.text(), done.stderr.text());
    let (mut verdict, theorems, mut notes) = match proof.language {
        Language::Lean => {
            let (verdict, theorems, mut notes) = read_lean(&said, &names, last);
            notes.extend(complained.lines().filter(|line| !line.trim().is_empty()).map(|line| Note { line: 0, error: false, text: line.into() }));
            (verdict, theorems, notes)
        }
        Language::Coq => read_coq(&said, &complained, &names, last, &mark),
    };
    match done.end {
        End::OutOfTime => verdict = Verdict::OutOfTime,
        End::Stopped => verdict = Verdict::Stopped,
        End::TooMuch => return Err("The checker printed more than can be read, so there is no result.".into()),
        // A checker that failed has not accepted anything, whatever could be read of its answer.
        End::Exited(status) if !status.success() && verdict < Verdict::Unclear => verdict = Verdict::Failed,
        End::Exited(_) => {}
    }
    if own_signs(proof.language, &proof.text) {
        notes.push(Note { line: 0, error: false, text: "This text defines signs of its own, and what a theorem says is shown with them. Look up what each one stands for before you trust the statement.".into() });
    }
    notes.sort_by_key(|note| (!note.error, note.line));
    notes.truncate(MAX_NOTES);
    let folder = crate::worktree::plain(folder).to_string_lossy().into_owned();
    notes.iter_mut().for_each(|note| note.text = clip(&note.text.replace(&folder, ""), 2_000));
    Ok(Report { verdict, language: proof.language, checker: proof.version.clone(), at_ms: crate::store::now_ms(), took_ms: started.elapsed().as_millis() as u64, theorems, notes })
}

fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.into() } else { text.chars().take(most).chain(['…']).collect() }
}

/// What was found, kept by the proof's own print, so a proof in a conversation shows it again.
/// The proof itself is not kept.
#[derive(Default, Serialize, Deserialize)]
struct Checked {
    #[serde(default)]
    checked: Vec<(String, Report)>,
}

static WRITING: Mutex<()> = Mutex::new(());

fn print_of(language: Language, text: &str) -> String {
    use sha2::Digest;
    crate::watchdog::hex_encode(&sha2::Sha256::digest(format!("{language:?}\n{}", text.trim()).as_bytes()))
}

fn keep(data: &Path, print: String, report: &Report) {
    let _one = WRITING.lock().unwrap_or_else(|error| error.into_inner());
    let path = data.join("proofs.json");
    // A file that cannot be read is left alone: the result is on the screen, and nothing is lost.
    let Ok(mut checked) = crate::saved::read_to_change::<Checked>(&path) else { return };
    checked.checked.retain(|(one, _)| *one != print);
    checked.checked.insert(0, (print, report.clone()));
    checked.checked.truncate(HISTORY);
    let _ = serde_json::to_vec(&checked).map(|bytes| crate::store::write_atomic(&path, &bytes));
}

#[derive(Serialize)]
pub struct Tool {
    language: Language,
    name: &'static str,
    /// Where it is, or None when it is not installed.
    program: Option<String>,
}

/// A proof in a conversation.
#[derive(Serialize)]
pub struct Written {
    id: String,
    who: String,
    language: Language,
    text: String,
    checked: Option<Report>,
}

#[derive(Serialize)]
pub struct Proofs {
    tools: Vec<Tool>,
    written: Vec<Written>,
}

fn written(events: &[Event], checked: &Checked) -> Vec<Written> {
    let mut found: Vec<Written> = events.iter().filter(|event| event.kind == "message").flat_map(|event| {
        crate::runcmd::fenced_blocks(&event.text).into_iter().enumerate().filter(|(_, block)| block.closed && !block.code.trim().is_empty())
            .filter_map(|(at, block)| Some((at, Language::of(&block.lang)?, block.code)))
            .map(|(at, language, text)| {
                let print = print_of(language, &text);
                Written { id: format!("{}#{at}", event.id), who: event.sender.clone(), language, checked: checked.checked.iter().find(|(one, _)| *one == print).map(|(_, report)| report.clone()), text }
            }).collect::<Vec<_>>()
    }).collect();
    found.reverse();
    found.truncate(60);
    found
}

static PREPARED: Mutex<Option<HashMap<String, Prepared>>> = Mutex::new(None);
static RUNNING: Mutex<Option<HashMap<String, CancellationToken>>> = Mutex::new(None);

fn with<T, R>(map: &Mutex<Option<HashMap<String, T>>>, work: impl FnOnce(&mut HashMap<String, T>) -> R) -> R {
    work(map.lock().unwrap_or_else(|error| error.into_inner()).get_or_insert_with(HashMap::new))
}

/// What the person is shown before a proof is checked.
#[derive(Serialize)]
pub struct Shown {
    ticket: String,
    checker: String,
    program: String,
    /// The folders of built libraries that will be used.
    libraries: Vec<String>,
    /// How many there are, when they were not asked for.
    libraries_there: usize,
    theorems: usize,
}

async fn prepare(data: &Path, workspace: Option<&Path>, language: Language, text: String, with_libraries: bool) -> Result<Shown, String> {
    if !crate::features::is_on(data, SWITCH) {
        return Err("The proof check is switched off.".into());
    }
    if text.trim().is_empty() || text.len() > MAX_TEXT {
        return Err("A proof has some text, and at most 200,000 letters.".into());
    }
    if let Some((line, word)) = refused(language, &text) {
        return Err(format!("Line {line} has “{word}”. With it a proof can have the checker run code or change what its words mean, so this one is not checked."));
    }
    let checker = checker(language, workspace).ok_or_else(|| format!("{} is not installed on this computer.", language.name()))?;
    let version = version(&checker).await?;
    let there = workspace.map(|dir| project_libraries(language, dir)).unwrap_or_default();
    let libraries_there = there.len();
    let libraries = if with_libraries { there } else { vec![] };
    let ticket = uuid::Uuid::new_v4().to_string();
    let shown = Shown {
        ticket: ticket.clone(), checker: version.clone(), program: checker.program.display().to_string(), libraries_there,
        libraries: libraries.iter().map(|dir| dir.display().to_string()).collect(), theorems: theorems(language, &text).len(),
    };
    with(&PREPARED, |all| {
        all.retain(|_, one| one.made.elapsed() < WAITS);
        all.insert(ticket, Prepared { language, text, checker, version, libraries, made: Instant::now() });
    });
    Ok(shown)
}

/// What was prepared under `ticket`. The ticket is used up, whatever comes of it.
fn redeem(ticket: &str) -> Result<Prepared, String> {
    with(&PREPARED, |all| all.remove(ticket)).filter(|one| one.made.elapsed() < WAITS).ok_or_else(|| "That proof was checked already, or has waited too long. Choose it again.".into())
}

/// The question in the system's own dialog. The panel shows the text whole; here stands enough of it
/// to know it again.
fn question(proof: &Prepared) -> String {
    let (lines, theorems) = (proof.text.lines().count(), theorems(proof.language, &proof.text));
    let clean = |line: &str| clip(&line.escape_debug().to_string(), 90);
    let first: Vec<String> = proof.text.lines().filter(|line| !line.trim().is_empty()).take(6).map(clean).collect();
    let mut out = format!("{} will read the proof you were shown, once.\n\nProgram: {}\n{lines} lines, {} named theorems. It begins:\n\n{}", proof.version, proof.checker.program.display(), theorems.len(), first.join("\n"));
    if !proof.libraries.is_empty() {
        out.push_str(&format!("\n\nIt also loads the project's built libraries, which can run code of their own:\n{}", proof.libraries.iter().take(8).map(|dir| dir.display().to_string()).collect::<Vec<_>>().join("\n")));
        if proof.libraries.len() > 8 {
            out.push_str(&format!("\nand {} more", proof.libraries.len() - 8));
        }
    }
    out
}

async fn run(data: &Path, ticket: &str, proof: Prepared) -> Result<Report, String> {
    if !crate::features::is_on(data, SWITCH) {
        return Err("The proof check is switched off.".into());
    }
    let stop = CancellationToken::new();
    with(&RUNNING, |all| all.insert(ticket.to_string(), stop.clone()));
    let report = check(&data.join("proofs").join(ticket), &proof, TIME, &stop).await;
    with(&RUNNING, |all| all.remove(ticket));
    let report = report?;
    if !matches!(report.verdict, Verdict::Stopped) {
        keep(data, print_of(proof.language, &proof.text), &report);
    }
    Ok(report)
}

type State<'a> = tauri::State<'a, crate::AppState>;

fn workspace(engine: &crate::engine::Engine, conversation: &str) -> Option<PathBuf> {
    engine.store.meta(conversation).ok()?.workspace.map(PathBuf::from).filter(|dir| dir.is_dir())
}

/// The checkers there are, and the proofs of one conversation, newest first.
#[tauri::command]
pub async fn proofs_view(state: State<'_>, conversation: Option<String>) -> Result<Proofs, String> {
    let engine: Arc<crate::engine::Engine> = state.engine.clone();
    crate::ui_request::blocking(move || {
        let folder = conversation.as_deref().and_then(|id| workspace(&engine, id));
        let tools = [Language::Lean, Language::Coq].map(|language| Tool { language, name: language.name(), program: checker(language, folder.as_deref()).map(|one| one.program.display().to_string()) });
        let events = match &conversation { Some(id) => engine.store.load(id).map_err(|error| error.to_string())?, None => vec![] };
        let checked = crate::saved::read_to_show(&engine.data.join("proofs.json"));
        Ok(Proofs { tools: tools.into(), written: written(&events, &checked) })
    }).await
}

/// Gets a proof ready and says what would be run. Nothing is checked yet.
#[tauri::command]
pub async fn proofs_prepare(state: State<'_>, conversation: Option<String>, language: Language, text: String, libraries: bool) -> Result<Shown, String> {
    let engine = state.engine.clone();
    let folder = conversation.as_deref().and_then(|id| workspace(&engine, id));
    prepare(&engine.data, folder.as_deref(), language, text, libraries).await
}

/// Checks what `proofs_prepare` showed, after the person's yes in the system's own dialog. None when
/// they said no.
#[tauri::command]
pub async fn proofs_run(window: tauri::Webview, state: State<'_>, ticket: String) -> Result<Option<Report>, String> {
    if window.label() != "main" {
        return Err("A proof is checked from Consilium's main window.".into());
    }
    let engine = state.engine.clone();
    let proof = redeem(&ticket)?;
    if !crate::confirm_pages(&window, "Check this proof?", "Check it", vec![question(&proof)]).await {
        return Ok(None);
    }
    let report = run(&engine.data, &ticket, proof).await;
    engine.ui.signal("proofs/changed", &serde_json::json!({}));
    report.map(Some)
}

#[tauri::command]
pub async fn proofs_stop(ticket: String) -> Result<(), String> {
    with(&RUNNING, |all| if let Some(stop) = all.get(&ticket) { stop.cancel() });
    Ok(())
}

pub fn guide() -> String {
    "\n\nPROOFS. The human can have a proof checked by a proof checker on their own computer. Offer one where certainty matters and the claim can be stated exactly. \
Write it as one whole file in a ```lean block (Lean 4) or a ```coq block, with every import it needs. Unless the human's project has Mathlib, use only what comes with Lean or Coq. \
Give every result a name (theorem or lemma), because only a named one can be asked what it rests on. Say in plain words what the statement means and what it leaves out: \
the checker confirms the proof, not that the statement is the one that was meant. Do not use sorry, Admitted, new axioms, native_decide, #eval, macros or syntax extensions; a file with code to run is refused. \
You cannot run the checker, so never say a proof was checked unless the human gives you the result.".into()
}

#[cfg(test)]
#[path = "proofs_tests.rs"]
mod tests;
