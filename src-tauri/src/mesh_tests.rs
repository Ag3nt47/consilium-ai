use super::*;
use crate::device_power::Supply;
use crate::test_support::temp_engine;

fn reading(on_battery: Option<bool>, percent: Option<u8>, heat: Heat) -> Reading {
    Reading { supply: Supply { battery: Some(percent.is_some()), percent, on_battery, saver: None }, heat, ..Reading::default() }
}

fn candidate(node: &str, reading: Option<Reading>, lends: bool, idle: bool, memory: u64) -> Candidate {
    Candidate { node: node.into(), word: Word { reading, lends, votes: false }, idle, free_memory_mb: Some(memory) }
}

#[test]
fn only_a_known_reason_moves_work_away() {
    let settings = Settings { battery_below: 40 };
    assert_eq!(strain(&Reading::default(), settings), None, "nothing known is no reason");
    assert_eq!(strain(&reading(Some(true), Some(41), Heat::Normal), settings), None);
    assert_eq!(strain(&reading(Some(true), Some(40), Heat::Normal), settings), Some(Why::Battery));
    assert_eq!(strain(&reading(Some(true), None, Heat::Normal), settings), Some(Why::Battery));
    assert_eq!(strain(&reading(Some(false), Some(3), Heat::Warm), settings), None, "it is charging");
    assert_eq!(strain(&reading(Some(false), None, Heat::Hot), settings), Some(Why::Heat));
    let mut saving = reading(Some(true), Some(90), Heat::Normal);
    saving.supply.saver = Some(true);
    assert_eq!(strain(&saving, settings), Some(Why::Saver));
    assert_eq!(strain(&reading(Some(true), Some(99), Heat::Normal), Settings { battery_below: 100 }), Some(Why::Battery));
}

#[test]
fn work_goes_to_a_computer_that_agreed_and_is_doing_well() {
    let settings = Settings::default();
    let well = || Some(reading(Some(false), None, Heat::Normal));
    assert!(choose(&[candidate("a", well(), false, true, 64_000)], settings).is_none(), "nobody is used without its word");
    assert!(choose(&[candidate("a", Some(reading(Some(true), Some(20), Heat::Normal)), true, true, 64_000)], settings).is_none());
    assert!(choose(&[candidate("a", Some(reading(Some(false), None, Heat::Hot)), true, true, 64_000)], settings).is_none());
    let all = [
        candidate("busy", well(), true, false, 256_000),
        candidate("battery", Some(reading(Some(true), Some(90), Heat::Normal)), true, true, 256_000),
        candidate("warm", Some(reading(Some(false), None, Heat::Warm)), true, true, 256_000),
        candidate("small", well(), true, true, 8_000),
        candidate("large", well(), true, true, 32_000),
        // It keeps its state to itself, so it comes after those known to do well.
        candidate("private", None, true, true, 512_000),
    ];
    let mut left = all.to_vec();
    let mut order = Vec::new();
    while let Some(next) = choose(&left, settings).map(|one| one.node.clone()) {
        left.retain(|one| one.node != next);
        order.push(next);
    }
    assert_eq!(order, ["large", "small", "warm", "battery", "private", "busy"]);
    let same = [candidate("b", well(), true, true, 1), candidate("a", well(), true, true, 1)];
    assert_eq!(choose(&same, settings).unwrap().node, "a", "every computer chooses the same");
}

#[test]
fn a_heartbeat_is_read_defensively_and_forgotten() {
    let node = "mesh-test-node";
    heard(node, Some(&json!({ "lends": true, "reading": { "heat": "hot", "celsius": 9_999, "cards": [] }, "later": 1 })));
    let word = word_of(node).unwrap();
    assert!(word.lends && !word.votes);
    assert_eq!(word.reading.unwrap(), Reading { heat: Heat::Hot, ..Reading::default() });
    for wrong in [json!({ "lends": "yes" }), json!(["lends"]), json!({ "reading": { "heat": "boiling" } }), Value::Null] {
        heard(node, Some(&json!({ "lends": true })));
        heard(node, Some(&wrong));
        assert!(word_of(node).is_none(), "{wrong}");
    }
    heard(node, Some(&json!({ "lends": true })));
    state().peers.get_mut(node).unwrap().1 = Instant::now() - FRESH;
    assert!(word_of(node).is_none(), "a computer that fell silent takes no work");
    heard(node, None);
}

