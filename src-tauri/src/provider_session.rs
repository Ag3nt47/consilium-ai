//! Keeps an AI program's own session from one run to the next, for the two programs that can go on
//! with one: Claude Code and Codex. A run that goes on needs only what is new; it does not read the
//! whole task again.
//!
//! Everywhere else Consilium asks those programs to keep nothing (`--no-session-persistence`,
//! `--ephemeral`), and that stays so: only work inside `kept` is different. What it keeps is
//! written by the program into its own folder on this computer, never by Consilium.

use crate::agents::{Kind, Plan};
use std::cell::RefCell;
use std::ffi::OsString;
use std::future::Future;

#[derive(Default)]
struct Session {
    /// Kept for the whole of `kept`: a run that `agents` starts once more, after a failed
    /// connection for one, has to go on with it too. Its prompt tells only what is new.
    resume: Option<String>,
    id: Option<String>,
}

tokio::task_local! {
    static SESSION: RefCell<Session>;
}

/// Whether this program can go on with a session at all.
pub fn supported(kind: Kind) -> bool {
    matches!(kind, Kind::ClaudeCode | Kind::Codex)
}

/// An id goes onto a command line, so it is only ever a plain UUID.
fn valid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok() && id.len() == 36
}

/// Runs `work`, going on with session `resume` where there is one, and returns the id of the
/// session it ran in, once the program has one.
pub async fn kept<T>(resume: Option<String>, work: impl Future<Output = T>) -> (T, Option<String>) {
    SESSION.scope(RefCell::new(Session { resume: resume.filter(|id| valid(id)), id: None }), async {
        let result = work.await;
        (result, SESSION.with(|session| session.borrow_mut().id.take()))
    }).await
}

/// Changes the arguments of a run inside `kept`. Outside it they stay as they are.
pub fn apply(kind: Kind, plan: &mut Plan) {
    let _ = SESSION.try_with(|session| {
        let mut session = session.borrow_mut();
        let args = &mut plan.args;
        let word = |text: &str| OsString::from(text);
        match kind {
            Kind::ClaudeCode => {
                let Some(at) = args.iter().position(|arg| arg == "--no-session-persistence") else { return };
                let (option, id) = match session.resume.clone() {
                    Some(id) => ("--resume", id),
                    None => ("--session-id", uuid::Uuid::new_v4().to_string()),
                };
                args.splice(at..=at, [word(option), word(&id)]);
                session.id = Some(id);
            }
            Kind::Codex => {
                let Some(at) = args.iter().position(|arg| arg == "--ephemeral") else { return };
                args.remove(at);
                if let Some(id) = session.resume.clone() {
                    // `codex exec <options> resume <id> -`, with the prompt still on stdin.
                    let end = args.len() - 1;
                    args.splice(end..end, [word("resume"), word(&id)]);
                    session.id = Some(id);
                }
            }
            _ => {}
        }
    });
}

/// Codex names its session in its first line.
pub fn heard(kind: Kind, line: &str) {
    if kind != Kind::Codex || !line.contains("thread.started") { return; }
    let _ = SESSION.try_with(|session| {
        let value: serde_json::Value = serde_json::from_str(line).unwrap_or_default();
        if value["type"] == "thread.started" {
            if let Some(id) = value["thread_id"].as_str().filter(|id| valid(id)) { session.borrow_mut().id = Some(id.to_string()); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Access;
    use std::path::Path;

    const ID: &str = "0199a213-81c0-7800-8aa1-bbab2a035a53";

    fn args(kind: Kind) -> Plan {
        crate::agents::plan(kind, Access::Read, Path::new("/project"), Path::new("/tmp/reply.txt"), "system", "prompt")
    }

    fn words(plan: &Plan) -> Vec<String> {
        plan.args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    #[tokio::test]
    async fn only_kept_work_leaves_a_session_behind() {
        for kind in [Kind::ClaudeCode, Kind::Codex, Kind::Antigravity, Kind::GeminiCli] {
            let (before, mut plan) = (words(&args(kind)), args(kind));
            apply(kind, &mut plan);
            assert_eq!(words(&plan), before, "an ordinary turn keeps nothing");
            let (_, id) = kept(Some(ID.into()), async { let mut plan = args(kind); apply(kind, &mut plan); assert_eq!(words(&plan) != before, supported(kind)); }).await;
            assert_eq!(id.is_some(), supported(kind));
        }
    }

    #[tokio::test]
    async fn claude_code_names_its_session_and_goes_on_with_it() {
        let (first, id) = kept(None, async { let mut plan = args(Kind::ClaudeCode); apply(Kind::ClaudeCode, &mut plan); words(&plan) }).await;
        let id = id.unwrap();
        assert!(valid(&id) && !first.contains(&"--no-session-persistence".to_string()));
        assert!(first.windows(2).any(|pair| pair[0] == "--session-id" && pair[1] == id));
        let (second, same) = kept(Some(id.clone()), async { let mut plan = args(Kind::ClaudeCode); apply(Kind::ClaudeCode, &mut plan); words(&plan) }).await;
        assert!(second.windows(2).any(|pair| pair[0] == "--resume" && pair[1] == id));
        assert_eq!(same, Some(id));
        // What it may do is the same either way.
        assert!(second.windows(2).any(|pair| pair[0] == "--tools" && pair[1] == "Read,Grep,Glob"));
    }

    #[tokio::test]
    async fn codex_tells_its_session_and_goes_on_with_it() {
        let ((), id) = kept(None, async {
            let mut plan = args(Kind::Codex);
            apply(Kind::Codex, &mut plan);
            assert!(!words(&plan).iter().any(|word| word == "--ephemeral" || word == "resume"));
            heard(Kind::Codex, &format!(r#"{{"type":"thread.started","thread_id":"{ID}"}}"#));
            heard(Kind::Codex, r#"{"type":"thread.started","thread_id":"--last"}"#);
        }).await;
        assert_eq!(id.as_deref(), Some(ID));
        let (words, _) = kept(id, async { let mut plan = args(Kind::Codex); apply(Kind::Codex, &mut plan); words(&plan) }).await;
        assert_eq!(words[words.len() - 3..], ["resume", ID, "-"]);
        // Codex is started a second time when it could not connect. That one goes on with it too.
        for kind in [Kind::ClaudeCode, Kind::Codex] {
            let (tries, same) = kept(Some(ID.into()), async {
                [0, 1].map(|_| { let mut plan = args(kind); apply(kind, &mut plan); self::words(&plan) })
            }).await;
            assert!(tries.iter().all(|words| words.iter().any(|word| word == ID)), "{tries:?}");
            assert_eq!(same.as_deref(), Some(ID));
        }
        assert!(words.windows(2).any(|pair| pair[0] == "-s" && pair[1] == "read-only"), "still read-only");
    }

    #[tokio::test]
    async fn an_id_that_is_not_one_never_reaches_a_command_line() {
        for wrong in ["--dangerously-skip-permissions", "", "last", "0199a21381c078008aa1bbab2a035a53"] {
            let (words, _) = kept(Some(wrong.into()), async { let mut plan = args(Kind::ClaudeCode); apply(Kind::ClaudeCode, &mut plan); words(&plan) }).await;
            assert!(!words.iter().any(|word| word == "--resume" || (!wrong.is_empty() && word == wrong)), "{wrong}");
        }
    }
}
