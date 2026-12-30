//! Short texts that features add to an AI's instructions, in one table.
//!
//! WHERE A TEXT GOES IS THE CACHING RULE. Providers charge less for a start of a request that is
//! the same as last time, so what an AI is told has two places:
//!
//! - `Place::System`: the instructions. The text must be the same on every turn while the state it
//!   describes is the same. No counts, no times, nothing from the messages. To keep it so, a
//!   System section is given no messages at all: `Ask::events` is empty for it.
//! - `Place::Live`: LIVE STATUS, after the conversation. For whatever changes from turn to turn.
//!
//! To add one: a line in `SECTIONS` under your lane's anchor. Return an empty string when there is
//! nothing to say. A section runs on every answer, so it reads a cached file at most, and never
//! the network. A feature that takes hundreds of words to explain is a guide instead (`guides`).
//!
//! A review turn gets no sections: it reads a proposal and does nothing else.

use crate::agents::Agent;
use crate::config::{Access, Council};
use crate::store::Event;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    #[allow(dead_code, reason = "for the sections that features add under their lanes")]
    System,
    #[allow(dead_code, reason = "for the sections that features add under their lanes")]
    Live,
}

/// What a section can go by.
#[allow(dead_code, reason = "what a section may need; each uses its part")]
#[derive(Clone, Copy)]
pub struct Ask<'a> {
    /// Consilium's data folder.
    pub data: &'a Path,
    pub conversation: &'a str,
    pub agent: &'static Agent,
    /// Whether it is a model on this computer, which gets `local_chars` and not `max_chars`.
    pub local: bool,
    pub reviewing: bool,
    pub workspace: Option<&'a str>,
    pub access: Access,
    pub settings: &'a Council,
    /// The conversation so far. Empty for a System section, see above.
    pub events: &'a [Event],
    /// What a local model on the short instructions was asked, in lowercase. None for all others.
    pub topic: Option<&'a str>,
}

impl Ask<'_> {
    /// Whether the request is about one of `words`. True when there is no topic to go by.
    #[allow(dead_code, reason = "for the sections that features add under their lanes")]
    pub fn mentions(&self, words: &[&str]) -> bool {
        self.topic.is_none_or(|topic| words.iter().any(|word| topic.contains(word)))
    }
}

#[allow(dead_code, reason = "for the sections that features add under their lanes")]
pub struct Section {
    pub name: &'static str,
    pub place: Place,
    /// The feature that switches it on, or None for one that has another switch of its own.
    pub switch: Option<&'static str>,
    /// The most a cloud AI is given of it.
    pub max_chars: usize,
    /// The most a local model is given of it. 0 leaves it out: their windows are small.
    pub local_chars: usize,
    /// Starts with two line breaks and a title in capitals, like its neighbours.
    pub text: fn(&Ask) -> String,
}

/// All sections of one place together. One that does not fit any more is left out whole.
const CLOUD_BUDGET: usize = 8_000;
const LOCAL_BUDGET: usize = 1_200;

