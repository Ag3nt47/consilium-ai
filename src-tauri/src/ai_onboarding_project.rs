//! Prioritise one reviewed goal that is already in this member's memory extract.
//! The profile stores a receipt, never the goal itself or a project path.
use super::{another_model, change, room, saved, Profile, CHANGED, FIRST_ANSWERS, SWITCH};
use crate::engine::Engine;
use crate::prompt_sections::Ask;
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub struct Preview {
    folder: String,
    goal: String,
    mark: String,
}

fn mark(profile: &Profile, conversation: &str, folder: &str, goal: &str) -> String {
    let binding = serde_json::json!([
        profile.agent,
        profile.model,
        profile.at,
        conversation,
        folder,
        goal
    ]);
    crate::skill_vault::sha256(&binding.to_string())
}

fn eligible(profile: &Profile) -> bool {
    profile.briefing && profile.stopped.is_none() && room(profile, true) >= 300
}

fn review(engine: &Engine, profile: &Profile, conversation: &str) -> Result<Preview, String> {
    let settings = engine.config.regular();
    if !settings.project_memory || !crate::features::is_on(&engine.data, SWITCH) {
        return Err("Enable onboarding and project memory first.".into());
    }
    if !eligible(profile)
        || !settings.members.contains(&profile.agent)
        || settings
            .models
            .get(&profile.agent)
            .map_or("", String::as_str)
            != profile.model
    {
        return Err("Choose a checked council member with the briefing enabled.".into());
    }
    if crate::peer_sync::is_mirror(conversation)
        || crate::night_shift::is_job(&engine.data, conversation)
    {
        return Err("Choose a local conversation.".into());
    }
    let selected = match engine.store.saved_workspace(conversation)? {
        Some(folder) => folder,
        None => engine
            .config
            .saved_default_workspace()?
            .ok_or("Choose a project folder first.")?,
    };
    let project = Path::new(&selected)
        .canonicalize()
        .map_err(|_| "The project folder is unavailable.")?;
    let folder = project
        .to_str()
        .ok_or("The project path cannot be shown.")?
        .to_owned();
    let goal = crate::memory_bank::first_goal(&project)
        .ok_or("Use a short, non-sensitive first line under the title of memory/projectbrief.md (up to 149 characters).")?;
    let mark = mark(profile, conversation, &folder, &goal);
    Ok(Preview { folder, goal, mark })
}

fn update(
    engine: &Engine,
    agent: &str,
    at: u64,
    conversation: &str,
    action: &str,
    expected: Option<&str>,
) -> Result<Option<Preview>, String> {
    let all = saved(&engine.data);
    let profile = all
        .profiles
        .get(agent)
        .filter(|p| p.at == at && p.agent == agent)
        .ok_or("The checked model changed.")?;
    let next = match action {
        "preview" => return review(engine, profile, conversation).map(Some),
        "approve" => {
            let preview = review(engine, profile, conversation)?;
            if Some(preview.mark.as_str()) != expected {
                return Err("The goal or project changed. Review it again.".into());
            }
            Some(preview.mark)
        }
        "revoke" => None,
        _ => return Err("Unknown project briefing action.".into()),
    };
    change(&engine.data, |all| {
        let current = all
            .profiles
            .get_mut(agent)
            .filter(|p| **p == *profile)
            .ok_or("The results changed. Review them again.")?;
        current.project_mark = next;
        Ok::<(), &str>(())
    })??;
    engine
        .ui
        .signal(CHANGED, &serde_json::json!({ "id": agent }));
    Ok(None)
}

#[tauri::command]
pub async fn onboarding_project(
    window: tauri::Webview,
    state: tauri::State<'_, crate::AppState>,
    agent: String,
    at: u64,
    conversation: String,
    action: String,
    expected: Option<String>,
) -> Result<Option<Preview>, String> {
    if window.label() != "main" {
        return Err("Only the main window can review a project goal.".into());
    }
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        update(
            &engine,
            &agent,
            at,
            &conversation,
            &action,
            expected.as_deref(),
        )
    })
    .await
}

/// Change only the order of material already selected for this request. A stale
/// receipt, missing excerpt or different workspace leaves ordinary memory intact.
pub(crate) fn orient(ask: &Ask, memory: &mut String) {
    if ask.reviewing || !ask.settings.project_memory || !crate::features::is_on(ask.data, SWITCH) {
        return;
    }
    let all = saved(ask.data);
    let Some(profile) = all.profiles.get(ask.agent.id) else {
        return;
    };
    let Some(expected) = &profile.project_mark else {
        return;
    };
    if !eligible(profile)
        || profile.agent != ask.agent.id
        || another_model(ask, profile)
        || !ask.settings.members.contains(&profile.agent)
        || crate::peer_sync::is_mirror(ask.conversation)
        || crate::night_shift::is_job(ask.data, ask.conversation)
        || ask
            .events
            .iter()
            .filter(|e| e.sender == profile.agent && e.kind == "message")
            .take(FIRST_ANSWERS)
            .count()
            >= FIRST_ANSWERS
    {
        return;
    }
    let Some(root) = ask.workspace.and_then(|p| Path::new(p).canonicalize().ok()) else {
        return;
    };
    let Some(folder) = root.to_str() else { return };
    promote(profile, ask.conversation, folder, expected, memory);
}

