use super::*;
use serde_json::json;

const MODEL: &str = "demo/large:7b";

struct Fixture {
    base: PathBuf,
    local: PathBuf,
    drive: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Fixture {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!("consilium-archive-{}", uuid::Uuid::new_v4()));
        let local = base.join("local");
        let drive = base.join("other drive");
        fs::create_dir_all(local.join("blobs")).unwrap();
        fs::create_dir(&drive).unwrap();
        let layer = |kind: &str, data: &[u8]| {
            let digest = crate::watchdog::hex_encode(&Sha256::digest(data));
            fs::write(local.join(format!("blobs/sha256-{digest}")), data).unwrap();
            json!({"mediaType": kind, "digest": format!("sha256:{digest}"), "size": data.len()})
        };
        let weights = layer("application/vnd.ollama.image.model", b"weights");
        let manifest = json!({
            "config": layer("application/vnd.docker.container.image.v1+json", b"{}"),
            "layers": [weights, layer("application/vnd.ollama.image.template", b"template"), weights],
        });
        let path = local.join(manifest_path(MODEL).unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, manifest.to_string()).unwrap();
        Self { base, local, drive }
    }

    fn plan(&self) -> Result<Plan, String> {
        Plan::prepare(MODEL.into(), &self.local, &self.drive, false)
    }
}

#[test]
fn rejects_ambiguous_names_and_traversal() {
    for bad in [
        "",
        "../demo",
        "/name",
        "org/../tag",
        "foo:..",
        "model:tag:two",
        "a\\b",
        "C:/x",
        "NUL",
        "COM1.exe:tag",
    ] {
        assert!(manifest_path(bad).is_err(), "{bad}");
    }
    assert_eq!(
        manifest_path("llama3.2").unwrap(),
        PathBuf::from("manifests/registry.ollama.ai/library/llama3.2/latest")
    );
}

#[test]
fn archive_controls_belong_only_to_named_models_on_this_ollama_service() {
    let mut entry: crate::customai::CustomAi = serde_json::from_value(json!({
        "id": "demo", "name": "Demo", "model": MODEL, "local": true, "base_url": "http://localhost:11434/v1",
    }))
    .unwrap();
    assert!(local_ollama(&entry));
    entry.host = Some("other-machine".into());
    assert!(!local_ollama(&entry));
    entry.host = Some("local".into());
    assert!(local_ollama(&entry));
    entry.base_url = "http://192.0.2.1:11434/v1".into();
    assert!(!local_ollama(&entry));
    entry.base_url = "http://127.0.0.1:1234/v1".into();
    assert!(!local_ollama(&entry));
    entry.base_url = "http://127.0.0.1:11434/v1".into();
    entry.model.clear();
    assert!(!local_ollama(&entry));
}

#[test]
fn malformed_manifests_cannot_add_unverified_files_to_an_archive() {
    let fixture = Fixture::new();
    let path = fixture.local.join(manifest_path(MODEL).unwrap());
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    doc["config"]["digest"] = json!("sha256:../../unrelated");
    fs::write(&path, doc.to_string()).unwrap();
    assert!(fixture.plan().is_err());
    assert!(!fixture.drive.join("Consilium-models").exists());
}

#[test]
fn preview_is_read_only_and_verified_archives_restore_all_unique_layers() {
    let fixture = Fixture::new();
    let plan = fixture.plan().unwrap();
    assert_eq!(plan.blobs.len(), 3);
    assert_eq!(plan.report.bytes, plan.manifest.size + 2 + 7 + 8);
    assert!(!plan.target.exists());
    plan.copy().unwrap();
    fixture.plan().unwrap().copy().unwrap();
    let empty = fixture.base.join("restored");
    fs::create_dir(&empty).unwrap();
    let restore = Plan::prepare(MODEL.into(), &empty, &fixture.drive, true).unwrap();
    restore.copy().unwrap();
    for item in plan.blobs.iter().chain([&plan.manifest]) {
        for root in [&plan.source, &plan.target, &empty] {
            verify(&root.join(&item.relative), item).unwrap();
        }
    }
}

#[test]
fn corrupted_blob_never_publishes_the_tag_or_leaves_a_partial_file() {
    let fixture = Fixture::new();
    let plan = fixture.plan().unwrap();
    let blob = &plan.blobs[0];
    fs::write(plan.source.join(&blob.relative), vec![0; blob.size as usize]).unwrap();
    assert!(plan.copy().unwrap_err().contains("SHA-256"));
    assert!(plan.source.join(&plan.manifest.relative).is_file());
    assert!(!plan.target.join(&plan.manifest.relative).exists());
    assert_eq!(fs::read_dir(plan.target.join("blobs")).unwrap().count(), 0);
}

#[test]
fn existing_blobs_require_a_valid_digest_before_reuse() {
    let fixture = Fixture::new();
    let plan = fixture.plan().unwrap();
    let blob = &plan.blobs[0];
    let stale = plan.target.join(&blob.relative);
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, vec![0; blob.size as usize]).unwrap();
    assert!(plan.copy().unwrap_err().contains("SHA-256"));
    assert!(!plan.target.join(&plan.manifest.relative).exists());
    verify(&plan.source.join(&blob.relative), blob).unwrap();
    assert_eq!(fs::read(stale).unwrap(), vec![0; blob.size as usize]);
}

