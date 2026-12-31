//! What an AI proposes in a reply, on its way to the person.
//!
//! A hook reads the reply (`turn_hooks`), but it has no engine to ask with. So it leaves the
//! proposal here, and a watcher puts it before the person as a request card (`feature_approval`).
//! Nothing is done with a proposal but asking. One that cannot be asked about is dropped with a
//! note that says why.

use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const FOLDER: &str = "proposals";
/// More than this at once is an AI that does not stop.
const MOST: usize = 12;
pub const EVERY: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize)]
struct Proposal {
    feature: String,
    conversation: String,
    action: Value,
}

/// Leaves a proposal for the watcher.
pub fn leave(data: &Path, feature: &str, conversation: &str, action: Value) -> Result<(), String> {
    let dir = data.join(FOLDER);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if std::fs::read_dir(&dir).map_err(|e| e.to_string())?.count() >= MOST {
        return Err("too many proposals are waiting already.".into());
    }
    let bytes = serde_json::to_vec(&Proposal { feature: feature.into(), conversation: conversation.into(), action }).map_err(|e| e.to_string())?;
    let name = format!("{:013}-{}.json", crate::store::now_ms(), uuid::Uuid::new_v4().simple());
    crate::store::write_atomic(&dir.join(name), &bytes).map_err(|e| e.to_string())
}

/// Asks about everything that waits, the oldest first. Each is taken away before it is asked
/// about, so a crash can lose a proposal and never ask twice.
pub fn step(engine: &Arc<Engine>, _first: bool) {
    let mut waiting: Vec<_> = std::fs::read_dir(engine.data.join(FOLDER)).into_iter().flatten().flatten().map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    waiting.sort();
    for path in waiting {
        let read = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Proposal>(&bytes).ok());
        if std::fs::remove_file(&path).is_err() {
            continue;
        }
        let Some(proposal) = read else { continue };
        // What the person asks for themselves never comes this way, so a file that says so is none of ours.
        if proposal.action["by"].as_str().is_none_or(|by| by == "you" || crate::agents::by_id(by).is_none()) { continue }
        if let Err(why) = crate::feature_approval::ask(engine, &proposal.conversation, &proposal.feature, proposal.action) {
            let _ = engine.note(&proposal.conversation, &format!("A proposal in the reply above was dropped: {why}"));
        }
    }
}
