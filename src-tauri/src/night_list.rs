//! What a project's own lists say is still to do, for the night shift to choose from.
//!
//! Read, in this order of urgency: rows marked ⏭ (next) in a table, open entries of
//! `self-improvement/ledger.json` by severity, unticked Markdown boxes, and rows marked 🕓
//! (later). An entry that says it needs the person, their devices or somebody else is listed with
//! that reason and never taken by itself.

use serde::Serialize;
use std::path::Path;

const LISTS: [&str; 6] = [".consilium/todo.md", "docs/UPGRADE_STATUS.md", "TODO.md", "docs/TODO.md", "ROADMAP.md", "docs/ROADMAP.md"];
const LEDGER: &str = "self-improvement/ledger.json";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ITEMS: usize = 200;
const TITLE: usize = 160;
const DETAIL: usize = 900;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Item {
    /// The same entry has the same key each time the list is read.
    pub key: String,
    pub title: String,
    pub detail: String,
    pub file: &'static str,
    /// Why it is not taken without the person, if it isn't.
    pub not_alone: Option<&'static str>,
    #[serde(skip)]
    order: u8,
}

pub fn key(title: &str) -> String {
    let same: String = title.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    let hash = same.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

fn not_alone(text: &str) -> Option<&'static str> {
    let text = text.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if says(&["explicit approval", "owner decision", "decide with the", "owner's yes", "needs the owner", "needs the human"]) {
        Some("it needs your decision")
    } else if says(&["blocked upstream", "waiting for upstream", "waiting on upstream"]) {
        Some("it waits for somebody else")
    } else if says(&["live verification", "hardware trial", "physical trial", "macos acceptance", "phone"]) {
        Some("it needs your devices")
    } else if says(&["research item", "research items"]) {
        Some("it is a question to research, not a job")
    } else {
        None
    }
}

fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most { line } else { format!("{}…", line.chars().take(most - 1).collect::<String>()) }
}

fn item(title: &str, detail: &str, file: &'static str, order: u8) -> Option<Item> {
    let title = cut(title.trim_matches(['*', '_', ' ', '`']), TITLE);
    title.chars().any(char::is_alphanumeric).then(|| Item {
        key: key(&title), detail: cut(detail, DETAIL), file, order, not_alone: not_alone(&format!("{title} {detail}")), title,
    })
}

/// The cells of a Markdown table row; `\|` is a bar inside a cell.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    if !line.starts_with('|') {
        return vec![];
    }
    line.replace("\\|", "\u{0}").trim_matches('|').split('|').map(|cell| cell.replace('\u{0}', "|").trim().to_string()).collect()
}

fn markdown(text: &str, file: &'static str) -> Vec<Item> {
    let mut fenced = false;
    text.lines().filter_map(|line| {
        let line = line.trim();
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            return None;
        }
        if let Some(rest) = ["- [ ]", "* [ ]", "+ [ ]"].iter().find_map(|mark| line.strip_prefix(mark)) {
            return item(rest, "", file, 5);
        }
        let row = cells(line);
        let order = match row.get(1).map(String::as_str)? { "⏭" => 0, "🕓" => 6, _ => return None };
        item(&row[0], row.get(2).map_or("", String::as_str), file, order)
    }).collect()
}

fn ledger(text: &str) -> Vec<Item> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(text).unwrap_or_default();
    entries.iter().filter(|entry| entry["status"] == "open").filter_map(|entry| {
        let said = |name: &str| entry[name].as_str().unwrap_or_default();
        let order = match said("severity") { "critical" => 1, "high" => 2, "medium" => 3, _ => 4 };
        item(said("title"), &format!("{} {}", said("evidence"), said("fix")), LEDGER, order)
    }).collect()
}

fn read(project: &Path, file: &str) -> Option<String> {
    let path = project.join(file);
    // A link could lead anywhere on the computer.
    let about = path.symlink_metadata().ok()?;
    (about.is_file() && about.len() <= MAX_BYTES).then(|| std::fs::read_to_string(&path).ok()).flatten()
}

