//! Maintenance for public GitHub content installed in Consilium's own data folder.
use crate::{engine::Engine, repo, skill_vault};
use reqwest::{Client, Url};
use std::{sync::Arc, time::Duration};

const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
static CHECK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent("Consilium")
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| error.to_string())
}

fn skill_endpoint(link: &str) -> Result<Url, String> {
    let invalid = "Use a public GitHub Markdown file link like https://github.com/owner/repo/blob/main/path/SKILL.md.";
    let path = link
        .trim()
        .strip_prefix("https://github.com/")
        .ok_or(invalid)?;
    let parts: Vec<_> = path.split('/').collect();
    let [owner, name, "blob", branch, file @ ..] = parts.as_slice() else {
        return Err(invalid.into());
    };
    let slug = format!("{owner}/{name}");
    let plain = |part: &str| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"-_.".contains(&ch))
    };
    if path.len() > 500
        || !crate::update_source::valid(&slug)
        || !plain(branch)
        || !file.iter().all(|part| plain(part))
        || !file
            .last()
            .is_some_and(|part| part.to_ascii_lowercase().ends_with(".md"))
    {
        return Err(invalid.into());
    }
    let file = file.join("/");
    Url::parse(&format!(
        "https://raw.githubusercontent.com/{slug}/refs/heads/{branch}/{file}"
    ))
    .map_err(|_| invalid.into())
}

fn decode_skill(bytes: Vec<u8>) -> Result<String, String> {
    let text = String::from_utf8(bytes).map_err(|_| "The GitHub file must be UTF-8 Markdown.")?;
    if text.trim().is_empty() || text.contains('\0') {
        return Err("The GitHub file must contain Markdown text.".into());
    }
    Ok(text)
}

pub(crate) async fn skill_text(client: &Client, link: &str) -> Result<String, String> {
    let url = skill_endpoint(link)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Could not reach GitHub to check the skill.")?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub returned HTTP {} for the skill.",
            response.status().as_u16()
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The GitHub file download was interrupted.")?
    {
        if bytes.len() + chunk.len() > skill_vault::MAX_TEXT {
            return Err("The GitHub file exceeds the vault's 16 KB limit.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    decode_skill(bytes)
}

#[tauri::command]
pub async fn preview_github_skill(
    state: tauri::State<'_, crate::AppState>,
    url: String,
) -> Result<String, String> {
    if !crate::features::is_on(&state.engine.data, skill_vault::SWITCH) {
        return Err("The skill vault is switched off.".into());
    }
    skill_text(&client()?, &url).await
}

pub(crate) async fn check(engine: &Arc<Engine>, manual: bool) -> Result<String, String> {
    let Ok(_one) = CHECK.try_lock() else {
        return Err("A managed GitHub update check is already running.".into());
    };
    let enabled = || manual || engine.config.get().auto_update_github_content;
    if !enabled() {
        return Ok(String::new());
    }
    let client = client()?;
    let data = engine.data.clone();
    let vault_on = || crate::features::is_on(&engine.data, skill_vault::SWITCH);
    let skills = if vault_on() {
        let vault_data = data.clone();
        tokio::task::spawn_blocking(move || skill_vault::followed(&vault_data))
            .await
            .map_err(|error| error.to_string())?
    } else {
        Vec::new()
    };
    let mut checked = 0;
    let mut updated = 0;
    let mut problems = Vec::new();
    for skill in skills {
        if !enabled() || !vault_on() {
            break;
        }
        checked += 1;
        let id = skill.id.clone();
        let result = match skill_text(&client, skill.url()).await {
            Ok(text) => {
                let engine = engine.clone();
                tokio::task::spawn_blocking(move || {
                    skill_vault::refresh_github(&engine.data, &skill, text, || {
                        (manual || engine.config.get().auto_update_github_content)
                            && crate::features::is_on(&engine.data, skill_vault::SWITCH)
                    })
                })
                .await
                .map_err(|error| error.to_string())?
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(true) => {
                updated += 1;
                skill_vault::changed(engine);
            }
            Ok(false) => {}
            Err(error) => problems.push(format!("{id}: {error}")),
        }
    }
    let engine_for_repos = engine.clone();
    let (repo_count, repo_updates, repo_problems) = tokio::task::spawn_blocking(move || {
        let enabled = || manual || engine_for_repos.config.get().auto_update_github_content;
        let mut count = 0;
        let mut updates = 0;
        let mut errors = Vec::new();
        if enabled() {
            for (owner, name) in repo::followed(&data) {
                if !enabled() {
                    break;
                }
                count += 1;
                match repo::refresh_followed(&data, &owner, &name, enabled) {
                    Ok(true) => updates += 1,
                    Ok(false) => {}
                    Err(error) => errors.push(format!("{owner}/{name}: {error}")),
                }
            }
        }
        (count, updates, errors)
    })
    .await
    .map_err(|error| error.to_string())?;
    problems.extend(repo_problems);
    let mut summary =
        format!("Updated {updated} of {checked} GitHub skills and {repo_updates} of {repo_count} repository snapshots.");
    if !problems.is_empty() {
        summary.push_str(&format!(
            " {} could not be refreshed. {}",
            problems.len(),
            problems
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ")
        ));
    }
    Ok(summary)
}

pub(crate) fn start(engine: Arc<Engine>) {
    tauri::async_runtime::spawn(async move {
        loop {
            let _ = check(&engine, false).await;
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_github_markdown_sources_are_followed() {
        let url =
            skill_endpoint("https://github.com/alice/skills/blob/main/test/SKILL.md").unwrap();
        assert_eq!(
            url.as_str(),
            "https://raw.githubusercontent.com/alice/skills/refs/heads/main/test/SKILL.md"
        );
        for link in [
            "https://github.com.evil.example/alice/skills/blob/main/SKILL.md",
            "https://github.com/alice/skills/blob/main/../SKILL.md",
            "https://github.com/alice/skills/blob/main/%2e%2e/SKILL.md",
            "https://github.com/alice/skills/blob/main/SKILL.md?ref=elsewhere",
            "https://github.com/alice/skills/blob/main/program.exe",
        ] {
            assert!(skill_endpoint(link).is_err(), "{link}");
        }
    }

    #[test]
    fn a_download_must_be_plain_utf8_text() {
        assert_eq!(decode_skill(b"# Skill\n".to_vec()).unwrap(), "# Skill\n");
        for bytes in [b"   ".as_slice(), b"# Skill\0", b"# Skill\xff"] {
            assert!(decode_skill(bytes.to_vec()).is_err());
        }
    }
}
