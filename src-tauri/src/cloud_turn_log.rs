//! How long each cloud AI took to answer, for the scorecard.
//!
//! A conversation already keeps what a cloud AI said, the tokens its provider counted and the
//! error when it could not answer. It does not keep how long the AI took: the time between two
//! messages also holds the wait for a free slot and for other AIs. So each time a cloud AI is
//! asked, one line is appended to `logs/cloud-turns.jsonl` in Consilium's data folder with that
//! time and how the turn ended. A local AI's turn is not written here: the local work log
//! (`local_work_log`) already times it.
//!
//! A line holds an id, when the AI was asked, the conversation's id, the AI's id, the model that
//! answered when its tool names one, whether it was a review of a local AI's proposal, the
//! milliseconds waited and one word for the ending. No prompt, no reply and no error text is
//! written.
//!
//! The log is on unless the person turns it off (`cloud_turn_log` in Settings). It stays on this
//! computer: nothing here is put into a prompt, sent to a linked computer or added to an export.

use crate::agents::AgentReply;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const FILE: &str = "cloud-turns.jsonl";
/// Past `MAX_BYTES` the log is set aside under this name and a new one is started.
const SET_ASIDE: &str = "cloud-turns.1.jsonl";
/// A line is about 200 bytes, so each of the two files holds some twenty thousand turns.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// A model's name is short; anything longer is not a name.
const MODEL_CHARS: usize = 80;

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Answered,
    /// The person stopped it.
    Stopped,
    /// Its plan's allowance or a rate limit ran out, which says nothing about the work.
    OutOfUsage,
    Error,
}

/// One turn of a cloud AI, as one line of the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    /// When the AI was asked, in milliseconds since 1970.
    pub ts: u64,
    pub conversation: String,
    /// The AI's id in the council.
    pub agent: String,
    /// The model that answered when its tool says, else the one chosen in its council box.
    #[serde(default)]
    pub model: Option<String>,
    /// A read-only review of a local AI's proposal: short by design, so not a time to answer.
    #[serde(default)]
    pub review: bool,
    /// Time spent waiting for the AI, from the request going out to its reply or failure. For an
    /// AI that works with its own tools this includes that work.
    pub duration_ms: u64,
    pub ended: Ended,
}

pub fn path(data: &Path) -> PathBuf {
    crate::local_work_log::folder(data).join(FILE)
}

/// A stopwatch around one request to a cloud AI.
pub struct Clock {
    ts: u64,
    started: Instant,
}

/// How long a request took, and when it went out.
pub struct Waited {
    ts: u64,
    took: Duration,
}

impl Clock {
    pub fn start() -> Self {
        Clock { ts: crate::store::now_ms(), started: Instant::now() }
    }

    pub fn stop(self) -> Waited {
        Waited { ts: self.ts, took: self.started.elapsed() }
    }
}

/// What is known about a turn once the AI has answered or failed.
pub struct Turn<'a> {
    pub conversation: &'a str,
    pub agent: &'a str,
    /// The model chosen in its council box, used when the reply names none.
    pub chosen_model: Option<&'a str>,
    pub review: bool,
    pub waited: Waited,
}

fn ended(reply: &Result<AgentReply, String>, now: u64) -> Ended {
    match reply {
        Ok(_) => Ended::Answered,
        Err(error) if error == "stopped" => Ended::Stopped,
        Err(error) if crate::bench::usage_limit(error, now).is_some() => Ended::OutOfUsage,
        Err(_) => Ended::Error,
    }
}

/// One writer at a time in this process, so setting a full log aside and starting the next
/// never happens between another turn's check and its write.
static WRITING: Mutex<()> = Mutex::new(());

fn append(data: &Path, entry: &Entry) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let path = path(data);
    std::fs::create_dir_all(path.parent().unwrap_or(data)).map_err(|e| e.to_string())?;
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_file_name(SET_ASIDE));
    }
    // The line and its end go out in one write: the terminal and the app can both be appending.
    let line = serde_json::to_string(entry).map_err(|e| e.to_string())? + "\n";
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
    file.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Writes the turn's line. A line that cannot be written is dropped: the log is a convenience,
/// and the turn's answer matters more than a record of it.
pub fn record(data: &Path, turn: Turn, reply: &Result<AgentReply, String>) {
    let model = reply.as_ref().ok().and_then(|reply| reply.model.as_deref()).or(turn.chosen_model);
    let entry = Entry {
        id: uuid::Uuid::new_v4().to_string(),
        ts: turn.waited.ts,
        conversation: turn.conversation.to_string(),
        agent: turn.agent.to_string(),
        // Masked and cut like everything else the logs keep, though a model's name holds no secret.
        model: model.map(|model| crate::handover_log::clean(model, MODEL_CHARS)).filter(|model| !model.is_empty()),
        review: turn.review,
        duration_ms: turn.waited.took.as_millis() as u64,
        ended: ended(reply, crate::store::now_ms()),
    };
    let _ = append(data, &entry);
}

/// The turns asked at or after `from`, oldest first, from the log and the part set aside. A line
/// that cannot be read (cut off by a crash, or written by a newer build) is skipped.
pub fn since(data: &Path, from: u64) -> Vec<Entry> {
    [path(data).with_file_name(SET_ASIDE), path(data)]
        .iter()
        .flat_map(|file| {
            std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str::<Entry>(line).ok())
                .filter(|entry| entry.ts >= from)
                .collect::<Vec<Entry>>()
        })
        .collect()
}

