//! Older messages an AI asks to read again.
//!
//! A long conversation reaches a cloud AI as a digest of its older part and the newest messages
//! in full (`prompt::transcript`). When the digest is not enough, the AI writes `RECALL: <words>`
//! and is asked again in the same turn with the messages that hold them, so a shorter history
//! costs fewer tokens on every request and still puts nothing out of reach.

use crate::store::Event;

/// Questions answered from one reply.
const MAX_ASKED: usize = 3;
const MAX_FOUND: usize = 4;
const MAX_EACH: usize = 4_000;
const MAX_ALL: usize = 14_000;

fn line_of(line: &str) -> Option<&str> {
    line.trim().trim_matches('`').strip_prefix("RECALL:").map(str::trim).filter(|words| !words.is_empty())
}

/// What a reply asks to read again. A line inside a code box is only text.
pub fn asked(reply: &str) -> Vec<String> {
    let mut fenced = false;
    reply.lines().filter(|line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            return false;
        }
        !fenced
    }).filter_map(line_of).take(MAX_ASKED).map(str::to_owned).collect()
}

/// A reply without its `RECALL:` lines, which are meant for Consilium and not for the human.
pub fn without_asking(reply: &str) -> String {
    if asked(reply).is_empty() {
        return reply.to_owned();
    }
    let mut fenced = false;
    reply.lines().filter(|line| {
        fenced ^= line.trim_start().starts_with("```");
        fenced || line_of(line).is_none()
    }).collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// Part of a long message around the first of the words, or all of a short one.
fn part(text: &str, terms: &[&String]) -> String {
    let total = text.chars().count();
    if total <= MAX_EACH {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    let first = terms.iter().filter_map(|term| lower.find(term.as_str())).min().unwrap_or(0);
    // Lowercasing can change a text's length; near enough for where an excerpt begins.
    let at = lower[..first].chars().count().min(total).saturating_sub(MAX_EACH / 4).min(total - MAX_EACH);
    let shown: String = text.chars().skip(at).take(MAX_EACH).collect();
    format!("{}{shown}{}", if at > 0 { "…" } else { "" }, if at + MAX_EACH < total { "…" } else { "" })
}

/// The messages of `older` that best fit each question, oldest first, as the AI is given them.
pub fn find(older: &[&Event], asked: &[String], name: impl Fn(&Event) -> String) -> String {
    let messages: Vec<(&Event, String)> = older.iter().filter(|event| event.kind == "message" && !event.text.trim().is_empty())
        .map(|event| (*event, event.text.to_lowercase())).collect();
    let mut out = String::new();
    let mut given = std::collections::HashSet::new();
    for words in asked {
        // Words that say little are left out, unless there are no others.
        let all = crate::search::terms(words);
        let long: Vec<&String> = all.iter().filter(|term| term.chars().count() > 3).collect();
        let terms = if long.is_empty() { all.iter().collect() } else { long };
        // A word few messages hold says more about which message is meant.
        let weight: Vec<f64> = terms.iter().map(|term| {
            let held = messages.iter().filter(|(_, text)| text.contains(term.as_str())).count();
            if held == 0 { 0.0 } else { (1.0 + messages.len() as f64 / held as f64).ln() }
        }).collect();
        let mut scored: Vec<(f64, usize)> = messages.iter().enumerate().map(|(index, (_, text))| {
            (terms.iter().zip(&weight).filter(|(term, _)| text.contains(term.as_str())).map(|(_, weight)| weight).sum(), index)
        }).filter(|(score, _)| *score > 0.0).collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        let best = scored.first().map_or(0.0, |(score, _)| *score);
        let mut chosen: Vec<usize> = scored.into_iter().filter(|(score, _)| *score >= best / 2.0).take(MAX_FOUND).map(|(_, index)| index).collect();
        chosen.sort_unstable();
        out.push_str(&format!("\n\nRECALL: {words}\n"));
        if chosen.is_empty() {
            out.push_str("No older message holds these words.");
        }
        for index in chosen {
            let event = messages[index].0;
            if !given.insert(event.id.as_str()) {
                out.push_str(&format!("\n[{}] (the same message as above)", name(event)));
                continue;
            }
            let text = part(&event.text, &terms);
            if out.chars().count() + text.chars().count() > MAX_ALL {
                out.push_str("\n(More was found than fits. Ask with fewer or rarer words.)");
                break;
            }
            out.push_str(&format!("\n[{}] {text}\n", name(event)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: &str, sender: &str, text: &str) -> Event {
        serde_json::from_value(serde_json::json!({ "id": id, "seq": 1, "ts": 1, "conversation": "c", "sender": sender, "kind": "message", "text": text })).unwrap()
    }

    fn found(events: &[Event], words: &str) -> String {
        find(&events.iter().collect::<Vec<_>>(), &[words.into()], |event| event.sender.clone())
    }

    #[test]
    fn only_a_line_of_its_own_asks_and_it_is_never_shown() {
        let reply = "Let me check.\nRECALL: port number\n`RECALL: colours`\nRECALL:\n```text\nRECALL: in a box\n```";
        assert_eq!(asked(reply), ["port number", "colours"]);
        assert_eq!(without_asking(reply), "Let me check.\nRECALL:\n```text\nRECALL: in a box\n```");
        assert_eq!(without_asking("I recall: nothing"), "I recall: nothing");
        assert_eq!(asked(&"RECALL: x y\n".repeat(9)).len(), MAX_ASKED);
    }

    #[test]
    fn the_message_with_the_rare_words_is_found_among_many() {
        let mut events: Vec<Event> = (0..200).map(|i| said(&format!("n{i}"), "gpt", &format!("Still working on the server, step {i}."))).collect();
        events.insert(20, said("key", "human", "The server must listen on port 8791 and nothing else."));
        let text = found(&events, "which port should the server use");
        assert!(text.contains("[human] The server must listen on port 8791"), "{text}");
        assert!(text.matches("Still working").count() < MAX_FOUND, "messages that share only a common word are left out");
        assert!(found(&events, "zebra").contains("No older message holds these words."));
    }

    #[test]
    fn a_long_message_is_given_around_the_words_and_the_whole_answer_is_bounded() {
        let long = format!("{} the ZEBRA colour is teal {}", "é".repeat(9_000), "b".repeat(9_000));
        let text = found(&[said("a", "gpt", &long)], "zebra colour");
        assert!(text.contains("the ZEBRA colour is teal") && text.chars().count() < MAX_EACH + 200);
        let many: Vec<Event> = (0..4).map(|i| said(&i.to_string(), "gpt", &long)).collect();
        let text = find(&many.iter().collect::<Vec<_>>(), &["zebra".into(), "teal".into()], |event| event.sender.clone());
        assert!(text.chars().count() <= MAX_ALL + 200 && text.contains("More was found than fits"), "{}", text.chars().count());
    }
}
