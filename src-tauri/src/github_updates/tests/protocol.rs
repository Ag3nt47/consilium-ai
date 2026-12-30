use super::*;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const REPO: &str = "alice/guide";
fn source(path: &str) -> inventory::Link {
    inventory::Link {
        repo: REPO.into(),
        path: path.into(),
        pin: (10, 20),
        ..Default::default()
    }
}

// All requests (including asset bytes) go to loopback. Production has no endpoint override.
async fn fixture(answers: Vec<String>) -> Github {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut github = Github::new().unwrap();
    github.fixture = Some(listener.local_addr().unwrap());
    tokio::spawn(async move {
        for body in answers {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                if stream.read_line(&mut line).await.unwrap() == 0 {
                    return;
                }
                if line == "\r\n" {
                    break;
                }
            }
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    });
    github
}

fn repo(owner: u64) -> String {
    json!({"id":10,"full_name":REPO,"owner":{"id":owner},"private":false}).to_string()
}
fn release(tag: &str, stamp: &str, content: &str) -> serde_json::Value {
    json!({
        "tag_name":tag, "published_at":"2024-01-01T00:00:00Z","draft":false,"prerelease":false,
        "assets":[{"name":"guide.zip","updated_at":stamp,"state":"uploaded","size":content.len(),
            "browser_download_url":format!("https://github.com/{REPO}/releases/download/{tag}/guide.zip"),
            "digest":format!("sha256:{}",hash(content))}]
    })
}
fn project(link: &inventory::Link) -> Entry {
    Entry::new(
        Row {
            id: "project:test".into(),
            kind: "project".into(),
            installed: link.version.clone(),
            ..Default::default()
        },
        Local::Project,
        Some(link.clone()),
    )
}

#[tokio::test]
async fn skills_share_a_verified_head_within_one_pinned_repository() {
    let github = fixture(vec![
        repo(20),
        json!({"sha":"a".repeat(40)}).to_string(),
        "first".into(),
        "second".into(),
    ])
    .await;
    let (first, _) = github.skill(REPO, "a.md", (10, 20)).await.unwrap();
    let (second, text) = github.skill(REPO, "b.md", (10, 20)).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(text, "second\n");
}

#[tokio::test]
async fn newer_files_on_hold_do_not_starve_an_eligible_stable_release() {
    let data = temp("eligible-release");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    let mut settings = Settings::default();
    let mut entry = project(&source("guide.zip"));
    settings
        .links
        .insert(entry.row.id.clone(), entry.source.clone().unwrap());
    let recent = release("v3.0.0", "2099-01-01T00:00:00Z", "later");
    let eligible = release("v2.0.0", "2024-01-01T00:00:00Z", "safe");
    let old = release("v1.0.0", "2023-01-01T00:00:00Z", "old");
    let releases =
        json!([old,{"draft":true,"published_at":null},eligible,recent,{"prerelease":true}]);
    let github = fixture(vec![
        repo(20),
        releases.to_string(),
        "safe".into(),
        repo(20),
    ])
    .await;
    Check {
        data,
        github: &github,
        settings: &mut settings,
    }
    .one(&mut entry, None)
    .await
    .unwrap();
    assert_eq!(entry.row.wait_version, "v3.0.0");
    assert_eq!(entry.row.installed, "2.0.0");
    let settings = Settings::load(data).unwrap();
    let saved = &settings.links["project:test"];
    assert_eq!(fs::read_to_string(&saved.location).unwrap(), "safe");
    assert_eq!(saved.revision, format!("sha256:{}", hash("safe")));
}

#[tokio::test]
async fn changed_checksum_restarts_hold_even_for_a_backdated_file_and_survives_restart() {
    let data = temp("release-swap");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    let link = source("guide.zip");
    let start = now();
    let mut until = 0;
    for (index, content) in ["first", "other", "other"].iter().enumerate() {
        let mut settings = Settings::load(data).unwrap();
        let mut entry = project(&link);
        let github = fixture(vec![
            repo(20),
            json!([release("v1.0.0", "2024-01-01T00:00:00Z", content)]).to_string(),
        ])
        .await;
        let mut check = Check {
            data,
            github: &github,
            settings: &mut settings,
        };
        check.github.identify(REPO, Some(link.pin)).await.unwrap();
        let choice = check.candidate(&mut entry.row, None, &link).await.unwrap();
        if index == 0 {
            assert!(choice.is_some());
            continue;
        }
        assert!(choice.is_none() && entry.row.replaced);
        assert!(entry.row.wait_until >= start + remote::HOLD);
        if index == 1 {
            until = entry.row.wait_until;
        }
        assert_eq!(entry.row.wait_until, until);
    }
}

#[tokio::test]
async fn publisher_transfer_or_bad_download_keeps_the_active_release_intact() {
    let data = temp("failed-release");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    let mut settings = Settings::default();
    let original = data.join("original.zip");
    fs::write(&original, b"original").unwrap();
    let link = inventory::Link {
        version: "1.0.0".into(),
        location: original.display().to_string(),
        ..source("guide.zip")
    };
    settings.links.insert("project:test".into(), link.clone());
    settings.save(data).unwrap();
    let metadata = json!([release("v2.0.0", "2024-01-01T00:00:00Z", "good")]).to_string();
    for replies in [
        vec![repo(99)],
        vec![repo(20), metadata.clone(), "evil".into()],
        vec![repo(20), metadata.clone(), "good".into(), repo(99)],
    ] {
        let github = fixture(replies).await;
        let mut entry = project(&link);
        assert!(Check {
            data,
            github: &github,
            settings: &mut settings
        }
        .one(&mut entry, None)
        .await
        .is_err());
        assert_eq!(
            Settings::load(data).unwrap().links["project:test"].version,
            "1.0.0"
        );
        assert_eq!(fs::read(&original).unwrap(), b"original");
        assert_eq!(fs::read_dir(inventory::root(data)).unwrap().count(), 2);
    }
}

