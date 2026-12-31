use super::*;

const LISTING: &str = r#"{"tag_name":"v9.1.0","draft":false,"prerelease":false,"assets":[
    {"name":"SHA256SUMS","browser_download_url":"https://x/s","digest":"sha256:0"},
    {"name":"lash-9.1.0-linux-x86_64","browser_download_url":"https://github.com/me/Local-A.I.-Super-Harness/releases/download/v9.1.0/lash-9.1.0-linux-x86_64","digest":"sha256:ab"}]}"#;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("consilium-switchblade-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(folder(&path)).unwrap();
        Self(path)
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> =
            fs::read_dir(folder(&self.0)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_release_is_read_for_this_computer_only() {
    let release = pick(LISTING.as_bytes(), "linux-x86_64").unwrap();
    assert_eq!((release.version.as_str(), release.digest.as_str()), ("9.1.0", "sha256:ab"));
    assert!(pick(LISTING.as_bytes(), "macos-arm64").unwrap_err().contains("no download for this computer"));
    for (from, to) in [("\"draft\":false", "\"draft\":true"), ("\"prerelease\":false", "\"prerelease\":true"), ("v9.1.0\",", "nightly\","), ("{\"tag", "{tag")] {
        assert!(pick(LISTING.replacen(from, to, 1).as_bytes(), "linux-x86_64").is_err(), "{to}");
    }
    // The checks that Consilium's own downloads go through apply here too.
    let good = format!("sha256:{}", "a".repeat(64));
    let check = |repository: &str, url: &str, digest: &str| update::check_release_download(repository, "9.1.0", url, digest);
    assert!(check("me/Local-A.I.-Super-Harness", &release.url, &good).is_ok());
    assert!(check("other/Local-A.I.-Super-Harness", &release.url, &good).is_err());
    assert!(check("me/Local-A.I.-Super-Harness", &release.url, &release.digest).is_err());
}

#[test]
fn only_a_later_version_counts() {
    assert_eq!(newer("0.10.0", "0.9.9").unwrap().to_string(), "0.10.0");
    for version in ["0.9.9", "0.9.8", "1.0.0-beta", "", "../9.9.9"] {
        assert!(newer(version, "0.9.9").is_none(), "{version}");
    }
}

#[tokio::test]
async fn nothing_is_contacted_before_a_repository_is_connected() {
    let home = Folder::new();
    assert_eq!(source(&home.0).await.unwrap(), None);
    if PLATFORM.is_some() {
        assert!(look(&home.0, None).await.unwrap_err().contains("Settings → Updates"));
    }
}

#[test]
fn a_damaged_or_outdated_install_is_cleared_and_the_built_in_engine_answers() {
    let home = Folder::new();
    let version = Version::new(99, 0, 0);
    let write = |version: &str, sha: &str| {
        let receipt = Receipt { version: version.into(), sha256: sha.into() };
        fs::write(folder(&home.0).join(RECEIPT), serde_json::to_vec(&receipt).unwrap()).unwrap();
    };
    for (stated, sha) in [("99.0.0", "0"), (super::super::version(), "0"), ("99.0.0-x", "0")] {
        fs::write(program(&home.0, &version), "not the program").unwrap();
        fs::write(folder(&home.0).join("notes.txt"), "not ours").unwrap();
        write(stated, sha);
        resume(&home.0);
        assert_eq!(home.files(), ["notes.txt"], "{stated}");
    }
    // A file that matches its record but does not run is not kept either.
    assert!(install(&home.0, &version, b"not the program").is_err());
    assert_eq!(home.files(), ["notes.txt"]);
    assert_eq!(built_in("What is 17.5% of 360?").answer.as_deref(), Some("63"));
}

/// A stand-in for a release, as a shell script.
#[cfg(unix)]
fn script(version: &str, body: &str) -> Vec<u8> {
    format!("#!/bin/sh\n[ \"$1\" = engine ] || exit 1\necho '{{\"engine\":\"{version}\",\"protocol\":1}}'\nn=0\nwhile read -r line; do n=$((n+1)); a=null\ncase \"$line\" in *17.5*) a='\"63\"';; *'n * n'*) a='\"55\"';; esac\n{body}\necho \"{{\\\"id\\\":$n,\\\"route\\\":\\\"math\\\",\\\"answer\\\":$a,\\\"hint\\\":\\\"\\\",\\\"location\\\":null}}\"\ndone\n").into_bytes()
}

#[cfg(unix)]
#[test]
fn a_release_is_tried_recorded_resumed_and_left_when_it_fails() {
    let home = Folder::new();
    let version = Version::new(99, 0, 0);
    // One of another version, of another form, or with a wrong answer is not kept.
    assert!(install(&home.0, &version, &script("98.0.0", "")).is_err());
    let other = String::from_utf8(script("99.0.0", "")).unwrap().replace("\"protocol\":1", "\"protocol\":2");
    assert!(install(&home.0, &version, other.as_bytes()).err().unwrap().contains("does not work with this version"));
    assert!(install(&home.0, &version, &script("99.0.0", "a='\"1\"'")).err().unwrap().contains("first questions"));
    assert!(home.files().is_empty());

    // Text from the question reaches it as data, and its environment is empty.
    let program_text = script("99.0.0", "case \"$line\" in *env*) a=\"\\\"${HOME:-none}\\\"\";; *stop*) exit 0;; esac");
    let engine = install(&home.0, &version, &program_text).unwrap();
    assert_eq!(home.files(), ["current.json", "switchblade-99.0.0"]);
    drop(engine);
    let receipt: Receipt = serde_json::from_slice(&fs::read(folder(&home.0).join(RECEIPT)).unwrap()).unwrap();
    assert_eq!(receipt, Receipt { version: "99.0.0".into(), sha256: sha256(&program_text) });

    let engine = Engine::start(&program(&home.0, &version), &version, START).unwrap();
    let mut slot = Slot { engine: Some(engine), failures: 0, dropped: None };
    assert_eq!(slot.plan("$(env)\n\"quoted\"").unwrap().answer.as_deref(), Some("none"));
    // One stop is made good. After several in a row the built-in engine takes over.
    assert!(slot.plan("stop").is_none());
    assert_eq!(slot.plan("What is 17.5% of 360?").unwrap().answer.as_deref(), Some("63"));
    for _ in 0..FAILURES {
        assert!(slot.plan("stop").is_none());
    }
    assert!(slot.engine.is_none() && slot.dropped == Some(version));
    assert!(slot.plan("What is 17.5% of 360?").is_none());
    note(|s| s.error = None);
}

/// Run by hand with SWITCHBLADE_PROGRAM and SWITCHBLADE_VERSION set to a real build.
#[test]
#[ignore = "needs a SwitchBlade program"]
fn a_real_release_installs_and_agrees_with_the_built_in_engine() {
    let home = Folder::new();
    let version = Version::parse(&std::env::var("SWITCHBLADE_VERSION").unwrap()).unwrap();
    let bytes = fs::read(std::env::var("SWITCHBLADE_PROGRAM").unwrap()).unwrap();
    adopt(&home.0, install(&home.0, &version, &bytes).unwrap());
    assert_eq!(status().version, version.to_string());
    for task in ["What is 17.5% of 360?", "Debug src/cache.rs:43:11", "Tell me a story", "Sort these words alphabetically: lime, apple, cherry"] {
        assert_eq!(hold(&SLOT).plan(task).as_ref(), Some(&built_in(task)), "{task}");
    }
    *hold(&SLOT) = Slot::default();
    note(|s| s.version.clear());
    resume(&home.0);
    assert_eq!(status().version, version.to_string());
    *hold(&SLOT) = Slot::default();
    note(|s| s.version.clear());
}
