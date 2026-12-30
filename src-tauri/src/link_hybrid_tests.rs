use super::super::tests::{free_port, wait_for};
use super::*;
use crate::test_support::{temp, Folder};

/// A computer of its own, with the switch as given.
fn computer(name: &str, on: bool) -> (Folder, Link, Arc<Mutex<Vec<PeerPacket>>>) {
    let data = temp(name);
    if on { crate::features::set(&data.0, SWITCH, true).unwrap(); }
    let got: Arc<Mutex<Vec<PeerPacket>>> = Arc::default();
    let kept = got.clone();
    let link = Link::open(&data.0.join("link"), free_port(), Arc::new(move |packet: &PeerPacket| { kept.lock().unwrap().push(packet.clone()); Ok(()) })).unwrap();
    (data, link, got)
}

async fn joined(host: &Link, guest: &Link) {
    let code = host.begin_pairing().unwrap();
    guest.join(&format!("127.0.0.1:{}", host.0.port), &code.code).await.unwrap();
    assert!(wait_for(|| guest.status().peers[0].connected && host.status().peers[0].connected).await);
}

async fn talks(from: &Link, to: &Arc<Mutex<Vec<PeerPacket>>>, text: &str) {
    from.send(PacketKind::Chat, json!({ "conversation": "", "title": "", "id": "", "sender": "system", "kind": "test", "text": text })).unwrap();
    assert!(wait_for(|| to.lock().unwrap().iter().any(|packet| packet.payload["text"] == text)).await, "{text} did not arrive");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_computers_with_the_switch_on_talk_inside_the_layer() {
    let ((_a, host, host_got), (_b, guest, guest_got)) = (computer("hybrid-host", true), computer("hybrid-guest", true));
    joined(&host, &guest).await;
    assert!(host.status().peers[0].hybrid && guest.status().peers[0].hybrid);
    // More than one frame each way, and one as large as a packet may be.
    let long = "x".repeat(700_000);
    talks(&guest, &host_got, "one").await;
    talks(&host, &guest_got, "two").await;
    talks(&guest, &host_got, &long).await;
    assert!(wait_for(|| guest.status().peers[0].queued == 0 && host.status().peers[0].queued == 0).await, "both were acknowledged");
    host.stop();
    guest.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_without_it_still_connects_in_both_directions() {
    for (host_on, guest_on) in [(true, false), (false, true), (false, false)] {
        let ((_a, host, host_got), (_b, guest, guest_got)) = (computer("hybrid-host", host_on), computer("hybrid-guest", guest_on));
        joined(&host, &guest).await;
        assert!(!host.status().peers[0].hybrid && !guest.status().peers[0].hybrid);
        talks(&guest, &host_got, "one").await;
        talks(&host, &guest_got, "two").await;
        host.stop();
        guest.stop();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_switch_takes_effect_on_a_running_link() {
    let ((a, host, host_got), (b, guest, _)) = (computer("hybrid-host", false), computer("hybrid-guest", false));
    joined(&host, &guest).await;
    for data in [&a, &b] { crate::features::set(&data.0, SWITCH, true).unwrap(); }
    host.renew_sessions();
    guest.renew_sessions();
    assert!(wait_for(|| [&host, &guest].iter().all(|link| link.status().peers[0].connected && link.status().peers[0].hybrid)).await);
    talks(&guest, &host_got, "after").await;
    host.stop();
    guest.stop();
}

const CONTEXT: Context = Context { pair: b"0123456789abcdef0123456789abcdef", dialler: "a", acceptor: "b", nonces: ["n1", "n2"] };

#[test]
fn both_sides_get_the_same_keys_only_when_they_mean_the_same_handshake() {
    let line = serde_json::to_string(&Wire::Challenge { nonce: "x".into() }).unwrap();
    let opens = |other: &Context| {
        let offer = Offer::new().unwrap();
        let (answer, mut acceptor) = accept(Some(&offer.field()), other).unwrap();
        let mut dialler = offer.finish(&answer, &CONTEXT).unwrap();
        let there = acceptor.receive.unwrap(serde_json::from_str(&dialler.send.wrap(&line).unwrap()).unwrap()).is_ok();
        let back = dialler.receive.unwrap(serde_json::from_str(&acceptor.send.wrap(&line).unwrap()).unwrap()).is_ok();
        assert_eq!(there, back);
        there
    };
    assert!(opens(&CONTEXT));
    assert!(!opens(&Context { pair: b"another key", ..CONTEXT }));
    assert!(!opens(&Context { dialler: "c", ..CONTEXT }));
    assert!(!opens(&Context { nonces: ["n1", "n3"], ..CONTEXT }));
}

#[test]
fn an_offer_that_is_unknown_or_damaged_gives_an_ordinary_session_and_no_panic() {
    let good = Offer::new().unwrap().field();
    let with = |name: &str, value: Value| { let mut bad = good.clone(); bad[name] = value; bad };
    for bad in [
        json!(null), json!("x"), with("v", json!(2)), with("x25519", json!("AAAA")), with("x25519", json!(BASE64.encode([0u8; 32]))),
        with("mlkem768", json!("")), with("mlkem768", json!(BASE64.encode([255u8; 1184]))), with("mlkem768", json!("*".repeat(1_580))), with("mlkem768", json!(7)),
    ] {
        assert!(accept(Some(&bad), &CONTEXT).is_none(), "{}", bad.to_string().chars().take(80).collect::<String>());
    }
    assert!(accept(None, &CONTEXT).is_none());
    assert!(Offer::new().unwrap().finish(&json!({ "v": 1 }), &CONTEXT).is_err());
}

#[test]
fn every_attack_of_the_drill_is_refused() {
    let tried = drill().unwrap();
    assert_eq!(tried.len(), 5);
    assert!(tried.iter().all(|(_, refused)| *refused), "{tried:?}");
}
