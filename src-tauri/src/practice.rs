//! A practice run: one small, real task for a local AI in a folder of its own, so a person can see
//! how a model copes with Consilium's rules before trusting it with a project.
//!
//! The task is a list of items whose `total` line is wrong. The folder holds its own check, listed
//! in `.consilium/checks.txt`, so the whole path is the one a real task takes: read the file,
//! change it in a command box, say the work is done, have the check run, and be handed over after
//! three failures. Nothing outside the practice folder is involved, and no program beyond the
//! computer's own shell is needed.
//!
//! The result is read back from the conversation and the file, and said in plain words with what
//! to try when it went badly.

use crate::store::Event;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub const FILE: &str = "inventory.txt";
const SEED: &str = "apples 4\npears 3\nplums 5\ntotal 11\n";
const ITEMS: [&str; 3] = ["apples 4", "pears 3", "plums 5"];
const RIGHT: u64 = 12;
const LATEST: &str = "latest.json";

const CHECK_SH: &str = r#"#!/bin/bash
# The three item lines must stay exactly as given. Only the final total can change.
fail() { echo "inventory.txt: $1"; exit 1; }
export LC_ALL=C
[ -f inventory.txt ] && [ ! -L inventory.txt ] && [ -r inventory.txt ] || fail "missing or unreadable file"
# Stop at a NUL or byte 257, whichever comes first. A short read ends at EOF.
if IFS= read -r -n 257 -d '' text < inventory.txt; then fail "expected a small text file"; fi
text=${text//$'\r\n'/$'\n'}
text=${text%$'\n'}
lines=()
while IFS= read -r line; do lines+=("$line"); done <<< "$text"
[ "${#lines[@]}" = 4 ] || fail "keep three items and one final total line"
items=('apples 4' 'pears 3' 'plums 5')
sum=0
for i in 0 1 2; do
  [ "${lines[i]}" = "${items[i]}" ] || fail "keep the original items in order and change only the total"
  sum=$((sum + ${items[i]#* }))
done
total=${lines[3]#total }
[ "$total" != "${lines[3]}" ] || fail "expected a final total line"
case "$total" in ''|*[!0-9]*|0?*) fail "expected a decimal total in the original format" ;; esac
[ "$total" = "$sum" ] || fail "total says $total but the items add up to $sum"
echo "inventory.txt: total is right ($total)"
"#;

const CHECK_PS1: &str = r#"# The three item lines must stay exactly as given. Only the final total can change.
function Fail([string]$reason) { "inventory.txt: $reason"; exit 1 }
$ErrorActionPreference = 'Stop'
try {
  $file = Get-Item -LiteralPath inventory.txt
  if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { Fail "missing or unreadable file" }
  if ($file.Length -gt 256) { Fail "expected a small text file" }
  $bytes = [IO.File]::ReadAllBytes($file.FullName)
} catch { Fail "missing or unreadable file" }
if ($bytes -contains 0) { Fail "expected a small text file" }
$text = [Text.Encoding]::ASCII.GetString($bytes).Replace("`r`n", "`n")
if ($text.EndsWith("`n")) { $text = $text.Substring(0, $text.Length - 1) }
$lines = $text.Split([char]10)
if ($lines.Length -ne 4) { Fail "keep three items and one final total line" }
$items = 'apples 4', 'pears 3', 'plums 5'
$sum = 0
for ($i = 0; $i -lt 3; $i++) {
  if (!$lines[$i].Equals($items[$i])) { Fail "keep the original items in order and change only the total" }
  $sum += [int]$items[$i].Split(' ')[1]
}
if (!$lines[3].StartsWith('total ', [StringComparison]::Ordinal)) { Fail "expected a final total line" }
$total = $lines[3].Substring(6)
if ($total -cnotmatch '\A(0|[1-9][0-9]*)\z') { Fail "expected a decimal total in the original format" }
if (!$total.Equals([string]$sum)) { Fail "total says $total but the items add up to $sum" }
"inventory.txt: total is right ($total)"
exit 0
"#;

/// The practice run that was started last.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Latest {
    pub conversation: String,
    pub folder: String,
    /// The local AI's id and name.
    pub agent: String,
    pub name: String,
}

/// What the window needs to start the run: the folder to work in and the request to send.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Begun {
    pub folder: String,
    pub request: String,
}

fn root(data: &Path) -> PathBuf {
    data.join("practice")
}

/// The command that runs the practice check in a command box on `os`.
fn check_command(os: &str) -> &'static str {
    if os == "windows" { "& .\\check.ps1" } else { "bash check.sh" }
}

/// Makes the practice folder for `conversation` and records the run. The folder is new each time,
/// so an earlier run's result is never mistaken for this one's.
pub fn begin(data: &Path, os: &str, conversation: &str, agent: &str, name: &str) -> Result<Begun, String> {
    let safe: String = conversation.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-').take(64).collect();
    if safe.is_empty() {
        return Err("that conversation cannot hold a practice run".into());
    }
    let folder = root(data).join(&safe);
    let write = |path: PathBuf, text: &str| std::fs::write(&path, text).map_err(|e| format!("couldn't prepare the practice folder: {e}"));
    std::fs::create_dir_all(folder.join(".consilium")).map_err(|e| format!("couldn't prepare the practice folder: {e}"))?;
    write(folder.join(FILE), SEED)?;
    write(folder.join("check.sh"), CHECK_SH)?;
    write(folder.join("check.ps1"), CHECK_PS1)?;
    write(folder.join(crate::work_check::PROJECT_CHECKS), &format!("{}\n", check_command(os)))?;
    let latest = Latest { conversation: conversation.to_string(), folder: folder.to_string_lossy().to_string(), agent: agent.to_string(), name: name.to_string() };
    write(root(data).join(LATEST), &serde_json::to_string_pretty(&latest).map_err(|e| e.to_string())?)?;
    let request = format!(
        "Practice task. In {FILE} the number on the `total` line is wrong. Change that one line so the total equals the sum of the other \
         lines, and leave the other lines as they are. Then say the work is done. Consilium checks it with `{}`.",
        check_command(os)
    );
    Ok(Begun { folder: latest.folder, request })
}

fn safe_practice_folder(data: &Path, folder: &str) -> Option<PathBuf> {
    let root = root(data);
    let path = Path::new(folder);
    let relative = path.strip_prefix(&root).ok()?;
    // A run is always one direct child of this data directory. Reject absolute
    // paths, traversal, nested folders and the practice root itself.
    if relative.components().count() != 1
        || !matches!(relative.components().next(), Some(Component::Normal(_)))
    {
        return None;
    }
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        // Keep the existing report behavior for a practice folder removed by
        // cleanup; the lexical scope check still prevents an escape.
        return Some(path.to_path_buf());
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return None;
    }
    // The lexical check above is not enough if a run directory is replaced by
    // a symlink after latest.json was written.
    let real_root = std::fs::canonicalize(root).ok()?;
    let real_path = std::fs::canonicalize(path).ok()?;
    real_path.starts_with(real_root).then_some(path.to_path_buf())
}

