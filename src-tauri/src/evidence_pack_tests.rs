use super::*;
use crate::change_review::tests::{commit, project, write as put};
use crate::test_support::temp;

fn made(data: &Path, repo: &Path) -> PathBuf {
    let id = make(data, repo).unwrap();
    pack(data, &id).unwrap()
}

fn json_of(path: &Path, name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(path.join(name)).unwrap()).unwrap()
}

fn hash_in(path: &Path, name: &str) -> String {
    json_of(path, MANIFEST)["files"].as_array().unwrap().iter().find(|file| file["path"] == name).unwrap()["sha256"].as_str().unwrap().to_string()
}

#[test]
fn a_pack_says_what_was_found_and_nothing_private() {
    let (data, repo) = (temp("evidence"), project());
    let key = format!("ghp_{}", "A1b2".repeat(10));
    put(&repo.0, "src/a.py", &format!("requests.get(u, verify=False)\ntoken = '{key}'\nx = '<b>'\n"));
    put(&repo.0, "requirements.txt", "flask==3.0.0\n");
    commit(&repo.0, "Add it");
    project_rules::save_own(&data.0, &project_rules::Own { off: ["weak-crypto".to_string()].into(), rules: vec![] }).unwrap();
    let path = made(&data.0, &repo.0);

    let found = check(&path, fingerprint(&data.0).as_deref()).unwrap();
    assert!(found.good && found.ours, "{found:?}");
    let review = json_of(&path, "review.json");
    let rules: Vec<&str> = review["findings"].as_array().unwrap().iter().filter_map(|f| f["rule"].as_str()).collect();
    assert_eq!(rules, ["tls-check-off", "secret-in-change"]);
    let state = |control: &str| json_of(&path, "controls.json").as_array().unwrap().iter().find(|c| c["control"] == control).unwrap()["state"].clone();
    assert_eq!((state("CWE-295"), state("CWE-89"), state("CWE-327")), (json!("findings"), json!("no finding"), json!("switched off")));
    assert_eq!(json_of(&path, "components.cdx.json")["components"][0]["purl"], "pkg:pypi/flask@3.0.0");
    assert_eq!(json_of(&path, "statement.json")["open_work"], false);

    let place = repo.0.to_string_lossy().into_owned();
    for file in std::fs::read_dir(&path).unwrap().flatten() {
        let text = String::from_utf8_lossy(&std::fs::read(file.path()).unwrap()).into_owned();
        assert!(!text.contains(&key), "{:?} holds the secret", file.file_name());
        assert!(!text.contains(&place) && !text.contains(&place.replace('\\', "\\\\")), "{:?} says where the project is", file.file_name());
    }
    let page = std::fs::read_to_string(path.join("report.html")).unwrap();
    assert!(page.contains("Certificates are not checked") && !page.contains("<script") && !page.contains("<b>'"));
}

