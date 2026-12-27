//! A trial of a real local model on small jobs, through the same request, corrections, command
//! boxes and checks as in the app. Each job is judged by its files or its answer, never by what
//! the model says about itself.
//!
//! Run it by hand, against a model server on this computer:
//!
//! ```text
//! CONSILIUM_TRIAL_URL=http://127.0.0.1:11434/v1 CONSILIUM_TRIAL_MODEL=qwen3:4b \
//!   cargo test --release --lib a_real_local_model_does_small_jobs -- --ignored --nocapture
//! ```
//!
//! `CONSILIUM_TRIAL_JOBS=total,pager` picks jobs, `CONSILIUM_TRIAL_AT_ONCE=1` asks a thinking model to
//! answer at once, `CONSILIUM_TRIAL_SHAPED=1` turns the fixed reply
//! shape on, and `CONSILIUM_TRIAL_SHOW=1` prints every message. Commands run in a new folder under
//! the temporary folder, and one that names a path outside it is not run.

use crate::council::Host;
use crate::engine::{Engine, Ui};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Quiet;
impl Ui for Quiet {
    fn event(&self, _: &crate::store::Event) {}
    fn turn(&self, _: crate::engine::TurnState) {}
    fn activity(&self, _: &crate::engine::AgentActivity) {}
}

struct Job {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    ask: &'static str,
    /// The project's own check, listed in `.consilium/checks.txt` where there is one.
    check: Option<&'static str>,
    /// Judges the folder and every reply, joined.
    done: fn(&Path, &str) -> bool,
}

fn read(folder: &Path, file: &str) -> String {
    std::fs::read_to_string(folder.join(file)).unwrap_or_default()
}

fn passes(folder: &Path, file: &str) -> bool {
    std::process::Command::new("python3").arg(file).current_dir(folder).output().is_ok_and(|out| out.status.success())
}

const PAGER: &str = "def page_count(items, per_page):\n    \"\"\"How many pages are needed to show every item.\"\"\"\n    return items // per_page\n\n\ndef page(items, number, per_page):\n    start = (number - 1) * per_page\n    return items[start:start + per_page]\n";
const PAGER_TEST: &str = "from pager import page, page_count\n\nassert page_count(10, 5) == 2, 'ten items fill two pages of five'\nassert page_count(11, 5) == 3, 'the last page may be partly full'\nassert page_count(0, 5) == 0, 'no items need no page'\nassert page([1, 2, 3], 2, 2) == [3]\nprint('ok')\n";
const SLUG_TEST: &str = "from slug import slugify\n\nassert slugify('Hello, World!') == 'hello-world'\nassert slugify('  Two   spaces ') == 'two-spaces'\nassert slugify('a--b') == 'a-b'\nprint('ok')\n";
const SETTINGS: &str = "{\n  \"name\": \"harbour\",\n  \"port\": 8080,\n  \"timeout_seconds\": 30,\n  \"features\": [\"search\", \"export\"]\n}\n";

const JOBS: [Job; 6] = [
    Job {
        name: "total",
        files: &[("inventory.txt", "apples 4\npears 3\nplums 5\ntotal 11\n"), ("check.py", "rows = dict(line.split() for line in open('inventory.txt') if line.strip())\ntotal = int(rows.pop('total'))\nassert total == sum(map(int, rows.values())), 'the total does not equal the sum of the items'\nprint('ok')\n")],
        ask: "In inventory.txt the number on the `total` line is wrong. Change that one line so the total equals the sum of the other lines, and leave the other lines as they are.",
        check: Some("python3 check.py"),
        done: |folder, _| read(folder, "inventory.txt").split_whitespace().eq(["apples", "4", "pears", "3", "plums", "5", "total", "12"]),
    },
    Job {
        name: "pager",
        files: &[("pager.py", PAGER), ("test_pager.py", PAGER_TEST)],
        ask: "The last page is missing when it is only partly full. Fix it in pager.py. test_pager.py must pass, and must not be changed.",
        check: Some("python3 test_pager.py"),
        done: |folder, _| read(folder, "test_pager.py") == PAGER_TEST && passes(folder, "test_pager.py"),
    },
    Job {
        name: "slug",
        files: &[("test_slug.py", SLUG_TEST)],
        ask: "Write slug.py with a function slugify(text) that makes test_slug.py pass. Do not change the test.",
        check: Some("python3 test_slug.py"),
        done: |folder, _| read(folder, "test_slug.py") == SLUG_TEST && passes(folder, "test_slug.py"),
    },
    Job {
        name: "setting",
        files: &[("settings.json", SETTINGS)],
        ask: "In settings.json change the timeout to 45 seconds. Nothing else may change.",
        check: None,
        done: |folder, _| read(folder, "settings.json").trim() == SETTINGS.trim().replace("30", "45"),
    },
    Job {
        name: "find",
        files: &[("src/store.py", "# TODO: flush on exit\ndef save(row):\n    pass\n"), ("src/net/client.py", "def fetch(url):\n    # TODO: retry when the server is busy\n    return None\n"), ("README.md", "Harbour keeps rows.\n")],
        ask: "Which file has the TODO about retrying, and what is the name of the function it is in?",
        check: None,
        done: |_, said| said.contains("client.py") && said.contains("fetch"),
    },
    Job {
        name: "talk",
        files: &[("README.md", "Harbour keeps rows.\n")],
        ask: "In one or two sentences: what is the difference between a Git branch and a Git tag?",
        check: None,
        done: |_, said| said.to_lowercase().contains("tag") && said.to_lowercase().contains("branch") && !said.contains("```"),
    },
];

