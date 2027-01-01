//! Link, model catalogue, mesh and Sync are per-process singletons. The parent
//! runs exactly two instances of the worker below, each with a fresh engine.
//! Only the power readings and the local HTTP model replies are scripted.
use crate::{apiagent, customai, engine, features, link::Link, mesh, peer_model};
use serde_json::Value;
use std::io::{BufRead, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const WORKER: &str = "peer_sync::moved_answer_tests::paired_engine";
const ROLE: &str = "CONSILIUM_MESH_TEST_ROLE";
const MODEL: &str = "mesh-test";
const SYSTEM: &str = "Write one sentence.";
const LIMIT: Duration = Duration::from_secs(90);

// The pairing code travels only through private pipes, never arguments, files or logs.
struct Worker(Child, mpsc::Receiver<String>);

impl Worker {
    fn start(role: &str) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", WORKER, "--ignored", "--nocapture"])
            .env(ROLE, role).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let pipe = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(message) = line.strip_prefix("mesh-test ") {
                    let _ = tx.send(message.to_owned());
                }
            }
        });
        Self(child, rx)
    }

    fn finish(&mut self) {
        drop(self.0.stdin.take());
        let until = Instant::now() + LIMIT;
        while self.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "paired engine did not exit");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(self.0.wait().unwrap().success());
        assert_eq!(self.1.recv_timeout(LIMIT).unwrap(), "finished", "worker did not run");
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_moved_answer_returns_and_loss_or_refusal_falls_back_here() {
    let mut lender = Worker::start("lend");
    let pairing = lender.1.recv_timeout(LIMIT).expect("lender did not open");
    let mut asker = Worker::start("ask");
    writeln!(asker.0.stdin.as_mut().unwrap(), "{pairing}").unwrap();
    asker.finish();
    lender.finish();
}

async fn until(mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !ready() { tokio::time::sleep(Duration::from_millis(50)).await; }
    }).await.expect("peers did not become ready");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run in isolation by a_moved_answer_returns_and_loss_or_refusal_falls_back_here"]
async fn paired_engine() {
    let lending = match std::env::var(ROLE).as_deref() {
        Ok("lend") => true,
        Ok("ask") => false,
        _ => return,
    };
    let bench = crate::test_support::temp_engine("");
    let engine = &bench.engine;
    mesh::tests::for_paired_answer(engine, lending);
    let replies = if lending { vec!["Written there.", "Lost on return."] }
        else { vec!["Written here after loss.", "Written here after refusal."] };
    let (url, seen) = engine::model_server(replies).await;
    let id = customai::add("MeshBot", &url, MODEL, true).unwrap();
    let data = engine.data.clone();
    let received = Arc::new(Mutex::new(Vec::new()));
    let record = received.clone();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let dir = data.join("link");
    let link = Link::open(&dir, port, Arc::new(move |packet| {
        let kind = packet.payload["kind"].as_str();
        if matches!(kind, Some(peer_model::REQUEST_KIND | peer_model::RESPONSE_KIND)) {
            let body: Value = serde_json::from_str(packet.payload["text"].as_str().unwrap()).unwrap();
            // Revoke consent after the third question has crossed, before admission.
            if lending && body["prompt"] == "Third question." {
                features::set(&data, mesh::LEND, false)?;
            }
            // Lose only the second reply, after authenticated delivery and before filing.
            let lose = !lending && body["reply"]["text"] == "Lost on return.";
            record.lock().unwrap().push(body);
            if lose { return Ok(()); }
        }
        super::receive(packet).map(|_| ())
    })).unwrap();
    let sync = super::Sync::new(engine.store.clone(), &dir);
    *sync.me.lock().unwrap() = link.node_id();
    assert!(super::SYNC.set(sync).is_ok());
    assert!(crate::LINK.set(link.clone()).is_ok());
    let mut input = String::new();
    if lending {
        let code = link.begin_pairing().unwrap();
        println!("\nmesh-test {port} {}", code.code);
        until(|| link.status().peers.iter().any(|p| p.connected)).await;
        super::share_resources(None).unwrap();
        // The parent closes this pipe only once the requester has checked the answers.
        std::io::stdin().read_line(&mut input).unwrap();
        let requests = received.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests.iter().all(|r| r["moved"] == true && r["agent"] == id && r["model"] == MODEL));
        assert_eq!(requests[2]["prompt"], "Third question.");
    } else {
        std::io::stdin().read_line(&mut input).unwrap();
        let (port, code) = input.trim().split_once(' ').unwrap();
        let peer = link.join(&format!("127.0.0.1:{}", port.parse::<u16>().unwrap()), code).await.unwrap();
        let node = &peer.node_id;
        until(|| mesh::word_of(node).is_some_and(|w| w.lends)
            && super::peer_model_capabilities().get(node).is_some_and(|models|
                models.iter().any(|m| m.agent == id && m.model == MODEL))).await;
        let agent = crate::agents::by_id(&id).unwrap();
        let provider = crate::agents::provider_of(agent).unwrap();
        for (prompt, reply, seconds) in [
            ("First question.", "Written there.", 30),
            ("Second question.", "Written here after loss.", 5),
            ("Third question.", "Written here after refusal.", 30),
        ] {
            let (text, usage, model) = apiagent::run(&id, agent.name, provider, SYSTEM, prompt,
                &CancellationToken::new(), Duration::from_secs(seconds), Some(32768)).await.unwrap();
            assert_eq!(text, reply);
            assert_eq!(model, MODEL);
            assert_eq!(usage.unwrap().total_tokens, 110);
        }
        let replies = received.lock().unwrap();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[1]["reply"]["text"], "Lost on return.");
        assert!(replies[2]["error"].as_str().unwrap().contains("takes no moved work"));
        mesh::tests::check_moves(node);
    }
    link.stop();
    let calls = seen.lock().unwrap();
    assert_eq!(calls.len(), 2);
    let expected = if lending { ["First question.", "Second question."] }
        else { ["Second question.", "Third question."] };
    for (call, prompt) in calls.iter().zip(expected) {
        assert_eq!(call["model"], MODEL);
        assert_eq!(call["messages"][0]["content"], SYSTEM);
        assert_eq!(call["messages"][1]["content"], prompt);
    }
    println!("\nmesh-test finished");
}