#[test]
fn npm_upkeep_only_reads_an_intact_pack_signed_here() {
    let (data, repo) = (temp("evidence"), project());
    put(&repo.0, "package-lock.json", r#"{"lockfileVersion":3,"packages":{"node_modules/fixture":{"version":"1.2.3"}}}"#);
    commit(&repo.0, "Add a lock file");
    let path = made(&data.0, &repo.0);
    let id = path.file_name().unwrap().to_str().unwrap();
    assert_eq!(inventory::load(&data.0, id).unwrap().packages, [("fixture".to_string(), "1.2.3".to_string())]);
    assert!(inventory::load(&data.0, &format!("../evidence/{id}")).is_err());
    std::fs::write(path.join("report.html"), "changed").unwrap();
    assert!(inventory::load(&data.0, id).is_err());
    let path = made(&data.0, &repo.0);
    let id = path.file_name().unwrap().to_str().unwrap();
    std::fs::remove_file(data.0.join(KEY)).unwrap();
    assert!(inventory::load(&data.0, id).is_err());
    assert!(!data.0.join(KEY).exists());
}

#[test]
fn every_kind_of_change_is_found() {
    let folder = temp("evidence");
    let tried = drill(&folder.0).unwrap();
    assert_eq!(tried.len(), 5);
    assert!(tried.iter().all(|(_, held)| *held), "{tried:?}");
    assert!(check(&folder.0, None).is_err());
}

#[test]
fn packs_name_the_one_before_and_a_copy_is_never_written_over() {
    let (data, repo, out) = (temp("evidence"), project(), temp("evidence-out"));
    let first = made(&data.0, &repo.0);
    let before = hash(&std::fs::read(first.join(MANIFEST)).unwrap());
    std::thread::sleep(std::time::Duration::from_millis(5));
    let second = made(&data.0, &repo.0);
    assert_eq!(json_of(&second, MANIFEST)["previous"], before);
    let id = second.file_name().unwrap().to_str().unwrap();
    // Looking at the folder on a Mac leaves this, which is no change of the pack.
    std::fs::write(second.join(".DS_Store"), "x").unwrap();
    let copy = copy_to(&data.0, id, &out.0).unwrap();
    assert!(!copy.join(".DS_Store").exists());
    assert!(check(&copy, None).unwrap().good);
    assert!(copy_to(&data.0, id, &out.0).unwrap_err().contains("already"));
    std::fs::write(second.join("review.json"), "{}").unwrap();
    assert!(copy_to(&data.0, id, &data.0).unwrap_err().contains("changed"));
    assert!(pack(&data.0, "../outside").is_err());
}

#[test]
fn a_manifest_that_points_outside_reads_nothing_there() {
    let (folder, signer) = (temp("evidence"), Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap().as_ref()).unwrap());
    let manifest = Manifest { version: 1, id: "x".into(), project: "x".into(), commit: String::new(), created_ms: 0, previous: None, findings: BTreeMap::new(), files: vec![Entry { path: "../secret".into(), size: 1, sha256: hash(b"s") }] };
    let text = serde_json::to_vec(&manifest).unwrap();
    std::fs::write(folder.0.join("inside"), "").unwrap();
    std::fs::write(folder.0.join(SIGNATURE), signer.sign(&text).as_ref()).unwrap();
    std::fs::write(folder.0.join(PUBLIC), pem(signer.public_key().as_ref())).unwrap();
    std::fs::write(folder.0.join(MANIFEST), text).unwrap();
    let found = check(&folder.0, None).unwrap();
    assert!(found.signer.is_some());
    assert_eq!(found.faults, ["The manifest names a file outside the pack: ../secret", "inside is not part of the pack."]);
}

#[test]
fn times_are_written_as_everybody_reads_them() {
    for text in ["1970-01-01T00:00:00Z", "2000-02-29T23:59:59Z", "2026-12-30T09:05:07Z", "2100-03-01T00:00:00Z"] {
        assert_eq!(iso(crate::agents::iso_ms(text).unwrap()), text);
    }
}

/// The check that works without Consilium says the same. Left out where Python is not installed.
#[test]
fn the_script_in_the_pack_agrees() {
    let (data, repo) = (temp("evidence"), project());
    let path = made(&data.0, &repo.0);
    let run = || std::process::Command::new("python3").arg("verify.py").current_dir(&path).env("PYTHONDONTWRITEBYTECODE", "1").output();
    let Ok(done) = run() else { eprintln!("python3 is not here, so the script was not tried"); return };
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    if !done.status.success() && said.is_empty() { eprintln!("python3 does not run here, so the script was not tried"); return; }
    // 2: the files are good, and there is no openssl here that can check the signature.
    let unsigned = done.status.code() == Some(2) && said.contains("NOT CHECKED");
    assert!((done.status.success() && said.contains("Signature: good") || unsigned) && said.contains(&fingerprint(&data.0).unwrap()), "{said}");
    std::fs::write(path.join("review.json"), "{}").unwrap();
    let done = run().unwrap();
    assert!(done.status.code() == Some(1) && String::from_utf8_lossy(&done.stdout).contains("changed: review.json"));
    if unsigned { return; }
    // Everything fits again but the signature: the hashes were written anew.
    let manifest = std::fs::read_to_string(path.join(MANIFEST)).unwrap().replace(&hash_in(&path, "review.json"), &hash(b"{}"));
    std::fs::write(path.join(MANIFEST), manifest).unwrap();
    let said = String::from_utf8_lossy(&run().unwrap().stdout).into_owned();
    assert!(said.contains("the signature does not fit") && !said.contains("changed:"), "{said}");
}
