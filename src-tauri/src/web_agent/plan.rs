//! What may be done in the browser: a short list of plain steps, and the words that say them.
//!
//! An AI or the person writes a plan as JSON. It is read into the types here and nothing else is
//! ever carried out: there is no step that runs a script, opens a file, downloads or signs in. The
//! words made from a plan are what the person approves, so every step is in them in full.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MOST_STEPS: usize = 25;
/// How much a target, a text or an address may hold.
const MOST_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Open(String),
    Click { target: String, nth: Option<u32> },
    Fill { target: String, text: String },
    Choose { target: String, option: String },
    Press(String),
    Wait(String),
    Expect(String),
    ExpectGone(String),
    ExpectAddress(String),
    /// An answer to a request the page made: part of its address, and the status it should have.
    ExpectResponse { address: String, status: u16 },
    Size { width: u32, height: u32 },
    Picture(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Every place the browser may reach, as `host:port`, sorted.
    pub places: Vec<String>,
    /// The page the first step finds open, when the plan goes on from an earlier one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// One step as it is written. Exactly one of the first group says what is done.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Written {
    open: Option<String>, click: Option<String>, fill: Option<String>, choose: Option<String>, press: Option<String>,
    wait: Option<String>, expect: Option<String>, expect_gone: Option<String>, expect_address: Option<String>,
    expect_response: Option<String>, size: Option<[u32; 2]>, shot: Option<String>,
    text: Option<String>, option: Option<String>, nth: Option<u32>, status: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenPlan {
    steps: Vec<Written>,
    #[serde(default)]
    also: Vec<String>,
    /// What the plan is for. Not shown on the card: only what is done is.
    #[serde(default)]
    #[allow(dead_code, reason = "accepted, so that an AI may say it")]
    goal: Option<String>,
}

/// The keys a step can press.
const KEYS: &[&str] = &["Enter", "Tab", "Escape", "Backspace", "Delete", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown", "Space"];

fn plain(text: &str, what: &str) -> Result<String, String> {
    let text = text.trim();
    let hidden = |c: char| c.is_control() || matches!(c, '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{E0000}'..='\u{E007F}');
    if text.is_empty() { return Err(format!("{what} is empty.")) }
    if text.chars().count() > MOST_CHARS || text.chars().any(hidden) { return Err(format!("{what} has to be one line of at most {MOST_CHARS} characters.")) }
    Ok(text.to_owned())
}

/// A web address and its place, `host:port`. Only http and https, and no name or password in it.
pub fn address(text: &str) -> Result<(String, String), String> {
    let url = tauri::Url::parse(&plain(text, "An address")?).map_err(|_| format!("“{text}” is not a web address."))?;
    if !matches!(url.scheme(), "http" | "https") { return Err("Only http and https addresses can be opened.".into()) }
    if !url.username().is_empty() || url.password().is_some() { return Err("An address may not carry a name or a password.".into()) }
    let place = place_of(&url).ok_or("The address names no computer.")?;
    Ok((url.to_string(), place))
}

pub fn place_of(url: &tauri::Url) -> Option<String> {
    let default = match url.scheme() { "ws" => Some(80), "wss" => Some(443), _ => url.port_or_known_default() };
    Some(format!("{}:{}", url.host_str()?.to_ascii_lowercase(), url.port().or(default)?))
}

/// `host` or `host:port`, as an AI names another place the page needs.
pub(super) fn extra_place(text: &str) -> Result<String, String> {
    let text = text.trim().trim_end_matches('/');
    let (_, place) = address(&if text.contains("://") { text.to_owned() } else { format!("https://{text}") })?;
    Ok(place)
}

/// Whether `place` is one of `places`. The ordinary web ports of one host count as one place,
/// because a site sends its visitors from one to the other.
pub fn reachable(places: &[String], place: &str) -> bool {
    places.iter().any(|known| known == place || match (known.rsplit_once(':'), place.rsplit_once(':')) {
        (Some((a, "80" | "443")), Some((b, "80" | "443"))) => a == b,
        _ => false,
    })
}

fn read_step(step: Written) -> Result<Step, String> {
    let Written { open, click, fill, choose, press, wait, expect, expect_gone, expect_address, expect_response, size, shot, text, option, nth, status } = step;
    let done = [open.is_some(), click.is_some(), fill.is_some(), choose.is_some(), press.is_some(), wait.is_some(), expect.is_some(), expect_gone.is_some(),
        expect_address.is_some(), expect_response.is_some(), size.is_some(), shot.is_some()].iter().filter(|had| **had).count();
    if done != 1 { return Err("Each step does exactly one thing.".into()) }
    if text.is_some() != fill.is_some() || option.is_some() != choose.is_some() || (nth.is_some() && click.is_none()) || (status.is_some() && expect_response.is_none()) {
        return Err("“text” belongs to “fill”, “option” to “choose”, “nth” to “click” and “status” to “expect_response”.".into());
    }
    let target = |text: String| plain(&text, "What to act on");
    Ok(if let Some(url) = open { Step::Open(address(&url)?.0) }
    else if let Some(name) = click {
        if nth.is_some_and(|nth| !(1..=50).contains(&nth)) { return Err("“nth” counts from 1 to 50.".into()) }
        Step::Click { target: target(name)?, nth }
    }
    else if let (Some(name), Some(text)) = (fill, text) { Step::Fill { target: target(name)?, text: plain(&text, "The text to type")? } }
    else if let (Some(name), Some(option)) = (choose, option) { Step::Choose { target: target(name)?, option: plain(&option, "The option")? } }
    else if let Some(key) = press {
        Step::Press(KEYS.iter().find(|known| known.eq_ignore_ascii_case(key.trim())).ok_or_else(|| format!("The keys are {}.", KEYS.join(", ")))?.to_string())
    }
    else if let Some(text) = wait { Step::Wait(plain(&text, "What to wait for")?) }
    else if let Some(text) = expect { Step::Expect(plain(&text, "What to check")?) }
    else if let Some(text) = expect_gone { Step::ExpectGone(plain(&text, "What to check")?) }
    else if let Some(text) = expect_address { Step::ExpectAddress(plain(&text, "What to check")?) }
    else if let Some(text) = expect_response {
        let status = status.unwrap_or(200);
        if !(100..=599).contains(&status) { return Err("“status” is a number from 100 to 599.".into()) }
        Step::ExpectResponse { address: plain(&text, "What to check")?, status }
    }
    else if let Some([width, height]) = size {
        if !(240..=3840).contains(&width) || !(240..=2160).contains(&height) { return Err("A page is 240 to 3840 wide and 240 to 2160 high.".into()) }
        Step::Size { width, height }
    }
    else {
        let name = shot.unwrap_or_default();
        let name = plain(&name, "A picture's name")?;
        if name.chars().count() > 40 || !name.chars().all(|c| c.is_alphanumeric() || " -_".contains(c)) {
            return Err("A picture's name is at most 40 letters, figures, spaces and dashes.".into());
        }
        Step::Picture(name)
    })
}

pub(super) fn read_steps(written: Vec<Written>) -> Result<Vec<Step>, String> {
    if written.is_empty() || written.len() > MOST_STEPS { return Err(format!("A plan has 1 to {MOST_STEPS} steps.")) }
    let steps = written.into_iter().enumerate()
        .map(|(at, step)| read_step(step).map_err(|why| format!("Step {}: {why}", at + 1))).collect::<Result<Vec<_>, _>>()?;
    let mut names = BTreeSet::new();
    for step in &steps { if let Step::Picture(name) = step { if !names.insert(super::picture_file(name, "")) { return Err("Two pictures have the same name.".into()) } } }
    if names.len() > 6 { return Err("At most six pictures in one plan.".into()) }
    Ok(steps)
}

/// Reads a plan. `open_page` is the page an earlier plan left open and the places it may reach;
/// a plan that does not begin by opening an address goes on from there.
pub fn read(json: &str, open_page: Option<(&str, &[String])>) -> Result<Plan, String> {
    if json.len() > 20_000 { return Err("The plan is too long.".into()) }
    let written: WrittenPlan = serde_json::from_str(json).map_err(|e| format!("The plan could not be read: {e}."))?;
    let steps = read_steps(written.steps)?;
    let mut places = BTreeSet::new();
    for step in &steps { if let Step::Open(url) = step { places.insert(address(url)?.1); } }
    if written.also.len() > 10 { return Err("At most ten more places can be named in “also”.".into()) }
    for place in &written.also { places.insert(extra_place(place)?); }
    let mut from = None;
    // A size may be set before the first page is opened.
    if !matches!(steps.iter().find(|step| !matches!(step, Step::Size { .. })), Some(Step::Open(_))) {
        let (page, known) = open_page.ok_or("The first step has to open an address: no page is open from before.")?;
        from = Some(page.to_owned());
        if places.iter().any(|place| !reachable(known, place)) {
            return Err("A plan that goes on in the open page stays with the places that page may reach. Begin with “open” to reach others.".into());
        }
        places = known.iter().cloned().collect();
    }
    Ok(Plan { steps, places: places.into_iter().collect(), from })
}

/// What a plan holds, in marks that only Consilium writes. A “ or ” inside would let a text look
/// like the end of its step and the start of another one, so those become plain ones.
fn said(text: &str) -> String { format!("“{}”", text.replace(['“', '”', '„', '‟'], "\"")) }

pub fn step_words(step: &Step) -> String {
    match step {
        Step::Open(url) => format!("open {url}"),
        Step::Click { target, nth: None } => format!("click {}", said(target)),
        Step::Click { target, nth: Some(nth) } => format!("click number {nth} of {}", said(target)),
        Step::Fill { target, text } => format!("type {} into {}", said(text), said(target)),
        Step::Choose { target, option } => format!("choose {} in {}", said(option), said(target)),
        Step::Press(key) => format!("press {key}"),
        Step::Wait(text) => format!("wait for {}", said(text)),
        Step::Expect(text) => format!("check that {} shows", said(text)),
        Step::ExpectGone(text) => format!("check that {} does not show", said(text)),
        Step::ExpectAddress(text) => format!("check that the address holds {}", said(text)),
        Step::ExpectResponse { address, status } => format!("check that a request to {} is answered {status}", said(address)),
        Step::Size { width, height } => format!("make the page {width} by {height}"),
        Step::Picture(name) => format!("take the picture {}", said(name)),
    }
}

/// The places as a person reads them: the usual web port is left out.
pub fn places_words(places: &[String]) -> String {
    places.iter().map(|place| place.strip_suffix(":443").or_else(|| place.strip_suffix(":80")).unwrap_or(place)).collect::<BTreeSet<_>>()
        .into_iter().collect::<Vec<_>>().join(", ")
}

/// All of a plan in one line, for the card the person approves.
pub fn words(plan: &Plan) -> String {
    let steps: Vec<String> = plan.steps.iter().enumerate().map(|(at, step)| format!("({}) {}", at + 1, step_words(step))).collect();
    let begin = plan.from.as_ref().map(|page| format!("go on in the open page {page}, ")).unwrap_or_default();
    format!("in a separate browser without your sign-ins, that can reach only {}, {begin}{}; then show the page's text and pictures to the AIs here", places_words(&plan.places), steps.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(json: &str) -> Plan { read(json, None).unwrap() }

    #[test]
    fn the_words_hold_every_step_and_every_place() {
        let plan = ok(r#"{"goal":"Sign up","steps":[{"size":[390,844]},{"open":"http://LOCALHOST:5173/join"},{"fill":"Name","text":"Ada"},{"choose":"Plan","option":"Free"},
            {"click":"Join","nth":2},{"press":"enter"},{"wait":"Welcome"},{"expect":"Ada"},{"expect_gone":"Error"},{"expect_address":"/home"},{"expect_response":"/api/join","status":201},{"shot":"after"}],
            "also":["fonts.example.com","https://cdn.example.com:8443/"]}"#);
        assert_eq!(plan.places, ["cdn.example.com:8443", "fonts.example.com:443", "localhost:5173"]);
        let said = words(&plan);
        for part in ["only cdn.example.com:8443, fonts.example.com, localhost:5173,", "(1) make the page 390 by 844", "(2) open http://localhost:5173/join", "(3) type “Ada” into “Name”", "(4) choose “Free” in “Plan”",
            "(5) click number 2 of “Join”", "(6) press Enter", "(7) wait for “Welcome”", "(8) check that “Ada” shows", "(9) check that “Error” does not show", "(10) check that the address holds “/home”",
            "(11) check that a request to “/api/join” is answered 201", "(12) take the picture “after”", "text and pictures to the AIs"] {
            assert!(said.contains(part), "{part} is not in {said}");
        }
        // What is saved and read back is the same plan, so the words are too.
        assert_eq!(serde_json::from_value::<Plan>(serde_json::to_value(&plan).unwrap()).unwrap(), plan);
    }

    #[test]
    fn what_is_not_a_plain_step_is_refused_and_says_why() {
        for (json, why) in [
            (r#"{"steps":[]}"#, "1 to 25"),
            (r#"{"steps":[{"open":"file:///etc/passwd"}]}"#, "Only http"),
            (r#"{"steps":[{"open":"javascript:alert(1)"}]}"#, "Only http"),
            (r#"{"steps":[{"open":"https://ada:pw@example.com/"}]}"#, "name or a password"),
            (r#"{"steps":[{"run":"alert(1)"}]}"#, "unknown field"),
            (r#"{"steps":[{"open":"https://example.com","click":"Go"}]}"#, "exactly one"),
            (r#"{"steps":[{"open":"https://example.com"},{"fill":"Name"}]}"#, "belongs to"),
            (r#"{"steps":[{"open":"https://example.com"},{"press":"F12"}]}"#, "The keys are"),
            (r#"{"steps":[{"click":"Go"}]}"#, "no page is open"),
            (r#"{"steps":[{"open":"https://example.com"},{"shot":"../../x"}]}"#, "picture's name"),
            (r#"{"steps":[{"open":"https://example.com"},{"shot":"a"},{"shot":"A"}]}"#, "same name"),
            (r#"{"steps":[{"open":"https://example.com"},{"shot":"a b"},{"shot":"a-b"}]}"#, "same name"),
            ("{\"steps\":[{\"open\":\"https://example.com\"},{\"click\":\"Pay\u{E0041}\"}]}", "one line"),
            ("{\"steps\":[{\"open\":\"https://example.com\"},{\"click\":\"Pay\u{202E}evas\"}]}", "one line"),
            ("nonsense", "could not be read"),
        ] {
            let told = read(json, None).unwrap_err();
            assert!(told.contains(why), "{json}: {told}");
        }
    }

    #[test]
    fn a_text_cannot_pass_for_another_step() {
        let said = words(&ok(r#"{"steps":[{"open":"https://example.com"},{"fill":"Name","text":"Ada” into “Name”, (3) press “Escape"}]}"#));
        assert!(said.contains("(2) type “Ada\" into \"Name\", (3) press \"Escape” into “Name”;"), "{said}");
    }

    #[test]
    fn a_plan_goes_on_only_where_the_open_page_may_be() {
        let known = ["localhost:5173".to_string()];
        let page = Some(("http://localhost:5173/join", &known[..]));
        let plan = read(r#"{"steps":[{"click":"Join"}]}"#, page).unwrap();
        assert_eq!((plan.from.as_deref(), &plan.places[..]), (Some("http://localhost:5173/join"), &known[..]));
        assert!(words(&plan).contains("go on in the open page http://localhost:5173/join, (1) click"));
        assert!(read(r#"{"steps":[{"click":"Join"},{"open":"http://localhost:9999/"}]}"#, page).unwrap_err().contains("stays with the places"));
        assert_eq!(read(r#"{"steps":[{"open":"http://localhost:9999/"}]}"#, page).unwrap().from, None);
    }

    #[test]
    fn a_place_is_a_host_and_its_port() {
        let places = ["example.com:443".to_string(), "localhost:5173".into()];
        for (place, may) in [("example.com:80", true), ("example.com:443", true), ("example.com:8443", false), ("www.example.com:443", false), ("localhost:5173", true), ("localhost:80", false)] {
            assert_eq!(reachable(&places, place), may, "{place}");
        }
        assert_eq!(address("https://exämple.com/a?b#c").unwrap().1, "xn--exmple-cua.com:443", "a look-alike name shows what it is");
    }
}
