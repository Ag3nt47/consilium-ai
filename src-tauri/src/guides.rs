//! Which of Consilium's features an AI is given full instructions for.
//!
//! Cards, 3D models, status boxes, file previews, project windows, window control, HUD scenes
//! and the tool catalogue each take hundreds of words to explain, and most requests use none of
//! them. So each AI always gets one short list of what there is (`index`) and the full
//! instructions for what the conversation is about. For anything else it writes `GUIDE: <name>`
//! and is asked again in the same turn with those instructions added: nothing is out of reach.
//!
//! What a conversation has once needed it keeps. That also keeps the instructions the same from
//! one turn to the next, which providers charge less for.
//!
//! Optional features bring their own guides in `EXTRA`. One of those exists for an AI only while its
//! feature is switched on and usable here. Until then no AI hears of it.

use crate::store::Event;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guide {
    Cards,
    Models,
    Film,
    Drawn,
    Status,
    Files,
    Windows,
    Control,
    Scenes,
    Tools,
    /// A line of `EXTRA`.
    Extra(usize),
}

struct Entry {
    guide: Guide,
    /// What an AI writes after `GUIDE:`.
    name: &'static str,
    /// The line in the list of what there is.
    offers: &'static str,
    /// Single words of the human's that call for it, in the singular.
    words: &'static [&'static str],
    /// Phrases of the human's that call for it.
    phrases: &'static [&'static str],
    /// What any message holds once the feature is in use here.
    marks: &'static [&'static str],
}

const ENTRIES: [Entry; 10] = [
    Entry {
        guide: Guide::Cards,
        name: "cards",
        offers: "interactive cards in the chat: charts, tables, maps, boards, timelines, polls, forms, diffs and approvals to click, dashboards",
        words: &["card", "chart", "graph", "plot", "table", "map", "board", "kanban", "timeline", "poll", "vote", "form", "dashboard", "widget",
            "diagram", "flowchart", "visual", "visualize", "visualise", "visualization", "infographic", "matrix", "compare", "comparison", "3d", "ui"],
        phrases: &["generative ui", "show me", "mock up", "mock-up"],
        marks: &["```widget", "WIDGET-ACTION:"],
    },
    Entry {
        guide: Guide::Models,
        name: "3d",
        offers: "3D models with animation, sound and scenery, exported for Blender, Unity, Unreal or printing",
        words: &["3d", "stl", "obj", "gltf", "glb", "mesh", "blender", "unity", "unreal", "ue5", "cad", "animation", "animate", "animated", "sculpt",
            "rigged", "printable"],
        phrases: &["3-d", "game asset", "game character", "three-dimensional"],
        marks: &["\"type\":\"model\"", "\"type\": \"model\""],
    },
    Entry {
        guide: Guide::Film,
        name: "film",
        offers: "a film cut from shots of 3D characters and sets: storyboard, dialogue, faces, sound, exported as one video",
        words: &["film", "movie", "anime", "storyboard", "animatic", "cutscene", "trailer"],
        phrases: &["animated short", "short animation"],
        marks: &["\"type\":\"film\"", "\"type\": \"film\""],
    },
    Entry {
        guide: Guide::Drawn,
        name: "drawn",
        offers: "hand-drawn 2D characters and backgrounds, and a 2D film played from them with voices the human recorded, exported as one video",
        words: &["2d", "cel", "inbetween", "keyframe"],
        phrases: &["hand-drawn", "hand drawn", "2-d", "drawn film", "flat animation"],
        marks: &["\"type\":\"drawings\"", "\"type\": \"drawings\"", "\"type\":\"anime\"", "\"type\": \"anime\""],
    },
    Entry {
        guide: Guide::Status,
        name: "status",
        offers: "a live status box above the chat: progress bars, timers, checklists",
        words: &["progress", "timer", "countdown", "checklist", "status", "eta"],
        phrases: &["how long", "keep me posted", "status box"],
        marks: &["```status"],
    },
    Entry {
        guide: Guide::Files,
        name: "files",
        offers: "a page, picture, diagram or document shown in the chat and saved from it",
        words: &["infographic", "diagram", "dashboard", "report", "poster", "picture", "image", "svg", "html", "website", "webpage", "mockup",
            "logo", "icon", "flyer", "draw", "drawing", "illustration", "document", "map"],
        phrases: &["web page", "mock up", "landing page"],
        marks: &["```material", "```strata"],
    },
    Entry {
        guide: Guide::Windows,
        name: "windows",
        offers: "a project file or a page you write open beside the chat, with live Consilium data",
        words: &["preview", "pane", "workspace", "workstation", "beside", "window", "website", "webpage", "html", "dashboard", "mockup", "ui", "game"],
        phrases: &["side by side", "show me", "web page", "landing page"],
        marks: &["WORKSPACE:"],
    },
    Entry {
        guide: Guide::Control,
        name: "control",
        offers: "pressing buttons and filling fields in another app on this computer, once the human allows it",
        words: &["click", "button", "menu", "window", "app", "desktop", "automate", "control"],
        phrases: &["press "],
        marks: &["```computer-control"],
    },
    Entry {
        guide: Guide::Scenes,
        name: "scenes",
        offers: "linked windows told as a story on the Aurelia HUD, which is running",
        words: &["aurelia", "hud", "briefing", "brief", "scene", "storyline", "investigate", "investigation", "compare", "comparison", "timeline",
            "incident", "correlate"],
        phrases: &["root cause", "what happened", "why did"],
        marks: &["```scene", "SCENE-ACTION:"],
    },
    Entry {
        guide: Guide::Tools,
        name: "tools",
        offers: "the catalogue of tools the human suggested, with install commands",
        words: &["quant", "install", "tool", "download", "setup", "mcp", "plugin", "extension", "cli", "library"],
        phrases: &["set up"],
        marks: &["INSTALL_COMMAND_JSON"],
    },
];

