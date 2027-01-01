use super::*;

fn ai(id: &str) -> Ai {
    Ai { id: id.into(), name: id.to_uppercase() }
}

fn names(down: &Option<Down>) -> Vec<&str> {
    down.iter().flat_map(|down| down.ais.iter().map(|ai| ai.id.as_str())).collect()
}

#[test]
fn it_is_reported_after_a_second_refused_look_and_never_for_a_slow_one() {
    let mut watch = Watch::default();
    let on = [ai("qwen")];
    watch.look(&on, vec![], Reach::Unsure, true, 1);
    watch.look(&on, vec![], Reach::Unsure, true, 2);
    assert_eq!(watch.shown(), None, "busy is not down");
    watch.look(&on, vec![], Reach::Refused, true, 3);
    assert!(watch.shown().is_none() && watch.unsettled(), "an update restarts it in a moment");
    watch.look(&on, vec![], Reach::Up, true, 4);
    watch.look(&on, vec![], Reach::Refused, true, 5);
    assert_eq!(watch.shown(), None, "the count starts again");
    watch.look(&on, vec![], Reach::Refused, false, 6);
    let down = watch.shown().unwrap();
    assert_eq!((down.since, down.installed, down.running), (6, false, false));
    watch.look(&on, vec![], Reach::Refused, false, 9);
    assert_eq!(watch.shown().unwrap().since, 6, "one stop is one question");
    watch.look(&on, vec![], Reach::Up, true, 10);
    assert_eq!(watch.shown(), None);
}

#[test]
fn a_server_consilium_started_is_missed_at_once_and_its_ais_are_remembered() {
    let mut watch = Watch::default();
    watch.look(&[], vec![ai("qwen"), ai("phi")], Reach::Refused, true, 1);
    assert_eq!(names(&watch.shown()), ["qwen", "phi"]);
    // The person started Ollama themselves: the AIs are still off, so there is still a question.
    watch.look(&[], vec![], Reach::Up, true, 2);
    assert!(watch.shown().unwrap().running);
    watch.look(&[ai("qwen")], vec![], Reach::Up, true, 3);
    assert_eq!(names(&watch.shown()), ["phi"], "one was switched on by hand");
    watch.look(&[ai("qwen"), ai("phi")], vec![], Reach::Up, true, 4);
    assert_eq!(watch.shown(), None);
}

#[test]
fn a_closed_card_stays_closed_until_ollama_has_been_up_again() {
    let mut watch = Watch::default();
    let on = [ai("qwen")];
    for now in 1..=2 { watch.look(&on, vec![], Reach::Refused, true, now); }
    watch.closed = true;
    watch.look(&on, vec![], Reach::Refused, true, 3);
    assert_eq!(watch.shown(), None);
    watch.look(&on, vec![], Reach::Up, true, 4);
    for now in 5..=6 { watch.look(&on, vec![], Reach::Refused, true, now); }
    assert!(watch.shown().is_some(), "a new stop is a new question");
    watch.look(&[], vec![], Reach::Unsure, true, 7);
    assert_eq!(watch.shown(), None, "nothing needs it once its AIs are off");
}

#[test]
fn a_restart_that_fails_keeps_the_question_for_the_ais_that_are_still_off() {
    let mut watch = Watch::default();
    let on = [ai("qwen"), ai("phi")];
    for now in 1..=2 { watch.look(&on, vec![], Reach::Refused, true, now); }
    // While it is carried out both are off for a while, and a look in the middle changes nothing.
    watch.busy = true;
    watch.look(&[], vec![], Reach::Refused, true, 3);
    assert_eq!(names(&watch.shown()), ["qwen", "phi"]);
    watch.settle(vec![ai("phi")]);
    watch.look(&[ai("qwen")], vec![], Reach::Up, true, 4);
    let down = watch.shown().unwrap();
    assert_eq!((names(&Some(down.clone())), down.since, down.running), (vec!["phi"], 2, true));
    watch.busy = true;
    watch.settle(vec![]);
    watch.look(&on, vec![], Reach::Up, true, 5);
    assert_eq!(watch.shown(), None);
}

