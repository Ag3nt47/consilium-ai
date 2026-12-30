//! Reads a conversation from its end, a part at a time, so that a long one opens at once. The log
//! only grows at its end, so the place where a part begins stays the end of the part before it.
//! Joined, the parts are exactly what `Store::load` gives; the test holds them to that.

use super::{complete_len, events_in, Event, Store};
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Bytes read first for a page. Entries are a few kilobytes at most in practice.
const FIRST: u64 = 256 * 1024;
/// A page past this size ends, however few messages it has: it has to cross into the window.
const MOST: u64 = 4 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct Page {
    /// Oldest first.
    pub events: Vec<Event>,
    /// Where the part before this one ends. None: this part starts the conversation.
    pub earlier: Option<u64>,
}

impl Store {
    /// At least `least` entries that end at `before`, or at the end of the log, unless they are
    /// very large. An error means that the whole conversation has to be loaded instead.
    pub fn load_page(&self, id: &str, before: Option<u64>, least: usize) -> Result<Page, String> {
        self.page_within(id, before, least, FIRST, MOST)
    }

    fn page_within(&self, id: &str, before: Option<u64>, least: usize, first: u64, most: u64) -> Result<Page, String> {
        Self::check(id)?;
        let (events, earlier) = read_page(&self.log_path(id), before, least, first, most)
            .map_err(|error| format!("Could not read this part of the conversation: {error}"))?;
        let mut events = self.with_attachment_repairs(id, events)?;
        let retracted = self.retracted(id);
        events.retain(|event| !retracted.contains(&event.id));
        Ok(Page { events, earlier })
    }
}

fn read_page(path: &Path, before: Option<u64>, least: usize, first: u64, most: u64) -> std::io::Result<(Vec<Event>, Option<u64>)> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let end = before.unwrap_or(len);
    if before.is_some() {
        // A cursor always stands behind a line end. Anything else is another log.
        let mut last = [0u8];
        if end == 0 || end > len { return Err(std::io::ErrorKind::InvalidInput.into()); }
        file.seek(SeekFrom::Start(end - 1))?;
        file.read_exact(&mut last)?;
        if last != [b'\n'] { return Err(std::io::ErrorKind::InvalidInput.into()); }
    }
    let mut window = first.max(1);
    loop {
        let start = end.saturating_sub(window);
        let mut data = Vec::new();
        file.seek(SeekFrom::Start(start))?;
        Read::by_ref(&mut file).take(end - start).read_to_end(&mut data)?;
        // Unless the window reaches the start of the log, its first line may be cut off.
        let skipped = if start == 0 { 0 } else { data.iter().position(|&byte| byte == b'\n').map_or(data.len(), |at| at + 1) };
        let whole = &data[skipped..];
        let events = events_in(whole);
        let from = start + skipped as u64;
        if from == 0 { return Ok((events, None)); }
        if complete_len(whole) > 0 && (events.len() >= least || window >= most) { return Ok((events, Some(from))); }
        window = window.saturating_mul(4);
    }
}

