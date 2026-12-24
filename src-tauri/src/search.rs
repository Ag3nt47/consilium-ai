//! Search across every conversation on this computer.
//!
//! A query is a few words; a message matches when it holds all of them, in any order and any
//! letter case. Only messages are searched (not Consilium's notes or errors), deleted messages
//! are left out because `Store::load` leaves them out, and nothing leaves this computer.
//! `src/conversation-search.mjs` splits and highlights the same way; keep the two in step.

use crate::store::{Event, Store};
use serde::Serialize;
use std::time::{Duration, Instant};

/// Shortest query that is searched. One letter matches nearly every message.
pub const MIN_QUERY: usize = 2;
const MAX_QUERY: usize = 200;
const MAX_TERMS: usize = 8;
/// Messages shown under one conversation; the rest are counted in `total`.
const PER_CONVERSATION: usize = 4;
/// Messages shown in all. A search that finds more says so.
const MAX_SHOWN: usize = 80;
/// Characters of a message shown around the first word found.
const SNIPPET: usize = 180;
const LEAD: usize = 50;
/// Long enough for thousands of conversations on a slow disk; past it the answer is marked partial.
const BUDGET: Duration = Duration::from_millis(2500);

#[derive(Debug, Serialize, PartialEq)]
pub struct SearchHit {
    /// The message's id, so the window can scroll to it.
    pub event: String,
    pub sender: String,
    pub ts: u64,
    pub snippet: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SearchGroup {
    pub conversation: String,
    pub title: String,
    pub updated: u64,
    /// The title itself holds every word.
    pub title_match: bool,
    /// Messages in this conversation that match, shown or not.
    pub total: usize,
    /// The newest matches, newest first.
    pub hits: Vec<SearchHit>,
}

#[derive(Debug, Serialize, PartialEq, Default)]
pub struct SearchOutcome {
    /// Conversations with a match, most recently used first.
    pub groups: Vec<SearchGroup>,
    /// Matching messages across all of them.
    pub messages: usize,
    /// The time limit ran out before every conversation was read.
    pub partial: bool,
}

/// One character, folded for comparison. ASCII folds to ASCII and nothing else does, so a plain
/// ASCII word can be looked for in a log's raw bytes before the log is parsed (see `may_hold`).
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    match c.to_lowercase().next() {
        Some(lower) if !lower.is_ascii() => lower,
        _ => c,
    }
}

fn folded(text: &str) -> String {
    text.chars().map(fold).collect()
}

/// The words of a query, folded, without repeats. Empty when there is too little to search for.
pub fn terms(query: &str) -> Vec<String> {
    let query: String = query.chars().take(MAX_QUERY).collect();
    if query.trim().chars().count() < MIN_QUERY {
        return vec![];
    }
    let mut out: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let word = folded(word);
        if !out.contains(&word) {
            out.push(word);
        }
        if out.len() == MAX_TERMS {
            break;
        }
    }
    out
}

fn holds_all(folded_text: &str, terms: &[String]) -> bool {
    terms.iter().all(|term| folded_text.contains(term.as_str()))
}

/// True when a word can be looked for in a log's raw text: JSON writes these characters as
/// themselves, so a message holding the word has the same bytes in the file.
fn plain(term: &str) -> bool {
    term.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
}

/// False only when no message in this log can match, so the log need not be parsed.
fn may_hold(raw: &str, terms: &[String]) -> bool {
    let plain_terms: Vec<&String> = terms.iter().filter(|term| plain(term)).collect();
    if plain_terms.is_empty() {
        return true;
    }
    let lower = raw.to_ascii_lowercase();
    plain_terms.iter().all(|term| lower.contains(term.as_str()))
}

