//! What linked computers say about themselves, and a vote, over real connections on this machine.

use super::tests::node;
use super::*;
use crate::device_power::{Heat, Reading};
use crate::mesh::{tests as state, word_of, Word};

fn soon<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
    for _ in 0..300 {
        if let Some(found) = look() { return Some(found); }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_computer_says_how_it_is_doing_and_votes() {
    let _one = state::ONE.lock().await;
    let dir = crate::test_support::temp("link-mesh");
    crate::features::set(&dir.0, crate::mesh::POWER, true).unwrap();
    crate::features::set(&dir.0, crate::fleet_votes::SWITCH, true).unwrap();
    let reading = Reading { heat: Heat::Warm, celsius: Some(81), ..Reading::default() };
    // Lending is claimed here too, but its switch is off.
    state::say(Some(&dir.0), Some(Word { reading: Some(reading.clone()), lends: true, votes: true }));
    let (host, at_host) = node(&dir.0, "host");
    let (joiner, at_joiner) = node(&dir.0, "joiner");
    let code = host.begin_pairing().unwrap();
    joiner.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();
    let there = joiner.node_id();
    let word = soon(|| word_of(&there)).expect("its heartbeat says it");
    assert_eq!(word, Word { reading: Some(reading), lends: false, votes: true });
    assert!(soon(|| word_of(&host.node_id())).is_some());

    crate::fleet_votes::tests::over_a_link(&host, &joiner, |end| {
        let inbox = if end == "here" { &at_host } else { &at_joiner };
        soon(|| inbox.lock().unwrap().iter().find(|packet| packet.payload["kind"] == crate::fleet_votes::KIND).cloned()).expect("the vote crosses the link")
    });

    // Every switch off: the next heartbeat says nothing, and what was known is gone at once.
    state::say(None, None);
    assert!(soon(|| word_of(&there).is_none().then_some(())).is_some());
    host.stop();
    joiner.stop();
}