/// Deletes the log and the part set aside. A log that is not there is already clear.
pub fn clear(data: &Path) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for file in [path(data), path(data).with_file_name(SET_ASIDE)] {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("couldn't delete the log: {error}")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("consilium-cloud-turns-{name}-{}", uuid::Uuid::new_v4()))
    }

    fn turn<'a>(conversation: &'a str, agent: &'a str, chosen_model: Option<&'a str>, review: bool) -> Turn<'a> {
        Turn { conversation, agent, chosen_model, review, waited: Clock::start().stop() }
    }

    fn answer(model: Option<&str>) -> Result<AgentReply, String> {
        Ok(AgentReply { text: "The pager skips its last page because the loop stops one early.".into(), usage: None, model: model.map(str::to_string) })
    }

    fn lines(data: &Path) -> Vec<Entry> {
        std::fs::read_to_string(path(data)).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    #[test]
    fn a_turn_is_one_short_line_with_no_words_from_the_reply_or_the_error() {
        let data = temp("line");
        let clock = Clock::start();
        std::thread::sleep(Duration::from_millis(15));
        record(&data, Turn { conversation: "conv-1", agent: "claude", chosen_model: Some("chosen"), review: false, waited: clock.stop() }, &answer(Some("answered-with")));
        // Put together here, so no file in this repository holds anything shaped like a key.
        let key = format!("ghp_{}", "A1b2".repeat(10));
        record(&data, turn("conv-1", "gpt", Some("chosen"), false), &Err(format!("ChatGPT: the request with {key} failed\nmore detail")));
        record(&data, turn("conv-2", "gemini", None, true), &Err("stopped".into()));
        record(&data, turn("conv-2", "gpt", None, false), &Err("You've hit your usage limit. Try again in 2 hours.".into()));

        let text = std::fs::read_to_string(path(&data)).unwrap();
        assert_eq!(text.lines().count(), 4, "{text}");
        assert!(text.ends_with('\n'));
        assert!(!text.contains("pager") && !text.contains("ghp_") && !text.contains("failed") && !text.contains("usage limit"), "{text}");
        assert!(text.lines().all(|line| line.len() < 300), "{text}");
        let logged = lines(&data);
        assert_eq!((logged[0].conversation.as_str(), logged[0].agent.as_str(), logged[0].review, logged[0].ended), ("conv-1", "claude", false, Ended::Answered));
        // The model that answered is kept before the one chosen in the council box.
        assert_eq!(logged[0].model.as_deref(), Some("answered-with"));
        assert!(logged[0].duration_ms >= 15 && logged[0].ts > 0, "{:?}", logged[0]);
        assert_eq!((logged[1].model.as_deref(), logged[1].ended), (Some("chosen"), Ended::Error));
        assert_eq!((logged[2].model.clone(), logged[2].review, logged[2].ended), (None, true, Ended::Stopped));
        assert_eq!(logged[3].ended, Ended::OutOfUsage);
        // With `--nocapture`, what one line of the log looks like.
        println!("EXAMPLE LINE: {}", text.lines().next().unwrap());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_full_log_is_set_aside_and_both_parts_are_read_from_a_time_on() {
        let data = temp("cap");
        let entry = |ts: u64| Entry {
            id: "id".into(), ts, conversation: "conv".into(), agent: "claude".into(), model: None, review: false, duration_ms: 1_000, ended: Ended::Answered,
        };
        append(&data, &entry(10)).unwrap();
        // Stands in for a log that has grown past the cap.
        let mut big = std::fs::OpenOptions::new().append(true).open(path(&data)).unwrap();
        big.write_all(&vec![b' '; MAX_BYTES as usize]).unwrap();
        big.write_all(b"\n{\"cut off by a crash\n").unwrap();
        drop(big);
        append(&data, &entry(20)).unwrap();
        append(&data, &entry(30)).unwrap();
        let aside = path(&data).with_file_name(SET_ASIDE);
        assert!(std::fs::metadata(&aside).unwrap().len() > MAX_BYTES);
        assert_eq!(lines(&data).iter().map(|entry| entry.ts).collect::<Vec<_>>(), [20, 30]);
        // The unreadable lines are skipped, not an error; older turns are left out by time.
        assert_eq!(since(&data, 0).iter().map(|entry| entry.ts).collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(since(&data, 20).iter().map(|entry| entry.ts).collect::<Vec<_>>(), [20, 30]);
        // A second full log replaces the one set aside: two files at most.
        let mut big = std::fs::OpenOptions::new().append(true).open(path(&data)).unwrap();
        big.write_all(&vec![b' '; MAX_BYTES as usize]).unwrap();
        drop(big);
        append(&data, &entry(40)).unwrap();
        assert_eq!(since(&data, 0).iter().map(|entry| entry.ts).collect::<Vec<_>>(), [20, 30, 40]);
        assert_eq!(std::fs::read_dir(crate::local_work_log::folder(&data)).unwrap().count(), 2);

        clear(&data).unwrap();
        assert!(!path(&data).exists() && !aside.exists());
        assert!(since(&data, 0).is_empty());
        clear(&data).unwrap();
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_log_that_cannot_be_written_is_dropped_without_a_panic() {
        // A file where the data folder should be: the log's folder cannot be made.
        let data = temp("blocked");
        std::fs::write(&data, "not a folder").unwrap();
        record(&data, turn("conv", "claude", None, false), &answer(None));
        assert!(data.is_file());
        assert!(since(&data, 0).is_empty());
        let _ = std::fs::remove_file(data);
    }
}
