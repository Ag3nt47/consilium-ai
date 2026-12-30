//! What stays out of the text the AIs are given about a project: files a tool wrote, and whatever
//! the project names in `.consilium/ignore`. The names still stand in the Git status, so a change
//! to one of them is never hidden; only its contents are left out.
//!
//! The file is read like `.gitignore`: one pattern a line, `#` begins a comment, a pattern without
//! a slash counts in every folder. A line that begins with `!` takes one of the usual names below
//! back in.

use std::path::Path;

pub const FILE: &str = ".consilium/ignore";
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
    let small = std::fs::symlink_metadata(&file).is_ok_and(|about| about.is_file() && about.len() <= LARGEST);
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

/// Arguments for Git, after `-- .`, that leave these files out of what it prints.
pub fn pathspecs(project: &Path) -> Vec<String> {
    let (own, back) = listed(project);
    let mut out = vec![":(exclude,attr:linguist-generated)".to_owned()];
    for pattern in USUAL.into_iter().filter(|name| !back.iter().any(|back| back == name)).map(str::to_owned).chain(own) {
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
