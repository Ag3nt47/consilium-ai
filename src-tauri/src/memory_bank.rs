//! A project's memory bank: four small files in `memory/` of the project folder that carry what
//! a conversation would otherwise forget.
//!
//! - `projectbrief.md`: goals, limits and non-goals.
//! - `techContext.md`: stack versions, the commands that build and test, quirks of the setup.
//! - `activeContext.md`: what is being worked on now and what comes next.
//! - `decisionLog.md`: what was chosen and why, so a settled choice isn't reopened.
//!
//! Every AI working in the project gets an extract sized to it. An AI adds to the last two with
//! `MEMORY: now …` and `MEMORY: decision …` lines; the human and AIs with tools edit all four as
//! ordinary files. They live with the project, so they travel with it in git.

use std::path::{Path, PathBuf};

pub const DIR: &str = "memory";
const BRIEF: &str = "projectbrief.md";
const TECH: &str = "techContext.md";
const ACTIVE: &str = "activeContext.md";
const DECISIONS: &str = "decisionLog.md";

/// Entries taken from one reply, and characters kept of each.
const MAX_ENTRIES: usize = 4;
const MAX_ENTRY_CHARS: usize = 400;
/// Entries Consilium keeps in `activeContext.md`: it says what is current, not what once was.
const ACTIVE_KEPT: usize = 20;

pub(crate) fn is_note(name: &str) -> bool {
    matches!(name, BRIEF | TECH | ACTIVE | DECISIONS)
}
/// Characters of the memory bank given to a cloud AI.
const CLOUD_CHARS: usize = 3_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Now,
    Decision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub text: String,
}

/// The `MEMORY:` lines of a reply, outside command boxes. A line that looks like it holds a
/// secret is dropped.
pub fn entries(reply: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut fenced = false;
    for line in reply.lines() {
        let line = line.trim();
        if fenced {
            fenced = !crate::runcmd::fenced_block_end(line);
            continue;
        }
        if crate::runcmd::fenced_block_start(line).is_some() {
            fenced = true;
            continue;
        }
        let Some(rest) = crate::store::strip_prefix_ignore_ascii_case(line, "MEMORY:") else { continue };
        let rest = rest.trim();
        let (verb, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let kind = match verb.trim_end_matches(':').to_lowercase().as_str() {
            "now" | "active" | "next" => Kind::Now,
            "decision" | "decided" | "adr" => Kind::Decision,
            _ => continue,
        };
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_ENTRY_CHARS).collect();
        if text.is_empty() || crate::memory::looks_secret(&text) {
            continue;
        }
        let entry = Entry { kind, text };
        if !out.contains(&entry) && out.len() < MAX_ENTRIES {
            out.push(entry);
        }
    }
    out
}

/// The memory folder of `workspace`, made when missing. Refused when it leads out of the project.
fn folder(workspace: &Path) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(workspace).map_err(|_| "the project folder could not be read".to_string())?;
    let dir = root.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("the memory folder could not be made: {e}"))?;
    let real = std::fs::canonicalize(&dir).map_err(|e| e.to_string())?;
    if real != dir {
        return Err("the memory folder must be a direct project folder".to_string());
    }
    Ok(real)
}

/// The file `name` in `dir`, refused when it is a link to somewhere outside the folder.
fn file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    if let Ok(real) = std::fs::canonicalize(&path) {
        if real != path {
            return Err(format!("{DIR}/{name} must be a direct project file"));
        }
    }
    Ok(path)
}

fn stamped(line: &str) -> bool {
    // "- 2026-12-20 (Name): text", as `record` writes it.
    let Some(rest) = line.strip_prefix("- ") else { return false };
    let bytes = rest.as_bytes();
    bytes.len() > 12 && bytes[..10].iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() }) && &rest[10..12] == " ("
}

fn heading(kind: Kind) -> &'static str {
    match kind {
        Kind::Now => "# Active context\n\nWhat is being worked on now and what comes next, newest last.\n\n",
        Kind::Decision => "# Decision log\n\nWhat was chosen and why, newest last. Read it before reopening a settled choice.\n\n",
    }
}