/// The guide of an optional feature. Add a line to `EXTRA` under your lane's anchor; nothing else
/// has to be changed. A local model on the short instructions gets no guides: tell it what it needs
/// in a few words with a `prompt_sections` section.
#[allow(dead_code, reason = "for the guides that features add under their lanes")]
pub struct ExtraGuide {
    /// The feature that switches it on, or None for one that has another switch of its own.
    pub switch: Option<&'static str>,
    /// What an AI writes after `GUIDE:`: one lowercase word that no other guide has.
    pub name: &'static str,
    /// The line in the list of what there is. The list is sent on every turn, so keep it short.
    pub offers: &'static str,
    /// As in `Entry`: what the human says, and what a message holds, that calls for it in full.
    pub words: &'static [&'static str],
    pub phrases: &'static [&'static str],
    pub marks: &'static [&'static str],
    /// Whether this AI can use it at all here.
    pub offered: fn(&crate::prompt::Context) -> bool,
    /// The instructions in full. The same text every time.
    pub text: fn() -> String,
}

pub const EXTRA: &[ExtraGuide] = &[
    // lane: safety-exec
    // lane: deconstruct-agents
    ExtraGuide {
        switch: Some(crate::skill_vault::SWITCH), name: "vault", offers: "proposing a skill you worked out for the human to keep",
        words: &["skill", "runbook"], phrases: &["remember how"], marks: &["```vault-skill"], offered: |_| true, text: crate::skill_vault::guide,
    },
    ExtraGuide {
        switch: Some(crate::agent_shed::SWITCH), name: "shed", offers: "proposing a specialised agent for the human's Agent Shed",
        words: &["agent", "agents", "specialist"], phrases: &["agent shed"], marks: &["```agent-proposal"], offered: |_| true, text: crate::agent_shed::guide,
    },
    // lane: routing-eval
    // lane: retrieval-proofs
    ExtraGuide { switch: Some("rehearsal"), name: "rehearsal", offers: "a change the human can try on a copy of the project first", words: &["rehearse", "rehearsal", "migrate", "migration", "upgrade", "refactor"], phrases: &["dry run", "digital twin", "try it first", "on a copy"], marks: &["I rehearsed "], offered: |ctx| ctx.workspace.is_some(), text: crate::rehearsal::guide },
    ExtraGuide { switch: Some("proof_check"), name: "proofs", offers: "a mathematical proof the human can have checked by Lean or Coq", words: &["proof", "prove", "theorem", "lemma", "lean", "coq", "rocq"], phrases: &["formal verification", "formally verify"], marks: &["```lean", "```coq"], offered: |_| true, text: crate::proofs::guide },
    // lane: mesh-storage
    // lane: bridges-vault
    ExtraGuide {
        switch: Some(crate::api_clients::CALLS),
        name: "api",
        offers: "one call to an API the human set up",
        words: &["api", "endpoint"],
        phrases: &["api client"],
        marks: &["```api-call"],
        offered: |_| true,
        text: crate::api_clients::guide,
    },
    ExtraGuide {
        switch: Some(crate::vault::release::SWITCH),
        name: "secrets",
        offers: "running one command with a password or key of the human's that you never see",
        words: &["secret", "password", "credential"],
        phrases: &["api key", "access token"],
        marks: &["```use-secret"],
        offered: |_| true,
        text: crate::vault::release::guide,
    },
    // lane: ui-browser-spatial
    ExtraGuide {
        switch: Some("more_cards"),
        name: "decide",
        offers: "cards for options the human weighs, a heat map, and things joined by arrows",
        words: &["decide", "decision", "tradeoff", "criteria", "weigh", "heatmap", "density", "network", "dependencies", "relations", "architecture"],
        phrases: &["heat map", "trade-off", "which one should", "what depends on", "pros and cons"],
        marks: &["\"type\":\"decision\"", "\"type\": \"decision\"", "\"type\":\"heatmap\"", "\"type\": \"heatmap\"", "\"type\":\"network\"", "\"type\": \"network\""],
        offered: |_| true,
        text: || include_str!("more_cards.txt").trim_end().to_owned(),
    },
    ExtraGuide {
        switch: Some(crate::web_agent::SWITCH),
        name: "browser",
        offers: "use and test a web page in a browser: click, type, check, take pictures, see its requests and errors",
        words: &["browser", "webpage", "website", "localhost", "screenshot", "e2e", "responsive"],
        phrases: &["web page", "web site", "web test", "end to end", "end-to-end", "sign-up form", "click through"],
        marks: &["```browse", "Browser run for "],
        offered: |_| true,
        text: crate::web_agent::guide,
    },
    ExtraGuide {
        switch: Some(crate::web_agent::pane::SWITCH),
        name: "webpane",
        offers: "read and use a web page the human has open in the workspace, with their sign-ins",
        words: &["webpage", "website", "inbox", "logged"],
        phrases: &["web page", "web pane", "web site", "signed in", "this page", "open page"],
        marks: &["```browse-pane", "Run in your open web page", "WORKSPACE: open https://"],
        offered: |_| crate::web_panes::DRIVEN,
        text: crate::web_agent::pane::guide,
    },
    // lane: security-compliance
    // lane: self-improvement
    #[cfg(test)]
    crate::test_support::GUIDE,
];

