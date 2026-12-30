//! What goes to the phone: the answers to what came from it, and as much more as the person chose.

use super::{http::{Failure, Service}, key, live, send, shown_request, waiting, Follow, Kind, Link};
use crate::engine::Engine;
use crate::store::Event;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 2_000 });
/// An answer older than this is not sent any more, such as after a week without the app.
const MAX_AGE_MS: u64 = 6 * 60 * 60 * 1000;
const MAX_PIECES: usize = 3;

/// The last message of each conversation that was looked at, on disk so that an answer that comes
/// while the app is closed or the service is away is still sent, and sent once.
type Places = BTreeMap<String, u64>;

fn places_path(data: &Path, kind: Kind) -> PathBuf {
    super::folder(data).join(format!("{}-sent.json", kind.id()))
}

fn places(data: &Path, kind: Kind) -> Option<Places> {
    crate::saved::read_json(&places_path(data, kind)).ok().flatten()
}

fn save(data: &Path, kind: Kind, places: &Places) -> Result<(), String> {
    std::fs::create_dir_all(super::folder(data)).map_err(|e| e.to_string())?;
    crate::link::write_private_whole(&places_path(data, kind), &serde_json::to_vec(places).map_err(|e| e.to_string())?)
}

/// Two threads change the places: a message that comes in, and the loop that sends.
static PLACES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Marks where a conversation is now, unless it is followed already.
pub(super) fn begin(engine: &Engine, kind: Kind, conversation: &str) {
    let _one = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    let mut places = places(&engine.data, kind).unwrap_or_default();
    if !places.contains_key(conversation) {
        let last = engine.store.load(conversation).ok().and_then(|events| events.last().map(|event| event.seq)).unwrap_or(0);
        places.insert(conversation.to_owned(), last);
        let _ = save(&engine.data, kind, &places);
    }
}

/// A new pairing begins with what is said from then on, and not with what an earlier one missed.
pub(super) fn forget(data: &Path, kind: Kind) {
    let _one = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_file(places_path(data, kind));
}

fn passed(engine: &Engine, kind: Kind, conversation: &str, seq: u64) -> Result<(), Failure> {
    let _one = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    let mut places = places(&engine.data, kind).unwrap_or_default();
    places.insert(conversation.to_owned(), seq);
    save(&engine.data, kind, &places).map_err(|why| Failure::Refused(format!("What was sent cannot be written down, so nothing is sent: {why}")))
}

/// Whether the message answers something that came through this bridge. Follows the recorded
/// dispatch back to the person's own message; a report of a command they ran leads further back.
fn asked_from(events: &[Event], reply: &Event, kind: Kind, key: &str) -> bool {
    let (mut event, mut seen) = (reply, HashSet::new());
    while seen.insert(event.id.as_str()) {
        if let Some(trigger) = event.trigger.as_deref() {
            let Some(next) = events.iter().find(|other| other.id == trigger || other.source_event.as_deref() == Some(trigger)) else { return false };
            event = next;
            continue;
        }
        return event.sender == "human" && event.via.as_deref() == Some(kind.name()) && event.signal_group.as_deref() == Some(key);
    }
    false
}

/// Everything new that belongs on the phone, oldest first, with where each conversation is after it.
fn news(engine: &Engine, kind: Kind, link: &Link, looked: &mut HashMap<String, u64>) -> Vec<(String, u64, Option<String>)> {
    let now = crate::store::now_ms();
    let known = places(&engine.data, kind).unwrap_or_default();
    let key = key(kind, link);
    let mut found = Vec::new();
    for meta in engine.store.list().into_iter().filter(|meta| !crate::peer_sync::is_mirror(&meta.id)) {
        // An unanswered conversation costs one look at its date.
        if looked.get(&meta.id) == Some(&meta.updated) || (link.follow != Follow::All && !known.contains_key(&meta.id)) {
            continue;
        }
        let Ok(events) = engine.store.load(&meta.id) else { continue };
        looked.insert(meta.id.clone(), meta.updated);
        let last = events.last().map_or(0, |event| event.seq);
        let Some(&from) = known.get(&meta.id) else {
            // First seen by this bridge: what was said before it is not sent.
            found.push((meta.id, last, None));
            continue;
        };
        for event in events.iter().filter(|event| event.seq > from) {
            let wanted = event.sender != "human" && event.source_event.is_none() && now.saturating_sub(event.ts) < MAX_AGE_MS
                && (link.follow == Follow::All || asked_from(&events, event, kind, &key));
            if let Some(text) = wanted.then(|| crate::signal_chat::outbound_text(event)).flatten() {
                found.push((meta.id.clone(), event.seq, Some(text)));
            }
        }
        if last > from {
            found.push((meta.id, last, None));
        }
    }
    found
}