/// Part of a message around the first of the words found, on one line.
fn snippet(text: &str, terms: &[String]) -> String {
    let lower = folded(text);
    let first = terms.iter().filter_map(|term| lower.find(term.as_str())).min().unwrap_or(0);
    // `fold` maps one character to one character, so a character index in `lower` is the same
    // index in `text` even where the two differ in bytes.
    let at = lower[..first].chars().count();
    let chars: Vec<char> = text.chars().collect();
    let mut start = at.saturating_sub(LEAD);
    // Start on a word when one begins nearby.
    if start > 0 {
        if let Some(space) = chars[start..at].iter().position(|c| c.is_whitespace()) {
            start += space + 1;
        }
    }
    let end = (start + SNIPPET).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let mut gap = false;
    for &c in &chars[start..end] {
        if c.is_whitespace() || c.is_control() {
            gap = !out.is_empty();
        } else {
            if gap {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

fn matches(event: &Event, terms: &[String]) -> bool {
    event.kind == "message" && !event.text.is_empty() && holds_all(&folded(&event.text), terms)
}

pub fn search(store: &Store, query: &str) -> SearchOutcome {
    search_within(store, query, BUDGET)
}

fn search_within(store: &Store, query: &str, budget: Duration) -> SearchOutcome {
    let terms = terms(query);
    let mut outcome = SearchOutcome::default();
    if terms.is_empty() {
        return outcome;
    }
    let started = Instant::now();
    let mut shown = 0usize;
    for meta in store.list() {
        if started.elapsed() > budget {
            outcome.partial = true;
            break;
        }
        let title_match = holds_all(&folded(&meta.title), &terms);
        let mut found: Vec<Event> = match store.raw_log(&meta.id) {
            Some(raw) if may_hold(&raw, &terms) => {
                store.load(&meta.id).unwrap_or_default().into_iter().filter(|event| matches(event, &terms)).collect()
            }
            _ => vec![],
        };
        if found.is_empty() && !title_match {
            continue;
        }
        let total = found.len();
        outcome.messages += total;
        found.reverse();
        let room = MAX_SHOWN.saturating_sub(shown).min(PER_CONVERSATION);
        let hits: Vec<SearchHit> = found
            .into_iter()
            .take(room)
            .map(|event| SearchHit { snippet: snippet(&event.text, &terms), event: event.id, sender: event.sender, ts: event.ts })
            .collect();
        shown += hits.len();
        outcome.groups.push(SearchGroup { conversation: meta.id, title: meta.title, updated: meta.updated, title_match, total, hits });
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn store() -> (Store, Folder) {
        let dir = std::env::temp_dir().join(format!("consilium-search-{}", uuid::Uuid::new_v4()));
        (Store::new(dir.clone()).unwrap(), Folder(dir))
    }

    fn say(store: &Store, conversation: &str, sender: &str, text: &str) -> Event {
        store.append(conversation, sender, "message", vec![], text).unwrap()
    }

    #[test]
    fn a_query_is_split_into_folded_words_without_repeats() {
        assert_eq!(terms("  Trail   MAP trail "), vec!["trail", "map"]);
        assert!(terms("a").is_empty());
        assert!(terms("   ").is_empty());
        assert_eq!(terms("Ünïcode ÉTÉ"), vec!["ünïcode", "été"]);
        assert_eq!(terms(&"w ".repeat(40)).len(), 1);
        assert_eq!(terms("a b c d e f g h i j k").len(), MAX_TERMS);
    }

    #[test]
    fn a_message_must_hold_every_word_in_any_order_and_case() {
        let (store, _folder) = store();
        let one = store.create("Trail guide").unwrap();
        let two = store.create("Budget").unwrap();
        say(&store, &one.id, "human", "Please check the GPS track for the Ridgeline Loop.");
        let reply = say(&store, &one.id, "claude", "The ridgeline loop track has 3 gaps near the summit.");
        say(&store, &two.id, "human", "The loop in the build script never ends.");

        let found = search(&store, "LOOP gaps");
        assert_eq!(found.messages, 1);
        assert_eq!(found.groups.len(), 1);
        assert_eq!(found.groups[0].conversation, one.id);
        assert_eq!(found.groups[0].hits[0].event, reply.id);
        assert_eq!(found.groups[0].hits[0].sender, "claude");
        assert!(!found.partial);

        let both = search(&store, "loop");
        assert_eq!(both.messages, 3);
        assert_eq!(both.groups.len(), 2);
        // Newest first inside a conversation.
        let first = both.groups.iter().find(|group| group.conversation == one.id).unwrap();
        assert_eq!(first.total, 2);
        assert_eq!(first.hits[0].event, reply.id);

        assert_eq!(search(&store, "nothing-like-this"), SearchOutcome::default());
        assert_eq!(search(&store, "x"), SearchOutcome::default());
    }

    #[test]
    fn notes_errors_and_deleted_messages_are_not_found() {
        let (store, _folder) = store();
        let chat = store.create("Chat").unwrap();
        store.append(&chat.id, "consilium", "system", vec![], "Claude joined; codeword pineapple").unwrap();
        store.append(&chat.id, "claude", "error", vec![], "pineapple failed").unwrap();
        let mine = say(&store, &chat.id, "human", "The codeword is pineapple.");
        assert_eq!(search(&store, "pineapple").messages, 1);
        store.retract(&chat.id, &mine.id).unwrap();
        assert_eq!(search(&store, "pineapple"), SearchOutcome::default());
    }

    #[test]
    fn a_title_alone_can_match() {
        let (store, _folder) = store();
        let chat = store.create("Quarterly budget review").unwrap();
        say(&store, &chat.id, "human", "Start with travel.");
        let found = search(&store, "budget quarterly");
        assert_eq!(found.groups.len(), 1);
        assert!(found.groups[0].title_match);
        assert_eq!(found.groups[0].total, 0);
        assert!(found.groups[0].hits.is_empty());
        assert_eq!(found.messages, 0);
    }

    #[test]
    fn words_with_quotes_accents_and_line_breaks_are_found() {
        let (store, _folder) = store();
        let chat = store.create("Notes").unwrap();
        say(&store, &chat.id, "human", "She said \"ship-it\" and left.\nThen: C:\\Users\\dev\\café résumé.txt");
        for query in ["\"ship-it\"", "CAFÉ", "résumé.txt", "c:\\users\\dev\\café", "left. then:"] {
            assert_eq!(search(&store, query).messages, 1, "{query}");
        }
        // Two words are never joined across the line break that separated them.
        assert_eq!(search(&store, "left.then:").messages, 0);
    }

    #[test]
    fn the_raw_check_never_hides_a_real_match() {
        let text = "Path a/b, 100% done; e=mc^2 <tag> it's {ok} [x] ~tilde`tick` café";
        let (store, _folder) = store();
        let chat = store.create("Raw").unwrap();
        say(&store, &chat.id, "human", text);
        let raw = store.raw_log(&chat.id).unwrap();
        for word in text.split_whitespace() {
            let terms = terms(&format!("{word} {word}x"));
            assert!(may_hold(&raw, &terms[..1]), "{word}");
            assert_eq!(search(&store, word).messages, usize::from(word.chars().count() >= MIN_QUERY), "{word}");
        }
        assert!(!may_hold(&raw, &["absent".to_string()]));
        // A word that cannot be checked in raw text is never used to rule a log out.
        assert!(may_hold(&raw, &["\"absent\"".to_string()]));
    }

    #[test]
    fn a_snippet_is_one_line_around_the_first_word_found() {
        let terms = terms("summit");
        let long = format!("{}\n\nThe   track has gaps near the summit.\n{}", "intro ".repeat(40), "tail ".repeat(80));
        let got = snippet(&long, &terms);
        assert!(got.starts_with('…') && got.ends_with('…'), "{got}");
        assert!(got.contains("gaps near the summit. tail"), "{got}");
        assert!(!got.contains('\n') && !got.contains("  "), "{got}");
        assert!(got.chars().count() <= SNIPPET + 2);
        assert_eq!(snippet("Summit reached.", &terms), "Summit reached.");
        // Characters that change length when folded do not shift the window.
        let accented = format!("{} SUMMIT", "É".repeat(120));
        assert!(snippet(&accented, &terms).ends_with("SUMMIT"));
    }

    #[test]
    fn long_results_are_counted_in_full_and_shown_in_part() {
        let (store, _folder) = store();
        let mut ids = Vec::new();
        for n in 0..(MAX_SHOWN / PER_CONVERSATION + 2) {
            let chat = store.create(&format!("Chat {n}")).unwrap();
            for line in 0..(PER_CONVERSATION + 1) {
                say(&store, &chat.id, "human", &format!("needle {n} {line}"));
            }
            ids.push(chat.id);
        }
        let found = search(&store, "needle");
        assert_eq!(found.messages, ids.len() * (PER_CONVERSATION + 1));
        assert_eq!(found.groups.len(), ids.len());
        assert!(found.groups.iter().all(|group| group.total == PER_CONVERSATION + 1 && group.hits.len() <= PER_CONVERSATION));
        assert_eq!(found.groups.iter().map(|group| group.hits.len()).sum::<usize>(), MAX_SHOWN);
    }

    #[test]
    fn a_search_out_of_time_says_it_is_partial() {
        let (store, _folder) = store();
        let chat = store.create("Chat").unwrap();
        say(&store, &chat.id, "human", "needle");
        std::thread::sleep(Duration::from_millis(2));
        let found = search_within(&store, "needle", Duration::ZERO);
        assert!(found.partial);
        assert!(found.groups.is_empty());
    }
}