/// The most that the lines of `EXTRA` add to the list of what there is.
const EXTRA_INDEX_CHARS: usize = 700;

/// What a guide builds on: a 3D model is a card, a film is made of 3D models, and drawings are cards.
fn needs(guide: Guide) -> &'static [Guide] {
    match guide {
        Guide::Models | Guide::Drawn => &[Guide::Cards],
        Guide::Film => &[Guide::Models, Guide::Cards],
        _ => &[],
    }
}

/// The guides one AI is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guides(
    Vec<Guide>,
    /// Which lines of `EXTRA` there are for it, given in full or not.
    Vec<usize>,
);

impl Guides {
    /// Every one of them, as before there was a choice.
    pub fn all() -> Self {
        Self(ENTRIES.iter().map(|entry| entry.guide).collect(), Vec::new())
    }

    /// Those this conversation has called for so far.
    pub fn for_conversation(events: &[Event]) -> Self {
        let mut found = Self(Vec::new(), Vec::new());
        for event in events.iter().filter(|event| event.kind == "message") {
            if found.0.len() == ENTRIES.len() {
                break;
            }
            let human = event.sender == "human";
            let lower = if human { event.text.to_lowercase() } else { String::new() };
            let words: std::collections::HashSet<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
            for entry in &ENTRIES {
                if !found.has(entry.guide)
                    && (entry.marks.iter().any(|mark| event.text.contains(mark))
                        || entry.phrases.iter().any(|phrase| lower.contains(phrase))
                        || entry.words.iter().any(|word| words.contains(word) || words.contains(format!("{word}s").as_str())))
                {
                    found.0.push(entry.guide);
                }
            }
        }
        for guide in found.0.clone() {
            for part_of in needs(guide) {
                if !found.has(*part_of) {
                    found.0.push(*part_of);
                }
            }
        }
        found
    }

