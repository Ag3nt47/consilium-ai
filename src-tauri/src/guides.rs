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
pub struct Guides(Vec<Guide>);

impl Guides {
    /// Every one of them, as before there was a choice.
    pub fn all() -> Self {
        Self(ENTRIES.iter().map(|entry| entry.guide).collect())
    }

    /// Those this conversation has called for so far.
    pub fn for_conversation(events: &[Event]) -> Self {
        let mut found = Self(Vec::new());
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

    pub fn has(&self, guide: Guide) -> bool {
        self.0.contains(&guide)
    }

    /// These and what `reply` asks for, or None when it asks for nothing this AI does not have.
    pub fn with_asked_for(&self, reply: &str) -> Option<Self> {
        let mut more = self.clone();
        for guide in asked_for(reply) {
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
        let more: Vec<String> = ENTRIES.iter()
            .filter(|entry| !self.has(entry.guide) && offered(entry.guide))
            .map(|entry| format!("\n- {}: {}", entry.name, entry.offers))
            .collect();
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

fn guide_line(line: &str) -> Option<Vec<Guide>> {
    let names = line.trim().trim_matches('`').strip_prefix("GUIDE:")?;
    let guides: Vec<Guide> = names.split([',', ' ']).map(|name| name.trim_matches(['`', '.', '<', '>']).to_ascii_lowercase())
        .filter_map(|name| ENTRIES.iter().find(|entry| entry.name == name).map(|entry| entry.guide)).collect();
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
        assert_eq!(Guides::for_conversation(&[said("claude", "The chart library is unused.")]), Guides(vec![]));
    }

    #[test]
    fn any_guide_can_be_asked_for_and_the_asking_is_not_shown() {
        let none = Guides(vec![]);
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
        let list = Guides(vec![Guide::Cards]).index(|guide| guide != Guide::Scenes);
        assert!(list.contains("\n- 3d: ") && list.contains("\n- files: ") && !list.contains("\n- cards: ") && !list.contains("Aurelia"));
        assert!(Guides(vec![]).index(|_| true).len() < 1_500, "the list must stay far shorter than the guides");
    }
}