#[tokio::test]
async fn a_closed_port_is_refused_and_a_silent_one_is_not() {
    // A bound socket is not a stopped server. In particular, macOS may silently
    // drop its SYNs. Close a real listener and verify the fixture before testing
    // how the HTTP probe classifies that condition.
    let closed = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            drop(listener);
            // Windows takes about two seconds to return ConnectionRefused on loopback.
            let check = tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(address)).await;
            if matches!(check, Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused) {
                break address;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }).await.expect("the OS never returned a loopback connection refusal");
    assert_eq!(reach(&format!("http://{closed}/v1"), Duration::from_secs(5)).await, Reach::Refused);
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    assert_eq!(reach(&format!("http://127.0.0.1:{port}/v1/"), Duration::from_millis(300)).await, Reach::Unsure);
}

#[test]
fn only_ollamas_own_address_on_this_computer_counts() {
    for here in ["http://127.0.0.1:11434/v1", "http://localhost:11434", "http://[::1]:11434/v1/"] {
        assert!(is_ollama_here(here), "{here}");
    }
    for elsewhere in ["http://192.168.1.5:11434/v1", "http://127.0.0.1:1234/v1", "https://localhost.example.com:11434", "nonsense"] {
        assert!(!is_ollama_here(elsewhere), "{elsewhere}");
    }
}

#[test]
fn troubleshooting_names_the_cause_it_found() {
    let found = crate::local_health::Findings {
        model: "qwen2.5:7b".into(), program_found: Some(true), available_mb: 9000, total_mb: 16000, free_disk_mb: 90_000, ..Default::default()
    };
    let log = errors_in("time=1 level=INFO msg=ok\nError: listen tcp 127.0.0.1:11434: bind: address already in use\n");
    assert_eq!(log.len(), 1);
    let steps = explain(&found, log, "linux").steps;
    assert!(steps[0].contains("Another program was using port 11434"), "{steps:?}");
    assert!(steps.last().unwrap().contains("Choose Restart"));
    let missing = crate::local_health::Findings { program_found: Some(false), ..found };
    let steps = explain(&missing, vec![], "windows").steps;
    assert!(steps[0].contains("winget install") && !steps.iter().any(|step| step.contains("Choose Restart")), "{steps:?}");
}

/// Needs a program named `ollama` on the search path that answers on port 11434, and that port
/// free, so it is run by hand: the server Consilium
/// started is ended from outside, the card appears, and a restart brings the AI back.
#[tokio::test]
#[ignore = "takes Ollama's real port; run alone with a stand-in `ollama` on PATH"]
async fn a_server_that_ends_is_noticed_and_can_be_started_again() {
    use std::sync::Arc;
    let home = std::env::temp_dir().join(format!("consilium-ollama-down-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    crate::apiagent::init(home.join("api-keys.json"));
    crate::customai::init(home.join("custom-ais.json"));
    let id = crate::customai::add("Stand In", "http://127.0.0.1:11434/v1", "stand-in", true).unwrap();
    let told: Arc<Mutex<Vec<Option<Down>>>> = Arc::default();
    let heard = told.clone();
    let task = tokio::spawn(run(move |down| heard.lock().unwrap().push(down)));
    let until = |what: &'static str, want: fn(Option<&Option<Down>>) -> bool| {
        let told = told.clone();
        async move {
            for _ in 0..200 {
                if want(told.lock().unwrap().last()) { return; }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            panic!("{what}: {:?}", told.lock().unwrap());
        }
    };
    let report = crate::localpower::turn_on(&id, true).await.unwrap();
    assert_eq!(report.state, "on", "{}", report.detail);
    assert_eq!(current(), None);

    let stop = std::process::Command::new("pkill").args(["-f", "stand-in-ollama"]).status().unwrap();
    assert!(stop.success());
    until("noticed", |last| matches!(last, Some(Some(down)) if down.installed && !down.running)).await;
    assert_eq!(current().unwrap().ais[0].id, id);
    let found = diagnose(&home).await.unwrap();
    assert!(found.facts.contains(&("Its server".into(), "not running".into())), "{found:?}");

    let ais = begin();
    assert_eq!(ais.len(), 1);
    let report = crate::localpower::turn_on(&id, true).await.unwrap();
    assert_eq!(report.state, "on");
    finish(Vec::new());
    until("closed", |last| matches!(last, Some(None))).await;
    assert!(crate::localpower::is_on(&id));
    crate::localpower::turn_off(&id);
    task.abort();
    std::fs::remove_dir_all(&home).ok();
}
