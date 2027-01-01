//! Conditional permission for one proposal. Waiting never opens a project copy or calls an AI.
//! A restart leaves an interrupted record. It must never start the watch again.
use super::{candidate, git, Work, SWITCH};
use crate::ci::PushResult;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

const WINDOW: Duration = Duration::from_secs(60 * 60);
const INTERVAL: Duration = Duration::from_secs(60);

fn slug(url: &str) -> Option<&str> {
    let repo = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:")) // consilium-allow-secret-scan (GitHub SSH remote prefix)
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))? // consilium-allow-secret-scan (GitHub SSH remote prefix)
        .trim_end_matches('/');
    let name = repo.strip_suffix(".git").unwrap_or(repo);
    crate::project_tree::valid_slug(name).then_some(name)
}

pub(super) fn origin(project: &Path) -> Result<String, String> {
    git(project, &["remote", "get-url", "origin"])
        .ok()
        .and_then(|url| slug(&url).map(str::to_owned))
        .ok_or_else(|| "This watch needs a github.com origin for the project.".into())
}

pub(super) fn terms(action: &Value) -> Result<String, String> {
    let base = action["base"].as_str().unwrap_or_default();
    let repo = action["watch_repo"].as_str().unwrap_or_default();
    if base.len() != 40
        || !base.bytes().all(|b| b.is_ascii_hexdigit())
        || !crate::project_tree::valid_slug(repo)
    {
        return Err("Choose one GitHub repository and a full commit.".into());
    }
    let check = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    if !action["checks"]
        .as_array()
        .is_some_and(|v| !v.is_empty() && v.iter().all(check))
    {
        return Err("Set a project check before watching this commit.".into());
    }
    if !action["writers"]
        .as_array()
        .is_some_and(|v| v.len() == 1 && check(&v[0]))
        || !check(&action["reviewer"])
        || action["reviewer"] == action["writers"][0]
    {
        return Err("Choose an available writer and a different reviewer.".into());
    }
    Ok(format!("watch push checks on github.com/{repo} for {base} for up to one hour using GitHub CLI. Only if a settled failure also reproduces in a copy, propose one repair for review. Stop in Proposed updates. No automatic merge or push. If triggered, "))
}

pub(super) fn recheck(work: &Work) -> Result<(), String> {
    let (one, engine) = (&work.one, &work.engine);
    if work.stop.is_cancelled()
        || !crate::features::is_on(&engine.data, SWITCH)
        || crate::held::everywhere_since(engine.store.dir(), one.started)
    {
        return Err("Watch stopped.".into());
    }
    let folder = Path::new(&one.project);
    if candidate::project_of(engine, &one.conversation)? != one.project
        || origin(folder)? != one.watch_repo.as_deref().unwrap_or_default()
        || git(folder, &["rev-parse", "--verify", "HEAD"])? != one.base
        || candidate::check_names(&candidate::checks_of(&engine.data, folder)) != one.checks
    {
        return Err("Project, repository, checks or commit changed. Review a new watch.".into());
    }
    let ready = candidate::ready(engine, &one.conversation);
    if !one
        .writers
        .iter()
        .chain(&one.reviewer)
        .all(|id| ready.contains(id))
    {
        return Err("The selected writer or reviewer is unavailable.".into());
    }
    Ok(())
}

async fn poll(work: &Work) -> Result<(), String> {
    let repo = work
        .one
        .watch_repo
        .as_deref()
        .ok_or("Missing repository.")?;
    loop {
        recheck(work)?;
        match crate::ci::watched_push(&work.engine.data, repo, &work.one.base).await? {
            PushResult::Failed => return recheck(work),
            PushResult::Passed => return Err("Checks passed. No repair was started.".into()),
            PushResult::Inconclusive => {
                return Err("Incomplete or cancelled checks. No repair was started.".into())
            }
            PushResult::Waiting => tokio::time::sleep(INTERVAL).await,
        }
    }
}

pub(super) async fn wait(work: &Work) -> Result<(), String> {
    bounded(&work.stop, WINDOW, poll(work)).await
}

async fn bounded(
    stop: &tokio_util::sync::CancellationToken,
    window: Duration,
    result: impl std::future::Future<Output = Result<(), String>>,
) -> Result<(), String> {
    tokio::select! {
        biased;
        _ = stop.cancelled() => Err("Watch stopped.".into()),
        _ = tokio::time::sleep(window) => Err("The one-hour watch expired. No repair was started.".into()),
        outcome = result => outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn stop_wins_over_a_simultaneous_trigger_and_no_result_expires() {
        use tokio_util::sync::CancellationToken;
        let stopped = CancellationToken::new();
        stopped.cancel();
        assert!(bounded(&stopped, WINDOW, async { Ok(()) })
            .await
            .unwrap_err()
            .contains("stopped"));
        let running = CancellationToken::new();
        assert!(bounded(&running, Duration::ZERO, std::future::pending())
            .await
            .unwrap_err()
            .contains("expired"));
        assert!(bounded(&running, WINDOW, async { Ok(()) }).await.is_ok());
    }

    #[test]
    fn the_approved_watch_names_the_full_commit_and_different_reader() {
        let sha = "a".repeat(40);
        let action = json!({
            "base": sha, "watch_repo":"team/repo", "checks":["npm test"],
            "writers":["gpt"], "reviewer":"claude", "project":"/project",
            "subject":{"source":"watch","title":"untrusted", "detail":"untrusted"}
        });
        let text = super::super::words(&action).unwrap();
        assert!(text.contains(&sha) && text.contains("team/repo") && text.contains("one hour"));
        assert!(text.contains("npm test") && !text.contains("untrusted"));
        for (name, bad) in [
            ("base", json!(&sha[..7])),
            ("watch_repo", json!("one/two/extra")),
            ("reviewer", json!("gpt")),
            ("reviewer", Value::Null),
            ("checks", json!([])),
            ("writers", json!(["a", "b"])),
            ("checks", json!([" "])),
        ] {
            let mut changed = action.clone();
            changed[name] = bad;
            assert!(terms(&changed).is_err(), "accepted {name}");
        }
    }

    #[test]
    fn the_origin_must_be_a_real_github_slug_without_credentials() {
        assert_eq!(
            slug("https://github.com/group/project.git"),
            Some("group/project")
        );
        for url in [
            "file:///repo",
            "https://github.com.example/group/project",
            "https://github.com/a/b?secret",
            "https://github.com/a/../b",
        ] {
            assert_eq!(slug(url), None);
        }
    }
}