/// Everything open, most urgent first, in the lists' own order within that.
pub fn open_items(project: &Path) -> Vec<Item> {
    let mut found: Vec<Item> = LISTS.into_iter().filter_map(|file| Some(markdown(&read(project, file)?, file))).flatten().collect();
    found.extend(read(project, LEDGER).map(|text| ledger(&text)).unwrap_or_default());
    found.sort_by_key(|item| item.order);
    let mut seen = std::collections::HashSet::new();
    found.retain(|item| seen.insert(item.key.clone()));
    found.truncate(MAX_ITEMS);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> crate::restore::tests::Folder {
        let folder = crate::restore::tests::Folder(std::env::temp_dir().join(format!("consilium-list-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir_all(folder.0.join("docs")).unwrap();
        std::fs::create_dir_all(folder.0.join("self-improvement")).unwrap();
        folder
    }

    #[test]
    fn open_entries_come_out_most_urgent_first_and_finished_ones_do_not() {
        let at = folder();
        std::fs::write(at.0.join("docs/UPGRADE_STATUS.md"), "| What | Status | Notes |\n|---|---|---|\n| Dark mode | ✅ | |\n| Split `a \\| b` | 🕓 | Later |\n| Faster start | ⏭ | Measure first |\n").unwrap();
        std::fs::write(at.0.join("TODO.md"), "- [x] done\n- [ ] Tidy the menu\n```\n- [ ] an example\n```\n- [ ] faster START!\n").unwrap();
        std::fs::write(at.0.join(LEDGER), r#"[{"status":"open","severity":"low","title":"Small leak"},{"status":"open","severity":"high","title":"Lost draft","evidence":"Seen twice"},{"status":"fixed","title":"Old"}]"#).unwrap();
        let found = open_items(&at.0);
        assert_eq!(found.iter().map(|item| item.title.as_str()).collect::<Vec<_>>(), ["Faster start", "Lost draft", "Small leak", "Tidy the menu", "Split `a | b"]);
        assert_eq!(found[1].detail, "Seen twice");
    }

    #[test]
    fn what_needs_the_person_is_named_and_not_taken_alone() {
        let at = folder();
        std::fs::write(at.0.join("TODO.md"), "- [ ] Open the tunnel (needs the human's explicit approval)\n- [ ] Wake from sleep: live verification pending\n- [ ] Rename a button\n").unwrap();
        let found = open_items(&at.0);
        assert_eq!(found.iter().map(|item| item.not_alone).collect::<Vec<_>>(), [Some("it needs your decision"), Some("it needs your devices"), None]);
    }

    #[test]
    fn no_list_and_a_damaged_ledger_give_nothing() {
        let at = folder();
        assert!(open_items(&at.0).is_empty());
        std::fs::write(at.0.join(LEDGER), "not json").unwrap();
        assert!(open_items(&at.0).is_empty());
    }

    #[test]
    fn a_finished_queue_does_not_reopen_completed_work_or_take_device_trials() {
        let at = folder();
        let list = at.0.join("docs/UPGRADE_STATUS.md");
        let done = "| Completed fix | ✅ | Tested |\n| Awaiting review | 🟡 | Implemented |\n";
        std::fs::write(&list, done).unwrap();
        assert!(open_items(&at.0).is_empty());
        std::fs::write(list, format!("{done}| Compare results | 🕓 | macOS acceptance |\n")).unwrap();
        let found = open_items(&at.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Compare results");
        assert_eq!(found[0].not_alone, Some("it needs your devices"));
    }

    #[test]
    fn this_projects_own_list_is_understood() {
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let file = "docs/UPGRADE_STATUS.md";
        let mut ledger = read(project, file).unwrap();
        // The real backlog can run out of unattended work. Exercise its formatting
        // and fence state with known entries in a temporary copy.
        let at = folder();
        let ready = "Measure the time it takes to open a test conversation";
        let gated = "Cloud AI apps fixture";
        ledger.push_str(&format!("\n| {ready} | ⏭ | Test locally |\n| {gated} | ⏭ | Needs the owner's yes |\n"));
        std::fs::write(at.0.join(file), ledger).unwrap();
        let found = open_items(&at.0);
        assert!(found.iter().any(|item| item.file == file && item.title == ready && item.not_alone.is_none()));
        assert!(found.iter().any(|item| item.title == gated && item.not_alone == Some("it needs your decision")));
        assert!(found.iter().filter(|item| item.title.contains("Cloud AI apps")).all(|item| item.not_alone.is_some()));
    }
}