#[test]
fn receipt_is_visible_only_while_the_model_is_absent_even_with_drive_disconnected() {
    let fixture = Fixture::new();
    let plan = fixture.plan().unwrap();
    assert!(list_receipts(&fixture.local).unwrap().is_empty());
    plan.copy().unwrap();
    plan.record_archive().unwrap();
    assert!(list_receipts(&fixture.local).unwrap().is_empty());
    fs::rename(plan.source.join(&plan.manifest.relative), fixture.base.join("old-tag")).unwrap();
    let offline = fixture.base.join("offline");
    fs::rename(&fixture.drive, &offline).unwrap();
    let receipts = list_receipts(&fixture.local).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].model, MODEL);
    assert_eq!(receipts[0].bytes, plan.report.bytes);
    assert_eq!(Path::new(&receipts[0].folder).file_name(), fixture.drive.file_name());
    fs::rename(offline, &fixture.drive).unwrap();
    Plan::prepare(MODEL.into(), &fixture.local, &fixture.drive, true)
        .unwrap()
        .copy()
        .unwrap();
    assert!(list_receipts(&fixture.local).unwrap().is_empty());
    assert!(fixture.local.join(receipt_path(MODEL)).exists());
}

#[test]
fn archive_privacy_is_derived_even_without_an_active_member_and_ignores_untrusted_receipt_fields() {
    let mut receipt: Receipt = serde_json::from_value(json!({
        "model": "org/fixture-private-reviewer:latest", "folder": "drive", "bytes": 42, "red_team": "forged"
    })).unwrap();
    assert!(receipt.red_team.is_none());
    receipt.classify(&[]);
    assert_eq!(serde_json::to_value(&receipt).unwrap()["red_team"], "private");

    receipt.model = "ordinary".into();
    receipt.classify(&[]);
    assert!(serde_json::to_value(&receipt).unwrap().get("red_team").is_none());
    let local = crate::customai::LocalModel {
        id: "fixture-archive".into(), name: "fixture-private-reviewer".into(),
        model: "library/ordinary:latest".into(), runner: "ollama".into(), host: None,
    };
    receipt.classify(&[local]);
    assert_eq!(receipt.red_team, Some("private"));
}

#[test]
fn invalid_or_misnamed_receipts_are_ignored() {
    let fixture = Fixture::new();
    let marker = fixture.local.join(receipt_path("never-pulled"));
    fs::create_dir(marker.parent().unwrap()).unwrap();
    fs::write(&marker, b"invalid").unwrap();
    assert!(list_receipts(&fixture.local).unwrap().is_empty());
    for (model, folder) in [
        ("some-other-model", fixture.drive.clone()),
        ("never-pulled", PathBuf::from("../bad")),
    ] {
        fs::write(
            &marker,
            json!({"model": model, "folder": folder, "bytes": 10}).to_string(),
        )
        .unwrap();
        assert!(list_receipts(&fixture.local).unwrap().is_empty());
    }
}

#[test]
fn conflicts_and_overlapping_stores_leave_the_original_intact() {
    let fixture = Fixture::new();
    assert!(Plan::prepare(MODEL.into(), &fixture.local, &fixture.local, false).is_err());
    let plan = fixture.plan().unwrap();
    let tag = plan.target.join(&plan.manifest.relative);
    fs::create_dir_all(tag.parent().unwrap()).unwrap();
    fs::write(&tag, vec![0; plan.manifest.size as usize]).unwrap();
    assert!(fixture.plan().is_err());
    assert!(plan.copy().is_err());
    assert_eq!(fs::read(&tag).unwrap(), vec![0; plan.manifest.size as usize]);
    verify(&plan.source.join(&plan.manifest.relative), &plan.manifest).unwrap();
}

#[test]
fn idle_check_requires_the_same_digest_and_refuses_loaded_aliases() {
    let fixture = Fixture::new();
    let plan = fixture.plan().unwrap();
    let tag = |name: &str, digest: &str| -> OllamaTagModel {
        serde_json::from_value(json!({"name": name, "digest": digest})).unwrap()
    };
    let installed = [tag(MODEL, &plan.manifest.digest)];
    assert!(check_model(&plan, &installed, &[]).is_ok());
    assert!(check_model(&plan, &[tag(MODEL, "changed")], &[]).is_err());
    assert!(check_model(&plan, &[], &[]).is_err());
    assert!(check_model(&plan, &installed, &[tag("alias", &plan.manifest.digest)]).is_err());
    assert!(check_model(&plan, &installed, &[tag(MODEL, "other")]).is_err());
}

#[cfg(unix)]
#[test]
fn linked_target_directory_cannot_redirect_the_copy() {
    let fixture = Fixture::new();
    let plan = fixture.plan().unwrap();
    fs::create_dir(&plan.target).unwrap();
    std::os::unix::fs::symlink(&fixture.base, plan.target.join("blobs")).unwrap();
    assert!(plan.copy().is_err());
    assert!(!plan.target.join(&plan.manifest.relative).exists());
}
