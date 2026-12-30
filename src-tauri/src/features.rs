//! The switches of Consilium's optional features, in one table.
//!
//! A feature that is not part of the ordinary app gets one line in `FLAGS`, and with it a switch
//! in Settings. EVERY switch is off until the person turns it on. The table has no column for
//! anything else, so a feature cannot ship switched on by mistake.
//!
//! What the person chose is kept in `features.json` in Consilium's data folder, as
//! `{ "<id>": true }`. An id this build does not know, a missing file and a file that cannot be
//! read all mean off. The file belongs to this computer: it is not sent to linked computers.
//!
//! To add one: a line in `FLAGS` under your lane's anchor, then `features::is_on(data, "<id>")`
//! wherever the feature starts to do something. Ask on every pass and not once at the start, so
//! that the switch works without a restart. Hooks, prompt sections, guides, watchers and approval
//! askers name the id in their own tables and are asked for by those.

use crate::file_cache::FileCache;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use tokio::sync::watch;

const FILE: &str = "features.json";
/// The topic of the signal the window gets when a switch changes, with `{ id, on }`.
pub const CHANGED: &str = "features";

/// One optional feature.
pub struct Flag {
    /// Lowercase words joined with `_`. It is saved, so it never changes.
    pub id: &'static str,
    /// What the switch is called.
    pub title: &'static str,
    /// What turning it on does, in plain words.
    pub note: &'static str,
    /// The pane of Settings that shows it: appearance, access, council, tools, voice-packs,
    /// model-packs, connections or application.
    pub pane: &'static str,
    /// What has to be there before it can work, in plain words. Empty when nothing is.
    pub needs: &'static str,
    /// Whether it lets the AIs see or do more than before. The window says so beside the switch.
    pub widens_ai: bool,
}

pub const FLAGS: &[Flag] = &[
    Flag {
        id: "turn_facts",
        title: "Keep facts about each turn",
        note: "Writes one short line for each answer and each stand-in to a log on this computer: which AI, how long the answer was, the tokens it used. Never what was asked or answered.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    // lane: safety-exec
    // lane: deconstruct-agents
    // lane: routing-eval
    // lane: retrieval-proofs
    // lane: mesh-storage
    // lane: bridges-vault
    // lane: ui-browser-spatial
    // lane: security-compliance
    // lane: self-improvement
    Flag {
        id: "evolve_code",
        title: "Improve code by trial and measurement",
        note: "The AIs write many small variations of files you choose. Each is checked and measured in a copy of the project, and only what measures better is offered to you, on a branch. Every run and every merge asks you first.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "update_proposals",
        title: "Propose one update from the evidence",
        note: "One AI writes a single small change for a failing check or an open entry of your project's list. It is tried in a copy, reviewed by another AI, and comes back as a branch. Every run and every merge asks you first.",
        pane: "tools",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "idle_maintenance",
        title: "Start the night shift when the council is idle",
        note: "When nobody has written for twenty minutes and nothing runs, the night shift takes its next job at any hour, with the project, limits and yes to commands you set there. When you write or an update is ready, it finishes that job and begins no other.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "file_claims",
        title: "Keep work in copies out of each other's files",
        note: "When several conversations or night-shift jobs change one project in copies of their own, each file belongs to the first that changed it. The AIs in the others are told its name and whose it is, and a job that holds a file of another is not accepted.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "repair_feedback",
        title: "Hand faults straight back to the AI that made them",
        note: "After an answer, the files it changed are read for broken syntax, marks of a merge and imports that lead nowhere. What is found goes back to the AI that answered last, twice at most, which uses your allowance.",
        pane: "council",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "step_times",
        title: "Measure how long the app's own steps take",
        note: "Counts and milliseconds for each kind of request the window makes, kept on this computer. Never what was asked or answered. The night shift can use the slowest ones as evidence.",
        pane: "application",
        needs: "",
        widens_ai: true,
    },
    Flag {
        id: "release_times",
        title: "Measure how long updates take",
        note: "Notes on this computer when each update was found, loaded, installed and first ran. Release times at GitHub are read with your own login when you press the button. Nothing is sent anywhere.",
        pane: "application",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "handoff_check",
        title: "Measure how AIs hand work over",
        note: "Asks one AI four fixed, made-up questions and counts what can be counted: whether the next AI could read the answer, whether it went to the right one, and how long it is. You approve every round. Nothing of your project is sent.",
        pane: "council",
        needs: "",
        widens_ai: false,
    },
    Flag {
        id: "stale_files",
        title: "Clear up after finished work",
        note: "Finds copies and merged branches that Consilium's own jobs left behind, and proves that nothing in them is missing from your project. You approve each piece before it is deleted.",
        pane: "application",
        needs: "",
        widens_ai: false,
    },
    #[cfg(test)]
    crate::test_support::FLAG,
];

/// One switch as Settings shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub on: bool,
    pub title: &'static str,
    pub note: &'static str,
    pub pane: &'static str,
    pub needs: &'static str,
    pub widens_ai: bool,
}

