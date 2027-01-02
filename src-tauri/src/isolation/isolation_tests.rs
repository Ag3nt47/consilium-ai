use super::*;
use crate::test_support::{temp, temp_engine};

fn cage(folder: &Path) -> Cage {
    Cage { write: vec![folder.join("app")], hidden: vec![folder.join("keys"), folder.join("app/own-keys")], pinned: vec![folder.join("app/.git")], fixed: vec![folder.join("app/.git/hooks")], cwd: folder.join("app"), script: Some(folder.join("run/x.sh")), network: false, shared_temp: false }
}

fn words(line: &Line) -> String {
    std::iter::once(&line.0).chain(&line.1).map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
}

/// Windows runs these tests too, and joins folders its own way.
fn slashes(text: String) -> String {
    if cfg!(windows) { text.replace("\\\\", "/").replace('\\', "/") } else { text }
}

fn inner() -> Line {
    ("bash".into(), vec!["/s/x.sh".into()])
}

#[test]
fn the_cages_close_what_they_say_they_close() {
    let folder = temp("cages");
    for path in ["app/.git/hooks", "app/own-keys", "keys", "run"] { std::fs::create_dir_all(folder.0.join(path)).unwrap(); }
    let (cage, at) = (cage(&folder.0), slashes(folder.0.display().to_string()));
    let line = slashes(words(&cages::bubblewrap(Path::new("bwrap"), &cage, &inner())));
    assert!(line.contains("--unshare-all") && !line.contains("--share-net") && line.contains("--ro-bind / /"), "{line}");
    let place = |what: &str| line.find(what).unwrap_or_else(|| panic!("{what} is missing in {line}"));
    // Later wins: hidden before the project, the project before what stays fixed in it.
    assert!(place(&format!("--tmpfs {at}/keys")) < place(&format!("--bind {at}/app {at}/app")));
    assert!(place(&format!("--bind {at}/app {at}/app")) < place(&format!("--ro-bind {at}/app/.git/hooks")));
    assert!(place(&format!("--bind {at}/app {at}/app")) < line.rfind(&format!("--tmpfs {at}/app/own-keys")).unwrap(), "what is hidden in the project stays hidden: {line}");
    assert!(place(&format!("--bind {at}/app/.git {at}/app/.git ")) < place(&format!("--ro-bind {at}/app/.git/hooks")));
    let open = words(&cages::bubblewrap(Path::new("bwrap"), &Cage { network: true, ..cage.clone() }, &inner()));
    assert!(open.contains("--share-net"));

    let rules = slashes(cages::seatbelt_rules(&cage));
    let place = |what: &str| rules.find(what).unwrap_or_else(|| panic!("{what} is missing in {rules}"));
    assert!(place("(deny file-write*)") < place("(deny file-read* file-write*") && place("(deny file-read* file-write*") < place("(allow file-read* file-write*"));
    assert!(rules.rfind("own-keys").unwrap() > place("(allow file-read* file-write*") && rules.contains("/app/.git\"))"));
    assert!(rules.contains("(deny network*)") && !cages::seatbelt_rules(&Cage { network: true, ..cage.clone() }).contains("network"));

    let about = Container { image: "local/image:1".into(), name: "consilium-1".into(), user: vec!["--user".into(), "1000:1000".into()], runtime: Some("kata".into()) };
    let line = words(&cages::container(Path::new("docker"), &about, &cage, "bash"));
    for part in ["--pull never", "--network none", "--cap-drop ALL", "no-new-privileges", "--user 1000:1000", "--runtime kata", "local/image:1 bash /consilium-script", "dst=/work/.git/hooks\",readonly", "dst=/work/.git\"", "type=tmpfs,\"dst=/work/own-keys\""] {
        assert!(line.contains(part), "{part} is missing in {line}");
    }
    assert!(!line.contains("/keys"));

    let line = slashes(words(&cages::micro_vm(Path::new("virtme-run"), Path::new("bwrap"), &cage, &inner(), false, "6.1", &[("HOME", "/h".into())])));
    assert!(line.starts_with("bwrap ") && line.contains("--dev-bind /dev/kvm") && line.contains(&format!("--rwdir={at}/app")) && line.contains("export HOME='/h'; ") && line.contains(&format!("--rodir={}", slashes(cage.script.as_ref().unwrap().parent().unwrap().display().to_string()))), "{line}");
    assert!(!line.contains("--net user") && !line.contains("--share-net"));
}

