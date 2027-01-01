//! Proof for an edit is local to the computer that ran it. A command in a reply, a run-started
//! marker, a pasted success message or a filename in a diff cannot establish who wrote a file.
//! Keep only hashes, with the conversation's other files, while repair feedback is enabled.

use crate::{engine::Engine, local_edit, runcmd, skill_vault::sha256, store::Event};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Receipt {
    path: String,
    before: String,
    after: String,
}

pub(crate) struct Pending {
    file: PathBuf,
    edit: local_edit::Expected,
}

fn local(event: &Event) -> bool {
    event.kind == "message" && event.sender != "human" && event.sender != crate::council::CONSILIUM
        && event.via.is_none() && event.source_event.is_none()
}

fn file(engine: &Engine, project: &Path, event: &Event, index: usize) -> Option<PathBuf> {
    let root = project.canonicalize().ok()?;
    let key = serde_json::to_string(&(root.to_str()?, &event.conversation, &event.id, &event.sender, sha256(&event.text), index)).ok()?;
    Some(engine.store.files_dir(&event.conversation).join("repair-receipts").join(sha256(&key)))
}

pub(crate) fn prepare(engine: &Engine, project: &Path, event: &Event, index: usize, block: &runcmd::Block, edited: bool) -> Option<Pending> {
    if edited || !local(event) || !block.code.contains("edit-file.") || !crate::features::is_on(&engine.data, super::SWITCH) { return None; }
    if runcmd::fenced_blocks(&event.text).get(index)? != block { return None; }
    let edit = local_edit::expected(block, project, &engine.skill_library, std::env::consts::OS)?;
    Some(Pending { file: file(engine, project, event, index)?, edit })
}

impl Pending {
    /// Anything extra in the output, including an isolation copy report, is left unassigned.
    /// Losing a receipt may leave a fault for the person but must never rerun a command.
    pub(crate) fn finish(self, project: &Path, outcome: &runcmd::Outcome) {
        let edit = self.edit;
        if outcome.timed_out || outcome.code != Some(0) || outcome.output.trim_end() != edit.output
            || !local_edit::current(project, &edit.path, &edit.after) { return; }
        let receipt = Receipt { path: sha256(&edit.path), before: edit.before, after: edit.after };
        if let (Some(dir), Ok(bytes)) = (self.file.parent(), serde_json::to_vec(&receipt)) {
            let _ = std::fs::create_dir_all(dir).and_then(|_| crate::store::write_atomic(&self.file, &bytes));
        }
    }
}

#[derive(Default)]
pub(super) struct Writes(Vec<(String, Receipt)>);

fn content(text: &str) -> String {
    sha256(&text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n"))
}

impl Writes {
    pub(super) fn load(engine: &Engine, project: &Path, answers: &[Event]) -> Self {
        let mut writes = Self::default();
        let mut checked = 0;
        for event in answers.iter().filter(|e| local(e) && e.text.contains("edit-file.")) {
            for (index, block) in runcmd::fenced_blocks(&event.text).iter().enumerate() {
                if !block.closed || !block.code.contains("edit-file.") { continue; }
                checked += 1;
                // Never infer a sole author from a truncated history.
                if checked > 64 { return Self::default(); }
                let Some(file) = file(engine, project, event, index) else { return Self::default() };
                if !file.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= 512) { continue; }
                let Some(receipt) = std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) else { return Self::default() };
                writes.0.push((event.sender.clone(), receipt));
            }
        }
        writes
    }

    /// Accept one author's uninterrupted chain from the committed version to exactly what was
    /// checked. A dirty starting point, another contributor or a later change breaks the chain.
    pub(super) fn author(&self, path: &str, before: Option<&str>, now: &str) -> Option<(&str, &str)> {
        let name = sha256(path);
        let mut edits = self.0.iter().filter(|(_, receipt)| receipt.path == name);
        let (agent, first) = edits.next()?;
        if first.before != content(before?) { return None; }
        let mut last = first;
        for (next, edit) in edits {
            if next != agent || edit.before != last.after { return None; }
            last = edit;
        }
        (last.after == content(now)).then_some((agent, &last.after))
    }
}