    /// These, and the guides of optional features that are switched on: in full where the
    /// conversation calls for them, or where the person wants `everything` explained.
    pub fn with_extras(mut self, data: &std::path::Path, events: &[Event], everything: bool) -> Self {
        self.1.extend((0..EXTRA.len()).filter(|at| crate::features::allows(data, EXTRA[*at].switch)));
        let mut wanted: Vec<usize> = if everything { self.1.clone() } else { Vec::new() };
        for event in events.iter().filter(|event| event.kind == "message") {
            if wanted.len() == self.1.len() {
                break;
            }
            // In small letters once for all of them: a long conversation is read on every answer.
            let lower = if event.sender == "human" { event.text.to_lowercase() } else { String::new() };
            wanted.extend(self.1.iter().copied().filter(|at| !wanted.contains(at) && called_for(&EXTRA[*at], &event.text, &lower)).collect::<Vec<_>>());
        }
        // In the order of the table, whatever the conversation came to first.
        wanted.sort_unstable();
        self.0.extend(wanted.into_iter().map(Guide::Extra));
        self
    }

    /// The guides of optional features that are given in full.
    pub fn extras(&self) -> impl Iterator<Item = Guide> + '_ {
        self.0.iter().copied().filter(|guide| matches!(guide, Guide::Extra(_)))
    }

    pub fn has(&self, guide: Guide) -> bool {
        self.0.contains(&guide)
    }

    /// These and what `reply` asks for, or None when it asks for nothing this AI does not have.
    pub fn with_asked_for(&self, reply: &str) -> Option<Self> {
        let mut more = self.clone();
        let there = |guide: &Guide| !matches!(guide, Guide::Extra(at) if !self.1.contains(at));
        for guide in asked_for(reply).into_iter().filter(there) {
            for needed in [guide].iter().chain(needs(guide)).copied() {
                if !more.has(needed) {
                    more.0.push(needed);
                }
            }
        }
        (more.0.len() > self.0.len()).then_some(more)
    }

    /// The list of what there is besides the guides given in full. Empty when all are given.
    /// `offered` says whether a feature is there at all for this AI.
    pub fn index(&self, offered: impl Fn(Guide) -> bool) -> String {
        let mut more: Vec<String> = ENTRIES.iter()
            .filter(|entry| !self.has(entry.guide) && offered(entry.guide))
            .map(|entry| format!("\n- {}: {}", entry.name, entry.offers))
            .collect();
        let mut room = EXTRA_INDEX_CHARS;
        for at in self.1.iter().copied().filter(|at| !self.has(Guide::Extra(*at)) && offered(Guide::Extra(*at))) {
            let line = format!("\n- {}: {}", EXTRA[at].name, EXTRA[at].offers);
            if let Some(left) = room.checked_sub(line.chars().count()) {
                room = left;
                more.push(line);
            }
        }
        if more.is_empty() {
            return String::new();
        }
        format!(
            "\n\nMORE YOU CAN DO HERE\nConsilium has more ways to show and do things. When one would serve the human better than plain text, reply with \
only a line `GUIDE: <name>` for each you want. You are asked again at once, with its instructions added; nobody sees that reply. \
Never guess a format from memory.{}",
            more.concat()
        )
    }
}