type Chosen = BTreeMap<String, bool>;
static CACHE: FileCache<Chosen> = FileCache::new();
static WRITE: Mutex<()> = Mutex::new(());
/// Counts the changes, so that work that is waiting can look again at once (see `background`).
static CHANGES: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::Sender::new(0));

fn chosen(data: &Path) -> Chosen {
    CACHE.get(&data.join(FILE), crate::saved::read_to_show)
}

fn known(id: &str) -> bool {
    FLAGS.iter().any(|flag| flag.id == id)
}

/// Whether the person turned `id` on. Cheap enough to ask on every answer.
pub fn is_on(data: &Path, id: &str) -> bool {
    known(id) && chosen(data).get(id).copied().unwrap_or(false)
}

/// `is_on` for a table whose entries may have no switch of their own.
pub fn allows(data: &Path, switch: Option<&str>) -> bool {
    switch.is_none_or(|id| is_on(data, id))
}

pub fn list(data: &Path) -> Vec<Row> {
    let chosen = chosen(data);
    FLAGS.iter().map(|flag| Row {
        id: flag.id,
        on: chosen.get(flag.id).copied().unwrap_or(false),
        title: flag.title,
        note: flag.note,
        pane: flag.pane,
        needs: flag.needs,
        widens_ai: flag.widens_ai,
    }).collect()
}

/// Saves the person's choice. What an earlier or later build saved about other features stays.
pub fn set(data: &Path, id: &str, on: bool) -> Result<Vec<Row>, String> {
    if !known(id) {
        return Err("This version of Consilium has no such feature.".into());
    }
    {
        let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let path = data.join(FILE);
        let mut all: Chosen = crate::saved::read_to_change(&path)?;
        all.insert(id.to_string(), on);
        let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&path, &bytes).map_err(|e| format!("The switch could not be saved: {e}"))?;
        CACHE.forget(&path);
    }
    CHANGES.send_modify(|count| *count += 1);
    Ok(list(data))
}

/// How long a feature may keep an answer waiting before it is named on the error output.
const SLOW: std::time::Duration = std::time::Duration::from_millis(250);

/// Runs a feature's own code in the middle of ordinary work. An error in it that would end the
/// thread ends only this step: the answer an AI just gave, or the instructions of the next one,
/// goes on without it. None then. A step that takes long is named, so that it is found.
pub fn guarded<T>(what: &str, work: impl FnOnce() -> T) -> Option<T> {
    let started = std::time::Instant::now();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    if done.is_err() {
        eprintln!("consilium: {what} failed and was left out");
    } else if started.elapsed() > SLOW {
        eprintln!("consilium: {what} held up a turn for {} ms", started.elapsed().as_millis());
    }
    done.ok()
}

/// Tells when any switch was changed, for work that waits a long time between two looks.
pub fn changes() -> watch::Receiver<u64> {
    CHANGES.subscribe()
}

/// Settings: every optional feature, and whether it is on.
#[tauri::command]
pub async fn features_list(state: tauri::State<'_, crate::AppState>) -> Result<Vec<Row>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(list(&engine.data))).await
}

/// Settings: turns one optional feature on or off, and gives the whole list back.
#[tauri::command]
pub async fn features_set(state: tauri::State<'_, crate::AppState>, id: String, on: bool) -> Result<Vec<Row>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || choose(&engine, &id, on)).await
}