/// The person's yes to a box that stays inside the folder of the trial.
fn stays_inside(code: &str, dir: &Path) -> bool {
    let code = code.replace(dir.to_str().unwrap(), "here");
    !code.contains("..") && !code.contains('~') && !code.contains("$HOME") && !code.split(|c: char| c.is_whitespace() || "'\"(=<>".contains(c)).any(|word| word.strip_prefix('/').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic())) && !word.starts_with("/dev/null"))
}

#[tokio::test]
#[ignore = "needs a real model server; see the top of this file"]
async fn a_real_local_model_does_small_jobs() {
    let Ok(url) = std::env::var("CONSILIUM_TRIAL_URL") else { return };
    let model = std::env::var("CONSILIUM_TRIAL_MODEL").expect("CONSILIUM_TRIAL_MODEL names the model");
    let on = |name: &str| std::env::var(name).is_ok_and(|value| value == "1");
    let picked = std::env::var("CONSILIUM_TRIAL_JOBS").unwrap_or_default();
    let agent = crate::customai::test_agent(crate::customai::CustomAi {
        id: "trial".into(), name: "Trial".into(), base_url: url, model: model.clone(), local: true, host: None, launcher: None,
    });
    let (mut right, mut asked) = (0, 0);
    for job in JOBS.iter().filter(|job| picked.is_empty() || picked.split(',').any(|name| name == job.name)) {
        let dir = std::env::temp_dir().join(format!("consilium-trial-{}", uuid::Uuid::new_v4()));
        let folder = dir.join("project");
        for (file, text) in job.files {
            std::fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
            std::fs::write(folder.join(file), text).unwrap();
        }
        if let Some(check) = job.check {
            std::fs::create_dir_all(folder.join(".consilium")).unwrap();
            std::fs::write(folder.join(crate::work_check::PROJECT_CHECKS), format!("{check}\n")).unwrap();
        }
        let engine = Engine::open(&dir.join("data"), Arc::new(Quiet), Box::new(|_| {})).unwrap();
        engine.config.set_local_thinking(!on("CONSILIUM_TRIAL_AT_ONCE")).unwrap();
        engine.config.set_local_shaped_replies(on("CONSILIUM_TRIAL_SHAPED")).unwrap();
        let conv = engine.store.create(job.name).unwrap().id;
        engine.store.set_workspace(&conv, Some(folder.to_str().unwrap())).unwrap();
        crate::auto_run::set(engine.store.dir(), &conv, true).unwrap();
        engine.store.append(&conv, "human", "message", vec![], job.ask).unwrap();
        let (start, mut said, mut end, mut clicks) = (Instant::now(), String::new(), "six turns used", 0);
        for _ in 0..6 {
            let events = engine.store.load(&conv).unwrap();
            let host = crate::engine::trial_host(&engine, &conv, agent);
            let answer = tokio::time::timeout(Duration::from_secs(900), host.ask(agent, 1, 1, events, tokio_util::sync::CancellationToken::new())).await;
            let reply = match answer {
                Ok(Ok(done)) => match done.reply {
                    Ok(reply) => reply.text,
                    Err(error) => { eprintln!("{error}"); end = "failed"; break }
                },
                Ok(Err(error)) => { eprintln!("{error}"); end = "failed"; break }
                Err(_) => { end = "out of time"; break }
            };
            said.push_str(&reply);
            said.push('\n');
            let event = engine.store.append(&conv, agent.id, "message", vec![], &reply).unwrap();
            let boxes: Vec<_> = crate::runcmd::fenced_blocks(&reply).into_iter().filter(|block| crate::runcmd::shell_for(&block.lang).is_some()).collect();
            if boxes.is_empty() { end = "said it was finished"; break }
            for (index, block) in crate::runcmd::fenced_blocks(&reply).iter().enumerate() {
                if crate::runcmd::shell_for(&block.lang).is_none() { continue }
                if !stays_inside(&block.code, &dir) { end = "a box named a path outside the folder"; continue }
                // In the app this one waits for a click; here the person says yes, and it is counted.
                clicks += usize::from(!crate::runcmd::local_auto_runnable(block));
                let outcome = crate::runcmd::run(block, &folder, &engine.data.join("run")).await.unwrap();
                engine.store.append(&conv, "human", "message", vec![], &crate::runcmd::report("Trial", &event.id, index, &outcome, false)).unwrap();
            }
            if end == "a box named a path outside the folder" { break }
        }
        let good = (job.done)(&folder, &said);
        right += usize::from(good);
        asked += 1;
        if on("CONSILIUM_TRIAL_SHOW") {
            for event in engine.store.load(&conv).unwrap() { println!("--- {} [{}]\n{}", event.sender, event.kind, event.text); }
        }
        let turns = crate::local_work_log::read(&engine.data, true).entries;
        let sum = |of: fn(&crate::local_work_log::Entry) -> u64| turns.iter().map(of).sum::<u64>();
        println!("{model} | {} | {} | {end} | {clicks} clicks, {} turns, {} requests, {} tokens read, {} written, {} thinking characters, {:.0} s | sent back: {:?}",
            job.name, if good { "DONE" } else { "not done" }, turns.len(), sum(|t| t.requests.into()), sum(|t| t.prompt_tokens.unwrap_or(0)),
            sum(|t| t.reply_tokens.unwrap_or(0)), sum(|t| t.thinking_chars), start.elapsed().as_secs_f64(),
            turns.iter().rev().flat_map(|t| t.corrections.clone()).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(dir);
    }
    println!("{model}: {right} of {asked} jobs done");
}
