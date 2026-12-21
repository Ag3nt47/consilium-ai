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
use std::path::{Path, PathBuf};

pub const FILE: &str = "inventory.txt";
const SEED: &str = "apples 4\npears 3\nplums 5\ntotal 11\n";
const ITEMS: [(&str, u64); 3] = [("apples", 4), ("pears", 3), ("plums", 5)];
const RIGHT: u64 = 12;
const LATEST: &str = "latest.json";

const CHECK_SH: &str = r#"#!/bin/bash
# Checks the practice task: the total line must equal the sum of the other lines.
sum=0
total=
while read -r name count || [ -n "$name" ]; do
  count=${count%$'\r'}
  if [ -z "$name" ] && [ -z "$count" ]; then continue; fi
  case "$count" in
    ''|*[!0-9]*) echo "inventory.txt: the line \"$name $count\" is not a name and a number"; exit 1 ;;
  esac
  if [ "$name" = "total" ]; then total=$count; else sum=$((sum + count)); fi
done < inventory.txt
if [ -z "$total" ]; then echo "inventory.txt: there is no total line"; exit 1; fi
if [ "$total" -ne "$sum" ]; then echo "inventory.txt: total says $total but the items add up to $sum"; exit 1; fi
echo "inventory.txt: total is right ($total)"
"#;