/// In the order in which they get room: with everything switched on they do not all fit. What keeps
/// work from being lost comes first, then what the person set up for exactly this, then what was
/// looked up for the question, and last what is only good to know.
pub const SECTIONS: &[Section] = &[
    Section { name: "project-map", place: Place::System, switch: Some(crate::deconstruct::SWITCH), max_chars: 2_300, local_chars: 600, text: crate::deconstruct::for_prompt },
    Section { name: "onboarding", place: Place::System, switch: Some(crate::ai_onboarding::SWITCH), max_chars: 700, local_chars: 600, text: crate::ai_onboarding::coaching },
    Section { name: "fixes-found", place: Place::System, switch: Some(crate::fixes_found::SWITCH), max_chars: 1_000, local_chars: 0, text: crate::fixes_found::for_prompt },
    Section { name: "files-of-other-work", place: Place::Live, switch: Some(crate::file_claims::SWITCH), max_chars: 1_600, local_chars: 500, text: crate::file_claims::for_prompt },
    Section { name: "mentor-lesson", place: Place::Live, switch: Some(crate::mentor::SWITCH), max_chars: 1, local_chars: 560, text: crate::mentor::for_prompt },
    Section { name: "vault-names", place: Place::Live, switch: Some(crate::vault::release::SWITCH), max_chars: 1_800, local_chars: 600, text: crate::vault::release::for_prompt },
    Section { name: "api-clients", place: Place::Live, switch: Some(crate::api_clients::CALLS), max_chars: 1_800, local_chars: 600, text: crate::api_clients::for_prompt },
    Section { name: "fixes-not-settled", place: Place::Live, switch: Some(crate::fixes_found::SWITCH), max_chars: 1_000, local_chars: 0, text: crate::fixes_found::still_open },
    Section { name: "library-project", place: Place::Live, switch: Some("library_passages"), max_chars: 2_500, local_chars: 600, text: crate::library::project_section },
    Section { name: "library-vault", place: Place::Live, switch: Some("library_passages"), max_chars: 2_000, local_chars: 600, text: crate::library::vault_section },
    Section { name: "skill-vault", place: Place::Live, switch: Some(crate::skill_vault::SWITCH), max_chars: 1_900, local_chars: 600, text: crate::skill_vault::for_prompt },
    Section { name: "agent-shed", place: Place::Live, switch: Some(crate::agent_shed::SWITCH), max_chars: 1_600, local_chars: 600, text: crate::agent_shed::for_prompt },
    Section { name: "briefing", place: Place::Live, switch: Some(crate::ai_onboarding::SWITCH), max_chars: 2_200, local_chars: 600, text: crate::ai_onboarding::briefing },
    Section { name: "measured-record", place: Place::Live, switch: Some(crate::self_profile::SWITCH), max_chars: 700, local_chars: 400, text: crate::self_profile::for_prompt },
    #[cfg(test)]
    crate::test_support::SYSTEM_SECTION,
    #[cfg(test)]
    crate::test_support::LIVE_SECTION,
];

/// `text` cut to `most` characters, at the end of a line where there is one.
fn clamped(text: &str, most: usize) -> &str {
    let Some((end, _)) = text.char_indices().nth(most) else { return text };
    let head = &text[..end];
    head.rfind('\n').filter(|at| !head[..*at].trim().is_empty()).map_or(head, |at| &head[..at])
}

fn gather(sections: &[Section], place: Place, ask: &Ask) -> String {
    if ask.reviewing {
        return String::new();
    }
    let ask = if place == Place::System { Ask { events: &[], ..*ask } } else { *ask };
    let mut left = if ask.local { LOCAL_BUDGET } else { CLOUD_BUDGET };
    let mut out = String::new();
    for section in sections.iter().filter(|section| section.place == place) {
        let most = if ask.local { section.local_chars } else { section.max_chars };
        if most == 0 || !crate::features::allows(ask.data, section.switch) {
            continue;
        }
        let what = format!("the {} section of the instructions", section.name);
        let Some(text) = crate::features::guarded(&what, || (section.text)(&ask)) else { continue };
        let text = clamped(&text, most);
        let long = text.chars().count();
        if text.trim().is_empty() || long > left {
            continue;
        }
        left -= long;
        out.push_str(text);
    }
    out
}

/// What features add to the instructions. The same from one turn to the next.
pub fn system(ask: &Ask) -> String {
    gather(SECTIONS, Place::System, ask)
}