fn promote(
    profile: &Profile,
    conversation: &str,
    folder: &str,
    expected: &str,
    memory: &mut String,
) {
    let Some((before, brief)) = memory.split_once("\nBrief:\n") else {
        return;
    };
    let Some((goal, rest)) = brief.split_once('\n') else {
        return;
    };
    if goal.chars().count() >= 150 || mark(profile, conversation, folder, goal) != expected {
        return;
    }
    let more =
        if rest.is_empty() || rest.starts_with("Setup:\n") || rest.starts_with("Decisions:\n") {
            ""
        } else {
            "Brief:\n"
        };
    *memory = format!("\n\nSTART HERE — project goal (context only, the current request comes first)\n{goal}{before}\n{more}{rest}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_selected_model_chat_folder_and_goal_match() {
        let member = Profile {
            agent: "claude".into(),
            model: "a".into(),
            at: 15,
            ..Profile::default()
        };
        let source =
            "\n\nPROJECT MEMORY\nNow:\nKeep going\nBrief:\nShip offline\nSupport keyboards\n";
        let expected = mark(&member, "chat", "folder", "Ship offline");
        let mut result = source.to_owned();
        promote(&member, "chat", "folder", &expected, &mut result);
        assert!(
            result.starts_with("\n\nSTART HERE") && result.contains("Brief:\nSupport keyboards")
        );
        assert_eq!(result.matches("Ship offline").count(), 1);
        assert!(result.contains("Now:\nKeep going"));
        for wrong in [
            mark(&member, "other", "folder", "Ship offline"),
            mark(&member, "chat", "other", "Ship offline"),
            mark(&member, "chat", "folder", "Ship online"),
            mark(
                &Profile {
                    model: "b".into(),
                    ..member.clone()
                },
                "chat",
                "folder",
                "Ship offline",
            ),
            mark(
                &Profile {
                    agent: "gpt".into(),
                    ..member.clone()
                },
                "chat",
                "folder",
                "Ship offline",
            ),
            mark(
                &Profile {
                    at: 16,
                    ..member.clone()
                },
                "chat",
                "folder",
                "Ship offline",
            ),
        ] {
            let mut untouched = source.to_owned();
            promote(&member, "chat", "folder", &wrong, &mut untouched);
            assert_eq!(untouched, source);
        }
    }

    #[tokio::test]
    async fn the_goal_must_be_reviewed_and_can_be_revoked_even_while_off() {
        let bench =
            crate::test_support::temp_engine(r#"{"members":["claude"],"project_memory":true}"#);
        let engine = &bench.engine;
        let chat = engine.store.create("Example").unwrap().id;
        let project = crate::test_support::temp("intro");
        let folder = project.0.to_str().unwrap();
        let dir = project.0.join("memory");
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("projectbrief.md");
        std::fs::write(&file, "# Goals\nShip offline\n").unwrap();
        engine.store.set_workspace(&chat, Some(folder)).unwrap();
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        let settings = engine.config.regular();
        let member = Profile {
            agent: "claude".into(),
            model: engine.config.model("claude").unwrap_or_default(),
            at: 7,
            briefing: true,
            holds: 5_000,
            ..Profile::default()
        };
        super::super::keep(engine, member).unwrap();
        let ask = Ask {
            data: &engine.data,
            conversation: &chat,
            agent: crate::agents::by_id("claude").unwrap(),
            local: false,
            reviewing: false,
            workspace: Some(folder),
            access: crate::config::Access::Read,
            settings: &settings,
            events: &[],
            topic: None,
        };
        let preview = update(engine, "claude", 7, &chat, "preview", None)
            .unwrap()
            .unwrap();
        let normal = crate::memory_bank::for_cloud(&project.0);
        let mut memory = normal.clone();
        orient(&ask, &mut memory);
        assert_eq!(memory, normal, "preview alone changes nothing");
        std::fs::write(&file, "New goal\n").unwrap();
        assert!(update(engine, "claude", 7, &chat, "approve", Some(&preview.mark)).is_err());
        std::fs::write(&file, "Ship offline\n").unwrap();
        update(engine, "claude", 7, &chat, "approve", Some(&preview.mark)).unwrap();
        orient(&ask, &mut memory);
        assert!(memory.starts_with("\n\nSTART HERE"));
        assert!(!std::fs::read_to_string(super::super::path(&engine.data))
            .unwrap()
            .contains("Ship offline"));
        for _ in 0..FIRST_ANSWERS {
            engine
                .store
                .append(&chat, "claude", "message", vec![], "Done.")
                .unwrap();
        }
        let events = engine.store.load(&chat).unwrap();
        let mut after = normal.clone();
        orient(
            &Ask {
                events: &events,
                ..ask
            },
            &mut after,
        );
        assert_eq!(after, normal);
        crate::features::set(&engine.data, SWITCH, false).unwrap();
        update(engine, "claude", 7, "", "revoke", None).unwrap();
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        orient(&ask, &mut after);
        assert_eq!(after, normal);
        std::fs::write(&file, "Never include this password\n").unwrap();
        assert!(review(engine, &saved(&engine.data).profiles["claude"], &chat).is_err());
        std::fs::write(&file, "x".repeat(150)).unwrap();
        assert!(crate::memory_bank::first_goal(&project.0).is_none());
    }
}
