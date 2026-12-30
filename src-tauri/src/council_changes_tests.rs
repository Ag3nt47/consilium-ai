use super::*;
use crate::restore::tests::project;
use crate::test_support::temp_engine;

fn write(at: PathBuf, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

#[test]
fn the_folder_and_the_branches_are_listed_and_read_without_touching_the_project() {
    let (bench, folder) = (temp_engine(""), project());
    let at = &folder.0;
    let conv = bench.engine.store.create("Changes").unwrap().id;
    // A branch of the AI's own, and one that is merged and so has nothing to show.
    git(at, &["branch", "merged"]).unwrap();
    let copy = crate::test_support::temp("copy");
    let there = copy.0.join("work");
    git(at, &["worktree", "add", "--quiet", "-b", "consilium/claude", &there.to_string_lossy()]).unwrap();
    write(there.join("src/app.txt"), "one\nthree\n");
    git(&there, &["commit", "--quiet", "-am", "Count to three"]).unwrap();
    git(at, &["worktree", "remove", "--force", &there.to_string_lossy()]).unwrap();
    // The person's own settings may leave the a/ and b/ out, which the window needs.
    git(at, &["config", "diff.noprefix", "true"]).unwrap();
    let state = || git(at, &["status", "--porcelain=v2", "--branch"]).unwrap();
    let start = state();

    let listed = list(&bench.engine, &conv, at).unwrap();
    assert_eq!(listed.note, "");
    let seen: Vec<_> = listed.sources.iter().map(|s| (s.kind, s.name.as_str(), s.agent.as_deref(), s.files, s.added, s.removed)).collect();
    assert_eq!(seen, [(Kind::Uncommitted, "", None, 3, 3, 2), (Kind::Branch, "consilium/claude", Some("claude"), 1, 1, 1)]);
    let read = |kind, name: &str| patch(&bench.engine, &conv, at, kind, "", name).unwrap().patch;
    let mine = read(Kind::Uncommitted, "");
    assert!(mine.contains("+++ b/notes/new file.txt") && mine.contains("+never added") && !mine.contains("secret.env"), "{mine}");
    let theirs = read(Kind::Branch, "consilium/claude");
    assert!(theirs.contains("-two\n+three") && !theirs.contains("never added"), "{theirs}");
    assert_eq!(state(), start);
    // Only what Git lists can be read: no other name reaches it.
    for name in ["merged", "--output=/tmp/x", "main..consilium/claude", "nothing"] {
        assert!(patch(&bench.engine, &conv, at, Kind::Branch, "", name).is_err(), "{name}");
    }
    assert!(patch(&bench.engine, &conv, at, Kind::Branch, "../elsewhere", "consilium/claude").is_err());
}

#[test]
fn a_branch_of_a_job_is_not_taken_for_an_ai() {
    let data = crate::test_support::temp("data");
    let agent = |job: &str| copy_of(&data.0, &data.0, &data.0, job).0;
    for job in ["1234abcd", "evolve:1234abcd", "update:1234abcd", "repair-1234abcd"] {
        assert_eq!(agent(&crate::night_copy::branch(job)), None, "{job}");
    }
    assert_eq!(agent("consilium/claude").as_deref(), Some("claude"));
}

#[tokio::test]
async fn a_command_box_leaves_what_it_changed_and_nothing_more() {
    let (bench, folder) = (temp_engine(""), project());
    let (engine, at) = (&bench.engine, &folder.0);
    let conv = engine.store.create("Commands").unwrap().id;
    let ran = |code: &'static str, change: &'static str| {
        let conv = conv.clone();
        async move {
            let seen = before(engine, at).await;
            let looked = seen.is_some();
            if !change.is_empty() { write(at.join("src/app.txt"), change); }
            after(engine, &conv, "0f-event", 0, "claude", code, seen).await;
            looked
        }
    };
    assert!(!ran("make off", "off\n").await, "off, it does not even look");
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    assert!(ran("true", "").await);
    assert!(list(engine, &conv, at).unwrap().sources.iter().all(|s| s.kind != Kind::Command), "nothing changed, nothing kept");

    let secret = format!("ghp_{}", "a".repeat(36));
    let text: &'static str = Box::leak(format!("one\nkey {secret}\n").into_boxed_str());
    ran("\n  npm run build && \\\n  npm test", text).await;
    let listed = list(engine, &conv, at).unwrap();
    let command = listed.sources.iter().find(|s| s.kind == Kind::Command).unwrap();
    // What the person had changed before the command is not the command's.
    assert_eq!((command.title.as_str(), command.agent.as_deref(), command.files, command.added, command.removed), ("npm run build && \\", Some("claude"), 1, 2, 1));
    let kept = patch(engine, &conv, at, Kind::Command, "", &command.name).unwrap();
    assert!(kept.patch.contains("-off") && kept.patch.contains("+one") && !kept.patch.contains("never added"), "{}", kept.patch);
    assert!(!kept.patch.contains(&secret), "a secret is masked before it is kept");
    assert_eq!(bench.ui.signals().iter().filter(|(topic, _)| topic == "command_changes/changed").count(), 1);
    // It goes with the conversation.
    let dir = engine.store.files_dir(&conv).join(FOLDER);
    assert!(dir.is_dir());
    engine.store.delete(&conv).unwrap();
    assert!(!dir.exists());
}

#[test]
fn a_folder_without_git_says_so_and_a_long_patch_is_cut_between_lines() {
    let (bench, folder) = (temp_engine(""), crate::test_support::temp("plain"));
    let conv = bench.engine.store.create("Plain").unwrap().id;
    let listed = list(&bench.engine, &conv, &folder.0).unwrap();
    assert!(listed.sources.is_empty() && listed.note.contains("not a Git project"));
    let (text, cut) = shorten("+ a line of text\n".repeat(60_000));
    assert!(cut && text.len() <= MOST_TEXT && text.ends_with("+ a line of text"));
}

/// The way a command box really takes: without the two looks around it in `run_claimed_block`,
/// everything above would pass and nothing would ever be kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_runs_in_the_app_is_looked_at_before_and_after() {
    let bench = crate::test_support::played(r#"{"members":["claude"]}"#, |_, _| "Good.".into());
    let (engine, folder) = (&bench.engine, project());
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let conv = engine.store.create("Runs").unwrap().id;
    let shell = if cfg!(windows) { "powershell" } else { "sh" };
    let event = engine.store.append(&conv, "claude", "message", vec![], &format!("Now this.\n```{shell}\necho hello > made.txt\n```")).unwrap();
    let claim = crate::runcmd::take(&engine.store.load(&conv).unwrap(), &event.id, 0).unwrap();
    crate::run_claimed_block(engine, &conv, 0, claim, &folder.0, false, None).await.unwrap();
    let kept = records(&engine.store.files_dir(&conv));
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].1.command.as_str(), kept[0].1.agent.as_str(), kept[0].1.files), ("echo hello > made.txt", "claude", 1));
    assert!(kept[0].1.patch.contains("b/made.txt") && !kept[0].1.patch.contains("notes/new file.txt"), "{}", kept[0].1.patch);
    bench.idle(&conv).await;
}

#[test]
fn gigabytes_that_git_does_not_know_are_not_copied_into_it() {
    let (bench, folder) = (temp_engine(""), project());
    let conv = bench.engine.store.create("Large").unwrap().id;
    // A file with a hole: it says it is large and takes no room.
    std::fs::File::create(folder.0.join("data.bin")).unwrap().set_len(600 * 1024 * 1024).unwrap();
    assert!(look(&folder.0).is_none());
    let listed = list(&bench.engine, &conv, &folder.0).unwrap();
    assert!(listed.sources.is_empty() && listed.note.contains("600 MB"), "{}", listed.note);
}
