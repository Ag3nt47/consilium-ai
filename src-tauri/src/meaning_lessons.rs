//! Find a reviewed lesson by the situation that led to it. Only already indexed messages
//! participate. No request, disk read or wait for indexing is allowed during a turn.

use super::{hash, message_key, Event, Fingerprint, Index, Key, Meaning};
use crate::config::Council;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// A prompt has the data folder but no window or app handle. Never keep a profile alive.
static SERVICES: Mutex<Vec<Weak<Meaning>>> = Mutex::new(Vec::new());
static REVISION: AtomicUsize = AtomicUsize::new(0);

pub(super) fn register(service: &Arc<Meaning>) {
    let mut services = super::lock(&SERVICES);
    services.retain(|weak| weak.strong_count() > 0);
    services.push(Arc::downgrade(service));
}

/// A deletion disables matching immediately, even before the worker has pruned its index.
pub(super) fn invalidate() {
    REVISION.fetch_add(1, Ordering::Release);
}

pub(super) fn revision() -> usize {
    REVISION.load(Ordering::Acquire)
}

/// Opaque references only. The words, vectors and message ids stay in their own stores.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Anchor {
    conversation: Key,
    message: Key,
    text: Fingerprint,
}

impl Anchor {
    pub(crate) fn of(event: &Event) -> Option<Self> {
        if event.kind != "message" || event.id.is_empty() || event.conversation.is_empty()
            || event.via.is_some() || event.source_event.is_some() || (event.sender == "human" && event.trigger.is_some())
            || event.text.len() > 64 * 1024 || event.text.trim().is_empty()
        {
            return None;
        }
        Some(Self {
            conversation: hash(&[&event.conversation]),
            message: message_key(&event.conversation, &event.id),
            text: hash(&[&event.text]),
        })
    }

    pub(crate) fn belongs_to(&self, conversation: &str) -> bool {
        self.conversation == hash(&[conversation])
    }

    fn vector(&self, index: &Index) -> Option<Vec<f32>> {
        if !index.has(&self.message, &self.text) {
            return None;
        }
        index.vector_of(&self.message)
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.iter().zip(b) {
        dot += x * y;
        aa += x * x;
        bb += y * y;
    }
    // Index::vector_of only supplies non-zero vectors of the same size.
    dot / (aa * bb).sqrt()
}

/// Compare like with like (requests to requests, failed replies to failed replies).
/// A generic reply or a tie across several lessons is too little evidence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Context {
    pub(crate) request: Option<Anchor>,
    pub(crate) failure: Option<Anchor>,
}

fn rank(index: &Index, query: Context, sources: &[Context]) -> Option<usize> {
    let request = query.request.and_then(|a| a.vector(index));
    let failure = query.failure.and_then(|a| a.vector(index));
    if request.is_none() && failure.is_none() {
        return None;
    }
    let score = |question: &Option<Vec<f32>>, source: Option<Anchor>| {
        question.as_ref().zip(source).and_then(|(q, a)| a.vector(index).map(|v| cosine(q, &v))).unwrap_or(0.0)
    };
    let (mut best, mut second, mut winner) = (0.0_f32, 0.0_f32, None);
    for (i, source) in sources.iter().take(40).enumerate() {
        // A request must not revive a lesson's link after the failure itself was deleted.
        if !source.failure.is_some_and(|a| index.has(&a.message, &a.text)) {
            continue;
        }
        let value = score(&request, source.request).max(score(&failure, source.failure));
        if value > best {
            second = best;
            best = value;
            winner = Some(i);
        } else {
            second = second.max(value);
        }
    }
    winner.filter(|_| best >= 0.80 && best - second >= 0.04)
}