/// What features add to LIVE STATUS.
pub fn live(ask: &Ask) -> String {
    gather(SECTIONS, Place::Live, ask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guides::tests::said;
    use crate::test_support::{temp, SAMPLE};

    fn ask<'a>(data: &'a Path, settings: &'a Council, events: &'a [Event]) -> Ask<'a> {
        Ask {
            data, conversation: "c", agent: crate::agents::by_id("claude").unwrap(), local: false, reviewing: false,
            workspace: None, access: Access::Read, settings, events, topic: None,
        }
    }

    #[test]
    fn every_section_names_a_switch_that_exists_and_stays_small() {
        for (at, section) in SECTIONS.iter().enumerate() {
            assert!(SECTIONS[..at].iter().all(|other| other.name != section.name), "{}", section.name);
            assert!(section.switch.is_none_or(|id| crate::features::FLAGS.iter().any(|flag| flag.id == id)), "{}", section.name);
            assert!((1..=2_500).contains(&section.max_chars), "{}: longer texts are guides", section.name);
            assert!(section.local_chars <= 600, "{}", section.name);
        }
    }

    /// The caching rule, for every section there is or will be: with everything switched on, the
    /// instructions stay the same while the conversation goes on. What changes is in LIVE STATUS.
    #[test]
    fn the_instructions_stay_the_same_from_one_turn_to_the_next() {
        let data = temp("sections-cache");
        for flag in crate::features::FLAGS {
            crate::features::set(&data.0, flag.id, true).unwrap();
        }
        let settings = Council::default();
        let early = [said("human", "Start")];
        let later = [said("human", "Start"), said("claude", "Done."), said("human", "And now tell me the time and the budget")];
        for (local, topic) in [(false, None), (true, Some("start"))] {
            let first = system(&Ask { local, topic, ..ask(&data.0, &settings, &early) });
            std::thread::sleep(std::time::Duration::from_millis(5));
            let second = system(&Ask { local, topic, ..ask(&data.0, &settings, &later) });
            assert_eq!(first, second);
            assert!(first.contains("SAMPLE FEATURE"));
        }
        assert_ne!(live(&ask(&data.0, &settings, &early)), live(&ask(&data.0, &settings, &later)));
    }

    #[test]
    fn a_section_needs_its_switch_and_a_review_gets_none() {
        let data = temp("sections-switch");
        let settings = Council::default();
        let events = [said("human", "Start")];
        let asked = ask(&data.0, &settings, &events);
        assert_eq!(system(&asked) + &live(&asked), "");
        crate::features::set(&data.0, SAMPLE, true).unwrap();
        assert!(system(&asked).contains("SAMPLE FEATURE") && live(&asked).contains("1 message"));
        let review = Ask { reviewing: true, ..asked };
        assert_eq!(system(&review) + &live(&review), "");
    }

    #[test]
    fn a_long_text_is_cut_and_a_full_budget_leaves_the_rest_out() {
        assert_eq!(clamped("one\ntwo\nthree", 9), "one\ntwo");
        assert_eq!(clamped("één lang woord", 3), "één");
        assert_eq!(clamped("\n\nTITLE no more breaks", 10), "\n\nTITLE no");
        assert_eq!(clamped("short", 99), "short");

        const fn long(name: &'static str, local_chars: usize) -> Section {
            Section { name, place: Place::Live, switch: None, max_chars: 2_500, local_chars, text: |_| "x".repeat(9_000) }
        }
        let table = [long("a", 600), long("b", 0), long("c", 500), long("d", 600)];
        let data = temp("sections-budget");
        let settings = Council::default();
        let asked = ask(&data.0, &settings, &[]);
        assert_eq!(gather(&table, Place::Live, &asked).len(), 7_500, "three fit, the fourth does not");
        assert_eq!(gather(&table, Place::Live, &Ask { local: true, ..asked }).len(), 1_100, "b is not for local models, d does not fit");
        assert_eq!(gather(&table, Place::System, &asked), "");
    }

    /// With everything on, the sections that keep work from being lost are never the ones left out.
    #[test]
    fn what_keeps_work_safe_gets_room_first() {
        let live: Vec<&Section> = SECTIONS.iter().filter(|section| section.place == Place::Live).collect();
        assert_eq!(live[0].name, "files-of-other-work");
        let before = |name: &str| live.iter().take_while(|section| section.name != name).map(|section| section.max_chars).sum::<usize>();
        for name in ["mentor-lesson", "vault-names", "api-clients"] {
            assert!(before(name) < CLOUD_BUDGET / 2, "{name}");
        }
    }

    /// An AI is asked all the same when a feature cannot say its part.
    #[test]
    fn a_section_that_fails_is_left_out() {
        let table = [
            Section { name: "broken", place: Place::Live, switch: None, max_chars: 50, local_chars: 0, text: |_| panic!("a mistake") },
            Section { name: "good", place: Place::Live, switch: None, max_chars: 50, local_chars: 0, text: |_| "\n\nGOOD".into() },
        ];
        let data = temp("sections-broken");
        let settings = Council::default();
        assert_eq!(gather(&table, Place::Live, &ask(&data.0, &settings, &[])), "\n\nGOOD");
    }

    #[test]
    fn a_local_model_can_be_told_only_what_its_request_is_about() {
        let data = temp("sections-topic");
        let settings = Council::default();
        let asked = ask(&data.0, &settings, &[]);
        assert!(asked.mentions(&["budget"]), "a cloud AI has no topic, so it is told");
        assert!(Ask { topic: Some("what is the budget"), ..asked }.mentions(&["budget"]));
        assert!(!Ask { topic: Some("fix the pager"), ..asked }.mentions(&["budget"]));
    }
}
