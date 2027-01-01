//! What a change in a project is checked for, written down as data.
//!
//! A rule names the files it is about and one simple question about the change. It can only find
//! something: no rule allows anything, runs anything or changes a file. Three sets are used
//! together: Consilium's own (`project_rules/built_in.json`), the person's (in Consilium's data
//! folder), and the project's `.consilium/rules.json`. The person can switch single rules off; a
//! project's file cannot, because the AIs can write there. A change to that file is a finding.
//!
//! `apply` is pure: the same change and the same rules always give the same findings, with no
//! network and no model.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

/// Files that usually hold secrets. The rule of this id says which.
const PRIVATE_FILE: &str = "private-file";
const OWN_FILE: &str = "project-rules.json";
/// Where a project keeps rules of its own.
pub const PROJECT_FILE: &str = ".consilium/rules.json";
const MOST_RULES: usize = 200;
const MOST_PATTERN: usize = 600;
/// Findings of one rule in one change. More say nothing new.
const MOST_EACH: usize = 20;
/// Maximum number of following added lines a contextual rule can consider.
const MOST_FOLLOWING: usize = 8;
/// Longer lines are packed or generated code; only their start is looked at.
const LINE: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[default]
    Note,
    Warning,
    Serious,
}

/// The one question a rule asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// A new line matches `pattern` (and not `unless`). With `without`, only when no file of those
    /// names changed too.
    Added {
        pattern: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unless: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        without: Vec<String>,
    },
    /// A pair of matches on distinct, consecutive additions, possibly with added lines between.
    AddedContext {
        pattern: String,
        then: String,
        within: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unless: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        without: Vec<String>,
    },
    /// A line that was taken out matches `pattern`.
    Removed { pattern: String },
    /// A new line holds what `redact` would mask.
    Secret,
    /// The file changed at all.
    Touched,
    /// The files together got at least `lines` new lines, and no file of the names in `without` changed.
    Size {
        lines: usize,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        without: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub severity: Severity,
    /// The requirement it stands for, in the person's own words: "CWE-798", "Our handbook 4.2".
    #[serde(default)]
    pub control: String,
    #[serde(default)]
    pub why: String,
    /// The files it is about, as `src/**` or `**/*.py`. Empty means all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
    pub check: Check,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    pub version: u32,
    #[serde(default)]
    pub name: String,
    pub rules: Vec<Rule>,
}

/// What the person keeps: rules of their own, and the ids of rules that are switched off.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub off: BTreeSet<String>,
    pub rules: Vec<Rule>,
}

/// One changed file, as a change is given to the rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct File {
    /// From the top of the project, with `/`.
    pub path: String,
    /// New lines with their numbers in the new file.
    pub added: Vec<(usize, String)>,
    pub removed: Vec<String>,
    /// The change took the file away.
    pub gone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub title: String,
    pub severity: Severity,
    #[serde(default)]
    pub control: String,
    #[serde(default)]
    pub why: String,
    pub path: String,
    /// 0 when it is about the whole file.
    pub line: usize,
    /// The line itself, cut and with secrets masked.
    #[serde(default)]
    pub excerpt: String,
}

/// Where a rule comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin { BuiltIn, Yours, Project }

struct Ready {
    rule: Rule,
    paths: Vec<Regex>,
    except: Vec<Regex>,
    pattern: Option<Regex>,
    then: Option<Regex>,
    unless: Option<Regex>,
    without: Vec<Regex>,
}

/// The rules that apply to one project, ready to use.
pub struct Rules {
    ready: Vec<Ready>,
    pub off: BTreeSet<String>,
    pub origins: Vec<(Rule, Origin)>,
    /// Why the project's or the person's rules could not be used. Never passed over in silence.
    pub problems: Vec<String>,
}

fn regex(pattern: &str) -> Result<Regex, String> {
    if pattern.is_empty() || pattern.len() > MOST_PATTERN {
        return Err(format!("a pattern has to have 1 to {MOST_PATTERN} characters"));
    }
    regex::RegexBuilder::new(pattern).size_limit(2_000_000).build().map_err(|_| "a pattern cannot be read as a regular expression".to_string())
}