/// Return only a position in the caller's list. The worker cancels the run on every settings
/// change, pause or index deletion. Recheck after ranking as well as before it.
pub(crate) fn best(data: &Path, settings: &Council, query: Context, sources: &[Context]) -> Option<usize> {
    if !settings.meaning_search || settings.meaning_model.is_empty() || sources.is_empty() {
        return None;
    }
    let service = SERVICES.try_lock().ok()?.iter().rev().filter_map(Weak::upgrade)
        .find(|m| m.folder.parent() == Some(data))?;
    let state = service.state.try_lock().ok()?;
    let (run, seen) = state.lesson_run.as_ref()?;
    let index = state.index.as_ref()?;
    let current = || !service.paused.load(Ordering::Relaxed) && !run.stop.is_cancelled() && *seen == revision();
    if !current() || !run.on || run.model != settings.meaning_model || run.server != settings.meaning_server || run.owner != *index.owner() {
        return None;
    }
    rank(index, query, sources).filter(|_| current())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Message;
    use serde_json::json;

    fn event(id: &str, text: &str) -> Event {
        serde_json::from_value(json!({
            "id": id, "seq": 1, "ts": 1, "conversation": "private-chat",
            "sender": "human", "kind": "message", "text": text,
        })).unwrap()
    }

    fn add(index: &mut Index, id: &str, text: &str, vector: Vec<f32>) -> Anchor {
        let a = Anchor::of(&event(id, text)).unwrap();
        index.add(&[Message { conversation: a.conversation, message: a.message, text: a.text, pieces: vec![vector] }]);
        a
    }

    #[test]
    fn a_distinct_topic_wins_without_shared_words_and_stale_references_fail_closed() {
        let mut index = Index::new([1; 16], &[1., 0., 0.]);
        let ask = add(&mut index, "query", "Plan a hike", vec![1., 0., 0.]);
        let route = add(&mut index, "earlier", "Map the ridge path", vec![1., 0.1, 0.]);
        let cost = add(&mut index, "other", "Invoice", vec![0., 1., 0.]);
        let failure = add(&mut index, "failed", "Wrong trail", vec![0., 0., 1.]);
        let lesson = Context { request: Some(route), failure: Some(failure) };
        let unrelated = Context { request: Some(cost), failure: Some(cost) };
        let query = Context { request: Some(ask), failure: None };
        assert_eq!(rank(&index, query, &[unrelated, lesson]), Some(1));
        assert_eq!(rank(&index, query, &[unrelated]), None);
        assert_eq!(rank(&index, query, &[lesson, lesson]), None, "ambiguous");
        let mut many = vec![unrelated; 40];
        many.push(lesson);
        assert_eq!(rank(&index, query, &many), None, "bounded");
        let changed = Context { request: Anchor::of(&event("query", "A new subject")), failure: None };
        assert_eq!(rank(&index, changed, &[lesson]), None, "changed query");
        let retry = add(&mut index, "retry", "Bad waypoint", vec![0., 0.1, 1.]);
        let retry = Context { request: None, failure: Some(retry) };
        assert_eq!(rank(&index, retry, &[lesson]), Some(0));
        add(&mut index, "earlier", "Edited", vec![1., 0., 0.]);
        assert_eq!(rank(&index, query, &[lesson]), None, "changed source");
        index.retain(|key, _| key != &failure.message);
        assert_eq!(rank(&index, retry, &[lesson]), None, "deleted failure");
    }

    #[test]
    fn only_short_direct_messages_produce_opaque_references() {
        let mut e = event("private-id", "sensitive content");
        let a = Anchor::of(&e).unwrap();
        assert!(a.belongs_to("private-chat"));
        let saved = serde_json::to_string(&a).unwrap();
        for private in [&e.id, &e.conversation, &e.text] {
            assert!(!saved.contains(private));
        }
        e.source_event = Some("other device".into());
        assert!(Anchor::of(&e).is_none());
        e.source_event = None;
        e.via = Some("bridge".into());
        assert!(Anchor::of(&e).is_none());
        e.via = None;
        e.text = "x".repeat(64 * 1024 + 1);
        assert!(Anchor::of(&e).is_none());
    }

    /// The optional CPU fixture is generated from fixed synthetic messages only.
    /// Measure model-dependent decisions. Assert the controls independently of recall.
    #[test]
    #[ignore = "requires a local model fixture from scripts/check-mentor-embeddings.mjs"]
    fn local_embedding_trial() {
        #[derive(Deserialize)]
        struct Fixture {
            name: String,
            texts: std::collections::HashMap<String, String>,
            vectors: std::collections::HashMap<String, Vec<f32>>,
        }
        let path = std::env::var_os("CONSILIUM_MENTOR_TRIAL").expect("set CONSILIUM_MENTOR_TRIAL to the generated file");
        let fixture: Fixture = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let mut index = Index::new([1; 16], &fixture.vectors["password"]);
        let mut anchors = std::collections::HashMap::new();
        for (id, text) in &fixture.texts {
            let v = &fixture.vectors[id];
            assert!(v.len() == 384 && v.iter().all(|x| x.is_finite()));
            anchors.insert(id.as_str(), add(&mut index, id, text, v.clone()));
        }
        let lesson = |request: &str, failure: &str| Context {
            request: Some(anchors[request]), failure: Some(anchors[failure]),
        };
        let query = |id: &str| Context { request: Some(anchors[id]), failure: None };
        let kept = [lesson("password", "passwordFailure"), lesson("route", "routeFailure"), lesson("invoice", "invoiceFailure")];
        let similarity = |left: &str, right: &str| cosine(&anchors[left].vector(&index).unwrap(), &anchors[right].vector(&index).unwrap());
        println!("model {}", fixture.name);
        for (id, original, expected) in [
            ("passwordAgain", "password", 0), ("routeAgain", "route", 1), ("invoiceAgain", "invoice", 2),
        ] {
            let choice = rank(&index, query(id), &kept);
            println!("{id} similarity {:.4}, selected {choice:?}", similarity(id, original));
            assert!(choice.is_none() || choice == Some(expected), "selected a different topic");
        }
        // A negated instruction should not be counted as a successful paraphrase.
        println!("opposite similarity {:.4}, selected {:?}", similarity("opposite", "password"), rank(&index, query("opposite"), &kept));
        let retry = Context { request: None, failure: Some(anchors["failureAgain"]) };
        let chosen = rank(&index, retry, &kept);
        println!("retry similarity {:.4}, selected {chosen:?}", similarity("failureAgain", "passwordFailure"));
        assert!(chosen.is_none() || chosen == Some(0));
        let near = lesson("passwordNear", "passwordFailure");
        let ambiguous = rank(&index, query("passwordAgain"), &[kept[0], near]);
        println!("near alternatives {:.4} and {:.4}, selected {ambiguous:?}", similarity("passwordAgain", "password"),
            similarity("passwordAgain", "passwordNear"));
        assert_eq!(ambiguous, None, "nearly tied lessons");
        assert_eq!(rank(&index, query("password"), &kept), Some(0));
        assert_eq!(rank(&index, query("unrelated"), &kept), None);
        assert_eq!(rank(&index, query("password"), &[kept[0], kept[0]]), None, "tie");
        assert_eq!(rank(&index, query("password"), &kept[1..]), None, "lesson removed");
        index.retain(|key, _| key != &anchors["passwordFailure"].message);
        assert_eq!(rank(&index, query("password"), &kept), None, "source failure deleted");
        assert_eq!(rank(&index, retry, &kept), None, "deleted failure cannot win via a retry");
    }
}