/// The state is this process's own, so tests that change it take turns.
pub(crate) static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Makes this process say `word`, as the watcher does. Both ends of a link in a test are in it.
pub(crate) fn say(data: Option<&Path>, word: Option<Word>) {
    let mut state = state();
    (state.data, state.said) = (data.map(Path::to_path_buf), word);
}

/// What the switches mean, in the order a person would use them. One test: the state is this
/// process's own.
#[tokio::test]
async fn each_switch_gives_only_its_own_word() {
    let _one = ONE.lock().await;
    let bench = temp_engine("");
    let engine = &bench.engine;
    let set = |id: &str, on: bool| { crate::features::set(&engine.data, id, on).unwrap(); };
    step(engine, true);
    assert_eq!(heartbeat(), Value::Null, "nothing is said while every switch is off");
    assert!(!takes_work());

    set(POWER, true);
    step(engine, false);
    let said = heartbeat();
    assert!(said["reading"].is_object() && said["lends"] == false && said["votes"] == false);
    assert!(bench.ui.signals().iter().any(|(topic, _)| topic == "mesh/changed"));
    set(POWER, false);
    assert!(heartbeat().get("reading").is_none(), "off counts at once");

    set(LEND, true);
    state().reading = Some((reading(Some(false), None, Heat::Normal), Instant::now()));
    step(engine, false);
    let said = heartbeat();
    assert!(said["lends"] == true && said.get("reading").is_none(), "lending tells nothing about the battery");
    assert!(takes_work());
    state().reading = Some((reading(Some(true), Some(10), Heat::Normal), Instant::now()));
    assert!(!takes_work(), "the battery ran down after the last heartbeat");
    step(engine, false);
    assert_eq!(heartbeat()["lends"], false);
    state().reading = Some((reading(Some(false), None, Heat::Normal), Instant::now()));
    set(LEND, false);
    assert!(!takes_work());

    // This computer is strained, but nobody is linked: the answer is written here.
    set(ROUTE, true);
    state().reading = Some((reading(None, None, Heat::Hot), Instant::now()));
    step(engine, false);
    assert!(moved("qwen", "qwen3:8b", "", "", &CancellationToken::new(), Duration::from_secs(1)).await.is_none());
    set(ROUTE, false);
    step(engine, false);
    assert_eq!(heartbeat(), Value::Null);

    assert!(save_settings(engine, Settings { battery_below: 0 }).is_err());
    save_settings(engine, Settings { battery_below: 30 }).unwrap();
    assert_eq!(settings(&engine.data), Settings { battery_below: 30 });
    std::fs::write(engine.data.join(FILE), b"{\"battery_below\":").unwrap();
    assert_eq!(settings(&engine.data), Settings::default());
}

/// Only the sensor reading is synthetic. Publish the engine's actual switches and
/// let the receiver recheck them when it decides whether to take an answer.
pub(crate) fn for_paired_answer(engine: &Arc<Engine>, lending: bool) {
    let switch = if lending { LEND } else { ROUTE };
    crate::features::set(&engine.data, switch, true).unwrap();
    let heat = if lending { Heat::Normal } else { Heat::Hot };
    state().reading = Some((reading(Some(false), None, heat), Instant::now()));
    step(engine, true);
}

pub(crate) fn check_moves(node: &str) {
    let state = state();
    let moves: Vec<_> = state.moves.iter().rev().map(|m| {
        assert_eq!(m.node, node);
        assert_eq!(m.why, Why::Heat);
        m.worked
    }).collect();
    assert_eq!(moves, [Some(true), Some(false), Some(false)]);
}