/// The newest part of a conversation, or the part before one that was read. The window opens a
/// conversation with the first and then asks for the others.
#[tauri::command]
pub async fn chat_pages_read(state: tauri::State<'_, crate::AppState>, id: String, before: Option<u64>) -> Result<Page, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let page = engine.store.load_page(&id, before, if before.is_none() { 240 } else { 2_000 })?;
        if before.is_none() {
            // This looks through the whole log for commands whose outcome nobody knows. What it
            // finds reaches the window as notes.
            let host = engine.clone();
            engine.background(async move {
                let _ = tokio::task::spawn_blocking(move || crate::reconcile_unknown_outcomes(&host, &id)).await;
            });
        }
        Ok(page)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn add(path: &Path, bytes: &[u8]) {
        std::fs::OpenOptions::new().append(true).open(path).unwrap().write_all(bytes).unwrap();
    }

    fn joined(store: &Store, id: &str, least: usize, first: u64, most: u64) -> (Vec<Event>, usize) {
        let (mut all, mut before, mut pages) = (Vec::new(), None, 0);
        loop {
            let page = store.page_within(id, before, least, first, most).unwrap();
            pages += 1;
            assert!(page.earlier.is_none() || page.earlier < before.or(Some(u64::MAX)), "every page goes further back");
            all.splice(0..0, page.events);
            before = page.earlier;
            if before.is_none() { return (all, pages); }
        }
    }

    #[test]
    fn the_pages_joined_are_the_conversation() {
        let folder = crate::test_support::temp("log-pages");
        let store = Store::new(folder.0.clone()).unwrap();
        for round in 0..40u64 {
            let id = store.create("Long").unwrap().id;
            let path = store.log_path(&id);
            let mut chance = round.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut next = |below: u64| { chance ^= chance << 13; chance ^= chance >> 7; chance ^= chance << 17; chance % below };
            let mut mine = Vec::new();
            for number in 0..next(60) {
                let text = "žluť 🙂 \"line\"\nsecond ".repeat(1 + next(if number % 9 == 0 { 90 } else { 4 }) as usize);
                let event = store.append(&id, if next(3) == 0 { "human" } else { "claude" }, "message", vec![], &text).unwrap();
                if event.sender == "human" { mine.push(event.id); }
                match next(12) {
                    0 => add(&path, b"{\"id\":\"damaged\n"),
                    1 => add(&path, b"\n"),
                    2 => add(&path, &[0xFF, 0xFE, b'\n']),
                    _ => {}
                }
            }
            for id_of in mine.iter().step_by(4) { store.retract(&id, id_of).unwrap(); }
            if next(2) == 0 { add(&path, b"{\"id\":\"cut off"); }
            let whole = store.load(&id).unwrap();
            for (least, first, most) in [(1, 1, 1), (3, 40, 100_000), (10, 700, 2_000), (1_000, 64, 1 << 20), (240, FIRST, MOST)] {
                assert_eq!(joined(&store, &id, least, first, most).0, whole, "round {round}, pages of {least}");
            }
        }
    }

    #[test]
    fn what_is_added_meanwhile_changes_no_earlier_page() {
        let folder = crate::test_support::temp("log-pages-growing");
        let store = Store::new(folder.0.clone()).unwrap();
        let id = store.create("Long").unwrap().id;
        for number in 0..100 { store.append(&id, "human", "message", vec![], &format!("message {number}")).unwrap(); }
        let newest = store.page_within(&id, None, 10, 200, 1 << 20).unwrap();
        assert!(newest.events.len() < 100 && newest.events.last().unwrap().text == "message 99");
        store.append(&id, "human", "message", vec![], "one more").unwrap();
        let mut before = newest.earlier;
        let mut all = newest.events;
        while let Some(at) = before {
            let page = store.page_within(&id, Some(at), 10, 200, 1 << 20).unwrap();
            all.splice(0..0, page.events);
            before = page.earlier;
        }
        assert_eq!(all, store.load(&id).unwrap()[..100]);
    }

    #[test]
    fn a_place_that_is_not_one_is_refused() {
        let folder = crate::test_support::temp("log-pages-cursor");
        let store = Store::new(folder.0.clone()).unwrap();
        let id = store.create("Short").unwrap().id;
        store.append(&id, "human", "message", vec![], "hello").unwrap();
        let len = std::fs::metadata(store.log_path(&id)).unwrap().len();
        assert_eq!(store.load_page(&id, Some(len), 1).unwrap().events.len(), 1);
        for wrong in [0, 5, len + 1, u64::MAX] { assert!(store.load_page(&id, Some(wrong), 1).is_err(), "{wrong}"); }
        assert!(store.load_page("../elsewhere", None, 1).is_err());
        std::fs::write(store.log_path(&id), b"").unwrap();
        let empty = store.load_page(&id, None, 1).unwrap();
        assert!(empty.events.is_empty() && empty.earlier.is_none());
    }

    /// cargo test --release --lib store::log_pages -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement"]
    fn what_opening_a_long_conversation_costs() {
        let folder = crate::test_support::temp("log-pages-cost");
        let store = Store::new(folder.0.clone()).unwrap();
        let id = store.create("Long").unwrap().id;
        let one = store.append(&id, "claude", "message", vec![], &"A sentence of an answer. ".repeat(100)).unwrap();
        for count in [5_000u64, 20_000] {
            let mut lines = Vec::new();
            for seq in 1..=count {
                let event = Event { id: format!("event-{seq}"), seq, ..one.clone() };
                lines.extend(serde_json::to_vec(&event).unwrap());
                lines.push(b'\n');
            }
            std::fs::write(store.log_path(&id), &lines).unwrap();
            let start = std::time::Instant::now();
            let whole = serde_json::to_vec(&store.load(&id).unwrap()).unwrap().len();
            let all = start.elapsed();
            let start = std::time::Instant::now();
            let page = serde_json::to_vec(&store.load_page(&id, None, 240).unwrap()).unwrap().len();
            println!("{count} messages: whole {all:.1?} ({} KB), newest page {:.1?} ({} KB)", whole / 1024, start.elapsed(), page / 1024);
        }
    }
}