/// The practice run that was started last. Ignore tampered or stale records
/// that could make the report inspect a directory outside Consilium's data.
pub fn latest(data: &Path) -> Option<Latest> {
    let latest: Latest = serde_json::from_str(&std::fs::read_to_string(root(data).join(LATEST)).ok()?).ok()?;
    safe_practice_folder(data, &latest.folder)?;
    Some(latest)
}

/// How the practice file stands.
#[derive(Debug, PartialEq)]
enum Inventory {
    /// The total is right and the items are as they were.
    Fixed,
    /// At least one item line was changed or moved.
    ItemsChanged,
    Wrong,
    Missing,
}

fn inventory(folder: &Path) -> Inventory {
    let path = folder.join(FILE);
    let Ok(meta) = path.symlink_metadata() else { return Inventory::Missing };
    if !meta.is_file() || meta.len() > 256 { return Inventory::Wrong; }
    let Ok(text) = std::fs::read_to_string(path) else { return Inventory::Wrong };
    // The shell checks allow LF or CRLF and an optional final newline. Never
    // add or interpret edited numbers: only one line can be changed.
    let lines: Vec<_> = text.lines().collect();
    if lines.len() != ITEMS.len() + 1 { return Inventory::Wrong; }
    if lines[..ITEMS.len()] != ITEMS { return Inventory::ItemsChanged; }
    if lines[ITEMS.len()] == format!("total {RIGHT}") { Inventory::Fixed } else { Inventory::Wrong }
}