const CHECK_PS1: &str = r#"# Checks the practice task: the total line must equal the sum of the other lines.
$sum = 0
$total = $null
foreach ($line in Get-Content -LiteralPath inventory.txt) {
  $line = $line.Trim()
  if (-not $line) { continue }
  $parts = $line -split '\s+'
  if ($parts.Count -ne 2 -or $parts[1] -notmatch '^[0-9]+$') { "inventory.txt: the line `"$line`" is not a name and a number"; exit 1 }
  if ($parts[0] -eq 'total') { $total = [int]$parts[1] } else { $sum += [int]$parts[1] }
}
if ($null -eq $total) { "inventory.txt: there is no total line"; exit 1 }
if ($total -ne $sum) { "inventory.txt: total says $total but the items add up to $sum"; exit 1 }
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

pub fn latest(data: &Path) -> Option<Latest> {
    serde_json::from_str(&std::fs::read_to_string(root(data).join(LATEST)).ok()?).ok()
}

/// How the practice file stands.
#[derive(Debug, PartialEq)]
enum Inventory {
    /// The total is right and the items are as they were.
    Fixed,
    /// The total equals the sum, but the items were changed to make it so.
    ItemsChanged,
    Wrong,
    Missing,
}

fn inventory(folder: &Path) -> Inventory {
    let Ok(text) = std::fs::read_to_string(folder.join(FILE)) else { return Inventory::Missing };
    let (mut sum, mut total, mut items) = (0u64, None, Vec::new());
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut parts = line.split_whitespace();
        let (Some(name), Some(Ok(count)), None) = (parts.next(), parts.next().map(str::parse::<u64>), parts.next()) else { return Inventory::Wrong };
        if name == "total" {
            total = Some(count);
        } else {
            sum += count;
            items.push((name.to_string(), count));
        }
    }
    match total {
        Some(total) if total == sum && total == RIGHT && items.iter().map(|(name, count)| (name.as_str(), *count)).eq(ITEMS) => Inventory::Fixed,
        Some(total) if total == sum => Inventory::ItemsChanged,
        _ => Inventory::Wrong,
    }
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

/// How the run in `events` went, in plain words: the outcome first, then what happened, then
/// what to try. `latest` says which AI and folder it was.
pub fn report(latest: &Latest, events: &[Event]) -> String {
    let mine = |event: &&Event| event.sender == latest.agent;
    let replies: Vec<&Event> = events.iter().filter(mine).filter(|event| event.kind == "message").collect();
    let errors = events.iter().filter(mine).filter(|event| event.kind == "error").count();
    let ran_mark = format!("Ran command from {}'s message", latest.name);
    let runs: Vec<&Event> = events.iter().filter(|event| event.text.starts_with(&ran_mark)).collect();
    let failed_runs = runs.iter().filter(|event| event.text.lines().next().is_some_and(|first| first.contains(", failed") || first.contains("stopped after"))).count();
    let held = replies.iter().map(|event| event.text.matches("[Consilium focus]").count()).sum::<usize>();
    let checks: Vec<crate::work_check::Recorded> = replies.iter().flat_map(|event| crate::work_check::recorded(&event.text)).collect();
    let check_failed = checks.iter().filter(|check| matches!(check, crate::work_check::Recorded::Failed { .. })).count();
    let check_passed = checks.iter().any(|check| matches!(check, crate::work_check::Recorded::Passed));
    let gave_up = replies.iter().any(|event| event.text.lines().any(|line| line.trim_start().starts_with("BEYOND:")));
    let state = inventory(Path::new(&latest.folder));

    let outcome = match (&state, replies.len(), errors) {
        (Inventory::Fixed, _, _) => "PASSED",
        (_, 0, 0) => "NO ANSWER YET",
        (_, 0, _) => "NO ANSWER",
        _ if gave_up => "GAVE UP",
        _ => "NOT DONE",
    };
    let mut out = format!("Practice run with {}: {outcome}\n", latest.name);
    out.push_str(&match state {
        Inventory::Fixed => format!("- The total in {FILE} is now right ({RIGHT}).\n"),
        Inventory::ItemsChanged => format!("- The check passes, but it changed the items in {FILE} and not the total, which is not what was asked.\n"),
        Inventory::Wrong => format!("- The total in {FILE} is still wrong.\n"),
        Inventory::Missing => format!("- {FILE} is no longer in the practice folder.\n"),
    });
    out.push_str(&format!(
        "- It answered {}, and {} of its commands ran ({} failed).\n",
        times(replies.len()),
        runs.len(),
        failed_runs
    ));
    out.push_str(&match (check_failed, check_passed) {
        (0, true) => "- Consilium's check passed the first time it ran.\n".to_string(),
        (failed, true) => format!("- Consilium's check failed {} and then passed.\n", times(failed)),
        (0, false) => "- Consilium's check has not run: the model has not said the work is done.\n".to_string(),
        (failed, false) => format!("- Consilium's check failed {} and has not passed.\n", times(failed)),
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
        _ if runs.is_empty() => {
            "It answered without a command box, so nothing could run. Small models often do this. Try a larger or a coder model: Local AIs, Scan installed models."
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
        let run = || crate::work_check::run(&checks, &folder, &scratch, os, &stop, false, |_| {});
        match run().await.unwrap() {
            crate::work_check::Verdict::Failed { evidence, .. } => assert_eq!(evidence, "inventory.txt: total says 11 but the items add up to 12"),
            other => panic!("{other:?}"),
        }
        // Windows line ends, as a model on Windows may write them, are read the same.
        std::fs::write(folder.join(FILE), "apples 4\r\npears 3\r\nplums 5\r\ntotal 12\r\n").unwrap();
        assert!(matches!(run().await.unwrap(), crate::work_check::Verdict::Passed { .. }));
        assert_eq!(inventory(&folder), Inventory::Fixed);
        // Making the sum fit the wrong total passes the check but is not what was asked.
        std::fs::write(folder.join(FILE), "apples 4\npears 3\nplums 4\ntotal 11").unwrap();
        assert!(matches!(run().await.unwrap(), crate::work_check::Verdict::Passed { .. }));
        assert_eq!(inventory(&folder), Inventory::ItemsChanged);
        std::fs::write(folder.join(FILE), "apples four\ntotal 12\n").unwrap();
        assert!(matches!(run().await.unwrap(), crate::work_check::Verdict::Failed { .. }));

        // A second run gets its own folder and becomes the latest.
        let again = begin(&data, os, "conv-2", "qwen", "Qwen").unwrap();
        assert_ne!(again.folder, begun.folder);
        assert_eq!(latest(&data).unwrap().conversation, "conv-2");
        assert!(begin(&data, os, "../..", "qwen", "Qwen").is_err());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_result_says_what_happened_and_what_to_try() {
        let data = data();
        let begun = begin(&data, "linux", "conv-1", "qwen", "Qwen").unwrap();
        let latest = latest(&data).unwrap();
        let folder = PathBuf::from(&begun.folder);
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
            ran("exit 1, failed"),
            event("qwen", "message", "[Consilium focus] The check `bash check.sh` has failed 3 times.\nBEYOND: `bash check.sh` fails 3 times"),
        ]);
        assert!(gave_up.starts_with("Practice run with Qwen: GAVE UP\n"), "{gave_up}");
        for expected in ["answered 2 times, and 1 of its commands ran (1 failed)", "check failed once and has not passed", "held its commands back once", "was handed over", "larger or a coder model"] {
            assert!(gave_up.contains(expected), "{expected:?} in:\n{gave_up}");
        }

        // It gets there after one correction, and then cleanly.
        std::fs::write(folder.join(FILE), "apples 4\npears 3\nplums 5\ntotal 12\n").unwrap();
        let corrected = report(&latest, &[
            event("qwen", "message", &format!("Done.\n\n{failed}")),
            ran("exit 0, succeeded"),
            event("qwen", "message", "Fixed.\n\n[Consilium check] passed: `bash check.sh` (1 s)."),
        ]);
        assert!(corrected.starts_with("Practice run with Qwen: PASSED\n- The total in inventory.txt is now right (12).\n"), "{corrected}");
        assert!(corrected.contains("failed once and then passed") && corrected.contains("with Consilium's corrections"), "{corrected}");
        let clean = report(&latest, &[ran("exit 0, succeeded"), event("qwen", "message", "Fixed.\n\n[Consilium check] passed: `bash check.sh` (1 s).")]);
        assert!(clean.contains("passed the first time") && clean.ends_with("fit for small, well-described tasks."), "{clean}");
        // Another AI's messages are not this model's.
        assert!(report(&latest, &[event("claude", "message", "BEYOND: not mine")]).starts_with("Practice run with Qwen: PASSED"));

        std::fs::write(folder.join(FILE), "apples 4\npears 3\nplums 4\ntotal 11\n").unwrap();
        assert_eq!(window_line(None), None);
        assert_eq!(window_line(Some(32768)).unwrap(), "- It is loaded with a 32,768-token window.");
        let small = window_line(Some(4096)).unwrap();
        assert!(small.starts_with("- It is loaded with a 4,096-token window, which is small") && small.contains("OLLAMA_CONTEXT_LENGTH=8192"), "{small}");
        let bent = report(&latest, &[event("qwen", "message", "Done.")]);
        assert!(bent.starts_with("Practice run with Qwen: NOT DONE\n") && bent.contains("changed the items"), "{bent}");
        let _ = std::fs::remove_dir_all(data);
    }
}