fn choose(engine: &crate::engine::Engine, id: &str, on: bool) -> Result<Vec<Row>, String> {
    let rows = set(&engine.data, id, on)?;
    engine.ui.signal(CHANGED, &serde_json::json!({ "id": id, "on": on }));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{temp, temp_engine, SAMPLE};

    #[test]
    fn a_feature_that_fails_is_left_out_and_nothing_else_stops() {
        assert_eq!(guarded("a test", || 3), Some(3));
        assert_eq!(guarded("a test", || -> u8 { panic!("a feature's own mistake") }), None);
    }

    /// The rule for every feature, now and later: nothing is on until the person says so.
    #[test]
    fn every_switch_is_off_until_the_person_turns_it_on() {
        let data = temp("features-default");
        assert!(list(&data.0).iter().all(|row| !row.on));
        for flag in FLAGS {
            assert!(!is_on(&data.0, flag.id), "{} must start off", flag.id);
        }
    }

    #[test]
    fn every_line_of_the_table_can_be_shown_as_it_is() {
        for (at, flag) in FLAGS.iter().enumerate() {
            assert!(!flag.id.is_empty() && flag.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{}", flag.id);
            assert!(FLAGS[..at].iter().all(|other| other.id != flag.id), "{} is there twice", flag.id);
            assert!(!flag.title.is_empty() && !flag.note.is_empty(), "{}", flag.id);
            // The panes Settings has (src/features/Slots.tsx). One it does not know would put the
            // switch in the last pane, where nobody looks for it.
            assert!(["appearance", "access", "council", "tools", "voice-packs", "model-packs", "connections", "application"].contains(&flag.pane), "{}: {}", flag.id, flag.pane);
        }
    }

    #[test]
    fn a_choice_is_kept_and_leaves_the_others_alone() {
        let data = temp("features-set");
        std::fs::write(data.0.join(FILE), r#"{"from_a_later_build":true}"#).unwrap();
        let rows = set(&data.0, SAMPLE, true).unwrap();
        assert_eq!(rows.iter().filter(|row| row.on).map(|row| row.id).collect::<Vec<_>>(), [SAMPLE]);
        assert!(is_on(&data.0, SAMPLE) && !is_on(&data.0, "turn_facts"));
        assert!(std::fs::read_to_string(data.0.join(FILE)).unwrap().contains("from_a_later_build"));
        assert!(!is_on(&data.0, "from_a_later_build"), "an id this build does not know is off");
        set(&data.0, SAMPLE, false).unwrap();
        assert!(!is_on(&data.0, SAMPLE));
    }

    #[test]
    fn an_unknown_id_is_refused_and_an_unreadable_file_means_off() {
        let data = temp("features-broken");
        assert!(set(&data.0, "nothing_like_this", true).is_err());
        assert!(!data.0.join(FILE).exists());
        for broken in ["{\"turn_facts\":tr", "[true]", "{\"turn_facts\":\"yes\"}"] {
            std::fs::write(data.0.join(FILE), broken).unwrap();
            assert!(!is_on(&data.0, "turn_facts"), "{broken}");
            assert!(list(&data.0).iter().all(|row| !row.on), "{broken}");
        }
        // Turning something on starts a new file and keeps the damaged one beside it.
        assert!(set(&data.0, "turn_facts", true).unwrap().iter().any(|row| row.id == "turn_facts" && row.on));
        assert!(data.0.join("features.json.unreadable").exists());
    }

    #[test]
    fn the_window_gets_the_agreed_fields_and_is_told_of_a_change() {
        let bench = temp_engine("");
        let mut changes = changes();
        changes.mark_unchanged();
        let rows = choose(&bench.engine, "turn_facts", true).unwrap();
        assert!(changes.has_changed().unwrap());
        assert_eq!(bench.ui.signals(), [(CHANGED.to_string(), serde_json::json!({ "id": "turn_facts", "on": true }))]);
        let row = serde_json::to_value(&rows[0]).unwrap();
        let mut fields: Vec<&str> = row.as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort_unstable();
        assert_eq!(fields, ["id", "needs", "note", "on", "pane", "title", "widens_ai"]);
        assert!(choose(&bench.engine, "nothing_like_this", true).is_err());
        assert_eq!(bench.ui.signals().len(), 1, "a refused change is not announced");
    }
}