/// The requests this phone was not shown yet, if the person wants to be told of them.
fn new_requests(engine: &Engine, kind: Kind, link: &Link) -> Vec<String> {
    if link.follow == Follow::Asked {
        return vec![];
    }
    let shown = live(&engine.data, kind, |live| live.shown.clone());
    waiting(engine).0.iter().filter(|request| !shown.contains(&request.tag)).take(5).map(|request| shown_request(engine, kind, request)).collect()
}

/// Runs beside the reading of the phone's messages, until the service fails.
pub(super) async fn forward(engine: &Arc<Engine>, kind: Kind, service: &Service, link: &Link) -> Failure {
    let mut looked = HashMap::new();
    let mut turn = 0u32;
    loop {
        let (engine_, link_, mut looked_) = (engine.clone(), link.clone(), std::mem::take(&mut looked));
        // Requests are gathered from every chat, so they are looked for less often.
        let ask = turn.is_multiple_of(5);
        turn = turn.wrapping_add(1);
        let Ok((news, requests, looked_)) = tokio::task::spawn_blocking(move || {
            let news = news(&engine_, kind, &link_, &mut looked_);
            (news, if ask { new_requests(&engine_, kind, &link_) } else { vec![] }, looked_)
        }).await else { return Failure::Other("The conversations could not be read.".into()) };
        looked = looked_;
        let mut said = false;
        for (conversation, seq, text) in news {
            if let Some(text) = text {
                if let Err(failure) = send(kind, service, link, &text).await {
                    return failure;
                }
                said = true;
            }
            // Only now, so that an answer the service did not take is sent again later.
            if let Err(failure) = passed(engine, kind, &conversation, seq) {
                return failure;
            }
        }
        for request in requests {
            if let Err(failure) = send(kind, service, link, &request).await {
                return failure;
            }
            said = true;
        }
        if said {
            live(&engine.data, kind, |live| live.sent = Some(crate::store::now_ms()));
            super::changed(engine);
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// `text` in pieces no longer than the service takes, counted as Telegram and Discord count at
/// most. Broken at a line where there is one.
pub(super) fn pieces(text: &str, limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        if out.len() == MAX_PIECES {
            if let Some(last) = out.last_mut() {
                last.push_str("\n[The rest is in Consilium.]");
            }
            break;
        }
        let (mut size, mut end) = (0, rest.len());
        for (at, character) in rest.char_indices() {
            size += character.len_utf16();
            if size > limit {
                end = at;
                break;
            }
        }
        if end < rest.len() {
            end = rest[..end].rfind('\n').filter(|at| *at > end / 2).unwrap_or(end);
        }
        out.push(rest[..end].trim_end().to_owned());
        rest = rest[end..].trim_start();
    }
    out
}

pub(super) fn status(engine: &Arc<Engine>) -> String {
    let receipt = crate::signal_chat::status_receipt(engine);
    format!("Consilium:\n{}", receipt.split_once('\n').map_or("", |(_, rest)| rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_is_cut_between_lines_and_never_inside_a_character() {
        assert_eq!(pieces("short", 10), ["short"]);
        assert_eq!(pieces("one two\nthree", 9), ["one two", "three"]);
        let smiles = "\u{1F600}".repeat(9);
        let cut = pieces(&smiles, 8);
        assert!(cut.iter().take(2).all(|piece| piece.encode_utf16().count() == 8), "{cut:?}");
        let long = pieces(&"x".repeat(100), 10);
        assert_eq!(long.len(), 3);
        assert!(long[2].ends_with("in Consilium.]") && pieces("  ", 10).is_empty());
    }
}