/// `**/` is any folders or none, `**` anything, `*` anything within one name, `?` one letter.
fn glob(pattern: &str) -> Result<Regex, String> {
    let mut out = String::from("(?i)^");
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**/") {
            out.push_str("(?:.*/)?");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = after;
        } else {
            match first {
                '*' => out.push_str("[^/]*"),
                '?' => out.push_str("[^/]"),
                other => out.push_str(&regex::escape(&other.to_string())),
            }
            rest = &rest[first.len_utf8()..];
        }
    }
    out.push('$');
    if pattern.is_empty() || pattern.len() > MOST_PATTERN {
        return Err("a file name pattern is empty or too long".into());
    }
    Regex::new(&out).map_err(|_| format!("the file name pattern {pattern} cannot be read"))
}

fn globs(patterns: &[String]) -> Result<Vec<Regex>, String> {
    patterns.iter().map(|pattern| glob(pattern)).collect()
}

fn ready(rule: &Rule) -> Result<Ready, String> {
    let id_ok = !rule.id.is_empty() && rule.id.len() <= 60 && rule.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !id_ok {
        return Err("each rule needs an id of small letters, digits and -".into());
    }
    let named = |why: String| format!("rule {}: {why}", rule.id);
    if rule.title.trim().is_empty() || rule.title.chars().count() > 120 || rule.why.chars().count() > 400 || rule.control.chars().count() > 80 {
        return Err(named("its title is missing, or a text is too long".into()));
    }
    // These are said in the chat, so none may look like a message of its own.
    if [&rule.title, &rule.why, &rule.control].iter().any(|text| text.chars().any(char::is_control)) {
        return Err(named("its texts have to be on one line".into()));
    }
    let then = if let Check::AddedContext { then, within, .. } = &rule.check {
        if !(1..=MOST_FOLLOWING).contains(within) {
            return Err(named(format!("within must be between 1 and {MOST_FOLLOWING} lines")));
        }
        Some(regex(then).map_err(named)?)
    } else {
        None
    };
    let (pattern, unless, without) = match &rule.check {
        Check::Added { pattern, unless, without } | Check::AddedContext { pattern, unless, without, .. } => (
            Some(regex(pattern).map_err(named)?),
            unless.as_deref().map(regex).transpose().map_err(named)?,
            globs(without).map_err(named)?,
        ),
        Check::Removed { pattern } => (Some(regex(pattern).map_err(named)?), None, vec![]),
        Check::Secret | Check::Touched => (None, None, vec![]),
        Check::Size { lines, .. } if *lines == 0 => return Err(named("the number of lines cannot be 0".into())),
        Check::Size { without, .. } => (None, None, globs(without).map_err(named)?),
    };
    if then.is_some() && pattern.iter().chain(&then).any(|p| p.is_match("")) {
        return Err(named("pattern and then must not match empty text".into()));
    }
    Ok(Ready { rule: rule.clone(), paths: globs(&rule.paths).map_err(named)?, except: globs(&rule.except).map_err(named)?, pattern, then, unless, without })
}

/// Reads a set of rules, whole or not at all.
pub fn parse(text: &str) -> Result<RuleSet, String> {
    let set: RuleSet = serde_json::from_str(text).map_err(|e| format!("line {}: {}", e.line(), e.to_string().split(" at line").next().unwrap_or("not a list of rules")))?;
    if set.version != 1 {
        return Err("only version 1 is known here".into());
    }
    check_rules(&set.rules)?;
    Ok(set)
}

fn check_rules(rules: &[Rule]) -> Result<(), String> {
    if rules.len() > MOST_RULES {
        return Err(format!("there are more than {MOST_RULES} rules"));
    }
    let mut ids = BTreeSet::new();
    for rule in rules {
        ready(rule)?;
        if !ids.insert(&rule.id) {
            return Err(format!("two rules are called {}", rule.id));
        }
    }
    Ok(())
}

fn built_in() -> &'static RuleSet {
    static SET: OnceLock<RuleSet> = OnceLock::new();
    SET.get_or_init(|| parse(include_str!("project_rules/built_in.json")).expect("Consilium's own rules can be read"))
}

/// Whether a file of this name usually holds secrets, also when the rule for it is switched off.
pub fn private(path: &str) -> bool {
    static RULE: OnceLock<Option<Ready>> = OnceLock::new();
    RULE.get_or_init(|| built_in().rules.iter().find(|rule| rule.id == PRIVATE_FILE).and_then(|rule| ready(rule).ok()))
        .as_ref().is_some_and(|rule| Rules::any(&rule.paths, path) && !Rules::any(&rule.except, path))
}

