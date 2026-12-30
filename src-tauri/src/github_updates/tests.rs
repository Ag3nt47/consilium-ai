use super::*;
use crate::test_support::temp;
use std::fs;
mod protocol;

#[test]
fn update_review_only_accepts_the_app_webview() {
    assert!(from_main("main").is_ok());
    for label in ["", "main-child", "web-pane", "popup", "Main"] {
        assert!(from_main(label).is_err());
    }
}

#[test]
fn release_policy_uses_an_exact_three_day_boundary() {
    let published = 1_750_000_000;
    assert_eq!(
        gate(false, false, published, published + 259199, None),
        Gate::Waiting
    );
    assert_eq!(
        gate(false, false, published, published + 259200, None),
        Gate::Activate
    );
    assert_eq!(
        gate(true, false, published, published, None),
        Gate::Activate
    );
    assert_eq!(
        gate(false, true, published, published + 259200, None),
        Gate::Review
    );
    assert_eq!(gate(true, true, published, published, None), Gate::Review);
    assert_eq!(
        gate(false, true, published, published + 259200, Some(Gate::Skip)),
        Gate::Skip
    );
    assert_eq!(
        gate(false, false, published, published - 1, None),
        Gate::Waiting
    );
    assert_eq!(gate(false, false, u64::MAX, published, None), Gate::Waiting);
    assert_eq!(EVERY.as_secs(), 21_600);
}

#[test]
fn no_downgrade_or_build_metadata_update() {
    let current = version("1.2.3").unwrap();
    for v in ["v1.2.3", "1.2.3+build", "v1.2.2"] {
        assert!(!newer(&version(v).unwrap(), &current));
    }
    assert!(version("1.2.4-rc.1").is_err());
    assert!(newer(&version("1.2.4").unwrap(), &current));
}

#[test]
fn paths_cannot_escape_a_repository_or_become_a_command() {
    for bad in [
        "", ".", "..", "../file", "a//b", "a/../b", r"C:\file", "/tmp/a", "x?y", "%2e%2e", "a#ref",
        "a;sh", "con.txt", "-v",
    ] {
        assert!(inventory::validate_path("skill", bad).is_err(), "{bad}");
    }
    assert!(inventory::validate_path("skill", "skills/test/SKILL.md").is_ok());
    assert!(inventory::validate_path("module", "x/{version}").is_err());
    assert!(inventory::validate_path("project", "app-{version}.zip").is_ok());
    assert!(inventory::catalogue_pin("unknown").is_err());
}

#[test]
fn a_review_binds_the_local_copy_remote_text_commit_and_publisher() {
    let mut row = Row {
        id: "skill:test".into(),
        repo: "a/b".into(),
        path: "SKILL.md".into(),
        installed: "1".into(),
        latest: "commit".into(),
        before: "local".into(),
        after: "remote".into(),
        ..Default::default()
    };
    let mut settings = Settings::default();
    assert!(!review(&mut row, &settings, "publisher", "", None).unwrap());
    let token = row.token.clone();
    assert!(review(&mut row, &settings, "publisher", "", Some(&token)).unwrap());
    assert!(review(&mut row, &settings, "other", "", Some(&token)).is_err());
    for mut changed in [
        Row {
            after: "replacement".into(),
            ..row.clone()
        },
        Row {
            before: "edited".into(),
            ..row.clone()
        },
        Row {
            latest: "different".into(),
            ..row.clone()
        },
        Row {
            repo: "other/b".into(),
            ..row.clone()
        },
        Row {
            id: "skill:other".into(),
            ..row.clone()
        },
    ] {
        assert!(review(&mut changed, &settings, "publisher", "", Some(&token)).is_err())
    }
    settings.skipped.insert(row.id.clone(), token.clone());
    assert!(review(&mut row, &settings, "publisher", "", Some(&token)).is_err());
    assert!(!review(&mut row, &settings, "publisher", "", None).unwrap());
    assert_eq!(row.state, "skipped");
}

#[test]
fn settings_are_profile_scoped_locked_and_survive_restart() {
    let data = temp("update-settings");
    let data = &data.0;
    let lock = inventory::lock(data).unwrap();
    assert!(inventory::lock(data).is_err());
    let mut settings = Settings::load(data).unwrap();
    assert!(!settings.paused);
    settings.paused = true;
    settings
        .handled
        .insert("tool:example".into(), "file".into());
    settings.save(data).unwrap();
    drop(lock);
    let saved = Settings::load(data).unwrap();
    assert!(saved.paused);
    assert_eq!(prior(&saved, "tool:example", "file"), Some(Gate::Handled));
    assert!(prior(&saved, "tool:example", "new").is_none());
    fs::write(inventory::root(data).join("sources.json"), b"invalid").unwrap();
    assert!(Settings::load(data).is_err());
}

#[tokio::test]
async fn startup_waits_for_inventory_and_honours_pause_after_contention() {
    let data = temp("startup-check");
    let data = &data.0;
    let guard = BUSY.lock().await;
    let profile = inventory::lock(data).unwrap();
    let library = data.join("skills");
    let request = schedule(data, &library, false);
    tokio::pin!(request);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut request)
            .await
            .is_err()
    );
    Settings {
        paused: true,
        ..Default::default()
    }
    .save(data)
    .unwrap();
    drop(profile);
    drop(guard);
    let view = request.await.unwrap();
    assert!(!view.checking && !view.enabled);
    assert!(inventory::lock(data).is_ok());
}

#[tokio::test]
async fn pruning_is_limited_to_unchanged_managed_files() {
    let data = temp("release-retention");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    let digest = format!("sha256:{}", hash("saved"));
    assert!(inventory::Retained::from_path(data, &data.join("project.zip"), &digest).is_none());
    let stage = Stage::new(data, "project.zip").unwrap();
    let file = stage.file.as_ref().unwrap();
    let record = inventory::Retained::from_path(data, file, &digest).unwrap();
    fs::write(file, b"edited").unwrap();
    record.clone().prune(data).await;
    assert_eq!(fs::read(file).unwrap(), b"edited");
    fs::write(file, b"saved").unwrap();
    record.prune(data).await;
    assert!(!file.exists());
}

#[tokio::test]
async fn tampered_staging_files_are_rejected_and_removed_without_changing_current() {
    let data = temp("update-stage");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    let current = data.join("in-use");
    fs::write(&current, b"installed").unwrap();
    let download = remote::Download {
        name: "app.zip".into(),
        url: String::new(),
        digest: format!("sha256:{}", hash("before")),
        timestamp: 1,
        limit: 6,
    };
    let stage = Stage::new(data, &download.name).unwrap();
    let file = stage.file.clone().unwrap();
    fs::write(&file, b"before").unwrap();
    download.verify(&file).await.unwrap();
    fs::write(&file, b"edited").unwrap();
    assert!(download.verify(&file).await.is_err());
    drop(stage);
    assert!(!file.exists());
    assert_eq!(fs::read(current).unwrap(), b"installed");
}
