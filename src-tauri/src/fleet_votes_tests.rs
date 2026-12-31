use super::*;
use crate::test_support::temp_engine;

thread_local! {
    /// The engine that packets reach in a test. The one of the process belongs to the window.
    pub(super) static HERE: std::cell::RefCell<Option<Arc<Engine>>> = const { std::cell::RefCell::new(None) };
}

fn voters(names: &[&str]) -> Vec<Voter> {
    names.iter().map(|name| Voter { node: format!("node-{name}"), name: name.to_string() }).collect()
}

fn vote(names: &[&str]) -> Vote {
    Vote {
        id: "v".into(), question: "Which?".into(), options: vec!["One".into(), "Two".into(), "Three".into()], asked_at: 0, closes_at: 1_000,
        asked: voters(names), ballots: vec![], conversation: None, told: false,
    }
}

fn ballot(name: &str, choice: Option<usize>, at: u64) -> Ballot {
    Ballot { node: format!("node-{name}"), agent: "gpt".into(), choice, why: String::new(), at }
}

#[test]
fn more_than_half_of_everyone_asked_decides() {
    let mut four = vote(&["a", "b", "c", "d"]);
    assert_eq!(four.outcome(1), Outcome::Open);
    four.take(ballot("a", Some(1), 2));
    four.take(ballot("b", Some(1), 2));
    assert_eq!(four.outcome(3), Outcome::Open, "two of four are not more than half");
    assert_eq!(four.outcome(1_000), Outcome::Undecided, "nor when the time is up, though all who replied agree");
    let mut agreed = four.clone();
    agreed.take(ballot("c", Some(1), 3));
    assert_eq!(agreed.outcome(4), Outcome::Decided { choice: 1, votes: 3 });
    assert_eq!(agreed.outcome(5_000), Outcome::Decided { choice: 1, votes: 3 });
    // It ends early when nothing can win any more.
    four.take(ballot("c", None, 3));
    assert_eq!(four.outcome(4), Outcome::Open);
    four.take(ballot("d", Some(0), 3));
    assert_eq!(four.outcome(4), Outcome::Undecided);
}

#[test]
fn a_computer_has_one_ballot_and_only_if_it_was_asked() {
    let mut two = vote(&["a", "b"]);
    assert!(two.take(ballot("a", Some(0), 1)));
    assert!(!two.take(ballot("a", Some(1), 2)), "a second ballot");
    assert!(!two.take(ballot("stranger", Some(0), 2)));
    assert!(!two.take(ballot("b", Some(3), 2)), "an answer that was not offered");
    assert!(!two.take(ballot("b", Some(0), 1_000)), "after the end");
    assert_eq!(two.ballots.len(), 1);
}

#[test]
fn a_ballot_is_one_clear_number() {
    assert_eq!(ballot_in("VOTE: 2\nWHY: It is simpler.", 3), (Some(1), "It is simpler".into()));
    assert_eq!(ballot_in("**Vote: 1**\n**Why:** Fewer parts", 3), (Some(0), "Fewer parts".into()));
    assert_eq!(ballot_in("VOTE: NONE\nWHY: Not enough is known", 3), (None, "Not enough is known".into()));
    for unclear in ["VOTE: 4", "VOTE: 0", "VOTE: 1 or 2", "I like 2", "VOTE: 1\nVOTE: 2", ""] {
        assert_eq!(ballot_in(unclear, 3).0, None, "{unclear}");
    }
    assert_eq!(ballot_in("I like 2", 3).1, "It gave no clear ballot.");
}

#[test]
fn a_question_is_checked_on_both_ends() {
    let words = |list: &[&str]| list.iter().map(|word| word.to_string()).collect::<Vec<_>>();
    assert!(checked(" ", &words(&["a", "b"])).is_err());
    assert!(checked("Q", &words(&["a", " "])).is_err());
    assert!(checked("Q", &words(&["Yes", "yes"])).is_err());
    let (question, options) = checked("Which\none?\u{7}", &words(&["a", &"b".repeat(900)])).unwrap();
    assert_eq!((question.as_str(), options[1].len()), ("Which one?", OPTION));
}

