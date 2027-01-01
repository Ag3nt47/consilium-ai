//! What stays out of the text the AIs are given about a project: files a tool wrote, and whatever
//! the project names in `.consilium/ignore`. The names still stand in the Git status, so a change
//! to one of them is never hidden; only its contents are left out.
//!
//! The file is read like `.gitignore`: one pattern a line, `#` begins a comment, a pattern without
//! a slash counts in every folder. A line that begins with `!` takes one of the usual names below
//! back in.

use std::path::Path;

pub const FILE: &str = ".consilium/ignore";
/// Git distinguishes a set attribute from the string value `true`.
pub(crate) const GENERATED_EXCLUSIONS: [&str; 2] = [
    ":(exclude,attr:linguist-generated)",
    ":(exclude,attr:linguist-generated=true)",
];
/// Written by tools, long, and never worth reading in a change.
const USUAL: [&str; 11] = [
    "package-lock.json", "npm-shrinkwrap.json", "yarn.lock", "pnpm-lock.yaml", "Cargo.lock", "poetry.lock", "go.sum",
    "*.min.js", "*.min.css", "*.js.map", "*.css.map",
];
const LARGEST: u64 = 16 * 1024;
const MOST: usize = 60;

/// The patterns of the project's own list, and the usual names it wants to see after all.
fn listed(project: &Path) -> (Vec<String>, Vec<String>) {
    let file = project.join(FILE);
    let small = file.parent().is_some_and(|dir| std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()))
        && std::fs::symlink_metadata(&file).is_ok_and(|about| about.is_file() && about.len() <= LARGEST);
    let text = if small { std::fs::read_to_string(&file).unwrap_or_default() } else { String::new() };
    let (mut out, mut back) = (Vec::new(), Vec::new());
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        match line.strip_prefix('!') {
            Some(name) => back.push(name.trim().to_owned()),
            None if out.len() < MOST && plain(line) => out.push(line.to_owned()),
            None => {}
        }
    }
    (out, back)
}

/// Git refuses a whole command for one pattern it cannot read, so only plain ones are passed on.
fn plain(pattern: &str) -> bool {
    pattern.len() <= 200
        && pattern.chars().any(|ch| ch.is_alphanumeric())
        && pattern.chars().all(|ch| ch.is_alphanumeric() || " ._-+@~/*?".contains(ch))
        && !pattern.split('/').any(|part| part == "..")
}

/// The same ordered, bounded list drives both the Git diff and the search index.
pub(crate) fn patterns(project: &Path) -> Vec<String> {
    let (own, back) = listed(project);
    USUAL.into_iter().filter(|name| !back.iter().any(|back| back == name)).map(str::to_owned).chain(own).collect()
}

/// Notes folders need not have Git. Paths are relative to the chosen folder and
/// use / even on Windows. A plain name also matches a directory of that name.
pub(crate) fn index_filter(patterns: &[String]) -> Result<regex::RegexSet, regex::Error> {
    regex::RegexSet::new(patterns.iter().map(|pattern| {
        let name = pattern.trim_matches('/');
        let mut expression = if name.contains('/') || pattern.starts_with('/') { String::from("^") } else { String::from("(?:^|/)") };
        let mut rest = name;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("**/") {
                expression.push_str("(?:[^/]+/)*");
                rest = after;
            } else if let Some(after) = rest.strip_prefix("**") {
                expression.push_str("(?s:.*)");
                rest = after;
            } else {
                let ch = rest.chars().next().unwrap();
                match ch {
                    '*' => expression.push_str("[^/]*"),
                    '?' => expression.push_str("[^/]"),
                    _ => expression.push_str(&regex::escape(&ch.to_string())),
                }
                rest = &rest[ch.len_utf8()..];
            }
        }
        expression.push_str(if pattern.ends_with('/') { "/" } else { "(?:/|$)" });
        expression
    }))
}

/// Arguments for Git, after `-- .`, that leave these files out of what it prints.
pub fn pathspecs(project: &Path) -> Vec<String> {
    let mut out = Vec::from(GENERATED_EXCLUSIONS.map(str::to_owned));
    for pattern in patterns(project) {
        let folder = pattern.ends_with('/');
        let name = pattern.trim_matches('/');
        // "a/b" is meant from the top of the project, "b" anywhere.
        let anywhere = if name.contains('/') || pattern.starts_with('/') { "" } else { "**/" };
        if !folder { out.push(format!(":(exclude,glob){anywhere}{name}")); }
        out.push(format!(":(exclude,glob){anywhere}{name}/**"));
    }
    out
}

/// One line for the AIs about the project's own list; empty without one.
pub fn told(project: &Path) -> String {
    let (own, _) = listed(project);
    if own.is_empty() { return String::new(); }
    let mut shown = own.join(", ");
    if shown.chars().count() > 300 { shown = shown.chars().take(300).collect::<String>() + "…"; }
    format!("This project asks to leave these out of searches and reading, unless the task is about them ({FILE}): {}", crate::redact::scrub(&shown))
}

#[cfg(test)]
#[path = "project_ignore_tests.rs"]
mod tests;