/// The person's own part, as saved. A file that cannot be read is an error and stays as it is.
pub fn own(data: &Path) -> Result<Own, String> {
    let path = data.join(OWN_FILE);
    let own: Own = crate::saved::read_json(&path).map_err(|fault| fault.of(&path))?.unwrap_or_default();
    check_rules(&own.rules)?;
    Ok(own)
}

/// Replaces the person's rules and keeps what is switched off. A damaged file is set aside first.
pub fn replace_own(data: &Path, rules: Vec<Rule>) -> Result<(), String> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let mut own: Own = crate::saved::read_to_change(&data.join(OWN_FILE))?;
    own.rules = rules;
    save_own(data, &own)
}

static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Switches one rule on or off. One change at a time, so that two quick clicks both count.
pub fn switch(data: &Path, id: String, on: bool) -> Result<(), String> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let mut own = own(data)?;
    if on { own.off.remove(&id); } else { own.off.insert(id); }
    save_own(data, &own)
}

pub fn save_own(data: &Path, own: &Own) -> Result<(), String> {
    check_rules(&own.rules)?;
    if let Some(taken) = own.rules.iter().find(|rule| built_in().rules.iter().any(|known| known.id == rule.id)) {
        return Err(format!("{} is the id of one of Consilium's own rules. Choose another.", taken.id));
    }
    let bytes = serde_json::to_vec_pretty(own).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&data.join(OWN_FILE), &bytes).map_err(|e| format!("The rules could not be saved: {e}"))
}

/// The rules for the project in `project`. A set that cannot be read is named in `problems`.
pub fn load(data: &Path, project: &Path) -> Rules {
    let (mut origins, mut problems): (Vec<(Rule, Origin)>, Vec<String>) = (built_in().rules.iter().map(|rule| (rule.clone(), Origin::BuiltIn)).collect(), vec![]);
    let own = own(data).unwrap_or_else(|why| { problems.push(format!("Your own rules were not used: {why}")); Own::default() });
    origins.extend(own.rules.iter().map(|rule| (rule.clone(), Origin::Yours)));
    let file = project.join(PROJECT_FILE);
    match std::fs::symlink_metadata(&file) {
        // Without a project there is no such file, and not the one of the folder Consilium runs in.
        _ if project.as_os_str().is_empty() => {}
        Err(_) => {}
        Ok(meta) if !meta.is_file() || meta.len() > 500_000 => problems.push(format!("{PROJECT_FILE} was not used: it is not a plain file of a sensible size")),
        Ok(_) => match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|text| parse(&text)) {
            // A project cannot take the place of a rule that is there already.
            Ok(set) => for rule in set.rules {
                if origins.iter().any(|(known, _)| known.id == rule.id) {
                    problems.push(format!("{PROJECT_FILE}: {} is already the id of another rule, so this one was not used", rule.id));
                } else {
                    origins.push((rule, Origin::Project));
                }
            },
            Err(why) => problems.push(format!("{PROJECT_FILE} was not used: {why}")),
        },
    }
    // Only what the person may switch off: a project's rule is changed in the project.
    let ready = origins.iter().filter(|(rule, origin)| *origin == Origin::Project || !own.off.contains(&rule.id)).filter_map(|(rule, _)| ready(rule).ok()).collect();
    Rules { ready, off: own.off, origins, problems }
}

/// Whether a rule asks about a change alone and has no answer for a project as it stands.
pub fn only_for_changes(rule: &Rule) -> bool {
    match &rule.check {
        Check::Size { .. } | Check::Removed { .. } => true,
        Check::Added { without, .. } | Check::AddedContext { without, .. } => !without.is_empty(),
        Check::Touched => rule.id == "rules-changed",
        Check::Secret => false,
    }
}

fn excerpt(line: &str) -> String {
    let line = crate::redact::scrub(line.trim());
    let mut short: String = line.chars().filter(|c| !c.is_control()).take(160).collect();
    if line.chars().count() > 160 { short.push('…'); }
    short
}

fn start(line: &str) -> &str {
    &line[..line.floor_char_boundary(LINE)]
}