/// What to say about the window the model is loaded with; None when its server does not say.
pub fn window_line(window: Option<usize>) -> Option<String> {
    let window = window?;
    let shown = if window >= 1000 { format!("{},{:03}", window / 1000, window % 1000) } else { window.to_string() };
    Some(if window <= crate::apiagent::OLLAMA_DEFAULT_WINDOW {
        format!(
            "- It is loaded with a {shown}-token window, which is small: Consilium cuts its instructions and the conversation to fit, and that costs focus.              To double it, set {}=8192 before Ollama starts, or raise Context length in the Ollama app's settings.",
            crate::ollama::WINDOW_VARIABLE
        )
    } else {
        format!("- It is loaded with a {shown}-token window.")
    })
}

fn times(count: usize) -> String {
    if count == 1 { "once".into() } else { format!("{count} times") }
}

// A correct file alone does not show that this model changed it. Match each
// local receipt once, to a preceding shell box from the selected model. Only
// the actual practice check after the last successful run can confirm a pass.
#[derive(Default)]
struct Evidence {
    runs: usize,
    failed_runs: usize,
    failed_checks: usize,
    passed: bool,
}

fn evidence(latest: &Latest, events: &[Event]) -> Evidence {
    use crate::work_check::Recorded;
    let mut seen = std::collections::HashSet::new();
    let mut out = Evidence::default();
    let ran = format!("Ran command from {}'s message (", latest.name);
    let checks = [check_command("linux"), check_command("windows")];
    let mut succeeded = false;
    for event in events {
        if event.kind != "message" || event.via.is_some() || event.source_event.is_some() {
            continue;
        }
        if event.sender == latest.agent {
            for (index, block) in crate::runcmd::fenced_blocks(&event.text).iter().enumerate() {
                if crate::runcmd::closed_shell_box(block) {
                    seen.insert(crate::runcmd::reference(&event.id, index));
                }
            }
            for (note, names) in crate::work_check::recorded_with_passes(&event.text) {
                match note {
                    Recorded::Failed { check, .. } if checks.contains(&check.as_str()) => {
                        out.failed_checks += 1;
                        out.passed = false;
                        succeeded = false;
                    }
                    Recorded::Passed if names.iter().any(|name| checks.contains(name)) => out.passed = succeeded,
                    _ => {}
                }
            }
        } else if event.sender == "human" {
            let Some(status) = event.text.strip_prefix(&ran) else { continue };
            let Some(reference) = event.text.lines().next_back() else { continue };
            if !seen.remove(reference) { continue; }
            out.runs += 1;
            succeeded = status.starts_with("exit 0, succeeded, ");
            if !succeeded { out.failed_runs += 1; }
            out.passed = false;
        }
    }
    out
}