#[tokio::test]
async fn a_vote_runs_from_the_question_to_the_note() {
    let (asker, other) = (temp_engine(r#"{"members":["gpt"]}"#), temp_engine(r#"{"members":["claude"]}"#));
    let (here, there) = (&asker.engine, &other.engine);
    let conversation = here.store.create("Plans").unwrap().id;
    let now = crate::store::now_ms();
    let options = vec!["Ship it".to_string(), "Wait".to_string()];
    let begin_vote = || begin(here, "Ship today?", &options, voters(&["here", "there"]), Some(conversation.clone()), now);
    assert!(begin_vote().is_err(), "the switch is off");
    crate::features::set(&here.data, SWITCH, true).unwrap();
    let vote = begin_vote().unwrap();
    let ask = || Wire::Ask { vote: vote.id.clone(), question: vote.question.clone(), options: vote.options.clone(), asked_at: vote.asked_at, closes_at: vote.closes_at };

    // The other computer has to have agreed to votes, and the question has to be new.
    assert!(heard(there, "node-here", ask(), now).is_none());
    crate::features::set(&there.data, SWITCH, true).unwrap();
    assert!(heard(there, "node-here", ask(), now + LATE_MS + 1).is_none());
    let (question, choices, id, closes) = heard(there, "node-here", ask(), now + 50).unwrap();
    assert_eq!((question.as_str(), choices.len(), id.as_str(), closes), ("Ship today?", 2, vote.id.as_str(), now + 50 + OPEN_FOR_MS));

    // A ballot travels back and is counted once, whoever claims to send it.
    let answer = |choice| Wire::Ballot { vote: id.clone(), agent: "claude".into(), choice, why: "Tests\nare green".into() };
    assert!(heard(here, "node-stranger", answer(Some(1)), now + 60).is_none());
    heard(here, "node-there", answer(Some(0)), now + 70);
    heard(here, "node-there", answer(Some(1)), now + 80);
    let saved = |engine: &Arc<Engine>| crate::saved::read_to_show::<Vec<Vote>>(&engine.data.join(FILE));
    assert_eq!(saved(here)[0].ballots, [Ballot { node: "node-there".into(), agent: "claude".into(), choice: Some(0), why: "Tests are green".into(), at: now + 70 }]);
    assert!(asker.texts(&conversation).is_empty(), "nothing is said before it is decided");
    count(here, &vote.id, ballot("here", Some(0), now + 90));
    tell(here);
    let told = asker.texts(&conversation);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("2 of 2 chose \"Ship it\"") && told[0].contains("here"), "{}", told[0]);
    assert!(asker.ui.signals().iter().any(|(topic, _)| topic == "fleet-votes/changed"));
}

#[tokio::test]
async fn an_interrupted_vote_ends_by_itself_and_names_who_was_missing() {
    let bench = temp_engine("");
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    let conversation = bench.engine.store.create("Plans").unwrap().id;
    let long_ago = crate::store::now_ms() - OPEN_FOR_MS - 1;
    begin(&bench.engine, "Which?", &["a".into(), "b".into()], voters(&["one", "two"]), Some(conversation.clone()), long_ago).unwrap();
    step(&bench.engine, true);
    step(&bench.engine, false);
    let told = bench.texts(&conversation);
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("No answer was chosen") && told[0].contains("No ballot came from one, two."), "{}", told[0]);
}

#[tokio::test]
async fn the_ai_that_votes_gets_the_question_and_nothing_else() {
    let bench = temp_engine("");
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    let options = ["Left".to_string(), "Right".to_string()];
    let closes = crate::store::now_ms() + 60_000;
    let none = cast(&bench.engine, "me", "Where?", &options, crate::store::now_ms() + 100, |_, _, _, _| async { panic!("too late to ask") }).await;
    assert_eq!(none.choice, None);
    // Which AIs are installed differs between machines, so both ends are right: a ballot or a reason.
    let cast_one = cast(&bench.engine, "me", "Where?", &options, closes, |_, system, prompt, limit| async move {
        assert!(system.contains("no tools") && prompt.contains("Where?") && prompt.contains("2. Right"));
        assert!(limit < Duration::from_secs(60));
        Ok("VOTE: 2\nWHY: Room".into())
    }).await;
    match voter(&bench.engine) {
        Some(agent) => assert_eq!((cast_one.choice, cast_one.agent.as_str()), (Some(1), agent.id)),
        None => assert!(cast_one.choice.is_none() && cast_one.why.contains("No AI")),
    }
    crate::features::set(&bench.engine.data, SWITCH, false).unwrap();
    let off = cast(&bench.engine, "me", "Where?", &options, closes, |_, _, _, _| async { panic!("the switch is off") }).await;
    assert!(off.why.contains("turned off"));
}