/// As `for_conversation` decides it for the guides above. `lower` is what the human said in small
/// letters, and empty for an AI's message, whose own words do not count.
fn called_for(extra: &ExtraGuide, text: &str, lower: &str) -> bool {
    extra.marks.iter().any(|mark| text.contains(mark))
        || extra.phrases.iter().any(|phrase| lower.contains(phrase))
        || lower.split(|c: char| !c.is_alphanumeric())
            .any(|said| extra.words.iter().any(|word| said.strip_prefix(word).is_some_and(|rest| matches!(rest, "" | "s"))))
}

fn guide_line(line: &str) -> Option<Vec<Guide>> {
    let names = line.trim().trim_matches('`').strip_prefix("GUIDE:")?;
    let guides: Vec<Guide> = names.split([',', ' ']).map(|name| name.trim_matches(['`', '.', '<', '>']).to_ascii_lowercase())
        .filter_map(|name| ENTRIES.iter().find(|entry| entry.name == name).map(|entry| entry.guide)
            .or_else(|| EXTRA.iter().position(|extra| extra.name == name).map(Guide::Extra))).collect();
    (!guides.is_empty()).then_some(guides)
}

fn asked_for(reply: &str) -> Vec<Guide> {
    reply.lines().filter_map(guide_line).flatten().collect()
}