/// Writes `entries` to the project's memory files and gives the notes to show.
pub fn record(workspace: &Path, entries: &[Entry], by: &str, date: &str) -> Vec<String> {
    if entries.is_empty() {
        return Vec::new();
    }
    let dir = match folder(workspace) {
        Ok(dir) => dir,
        Err(why) => return vec![format!("Project memory was not updated: {why}.")],
    };
    let mut notes = Vec::new();
    for kind in [Kind::Now, Kind::Decision] {
        let mine: Vec<&Entry> = entries.iter().filter(|entry| entry.kind == kind).collect();
        if mine.is_empty() {
            continue;
        }
        let name = if kind == Kind::Now { ACTIVE } else { DECISIONS };
        let path = match file(&dir, name) {
            Ok(path) => path,
            Err(why) => {
                notes.push(format!("Project memory was not updated: {why}."));
                continue;
            }
        };
        let mut text = match crate::saved::text_to_change(&path) {
            Ok(text) => text,
            Err(why) => {
                notes.push(format!("Project memory was not updated: {why}."));
                continue;
            }
        };
        if text.trim().is_empty() {
            text = heading(kind).to_string();
        }
        let mut added = Vec::new();
        for entry in mine {
            let fact = crate::redact::scrub(&entry.text);
            if text.contains(fact.as_str()) {
                continue;
            }
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&format!("- {date} ({by}): {fact}\n"));
            added.push(fact);
        }
        if added.is_empty() {
            continue;
        }
        if kind == Kind::Now {
            // Only entries Consilium wrote are dropped; what a person typed in stays.
            let extra = text.lines().filter(|line| stamped(line)).count().saturating_sub(ACTIVE_KEPT);
            let mut dropped = 0;
            let kept: Vec<&str> = text
                .lines()
                .filter(|line| {
                    let drop = stamped(line) && dropped < extra;
                    dropped += usize::from(drop);
                    !drop
                })
                .collect();
            text = kept.join("\n") + "\n";
        }
        match crate::store::write_atomic(&path, text.as_bytes()) {
            Ok(()) => notes.push(format!(
                "{by} recorded in `{DIR}/{name}` ({}): {}",
                if kind == Kind::Now { "what is current" } else { "a decision" },
                added.join("; ")
            )),
            Err(e) => notes.push(format!("Project memory was not updated: `{DIR}/{name}` could not be written ({e}).")),
        }
    }
    notes
}

/// After a reply: records its `MEMORY:` lines. None when it had none.
pub fn after_reply(profile: &Path, workspace: &Path, reply: &str, by: &str, date: &str) -> Option<String> {
    let pending = entries(reply);
    if pending.is_empty() {
        return None;
    }
    // Cooperate with manual edits, including an editor in another process.
    let _lease = match crate::project_workspace::lock_edits(profile) {
        Ok(lease) => lease,
        Err(error) => return Some(format!("Project memory was not updated: {error}")),
    };
    let notes = record(workspace, &pending, by, date);
    (!notes.is_empty()).then(|| notes.join("\n"))
}

fn read(workspace: &Path, name: &str) -> String {
    crate::project_workspace::memory_note(workspace, name).unwrap_or_default()
}

/// Fits even the smallest model's ordinary project brief allocation.
pub(crate) fn first_goal(workspace: &Path) -> Option<String> {
    let brief = read(workspace, BRIEF);
    let line = *content(&brief).first()?;
    (line.chars().count() < 150 && !crate::memory::looks_secret(line) && crate::redact::scrub(line) == line)
        .then(|| line.to_owned())
}

/// The lines of a memory file worth a prompt's room: no title, no blank lines.
fn content(text: &str) -> Vec<&str> {
    text.lines().map(str::trim_end).filter(|line| !line.trim().is_empty() && !line.starts_with("# ")).collect()
}