/// Walk the numbered additions once. Each opening can produce only one finding and each
/// closing line consumes the whole window. No surrounding source is joined or retained.
fn context_hits<'a>(
    file: &'a File,
    pattern: &'a Regex,
    then: &'a Regex,
    unless: Option<&'a Regex>,
    within: usize,
) -> impl Iterator<Item = (&'a str, usize, String)> + 'a {
    let mut previous = 0usize;
    let mut remaining = 0usize;
    file.added.iter().filter_map(move |(at, line)| {
        if previous.checked_add(1) != Some(*at) {
            remaining = 0;
        }
        previous = *at;
        // A truncated line could hide a guard. Do not carry a match through it.
        if line.len() > LINE || unless.is_some_and(|guard| guard.is_match(line)) {
            remaining = 0;
            return None;
        }
        if remaining > 0 && then.is_match(line) {
            remaining = 0;
            return Some((file.path.as_str(), *at, excerpt(line)));
        }
        remaining = if pattern.is_match(line) { within } else { remaining.saturating_sub(1) };
        None
    })
}

impl Rules {
    /// Whether a file name matches one of these patterns.
    fn any(patterns: &[Regex], path: &str) -> bool {
        patterns.iter().any(|pattern| pattern.is_match(path))
    }

    pub fn count(&self) -> usize {
        self.ready.len()
    }

    /// Everything the rules find in a change, the most serious first.
    pub fn apply(&self, files: &[File]) -> Vec<Finding> {
        self.find(files, false)
    }

    /// The same for a whole project, where every line counts as new. What is only a question about
    /// a change (was the lock file changed too, was this file touched) is left out.
    pub fn apply_to_all(&self, files: &[File]) -> Vec<Finding> {
        self.find(files, true)
    }

    fn find(&self, files: &[File], whole: bool) -> Vec<Finding> {
        let mut found = Vec::new();
        for ready in &self.ready {
            if whole && only_for_changes(&ready.rule) {
                continue;
            }
            let about: Vec<&File> = files.iter().filter(|file| {
                (ready.paths.is_empty() || Self::any(&ready.paths, &file.path)) && !Self::any(&ready.except, &file.path)
            }).collect();
            if !ready.without.is_empty() && files.iter().any(|file| Self::any(&ready.without, &file.path)) {
                continue;
            }
            let mut hits: Vec<(&str, usize, String)> = Vec::new();
            match &ready.rule.check {
                // A file with secrets that was taken out is the remedy, not the fault.
                Check::Touched => hits.extend(about.iter().filter(|file| !(file.gone && ready.rule.id == PRIVATE_FILE)).map(|file| (file.path.as_str(), 0, String::new()))),
                Check::Size { lines, .. } => {
                    let added: usize = about.iter().map(|file| file.added.len()).sum();
                    if added >= *lines {
                        let largest = about.iter().max_by_key(|file| file.added.len()).map_or("", |file| file.path.as_str());
                        hits.push((largest, 0, format!("{added} new lines in {} files", about.len())));
                    }
                }
                Check::Removed { .. } => for file in &about {
                    hits.extend(file.removed.iter().filter(|line| ready.pattern.as_ref().is_some_and(|p| p.is_match(start(line)))).map(|line| (file.path.as_str(), 0, excerpt(line))).take(MOST_EACH));
                },
                Check::Secret => for file in &about {
                    hits.extend(file.added.iter().filter(|(_, line)| { let line = start(line); crate::redact::scrub(line) != line }).map(|(at, line)| (file.path.as_str(), *at, excerpt(line))).take(MOST_EACH));
                },
                Check::Added { .. } => for file in &about {
                    hits.extend(file.added.iter().filter(|(_, line)| {
                        let line = start(line);
                        ready.pattern.as_ref().is_some_and(|p| p.is_match(line)) && !ready.unless.as_ref().is_some_and(|p| p.is_match(line))
                    }).map(|(at, line)| (file.path.as_str(), *at, excerpt(line))).take(MOST_EACH));
                },
                Check::AddedContext { within, .. } => {
                    if let (Some(pattern), Some(then)) = (&ready.pattern, &ready.then) {
                        hits.extend(about.iter().flat_map(|file| {
                            context_hits(file, pattern, then, ready.unless.as_ref(), *within)
                        }).take(MOST_EACH));
                    }
                }
            }
            found.extend(hits.into_iter().take(MOST_EACH).map(|(path, line, excerpt)| Finding {
                rule: ready.rule.id.clone(), title: ready.rule.title.clone(), severity: ready.rule.severity, control: ready.rule.control.clone(),
                why: ready.rule.why.clone(), path: path.to_string(), line, excerpt,
            }));
        }
        found.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| (&a.path, a.line).cmp(&(&b.path, b.line))));
        found
    }
}

#[cfg(test)]
#[path = "project_rules_tests.rs"]
mod tests;