#[tokio::test]
async fn unsigned_archive_is_parked_and_checked_again_on_approval() {
    let data = temp("review-installer");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    let mut settings = Settings::default();
    let name = "jadx-2.0.0.zip";
    let release = release("v2.0.0", "2024-01-01T00:00:00Z", "good");
    let metadata = json!([release])
        .to_string()
        .replace("guide.zip", name)
        .replace(REPO, "skylot/jadx");
    let (id, owner) = inventory::catalogue_pin("jadx").unwrap();
    let repo =
        json!({"id":id,"owner":{"id":owner},"full_name":"skylot/jadx","private":false}).to_string();
    let entry = || {
        Entry::new(
            Row {
                id: "tool:jadx".into(),
                kind: "tool".into(),
                installed: "1.0.0".into(),
                ..Default::default()
            },
            Local::Tool(catalogue::Tool {
                id: "jadx".into(),
                name: "JADX".into(),
                repo: "skylot/jadx".into(),
                version: "1.0.0".into(),
                target: data.join("jadx"),
            }),
            Some(inventory::Link {
                repo: "skylot/jadx".into(),
                pin: (id, owner),
                ..Default::default()
            }),
        )
    };
    let mut shown = entry();
    let github = fixture(vec![repo.clone(), metadata.clone(), "good".into()]).await;
    Check {
        data,
        settings: &mut settings,
        github: &github,
    }
    .one(&mut shown, None)
    .await
    .unwrap();
    assert_eq!(shown.row.state, "review");
    let token = &shown.row.token;
    let parked = inventory::root(data).join(format!("review-{token}"));
    assert_eq!(fs::read(&parked).unwrap(), b"good");
    fs::write(&parked, b"evil").unwrap();
    let github = fixture(vec![repo, metadata]).await;
    let error = Check {
        data,
        settings: &mut settings,
        github: &github,
    }
    .one(&mut entry(), Some(token))
    .await
    .unwrap_err();
    assert!(error.contains("Checksum mismatch"), "{error}");
    assert!(settings.handled.is_empty() && !parked.exists());
}

#[tokio::test]
async fn prompt_uses_only_approved_skill_text_and_can_restore_it() {
    use crate::{config, features, skill_vault};
    let data = temp("approved-prompt");
    let data = &data.0;
    let _lock = inventory::lock(data).unwrap();
    features::set(data, skill_vault::SWITCH, true).unwrap();
    skill_vault::save_wrapper(
        data,
        skill_vault::Draft {
            id: "run-tests".into(),
            title: "Run tests".into(),
            keywords: vec!["tests".into()],
            licence: "MIT".into(),
            text: "Original instructions.".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let prompt = || {
        skill_vault::for_prompt(&crate::prompt_sections::Ask {
            data,
            conversation: "c",
            agent: crate::agents::by_id("claude").unwrap(),
            local: false,
            reviewing: false,
            workspace: None,
            access: config::Access::Read,
            settings: &config::Council::default(),
            events: &[crate::guides::tests::said("human", "run-tests tests")],
            topic: None,
        })
    };
    let entry = || {
        let item = content::installed(data).unwrap().pop().unwrap();
        Entry::new(
            Row {
                id: "skill:run-tests".into(),
                kind: "skill".into(),
                installed: item.version.clone(),
                ..Default::default()
            },
            Local::Content(item),
            Some(source("SKILL.md")),
        )
    };
    let mut settings = Settings::default();
    let commits = json!({"sha":"1".repeat(40)}).to_string();
    let mut shown = entry();
    let github = fixture(vec![repo(20), commits.clone(), "New instructions.".into()]).await;
    Check {
        data,
        github: &github,
        settings: &mut settings,
    }
    .one(&mut shown, None)
    .await
    .unwrap();
    assert_eq!(shown.row.state, "review");
    assert!(prompt().contains("Original instructions.") && !prompt().contains("New instructions."));
    let token = shown.row.token;
    let github = fixture(vec![
        repo(20),
        commits.clone(),
        "Other instructions.".into(),
    ])
    .await;
    assert!(Check {
        data,
        github: &github,
        settings: &mut settings
    }
    .one(&mut entry(), Some(&token))
    .await
    .is_err());
    assert!(prompt().contains("Original instructions."));
    let github = fixture(vec![
        repo(20),
        commits,
        "New instructions.".into(),
        repo(20),
    ])
    .await;
    Check {
        data,
        github: &github,
        settings: &mut settings,
    }
    .one(&mut entry(), Some(&token))
    .await
    .unwrap();
    assert!(prompt().contains("New instructions."));
    content::restore(data, &content::installed(data).unwrap()[0], 1).unwrap();
    assert!(prompt().contains("Original instructions."));
}