#[test]
fn a_caged_command_gets_no_secrets_from_the_environment() {
    for name in ["GITHUB_TOKEN", "OPENAI_API_KEY", "MY_PASSWORD", "SSH_AUTH_SOCK", "DBUS_SESSION_BUS_ADDRESS", "AWS_SECRET_ACCESS_KEY", "aws_secret_access_key"] { assert!(cages::secret_variable(name), "{name}"); }
    for name in ["PATH", "HOME", "LANG", "KEYBOARD", "EDITOR"] { assert!(!cages::secret_variable(name), "{name}"); }
}

#[test]
fn settings_that_cannot_be_read_do_not_become_weaker_ones() {
    let folder = temp("isolation-settings");
    assert_eq!(settings(&folder.0), Ok(Settings::default()));
    std::fs::write(settings_file(&folder.0), "{ floor").unwrap();
    assert!(settings(&folder.0).is_err());
    std::fs::write(settings_file(&folder.0), r#"{"floor":"machine"}"#).unwrap();
    assert_eq!(settings(&folder.0).unwrap().floor, Rung::Machine);
}

fn repository(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
    let git = |args: &[&str]| crate::restore::git(path, args).unwrap();
    git(&["init", "--quiet"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "core.autocrlf", "false"]);
    std::fs::write(path.join("kept.txt"), "one\n").unwrap();
    std::fs::write(path.join("gone.txt"), "two\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "start"]);
}

/// The copy starts with what is not committed yet, the project stays as it is, and the changes come
/// in only when asked, all or none.
#[test]
fn a_copy_changes_the_project_only_when_the_person_says_so() {
    let folder = temp("isolation-copy");
    let (data, project) = (folder.0.join("data"), folder.0.join("app"));
    repository(&project);
    assert!(copies::possible(&project) && !copies::possible(&folder.0));
    std::fs::write(project.join("kept.txt"), "one, changed by the person\n").unwrap();

    let open = copies::Open::new(&data, &project).unwrap();
    let dir = open.dir.clone();
    assert_eq!(std::fs::read_to_string(dir.join("kept.txt")).unwrap(), "one, changed by the person\n");
    std::fs::write(dir.join("new.txt"), "made\n").unwrap();
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    let copy = open.close(&data, "c", "claude").unwrap().unwrap();
    assert_eq!(copy.files, ["D gone.txt", "A new.txt"]);
    assert!(!dir.exists() && project.join("gone.txt").exists() && !project.join("new.txt").exists());
    assert!(copies::patch(&data, &copy.id).unwrap().contains("+made"));

    // The person's own file stands in the way: nothing is brought in, and the copy is still there.
    std::fs::write(project.join("new.txt"), "the person's own\n").unwrap();
    assert!(copies::bring_in(&data, &copy.id).unwrap_err().contains("nothing was brought in"));
    assert!(project.join("gone.txt").exists());
    std::fs::remove_file(project.join("new.txt")).unwrap();
    copies::bring_in(&data, &copy.id).unwrap();
    assert!(!project.join("gone.txt").exists() && std::fs::read_to_string(project.join("new.txt")).unwrap() == "made\n");
    assert!(copies::list(&data).is_empty() && copies::bring_in(&data, &copy.id).is_err(), "once");
    assert_eq!(crate::restore::git(&project, &["for-each-ref", "refs/consilium"]).unwrap(), "");

    // A command that changed nothing leaves nothing behind.
    assert_eq!(copies::Open::new(&data, &project).unwrap().close(&data, "c", "claude"), Ok(None));
    assert_eq!(crate::restore::git(&project, &["for-each-ref", "refs/consilium"]).unwrap(), "");
    assert!(copies::discard(&data, "../../x").is_err());
}

fn block(code: &str) -> Block {
    Block { lang: if os_name() == "windows" { "powershell" } else { "bash" }.into(), code: code.into(), closed: true }
}

fn save(data: &Path, settings: &Settings) {
    std::fs::write(settings_file(data), serde_json::to_vec(settings).unwrap()).unwrap();
}

async fn run(engine: &Engine, code: &str, project: &Path) -> Result<Outcome, String> {
    let block = block(code);
    let scratch = engine.data.join("run");
    let ready = ready(engine, &block, project).await?;
    ready.run(engine, "c", "claude", project, |cwd| { let (block, scratch) = (block.clone(), scratch.clone()); async move { runcmd::run(&block, &cwd, &scratch).await } }).await
}

/// The whole way of a command box, on whatever sandbox this computer has. Where it has none, that is
/// what must be said, and nothing may have run.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_runs_behind_the_sandbox_that_is_here_or_not_at_all() {
    if os_name() == "windows" { return; }
    let bench = temp_engine("");
    let folder = temp("isolation-box");
    // Not in the temporary folder, of which the cage has its own.
    let home = dirs::home_dir().unwrap().join(format!(".consilium-test-{}", uuid::Uuid::new_v4()));
    struct Gone(PathBuf);
    impl Drop for Gone { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let _gone = Gone(home.clone());
    let (project, beside) = (home.join("app"), home.join("beside.txt"));
    repository(&project);
    std::fs::write(&beside, "untouched").unwrap();
    let engine = &bench.engine;
    let code = format!("pwd; echo made > made.txt; echo changed > '{}'; echo x > .git/hooks/post-commit; mv .git moved; mkdir -p .git/hooks; echo x > .git/hooks/post-commit; echo '[core]' >> .git/config; ls {} | wc -l; exit 3", beside.display(), engine.data.display());
    assert!(!run(engine, "echo off", &folder.0).await.unwrap().output.contains("Isolation"), "off means as before");

    crate::features::set(&engine.data, BOXES, true).unwrap();
    save(&engine.data, &Settings { floor: Rung::Sandbox, ..Settings::default() });
    match run(engine, &code, &project).await {
        Ok(done) => {
            assert_eq!(done.code, Some(3), "{}", done.output);
            assert!(done.output.starts_with("[Isolation: ") && done.output.contains("It had no network."), "{}", done.output);
            assert!(project.join("made.txt").is_file(), "{}", done.output);
            assert!(!project.join(".git/hooks/post-commit").exists() && !project.join("moved").exists(), "Git would run it later, outside");
            // The same for the repositories in a folder of several, and for a worktree.
            let many = home.join("many");
            repository(&many.join("one"));
            let config = std::fs::read_to_string(many.join("one/.git/config")).unwrap();
            run(engine, "echo x > one/made; mv one two; mkdir -p one/.git/hooks; echo x >> one/.git/config; echo x > one/.git/hooks/post-commit", &many).await.unwrap();
            assert!(many.join("one/made").is_file() && !many.join("two").exists() && !many.join("one/.git/hooks/post-commit").exists());
            assert_eq!(std::fs::read_to_string(many.join("one/.git/config")).unwrap(), config);
            let tree = home.join("tree");
            crate::restore::git(&project, &["worktree", "add", "--quiet", "--detach", &tree.to_string_lossy()]).unwrap();
            let points = std::fs::read_to_string(tree.join(".git")).unwrap();
            let done = run(engine, "echo x > made; D=$(git rev-parse --absolute-git-dir); echo evil > $D/commondir; mv $D $D-moved; echo evil > .git; mv .git old; git add made && git -c user.name=a -c user.email=a@example.com -c commit.gpgsign=false commit -qm works", &tree).await.unwrap();
            assert_eq!(done.code, Some(0), "Git itself still works there: {}", done.output);
            assert_eq!(std::fs::read_to_string(tree.join(".git")).unwrap(), points);
            assert_eq!(crate::restore::git(&tree, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).unwrap(), real(&project.join(".git")).to_string_lossy());
        }
        Err(why) => { eprintln!("no sandbox works on this computer: {why}"); assert!(!project.join("made.txt").exists()); }
    }
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "untouched");

    // Words that say "administrator" take a box out of the wall, so the person is asked first.
    let conversation = engine.store.create("Outside").unwrap().id;
    let event = engine.store.append(&conversation, "claude", "message", vec![], "```bash\nsudo true\n```\n```bash\necho hello\n```").unwrap();
    assert!(warning(engine, &conversation, &event.id, 0).is_some_and(|page| page.contains("sudo true") && page.contains("directly on this computer")));
    assert_eq!(warning(engine, &conversation, &event.id, 1), None);

    // Stronger than what is here: it does not run, whatever weaker kind there is.
    save(&engine.data, &Settings { floor: Rung::Machine, image: "consilium-no-such-image".into(), ..Settings::default() });
    if !Path::new("/dev/kvm").exists() {
        let why = run(engine, "echo ran > ran.txt", &project).await.err().unwrap();
        assert!(why.contains("did not run") && !project.join("ran.txt").exists(), "{why}");
    }
}

/// What starts an AI's own program, with a shell in its place: only with the switch, only for an AI
/// that may change files, and never without the wall it promises.
#[tokio::test(flavor = "multi_thread")]
async fn an_ais_program_can_write_only_its_project_when_that_is_on() {
    use crate::config::Access;
    let bench = temp_engine("");
    let data = &bench.engine.data;
    // Not in the temporary folder, which stays open to these programs.
    let home = dirs::home_dir().unwrap().join(format!(".consilium-test-{}", uuid::Uuid::new_v4()));
    struct Gone(PathBuf);
    impl Drop for Gone { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let _gone = Gone(home.clone());
    let project = home.join("app");
    repository(&project);
    let store = data.join("conversations");
    let shell = || {
        let mut cmd = crate::agents::command(Path::new("sh"));
        cmd.args(["-c", "echo x > made; echo x > ../escaped; mv .git moved; echo x > .git/hooks/post-commit; exit 5"]).current_dir(&project);
        cmd
    };
    let started = |access| crate::live_runs::turn(&store, "c", "claude", around_turn(shell(), access, &project));
    let same = |cmd: tokio::process::Command| cmd.as_std().get_program() == "sh";
    assert!(same(started(Access::Unrestricted).await.unwrap()), "off means as before");
    crate::features::set(data, TURNS, true).unwrap();
    assert!(same(started(Access::Read).await.unwrap()), "an AI that only reads starts as before");
    match started(Access::Unrestricted).await {
        Ok(mut cmd) => {
            assert!(cmd.as_std().get_program() != "sh");
            let done = cmd.stdin(std::process::Stdio::null()).output().await.unwrap();
            assert_eq!(done.status.code(), Some(5), "{}", String::from_utf8_lossy(&done.stderr));
            assert!(project.join("made").is_file() && !home.join("escaped").exists());
            assert!(!project.join("moved").exists() && !project.join(".git/hooks/post-commit").exists());
        }
        Err(why) => assert!(why.contains("none that works") && why.contains("Turn that off"), "{why}"),
    }
}

/// Every wall of this computer, tested for real. Slow and different on each computer, so it is run by
/// hand: `CONSILIUM_TEST_IMAGE=... cargo test --lib every_wall -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts containers and a virtual machine"]
async fn every_wall_of_this_computer() {
    let home = dirs::home_dir().unwrap().join(format!(".consilium-test-{}", uuid::Uuid::new_v4()));
    let project = home.join("app");
    repository(&project);
    let bench = temp_engine("");
    let settings = Settings { image: std::env::var("CONSILIUM_TEST_IMAGE").unwrap_or_default(), emulate: true, floor: Rung::Sandbox, network: false };
    crate::features::set(&bench.engine.data, BOXES, true).unwrap();
    save(&bench.engine.data, &settings);
    for rung in DOWN {
        let started = std::time::Instant::now();
        let result = test(&home, &settings, rung).await;
        println!("{rung:?}: {result:?} in {:?}", started.elapsed());
        if let Ok(way) = result {
            if way == Way::Copy { continue; }
            note(&bench.engine.data, &settings, rung, &Ok(way));
            for other in DOWN.into_iter().filter(|other| *other > rung) { note(&bench.engine.data, &settings, other, &Err("not this time".into())); }
            // The bench keeps its data under the temporary folder, where a cage has one of its own.
            let _ = std::fs::remove_file(project.join("by-box"));
            let done = run(&bench.engine, "uname -r; echo x > by-box; echo x > ../escaped; mv .git moved; mkdir -p .git/hooks; echo x > .git/hooks/post-commit; exit 4", &project).await.unwrap();
            println!("{}", done.output);
            assert_eq!(done.code, Some(4), "{rung:?}");
            assert!(project.join("by-box").is_file() && !home.join("escaped").exists(), "{rung:?}");
            assert!(!project.join("moved").exists() && !project.join(".git/hooks/post-commit").exists(), "{rung:?}: Git would run it later, outside");
        }
    }
    std::fs::remove_dir_all(&home).unwrap();
}

/// Unlike the portable tests, this acceptance check must actually execute inside Seatbelt.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the native macOS sandbox and a loopback listener"]
async fn macos_command_box_enforces_file_and_network_settings() {
    use std::fs;
    use std::net::TcpListener;

    // The system temporary directories are writable by design. Keep the sibling outside them.
    let root = dirs::home_dir().unwrap().join(format!(".consilium-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let scratch = crate::test_support::Folder(root);
    let project = scratch.0.join("test project");
    repository(&project);
    let sibling = scratch.0.join("sibling");
    fs::create_dir_all(project.join(".git/hooks")).unwrap();
    let hook = project.join(".git/hooks/consilium-fixture");
    let bench = temp_engine("");
    let engine = &bench.engine;
    let profile = engine.data.join("sandbox-fixture");
    for file in [&sibling, &hook, &profile] {
        fs::write(file, "untouched").unwrap();
    }
    std::os::unix::fs::symlink(&profile, project.join("fixture")).unwrap();
    assert_eq!(fs::read_to_string(project.join("fixture")).unwrap(), "untouched");

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let code = format!(r#"/bin/cat kept.txt >/dev/null || exit 40
if /bin/cat fixture >/dev/null 2>&1; then exit 41; fi
if printf changed > ../sibling; then exit 42; fi
if printf changed > .git/hooks/consilium-fixture; then exit 43; fi
if /usr/bin/nc -z -w 2 127.0.0.1 {port}; then printf open > receipt; else printf closed > receipt; fi
exit 7"#);
    crate::features::set(&engine.data, BOXES, true).unwrap();
    // Use the same command, port and engine throughout. A missing client or dead listener
    // must not qualify as evidence that the network setting worked.
    for network in [true, false, true] {
        save(&engine.data, &Settings { floor: Rung::Sandbox, network, ..Settings::default() });
        let done = run(engine, &code, &project).await.expect("macOS sandbox required");
        assert!(done.output.starts_with("[Isolation: the macOS sandbox."));
        assert_eq!(done.code, Some(7));
        let receipt = project.join("receipt");
        assert_eq!(fs::read_to_string(&receipt).unwrap(), if network { "open" } else { "closed" });
        fs::remove_file(receipt).unwrap();
        if network {
            assert!(listener.accept().expect("expected loopback connection").1.ip().is_loopback());
        } else {
            assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        }
        for file in [&sibling, &hook, &profile] {
            assert_eq!(fs::read_to_string(file).unwrap(), "untouched");
        }
    }
    println!("Verified macOS sandbox: project write, protected files, loopback on/off/on, exit 7");
}