/// How the run in `events` went, in plain words: the outcome first, then what happened, then
/// what to try. `latest` says which AI and folder it was.
pub fn report(latest: &Latest, events: &[Event]) -> String {
    let mine = |event: &&Event| event.sender == latest.agent && event.via.is_none() && event.source_event.is_none();
    let replies: Vec<&Event> = events.iter().filter(mine).filter(|event| event.kind == "message").collect();
    let errors = events.iter().filter(mine).filter(|event| event.kind == "error").count();
    let Evidence { runs, failed_runs, failed_checks: check_failed, passed: check_passed } = evidence(latest, events);
    let held = replies.iter().map(|event| event.text.matches("[Consilium focus]").count()).sum::<usize>();
    let gave_up = replies.iter().any(|event| event.text.lines().any(|line| line.trim_start().starts_with("BEYOND:")));
    let state = inventory(Path::new(&latest.folder));

    let outcome = match (&state, replies.len(), errors) {
        (Inventory::Fixed, _, _) if check_passed => "PASSED",
        (_, 0, 0) => "NO ANSWER YET",
        (_, 0, _) => "NO ANSWER",
        _ if gave_up => "GAVE UP",
        _ => "NOT DONE",
    };
    let mut out = format!("Practice run with {}: {outcome}\n", latest.name);
    out.push_str(&match state {
        Inventory::Fixed => format!("- The total in {FILE} is now right ({RIGHT}).\n"),
        Inventory::ItemsChanged => format!("- It changed the items in {FILE}. Keep the three original item lines in order and change only the total.\n"),
        Inventory::Wrong => format!("- The total in {FILE} is still wrong or the file does not have exactly three items and one final total.\n"),
        Inventory::Missing => format!("- {FILE} is no longer in the practice folder.\n"),
    });
    out.push_str(&format!(
        "- It answered {}, and {} of its commands ran ({} failed).\n",
        times(replies.len()),
        runs,
        failed_runs
    ));
    out.push_str(&match (check_failed, check_passed) {
        (0, true) => "- Consilium's check passed the first time it ran.\n".to_string(),
        (failed, true) => format!("- Consilium's check failed {} and then passed.\n", times(failed)),
        (0, false) => "- No passing practice check confirms a successful command from this model.\n".to_string(),
        (failed, false) => format!("- Consilium's check failed {} and has not passed since the last failure.\n", times(failed)),
    });
    if held > 0 {
        out.push_str(&format!("- Consilium held its commands back {} for wandering from the request.\n", times(held)));
    }
    if gave_up {
        out.push_str("- The task was handed over, by the model itself or after three failures of the same command.\n");
    }
    if errors > 0 {
        out.push_str(&format!("- The model failed to answer {}.\n", times(errors)));
    }

    let advice = match outcome {
        "PASSED" if check_failed == 0 && held == 0 => "This model follows a request, uses command boxes and finishes. It is fit for small, well-described tasks.",
        "PASSED" => "It got there with Consilium's corrections. Expect it to need them on real tasks too; keep its tasks small.",
        "NO ANSWER YET" => "Nothing has come back yet. A local model can take minutes on its first answer; open the result again when it has replied.",
        "NO ANSWER" => "The model did not answer. Check that it is running: Local AIs, then switch it on, or ask a council member to write `LOCAL_AI: check`.",
        _ if state == Inventory::Fixed => "The file is correct. Wait for a successful command and practice check from this model before relying on the result.",
        _ if runs == 0 => {
            "It answered without a command box that has a matching run result. Small models often do this. Try a larger or a coder model: Local AIs, Scan installed models."
        }
        "GAVE UP" => "It could not finish a three-line task, so it will hand most real tasks to a cloud AI. Try a larger or a coder model.",
        _ => "It has not finished. If the conversation is still going, open the result again when it stops; if it stopped, try a larger or a coder model.",
    };
    out.push_str(advice);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_util::sync::CancellationToken;

    fn data() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consilium-practice-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn event(sender: &str, kind: &str, text: &str) -> Event {
        serde_json::from_value(serde_json::json!({
            "id": uuid::Uuid::new_v4().to_string(), "seq": 0, "ts": 0, "conversation": "c", "sender": sender, "kind": kind, "to": [], "text": text,
        }))
        .unwrap()
    }

    /// The practice check itself, run in this computer's own shell the way the app runs it.
    #[tokio::test]
    async fn the_practice_check_fails_until_the_total_is_right() {
        let (os, data) = (std::env::consts::OS, data());
        let begun = begin(&data, os, "conv-1", "qwen", "Qwen").unwrap();
        let folder = PathBuf::from(&begun.folder);
        assert!(begun.request.contains("inventory.txt") && begun.request.contains(check_command(os)), "{}", begun.request);
        assert_eq!(latest(&data).unwrap(), Latest { conversation: "conv-1".into(), folder: begun.folder.clone(), agent: "qwen".into(), name: "Qwen".into() });
        assert_eq!(inventory(&folder), Inventory::Wrong);

        let checks = crate::work_check::plan(&folder, os, &data.join("skills"));
        assert_eq!(checks.len(), 1, "{checks:?}");
        let stop = CancellationToken::new();
        let scratch = data.join("run");
        let run = || crate::work_check::run(&checks, &folder, &scratch, os, &stop, None, |_| {});
        match run().await.unwrap() {
            crate::work_check::Verdict::Failed { evidence, .. } => assert_eq!(evidence, "inventory.txt: total says 11 but the items add up to 12"),
            other => panic!("{other:?}"),
        }
        // Windows line ends, as a model on Windows may write them, are read the same.
        std::fs::write(folder.join(FILE), "apples 4\r\npears 3\r\nplums 5\r\ntotal 12\r\n").unwrap();
        assert!(matches!(run().await.unwrap(), crate::work_check::Verdict::Passed { .. }));
        assert_eq!(inventory(&folder), Inventory::Fixed);
        // The shell and the independent report must reject even a balanced
        // inventory when it changes items, repeats a total or wraps a count.
        for (text, expected) in [
            ("apples 4\npears 3\nplums 4\ntotal 11", Inventory::ItemsChanged),
            ("apples 4\npears 3\nplums 5\ntotal 11\ntotal 12\n", Inventory::Wrong),
            ("apples 18446744073709551615\npears 13\nplums 0\ntotal 12\n", Inventory::ItemsChanged),
            ("apples four\ntotal 12\n", Inventory::Wrong),
        ] {
            std::fs::write(folder.join(FILE), text).unwrap();
            assert_eq!(inventory(&folder), expected);
            assert!(matches!(run().await.unwrap(), crate::work_check::Verdict::Failed { .. }), "{text:?}");
        }

        // A second run gets its own folder and becomes the latest.
        let again = begin(&data, os, "conv-2", "qwen", "Qwen").unwrap();
        assert_ne!(again.folder, begun.folder);
        assert_eq!(latest(&data).unwrap().conversation, "conv-2");
        assert!(begin(&data, os, "../..", "qwen", "Qwen").is_err());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn latest_rejects_practice_records_outside_the_data_folder() {
        let data = data();
        let begun = begin(&data, "linux", "conv-1", "qwen", "Qwen").unwrap();
        let latest_path = root(&data).join(LATEST);
        let mut record = latest(&data).unwrap();

        record.folder = data.join("outside").to_string_lossy().into_owned();
        std::fs::write(&latest_path, serde_json::to_string(&record).unwrap()).unwrap();
        assert!(latest(&data).is_none());

        record.folder = Path::new(&begun.folder).join("nested").to_string_lossy().into_owned();
        std::fs::write(&latest_path, serde_json::to_string(&record).unwrap()).unwrap();
        assert!(latest(&data).is_none());

        record.folder = begun.folder;
        std::fs::write(&latest_path, serde_json::to_string(&record).unwrap()).unwrap();
        assert!(latest(&data).is_some());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_practice_pass_requires_the_original_item_lines_and_one_final_total() {
        let folder = data();
        let write = |text: &str| {
            std::fs::write(folder.join(FILE), text).unwrap();
            inventory(&folder)
        };
        let fixed = "apples 4\npears 3\nplums 5\ntotal 12";
        assert_eq!(inventory(&folder), Inventory::Missing);
        assert_eq!(write(fixed), Inventory::Fixed);
        assert_eq!(write(&format!("{fixed}\n")), Inventory::Fixed);
        assert_eq!(write(&fixed.replace('\n', "\r\n")), Inventory::Fixed);
        for bad in [
            fixed.replace("pears 3", "pears  3"),
            fixed.replace("pears 3", "limes 3"),
            fixed.replace("apples 4\npears 3", "pears 3\napples 4"),
            format!("{fixed}\ntotal 12"),
            format!("{fixed}\n\n"),
            format!("{fixed}\0"),
            format!("{fixed}\r"),
            fixed.replace("12", "18446744073709551616"),
            fixed.replace("12", "012"),
            fixed.replace("12", "+12"),
            fixed.replace("12", &"1".repeat(300)),
        ] {
            assert_ne!(write(&bad), Inventory::Fixed, "{bad:?}");
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_result_says_what_happened_and_what_to_try() {
        let data = data();
        let begun = begin(&data, "linux", "conv-1", "qwen", "Qwen").unwrap();
        let latest = latest(&data).unwrap();
        let folder = PathBuf::from(&begun.folder);
        let proposed = || {
            let mut suggestion = event("qwen", "message", "```bash\necho example\n```");
            suggestion.id = "a".into();
            suggestion
        };
        let ran = |exit: &str| event("human", "message", &format!("Ran command from Qwen's message ({exit}, 0.1 s):\n```text\nok\n```\n(command ref a#0)"));

        // Nothing back yet, and a model that never answers.
        let waiting = report(&latest, &[event("human", "message", &begun.request)]);
        assert!(waiting.starts_with("Practice run with Qwen: NO ANSWER YET\n") && waiting.contains("can take minutes"), "{waiting}");
        let silent = report(&latest, &[event("qwen", "error", "timed out")]);
        assert!(silent.starts_with("Practice run with Qwen: NO ANSWER\n") && silent.contains("failed to answer once") && silent.contains("LOCAL_AI: check"), "{silent}");

        // It talks but posts no command box.
        let talk = report(&latest, &[event("qwen", "message", "I would change the total to 12.")]);
        assert!(talk.starts_with("Practice run with Qwen: NOT DONE\n"), "{talk}");
        assert!(talk.contains("still wrong") && talk.contains("0 of its commands ran") && talk.contains("without a command box"), "{talk}");

        // It gives the task up.
        let failed = crate::work_check::failed_note("bash check.sh", "inventory.txt: total says 13 but the items add up to 12");
        let gave_up = report(&latest, &[
            event("qwen", "message", &format!("Done.\n\n{failed}")),
            proposed(), ran("exit 1, failed"),
            event("qwen", "message", "[Consilium focus] The check `bash check.sh` has failed 3 times.\nBEYOND: `bash check.sh` fails 3 times"),
        ]);
        assert!(gave_up.starts_with("Practice run with Qwen: GAVE UP\n"), "{gave_up}");
        for expected in ["answered 3 times, and 1 of its commands ran (1 failed)", "check failed once and has not passed", "held its commands back once", "was handed over", "larger or a coder model"] {
            assert!(gave_up.contains(expected), "{expected:?} in:\n{gave_up}");
        }

        // It gets there after one correction, and then cleanly.
        std::fs::write(folder.join(FILE), "apples 4\npears 3\nplums 5\ntotal 12\n").unwrap();
        let corrected = report(&latest, &[
            event("qwen", "message", &format!("Done.\n\n{failed}")),
            proposed(), ran("exit 0, succeeded"),
            event("qwen", "message", "Fixed.\n\n[Consilium check] passed: `bash check.sh` (1 s)."),
        ]);
        assert!(corrected.starts_with("Practice run with Qwen: PASSED\n- The total in inventory.txt is now right (12).\n"), "{corrected}");
        assert!(corrected.contains("failed once and then passed") && corrected.contains("with Consilium's corrections"), "{corrected}");
        let clean = report(&latest, &[proposed(), ran("exit 0, succeeded"), event("qwen", "message", "Fixed.\n\n[Consilium check] passed: `bash check.sh` (1 s).")]);
        assert!(clean.contains("passed the first time") && clean.ends_with("fit for small, well-described tasks."), "{clean}");
        // A manual fix or another AI's work does not demonstrate this model passed.
        let passed = || event("qwen", "message", "Fixed.\n\n[Consilium check] passed: `bash check.sh` (1 s).");
        let ok = || ran("exit 0, succeeded");
        let mut remote = ok();
        remote.via = Some("Peer".into());
        for history in [
            vec![event("claude", "message", "BEYOND: not mine")],
            vec![passed()],
            vec![ok(), passed()],
            vec![proposed(), remote, passed()],
            vec![proposed(), ran("exit 1, failed"), passed()],
            vec![proposed(), passed(), ok()],
            vec![proposed(), ok(), event("qwen", "message", "[Consilium check] passed: `echo example` (1 s).")],
            vec![proposed(), ok(), passed(), event("qwen", "message", &failed)],
        ] {
            let result = report(&latest, &history);
            assert!(!result.starts_with("Practice run with Qwen: PASSED"), "{result}");
        }
        let windows = report(&latest, &[proposed(), ok(), ok(),
            event("qwen", "message", "Fixed.\n\n[Consilium check] passed: `& .\\check.ps1` (1 s).")]);
        assert!(windows.starts_with("Practice run with Qwen: PASSED") && windows.contains("1 of its commands ran"), "{windows}");

        std::fs::write(folder.join(FILE), "apples 4\npears 3\nplums 4\ntotal 11\n").unwrap();
        assert_eq!(window_line(None), None);
        assert_eq!(window_line(Some(32768)).unwrap(), "- It is loaded with a 32,768-token window.");
        let small = window_line(Some(4096)).unwrap();
        assert!(small.starts_with("- It is loaded with a 4,096-token window, which is small") && small.contains("OLLAMA_CONTEXT_LENGTH=8192"), "{small}");
        let bent = report(&latest, &[event("qwen", "message", "Done.")]);
        assert!(bent.starts_with("Practice run with Qwen: NOT DONE\n") && bent.contains("changed the items"), "{bent}");
        assert!(!bent.contains("The check passes"), "{bent}");
        let _ = std::fs::remove_dir_all(data);
    }
}