#[test]
fn a_linked_computer_cannot_line_up_votes_without_end() {
    let waiting = AtomicUsize::new(0);
    let mut places: Vec<_> = (0..MOST_WAITING).map(|_| Place::take(&waiting).unwrap()).collect();
    assert!(Place::take(&waiting).is_none());
    places.pop();
    assert!(Place::take(&waiting).is_some());
}

/// A packet that the link hands to `peer_sync` reaches the vote it belongs to, once.
#[tokio::test]
async fn a_ballot_from_the_link_reaches_its_vote() {
    let bench = temp_engine("");
    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    HERE.with(|here| *here.borrow_mut() = Some(bench.engine.clone()));
    let vote = begin(&bench.engine, "Ship?", &["Yes".into(), "No".into()], voters(&["here", "there"]), None, crate::store::now_ms()).unwrap();
    let dir = crate::test_support::temp("vote-packets");
    let sync = crate::peer_sync::Sync::new(Arc::new(crate::store::Store::new(dir.0.join("conversations")).unwrap()), &dir.0);
    let wire = Wire::Ballot { vote: vote.id.clone(), agent: "claude".into(), choice: Some(1), why: "Not yet.".into() };
    let packet = PeerPacket {
        version: 1, id: "ballot-1".into(), node_id: "node-there".into(), timestamp_ms: crate::store::now_ms(), kind: PacketKind::Chat, seq: 0,
        payload: envelope(&wire).unwrap(), payload_sha256: String::new(), mac: String::new(),
    };
    assert!(sync.file(&packet, "Other computer").unwrap().is_none(), "it is no message of a conversation");
    let saved: Vec<Vote> = crate::saved::read_to_show(&bench.engine.data.join(FILE));
    assert_eq!(saved[0].ballots.iter().map(|one| (one.node.as_str(), one.choice)).collect::<Vec<_>>(), [("node-there", Some(1))]);
    assert!(sync.file(&packet, "Other computer").unwrap().is_none());
    HERE.with(|here| here.borrow_mut().take());
}

/// Two linked computers over real, sealed connections on this machine: the heartbeat tells that the
/// other one votes, and question and ballot cross the link. `received` is what each end got.
pub(crate) fn over_a_link(ask_through: &crate::link::Link, answer_through: &crate::link::Link, wait: impl Fn(&str) -> PeerPacket) {
    let (asker, other) = (temp_engine(""), temp_engine(""));
    for bench in [&asker, &other] { crate::features::set(&bench.engine.data, SWITCH, true).unwrap(); }
    let (here, there) = (ask_through.node_id(), answer_through.node_id());
    let now = crate::store::now_ms();
    let asked = vec![Voter { node: here.clone(), name: "here".into() }, Voter { node: there.clone(), name: "there".into() }];
    let vote = begin(&asker.engine, "Ship?", &["Yes".into(), "No".into()], asked, None, now).unwrap();
    let ask = Wire::Ask { vote: vote.id.clone(), question: vote.question.clone(), options: vote.options.clone(), asked_at: vote.asked_at, closes_at: vote.closes_at };
    ask_through.send_connected_to(&there, PacketKind::Chat, envelope(&ask).unwrap()).unwrap();
    let packet = wait("there");
    assert_eq!((packet.node_id.as_str(), packet.payload["kind"].as_str()), (here.as_str(), Some(KIND)));
    let wire = serde_json::from_str(packet.payload["text"].as_str().unwrap()).unwrap();
    let (.., id, _) = heard(&other.engine, &packet.node_id, wire, crate::store::now_ms()).expect("a question for this computer");
    let ballot = Wire::Ballot { vote: id, agent: "claude".into(), choice: Some(0), why: "It is ready.".into() };
    answer_through.send_connected_to(&here, PacketKind::Chat, envelope(&ballot).unwrap()).unwrap();
    let packet = wait("here");
    let wire = serde_json::from_str(packet.payload["text"].as_str().unwrap()).unwrap();
    heard(&asker.engine, &packet.node_id, wire, crate::store::now_ms());
    count(&asker.engine, &vote.id, Ballot { node: here, agent: "gpt".into(), choice: Some(0), why: String::new(), at: crate::store::now_ms() });
    let saved: Vec<Vote> = crate::saved::read_to_show(&asker.engine.data.join(FILE));
    assert_eq!(saved[0].outcome(crate::store::now_ms()), Outcome::Decided { choice: 0, votes: 2 });
}