/// A reply without its `GUIDE:` lines, which are meant for Consilium and not for the human.
pub fn without_asking(reply: &str) -> String {
    if asked_for(reply).is_empty() {
        return reply.to_string();
    }
    reply.lines().filter(|line| guide_line(line).is_none()).collect::<Vec<_>>().join("\n").trim().to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn said(sender: &str, text: &str) -> Event {
        serde_json::from_value(serde_json::json!({
            "id": "e", "seq": 1, "ts": 1, "conversation": "c", "sender": sender, "kind": "message", "text": text,
        })).unwrap()
    }

    fn for_request(text: &str) -> Vec<&'static str> {
        let found = Guides::for_conversation(&[said("human", text)]);
        ENTRIES.iter().filter(|entry| found.has(entry.guide)).map(|entry| entry.name).collect()
    }

    #[test]
    fn a_request_brings_the_guides_it_calls_for() {
        assert_eq!(for_request("Fix the off-by-one error in src/pager.rs so the last page shows"), Vec::<&str>::new());
        assert_eq!(for_request("Improve performance of the information parser"), Vec::<&str>::new(), "form is not in performance");
        assert_eq!(for_request("Chart the last ten builds"), ["cards"]);
        assert_eq!(for_request("Make a 3D T. rex for a video game"), ["cards", "3d", "windows"]);
        assert_eq!(for_request("Animate the logo in Blender"), ["cards", "3d", "files"]);
        assert_eq!(for_request("Make a short anime about a lighthouse"), ["cards", "3d", "film"], "a film is made of 3D models, which are cards");
        assert_eq!(for_request("Make a hand-drawn cartoon of a night clerk"), ["cards", "drawn"], "flat drawings need no 3D models");
        assert_eq!(for_request("Two polls, please"), ["cards"]);
        assert_eq!(for_request("Install ripgrep"), ["tools"]);
    }

    #[test]
    fn what_a_conversation_has_used_it_keeps() {
        let events = [
            said("claude", "```widget\n{\"widget_id\":\"rex\",\"type\":\"model\"}\n```"),
            said("human", "Thanks. Now fix the parser."),
        ];
        let found = Guides::for_conversation(&events);
        assert!(found.has(Guide::Cards) && found.has(Guide::Models) && !found.has(Guide::Files));
        // An AI's own words do not count: it may only be talking about a chart.
        assert_eq!(Guides::for_conversation(&[said("claude", "The chart library is unused.")]), Guides(vec![], vec![]));
    }

    #[test]
    fn any_guide_can_be_asked_for_and_the_asking_is_not_shown() {
        let none = Guides(vec![], vec![]);
        for entry in &ENTRIES {
            assert!(none.with_asked_for(&format!("GUIDE: {}", entry.name)).unwrap().has(entry.guide), "{}", entry.name);
        }
        let both = none.with_asked_for("I'll draw it.\n`GUIDE: 3d, status`").unwrap();
        assert!(both.has(Guide::Models) && both.has(Guide::Cards) && both.has(Guide::Status));
        assert!(none.with_asked_for("GUIDE: film").unwrap().has(Guide::Models));
        assert_eq!(both.with_asked_for("GUIDE: 3d"), None, "it has that one, so it is not asked again");
        assert_eq!(none.with_asked_for("See the GUIDE: cards are explained there"), None);
        assert_eq!(none.with_asked_for("GUIDE: nothing-like-this"), None);
        assert_eq!(without_asking("Here it is.\nGUIDE: cards\n"), "Here it is.");
        assert_eq!(without_asking("GUIDE: read the manual first"), "GUIDE: read the manual first");
    }

    #[test]
    fn the_list_names_what_was_left_out_and_only_what_is_there() {
        assert_eq!(Guides::all().index(|_| true), "");
        let list = Guides(vec![Guide::Cards], vec![]).index(|guide| guide != Guide::Scenes);
        assert!(list.contains("\n- 3d: ") && list.contains("\n- files: ") && !list.contains("\n- cards: ") && !list.contains("Aurelia"));
        assert!(Guides(vec![], vec![]).index(|_| true).len() < 1_500, "the list must stay far shorter than the guides");
    }

    #[test]
    fn every_extra_guide_has_a_name_of_its_own_and_a_switch_that_exists() {
        for (at, extra) in EXTRA.iter().enumerate() {
            assert!(!extra.name.is_empty() && extra.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{}", extra.name);
            assert!(ENTRIES.iter().all(|entry| entry.name != extra.name) && EXTRA[..at].iter().all(|other| other.name != extra.name), "{}", extra.name);
            assert!(extra.switch.is_none_or(|id| crate::features::FLAGS.iter().any(|flag| flag.id == id)), "{}", extra.name);
            assert!(extra.offers.chars().count() <= 120, "{}: the list is sent on every turn", extra.name);
            assert_eq!((extra.text)(), (extra.text)(), "{}: providers charge less for instructions that stay the same", extra.name);
        }
    }

    /// Off, no AI hears of it, even one that guesses its name. On, it is a line in the list, and
    /// the whole guide once the conversation calls for it or the AI asks.
    #[test]
    fn an_extra_guide_is_there_only_while_its_feature_is_on() {
        let data = crate::test_support::temp("guides-extra");
        let sample = Guide::Extra(EXTRA.iter().position(|extra| extra.name == "sample").unwrap());
        let plain = [said("human", "Fix the pager")];
        let about = [said("human", "Draw two samovars, please"), said("claude", "Done."), said("human", "Thanks")];
        let given = |events: &[Event]| Guides::for_conversation(events).with_extras(&data.0, events, false);
        assert!(!given(&about).has(sample) && !given(&about).index(|_| true).contains("- sample: "));
        assert_eq!(given(&plain).with_asked_for("GUIDE: sample"), None);

        crate::features::set(&data.0, crate::test_support::SAMPLE, true).unwrap();
        assert!(!given(&plain).has(sample) && given(&plain).index(|_| true).contains("\n- sample: "));
        assert!(!given(&plain).index(|guide| guide != sample).contains("- sample: "), "not where it cannot be used");
        assert!(given(&plain).with_asked_for("GUIDE: sample").unwrap().has(sample));
        assert!(given(&about).has(sample) && !given(&about).index(|_| true).contains("- sample: "));
        for text in ["The tea urn leaks", "```sample\nx\n```"] {
            assert!(given(&[said("human", text)]).has(sample), "{text}");
        }
        assert!(!given(&[said("claude", "A samovar is a tea urn.")]).has(sample), "an AI's own words do not count");
        assert!(!given(&[said("human", "samovarish")]).has(sample));
        assert!(Guides::all().with_extras(&data.0, &plain, true).has(sample));
    }
}