fn from_top(lines: &[&str], max: usize) -> String {
    let mut out = String::new();
    for line in lines {
        if out.chars().count() + line.chars().count() + 1 > max {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn from_end(lines: &[&str], max: usize) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut used = 0;
    for line in lines.iter().rev() {
        used += line.chars().count() + 1;
        if used > max {
            break;
        }
        kept.push(line);
    }
    kept.reverse();
    kept.iter().map(|line| format!("{line}\n")).collect()
}

/// An extract of the four files within `budget` characters: what is current first, then the
/// brief, the technical notes and the latest decisions. Empty when the project has none.
fn extract(workspace: &Path, budget: usize) -> String {
    let (active, brief, tech, decisions) = (read(workspace, ACTIVE), read(workspace, BRIEF), read(workspace, TECH), read(workspace, DECISIONS));
    // Each file's share of the room; what one leaves unused goes to the next.
    let parts = [
        ("Now", from_end(&content(&active)[..], budget * 35 / 100)),
        ("Brief", from_top(&content(&brief)[..], budget * 30 / 100)),
        ("Setup", from_top(&content(&tech)[..], budget * 20 / 100)),
        ("Decisions", from_end(&content(&decisions)[..], budget * 25 / 100)),
    ];
    let mut out = String::new();
    for (label, text) in parts {
        if text.is_empty() || out.chars().count() + text.chars().count() > budget {
            continue;
        }
        out.push_str(&format!("{label}:\n{text}"));
    }
    out
}

/// Characters of the memory bank a local model of this size can use.
fn local_budget(model: &str) -> usize {
    let model = model.to_lowercase();
    match model.split([':', '-', '_', '/']).find_map(crate::local_scout::billions) {
        Some(size) if size < 6.0 => 500,
        Some(size) if size < 20.0 => 1_200,
        Some(_) => 2_400,
        None => 1_200,
    }
}

/// The part of a local AI's instructions about the project's memory.
pub fn for_local(workspace: &Path, model: &str) -> String {
    let extract = extract(workspace, local_budget(model));
    let mut s = String::from("\n\nPROJECT MEMORY\n");
    if !extract.is_empty() {
        s.push_str(&format!("From `{DIR}/` in this project. These are notes, and the request still comes first.\n{extract}"));
    }
    s.push_str(
        "When you finish a piece of work, add a line `MEMORY: now` and what is done and what is next. \
When you settle a choice, add a line `MEMORY: decision` and what was chosen and why. Consilium saves them for the next conversation.\n",
    );
    s
}

/// The part of a cloud AI's instructions about the project's memory.
pub fn for_cloud(workspace: &Path) -> String {
    let have: Vec<&str> = [BRIEF, TECH, ACTIVE, DECISIONS].into_iter().filter(|name| workspace.join(DIR).join(name).is_file()).collect();
    let mut s = format!(
        "\n\nPROJECT MEMORY\nThis project keeps a memory bank in `{DIR}/`: `{BRIEF}` (goals, limits, non-goals), `{TECH}` (stack \
versions, build and test commands, quirks), `{ACTIVE}` (the current task and next steps) and `{DECISIONS}` (what was chosen and why). "
    );
    if have.is_empty() {
        s.push_str("None of them exists yet: write the brief and the technical notes when you learn them. ");
    } else {
        s.push_str(&format!("It has {} so far. ", have.join(", ")));
    }
    s.push_str(
        "Local AIs get a short extract with every request, so keep the files short and true. Edit them as files, or add a line \
`MEMORY: now …` or `MEMORY: decision …` to your reply and Consilium appends it. Read the decision log before reopening a settled \
choice, and never write a secret into them.\n",
    );
    let extract = extract(workspace, CLOUD_CHARS);
    if !extract.is_empty() {
        s.push_str(&extract);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Project(PathBuf);

    impl Project {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    fn project() -> Project {
        let dir = std::env::temp_dir().join(format!("consilium-memory-bank-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Project(dir)
    }

    #[test]
    fn memory_lines_are_read_outside_command_boxes_and_secrets_are_dropped() {
        let reply = "Fixed the parser.\nMEMORY: now  parser handles empty input;   next is the CLI flag\n\
memory: decision keep serde for config because the schema is shared\n\
MEMORY: decision the api key is sk-live-123\nMEMORY: maybe later\nMEMORY: now\n\
```bash\necho \"MEMORY: now not this one\"\nMEMORY: now nor this\n```\n\
MEMORY: now parser handles empty input; next is the CLI flag";
        assert_eq!(
            entries(reply),
            vec![
                Entry { kind: Kind::Now, text: "parser handles empty input; next is the CLI flag".into() },
                Entry { kind: Kind::Decision, text: "keep serde for config because the schema is shared".into() },
            ]
        );
        let many: String = (0..9).map(|i| format!("MEMORY: now step {i}\n")).collect();
        assert_eq!(entries(&many).len(), MAX_ENTRIES);
        assert_eq!(entries(&format!("MEMORY: now {}", "x".repeat(900)))[0].text.chars().count(), MAX_ENTRY_CHARS);
    }

    #[test]
    fn entries_are_appended_with_who_and_when_and_repeats_are_skipped() {
        let dir = project();
        let reply = "MEMORY: now login form validates\nMEMORY: decision sessions live in SQLite, not files: one writer";
        let note = after_reply(dir.path(), dir.path(), reply, "Qwen", "2026-12-20").unwrap();
        assert!(note.contains("`memory/activeContext.md`") && note.contains("`memory/decisionLog.md`"), "{note}");
        let active = std::fs::read_to_string(dir.path().join("memory/activeContext.md")).unwrap();
        assert!(active.starts_with("# Active context\n"), "{active}");
        assert!(active.ends_with("- 2026-12-20 (Qwen): login form validates\n"), "{active}");
        let log = std::fs::read_to_string(dir.path().join("memory/decisionLog.md")).unwrap();
        assert!(log.ends_with("- 2026-12-20 (Qwen): sessions live in SQLite, not files: one writer\n"), "{log}");

        // Said again, nothing is written and nothing is announced.
        assert_eq!(after_reply(dir.path(), dir.path(), reply, "Qwen", "2026-12-21"), None);
        assert_eq!(std::fs::read_to_string(dir.path().join("memory/decisionLog.md")).unwrap(), log);
        assert_eq!(after_reply(dir.path(), dir.path(), "No memory lines here.", "Qwen", "2026-12-21"), None);
    }

    #[test]
    fn the_active_file_keeps_the_newest_entries_and_what_a_person_wrote() {
        let dir = project();
        std::fs::create_dir_all(dir.path().join("memory")).unwrap();
        std::fs::write(dir.path().join("memory/activeContext.md"), "# Active context\n\n- Ship the beta by March (my own note)\n").unwrap();
        for i in 0..(ACTIVE_KEPT + 5) {
            record(dir.path(), &[Entry { kind: Kind::Now, text: format!("step {i} done") }], "Llama", "2026-12-20");
        }
        let active = std::fs::read_to_string(dir.path().join("memory/activeContext.md")).unwrap();
        assert!(active.contains("- Ship the beta by March (my own note)"), "{active}");
        assert_eq!(active.lines().filter(|line| stamped(line)).count(), ACTIVE_KEPT);
        assert!(!active.contains("step 4 done") && active.contains("step 5 done") && active.contains("step 24 done"), "{active}");
        // A decision log is never trimmed.
        for i in 0..(ACTIVE_KEPT + 5) {
            record(dir.path(), &[Entry { kind: Kind::Decision, text: format!("choice {i}") }], "Llama", "2026-12-20");
        }
        let log = std::fs::read_to_string(dir.path().join("memory/decisionLog.md")).unwrap();
        assert_eq!(log.lines().filter(|line| stamped(line)).count(), ACTIVE_KEPT + 5);
    }

    #[test]
    fn a_secret_inside_an_entry_is_masked_before_it_is_written() {
        let dir = project();
        let entry = Entry { kind: Kind::Decision, text: "deploy with AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYzzzzKEY12 from the vault".into() };
        record(dir.path(), &[entry], "Gemma", "2026-12-20");
        let log = std::fs::read_to_string(dir.path().join("memory/decisionLog.md")).unwrap();
        assert!(!log.contains("wJalrXUtnFEMI"), "{log}");
        assert!(log.contains("from the vault"), "{log}");
    }

    #[test]
    fn a_local_ai_gets_an_extract_sized_to_it_with_the_newest_first() {
        let dir = project();
        // No files yet: only how to record.
        let empty = for_local(dir.path(), "qwen2.5-coder:7b");
        assert!(empty.contains("MEMORY: now") && !empty.contains("Now:"), "{empty}");

        std::fs::create_dir_all(dir.path().join("memory")).unwrap();
        let brief: String = (0..60).map(|i| format!("- Goal {i}: keep the importer under one second per thousand rows\n")).collect();
        std::fs::write(dir.path().join("memory/projectbrief.md"), format!("# Brief\n\n{brief}")).unwrap();
        std::fs::write(dir.path().join("memory/techContext.md"), "# Tech\n\n- Rust 1.83, tests with `cargo test`\n").unwrap();
        let active: String = (0..40).map(|i| format!("- 2026-12-{:02} (Qwen): step {i} done\n", i % 28 + 1)).collect();
        std::fs::write(dir.path().join("memory/activeContext.md"), active).unwrap();
        std::fs::write(dir.path().join("memory/decisionLog.md"), "- 2026-12-01 (Claude): keep SQLite: one writer\n").unwrap();

        let small = for_local(dir.path(), "phi4-mini:3.8b");
        let middle = for_local(dir.path(), "qwen2.5-coder:14b");
        let large = for_local(dir.path(), "llama3.3:70b");
        assert!(small.len() < middle.len() && middle.len() < large.len(), "{} {} {}", small.len(), middle.len(), large.len());
        for text in [&small, &middle, &large] {
            assert!(text.contains("step 39 done") && !text.contains("step 0 done"), "{text}");
            assert!(text.contains("MEMORY: decision"), "{text}");
        }
        assert!(small.chars().count() < 500 + 420, "{}", small.chars().count());
        assert!(large.contains("Goal 0:") && large.contains("cargo test") && large.contains("keep SQLite"), "{large}");
        assert!(!large.contains("# Brief"));
    }

    #[test]
    fn a_cloud_ai_is_told_which_files_exist_and_how_to_keep_them() {
        let dir = project();
        let none = for_cloud(dir.path());
        assert!(none.contains("None of them exists yet") && none.contains("MEMORY: decision"), "{none}");
        std::fs::create_dir_all(dir.path().join("memory")).unwrap();
        std::fs::write(dir.path().join("memory/techContext.md"), "- Node 22, `npm test`\n").unwrap();
        let some = for_cloud(dir.path());
        assert!(some.contains("It has techContext.md so far") && some.contains("Setup:\n- Node 22"), "{some}");
    }
}
