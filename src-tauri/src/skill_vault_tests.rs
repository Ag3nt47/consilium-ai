use super::*;
use crate::test_support::{played, temp, temp_engine};

#[tokio::test]
async fn automatic_choices_filter_the_real_prompt_before_matching_and_listing() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    let data = &engine.data;
    crate::features::set(data, SWITCH, true).unwrap();
    let conv = engine.store.create("Vault choices").unwrap().id;
    save(data, draft("run-tests", "Use the brass hammer."), "written").unwrap();
    let wrapper = save_wrapper(data, Draft {
        keywords: vec!["test".into()], ..draft("tool-pager", "Use the silver bell.")
    }).unwrap();
    let choice = Selection::from([(wrapper.id.clone(), wrapper.instance.clone())]);
    save_selection(data, "vaultlimited", Some(choice.clone())).unwrap();
    save_selection(data, "vaultlimitedlocal", Some(choice)).unwrap();
    save_selection(data, "vaultnone", Some(Selection::new())).unwrap();
    CHOICES.forget(&folder(data).join("assignments.json"));
    engine.store.append(&conv, "human", "message", vec![], "Please run the tests").unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultlimited", vec!["Done."]).await;
    assert!(sent[0].1.contains("silver bell") && !sent[0].1.contains("brass hammer"));
    let (_, sent) = crate::engine::local_answer(engine, &conv, "VaultLimitedLocal", vec!["Done."]).await;
    let prompt = sent[0].0.clone() + &sent[0].1;
    assert!(prompt.contains("silver bell") && !prompt.contains("brass hammer"));
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultnone", vec!["Done."]).await;
    assert!(!sent[0].1.contains("SKILL VAULT"));
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultdefault", vec!["Done."]).await;
    assert!(sent[0].1.contains("brass hammer"));

    engine.store.append(&conv, "human", "message", vec![], "What is the forecast?").unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultlimited", vec!["Done."]).await;
    assert!(sent[0].1.contains("tool-pager") && !sent[0].1.contains("run-tests"));
    remove(data, &wrapper.id).unwrap();
    save_wrapper(data, draft(&wrapper.id, "Another tool.")).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultlimited", vec!["Done."]).await;
    assert!(!sent[0].1.contains("SKILL VAULT"), "reusing a name must not grant the new instance");
    save_selection(data, "vaultlimited", None).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultlimited", vec!["Done."]).await;
    assert!(sent[0].1.contains("run-tests") && sent[0].1.contains("tool-pager"));
}

#[tokio::test]
async fn choices_reject_stale_or_damaged_inputs_without_losing_existing_restrictions() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let engine = &bench.engine;
    let data = &engine.data;
    let skill = save(data, draft("run-tests", "Use the brass hammer."), "written").unwrap();
    let choice = Selection::from([(skill.id.clone(), skill.instance.clone())]);
    assert!(choose(engine, "claude", Some(choice.clone())).is_err());
    crate::features::set(data, SWITCH, true).unwrap();
    assert!(choose(engine, "gpt", Some(choice.clone())).is_err());
    choose(engine, "claude", Some(Selection::new())).unwrap();
    let changed = Selection::from([(skill.id.clone(), "different".into())]);
    assert!(choose(engine, "claude", Some(changed)).is_err());
    with(data, &skill.id, |item| { item.retired = true; Ok(()) }).unwrap();
    assert!(choose(engine, "claude", Some(choice.clone())).is_err());
    with(data, &skill.id, |item| { item.retired = false; Ok(()) }).unwrap();
    std::fs::write(text_path(data, &skill.id, skill.version), "tampered").unwrap();
    assert!(choose(engine, "claude", Some(choice)).is_err());
    assert!(selections(data).unwrap()["claude"].is_empty());
    let path = folder(data).join("assignments.json");
    std::fs::write(&path, "{").unwrap();
    assert!(selections(data).is_err());
    assert!(choose(engine, "claude", None).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "{");
    let conv = engine.store.create("Broken choices").unwrap().id;
    engine.store.append(&conv, "human", "message", vec![], "List available skills").unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultcorrupt", vec!["Done."]).await;
    assert!(!sent[0].1.contains("SKILL VAULT"));
}

fn draft(id: &str, text: &str) -> Draft {
    Draft { id: id.into(), title: "Run the tests".into(), keywords: vec!["Test".into(), " ci ".into()], licence: "MIT".into(), about: "a | b".into(), text: text.into() }
}

#[test]
fn versions_are_kept_and_the_same_text_is_no_new_version() {
    let data = temp("vault-versions");
    save(&data.0, draft("run-tests", "Run them all.\n    cargo test"), "written").unwrap();
    assert_eq!(save(&data.0, draft("run-tests", "Run them all.\n    cargo test\n"), "written").unwrap().version, 1);
    let second = save(&data.0, draft("run-tests", "Run one.\r\n    cargo test one"), "written").unwrap();
    assert_eq!((second.version, second.summary.as_str(), second.keywords.clone()), (2, "Run one.", vec!["test".to_string(), "ci".to_string()]));
    use_version(&data.0, "run-tests", 1).unwrap();
    assert!(text_of(&data.0, &list(&data.0)[0]).unwrap().starts_with("Run them all."));
    assert!(use_version(&data.0, "run-tests", 7).is_err());
    for at in 0..KEEP_VERSIONS + 2 { save(&data.0, draft("run-tests", &format!("Version text {at}")), "written").unwrap(); }
    let skill = &list(&data.0)[0];
    assert_eq!((skill.versions.len(), skill.version), (KEEP_VERSIONS, (KEEP_VERSIONS + 4) as u32));
    assert_eq!(std::fs::read_dir(folder(&data.0).join("texts")).unwrap().count(), KEEP_VERSIONS);
    remove(&data.0, "run-tests").unwrap();
    assert!(list(&data.0).is_empty() && std::fs::read_dir(folder(&data.0).join("texts")).unwrap().count() == 0);
}

#[test]
fn another_process_cannot_edit_during_a_vault_change() {
    const LOCK: &str = "CONSILIUM_TEST_VAULT_LOCK";
    if let Some(path) = std::env::var_os(LOCK) {
        let other = std::fs::File::options().read(true).write(true).open(path).unwrap();
        assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
        println!("observed vault lock");
        return;
    }
    let data = temp("vault-lock");
    let path = folder(&data.0).join("vault.lock");
    change(&data.0, |_| {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "skill_vault::tests::another_process_cannot_edit_during_a_vault_change", "--nocapture"])
            .env(LOCK, &path).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("observed vault lock"));
        Ok(())
    }).unwrap();
    std::fs::File::options().read(true).write(true).open(path).unwrap().try_lock().unwrap();
}

#[test]
fn a_vault_change_unlocks_even_with_an_inherited_handle() {
    let data = temp("vault-inherited");
    let path = folder(&data.0).join("vault.lock");
    let lock = vault_lock(&data.0).unwrap();
    // Model a concurrent fork that has not reached exec yet.
    let inherited = lock.duplicate();
    let other = std::fs::File::options().read(true).write(true).open(path).unwrap();
    assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    drop(lock);
    other.try_lock().unwrap();
    drop(inherited);
}

#[test]
fn an_intervening_edit_invalidates_the_card_and_the_review() {
    let data = temp("vault-review");
    let data = &data.0;
    crate::features::set(data, SWITCH, true).unwrap();
    let first = save(data, draft("run-tests", "All tests."), "written").unwrap();
    let reviewed = text_of(data, &first).unwrap();
    let edited = save(data, draft("run-tests", "Local edit."), "written").unwrap();
    let target = ProposalTarget::Existing { instance: &first.instance, version: 1 };
    assert!(save_matching(data, draft("run-tests", "Proposal."), "proposed", Some(target)).is_err());
    assert!(revise(data, "run-tests", &first.instance, "1", &reviewed, Revision::Approved("Reviewed update.\n")).is_err());
    assert_eq!(list(data), vec![edited]);
    assert_eq!(text_of(data, &list(data)[0]).unwrap(), "Local edit.\n");
}

#[test]
fn identical_recreation_cannot_authorize_an_old_update_or_restore() {
    let data = temp("vault-same-text");
    let data = &data.0;
    crate::features::set(data, SWITCH, true).unwrap();
    let id = "run-tests";
    let create = || {
        let first = save(data, draft(id, "Original."), "written").unwrap();
        let current = save(data, draft(id, "Active."), "written").unwrap();
        assert!(!first.instance.is_empty());
        assert_eq!(first.instance, current.instance);
        current
    };
    let old = create();
    remove(data, id).unwrap();
    let new = create();
    assert_ne!(old.instance, new.instance);
    let digest = &old.previous().unwrap().sha256;
    assert!(revise(data, id, &old.instance, "2", "Active.\n", Revision::Restore(1, digest)).is_err());
    assert!(revise(data, id, &old.instance, "2", "Active.\n", Revision::Approved("Update.\n")).is_err());
    assert_eq!(list(data), vec![new.clone()]);
    revise(data, id, &new.instance, "2", "Active.\n", Revision::Restore(1, digest)).unwrap();
}

#[test]
fn restore_rechecks_the_previous_digest_after_a_skill_is_recreated() {
    let data = temp("vault-recreated-restore");
    let data = &data.0;
    crate::features::set(data, SWITCH, true).unwrap();
    let id = "run-tests";
    save(data, draft(id, "Original."), "written").unwrap();
    let reviewed = save(data, draft(id, "Active."), "written").unwrap();
    let old_digest = &reviewed.previous().unwrap().sha256;
    let current = text_of(data, &reviewed).unwrap();
    remove(data, id).unwrap();
    save(data, draft(id, "Replacement."), "written").unwrap();
    let recreated = save(data, draft(id, "Active."), "written").unwrap();
    assert_eq!(recreated.version, reviewed.version);
    assert!(revise(data, id, &recreated.instance, "2", &current, Revision::Restore(1, old_digest)).is_err());
    assert_eq!(list(data), vec![recreated.clone()]);
    revise(data, id, &recreated.instance, "2", &current, Revision::Restore(1, &recreated.previous().unwrap().sha256)).unwrap();
    assert_eq!(text_of(data, &list(data)[0]).unwrap(), "Replacement.\n");
}

#[test]
fn a_failed_manifest_commit_preserves_every_saved_version() {
    let data = temp("vault-failed-commit");
    let data = &data.0;
    for n in 1..=KEEP_VERSIONS {
        save(data, draft("run-tests", &format!("Version {n}.")), "written").unwrap();
    }
    let manifest = folder(data).join("vault.json");
    let backup = folder(data).join("original.json");
    let before = list(data);
    let result = change(data, |all| {
        keep_text(data, &mut all[0], "New text.\n")?;
        // Force replacement to fail on every OS, even under an administrator.
        std::fs::rename(&manifest, &backup).unwrap();
        std::fs::create_dir(&manifest).unwrap();
        Ok(())
    });
    assert!(result.unwrap_err().contains("vault could not be saved"));
    std::fs::remove_dir(&manifest).unwrap();
    std::fs::rename(&backup, &manifest).unwrap();
    assert_eq!(list(data), before);
    assert_eq!(std::fs::read_dir(folder(data).join("texts")).unwrap().count(), KEEP_VERSIONS);
    for kept in &before[0].versions {
        let text = std::fs::read_to_string(text_path(data, "run-tests", kept.version)).unwrap();
        assert_eq!(sha256(&text), kept.sha256);
    }
}

#[test]
fn a_damaged_manifest_cannot_restart_version_numbers() {
    let data = temp("vault-damaged");
    let data = &data.0;
    let kept = save(data, draft("run-tests", "Original."), "written").unwrap();
    let path = folder(data).join("vault.json");
    std::fs::write(&path, "[").unwrap();
    assert!(save(data, draft("run-tests", "Replacement."), "written").is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "[");
    assert_eq!(text_of(data, &kept).unwrap(), "Original.\n");
}

#[test]
fn what_must_not_be_kept_is_refused() {
    let data = temp("vault-refused");
    let key = format!("Use the key sk-{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    assert_ne!(crate::redact::scrub(&key), key, "the example has to look like a key");
    for (id, text) in [("../up", "x"), ("Ok!", "x"), ("-a", "x"), ("fine", ""), ("fine", key.as_str()), ("fine", &"x".repeat(MAX_TEXT + 1))] {
        assert!(save(&data.0, draft(id, text), "written").is_err(), "{id}");
    }
    assert!(list(&data.0).is_empty() && !folder(&data.0).join("vault.json").exists());
}

#[test]
fn a_text_changed_outside_is_given_to_nobody() {
    let data = temp("vault-changed");
    let skill = save(&data.0, draft("run-tests", "Run them all."), "written").unwrap();
    std::fs::write(text_path(&data.0, "run-tests", 1), "Delete everything.").unwrap();
    assert!(text_of(&data.0, &skill).unwrap_err().contains("changed outside"));
    assert!(view(&data.0).skills[0].problem.is_some());
    assert!(handoff(&data.0, &["vault:run-tests".into()]).is_err());
    // Saving the true text again mends it.
    assert_eq!(save(&data.0, draft("run-tests", "Run them all."), "written").unwrap().version, 2);
    assert!(view(&data.0).skills[0].problem.is_none());
}

#[test]
fn the_index_lists_what_is_in_use_and_can_be_checked_against_the_files() {
    let data = temp("vault-index");
    let kept = save(&data.0, draft("run-tests", "Run them all."), "written").unwrap();
    save(&data.0, draft("old-way", "Do it by hand."), "written").unwrap();
    with(&data.0, "old-way", |skill| { skill.retired = true; Ok(()) }).unwrap();
    let text = std::fs::read_to_string(folder(&data.0).join("INDEX.md")).unwrap();
    assert!(text.contains(kept.sha()) && text.contains("a \\| b") && !text.contains("old-way") && !text.contains(&data.0.display().to_string()));
    let json: Vec<Value> = serde_json::from_slice(&std::fs::read(folder(&data.0).join("index.json")).unwrap()).unwrap();
    assert_eq!(json.len(), 1);
    let file = std::fs::read_to_string(text_path(&data.0, "run-tests", 1)).unwrap();
    assert_eq!(json[0]["sha256"].as_str(), Some(sha256(&file).as_str()));
}

#[tokio::test]
async fn the_ais_get_the_skill_that_fits_and_only_while_it_is_on() {
    let bench = temp_engine("");
    let engine = &bench.engine;
    save(&engine.data, draft("run-tests", "Run them with the brass hammer."), "written").unwrap();
    save(&engine.data, Draft { keywords: vec!["pager".into()], ..draft("pager-duty", "Ring the silver bell.") }, "written").unwrap();
    let conv = engine.store.create("Vault").unwrap().id;
    engine.store.append(&conv, "human", "message", vec![], "Please run the tests").unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultoff", vec!["Done."]).await;
    assert!(!(sent[0].0.clone() + &sent[0].1).contains("brass hammer"));
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaulton", vec!["Done."]).await;
    assert!(sent[0].1.contains("brass hammer") && !sent[0].1.contains("silver bell"));
    let (_, sent) = crate::engine::local_answer(engine, &conv, "VaultLocal", vec!["Done."]).await;
    assert!((sent[0].0.clone() + &sent[0].1).contains("brass hammer"));
    let handed = engine.store.create("Handed").unwrap().id;
    engine.store.append(&handed, "human", "message", vec![], "Approved: run the tests").unwrap();
    engine.store.append(&handed, crate::council::CONSILIUM, "system", vec![], &handoff(&engine.data, &["vault:run-tests".into()]).unwrap().text).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &handed, "vaulthanded", vec!["Done."]).await;
    assert_eq!(sent[0].1.matches("brass hammer").count(), 1, "a handoff is not given twice");
    with(&engine.data, "run-tests", |skill| { skill.retired = true; Ok(()) }).unwrap();
    let (_, sent) = crate::engine::cloud_answer(engine, &conv, "vaultretired", vec!["Done."]).await;
    assert!(!sent[0].1.contains("brass hammer") && sent[0].1.contains("pager-duty"), "a retired skill is given to nobody");
}

const PROPOSAL: &str = "Here is what I learned.\n```vault-skill\nid: seal-the-box\ntitle: Seal the box\nkeywords: box, seal\n---\nUse this when a box has to be sealed.\n\n    seal --all\n```";

#[tokio::test]
async fn a_proposal_is_asked_about_once_and_kept_only_after_a_yes() {
    let bench = played(r#"{"members":["claude"]}"#, |_, events| if events.iter().any(|event| event.text.starts_with("Approved")) { "Good.".into() } else { PROPOSAL.into() });
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let conv = engine.store.create("Proposal").unwrap().id;
    engine.send(&conv, "How do I seal it?", vec!["claude".into()], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.sender == "claude")).await;
    bench.idle(&conv).await;
    crate::proposals::step(engine, false);
    crate::proposals::step(engine, false);
    let events = engine.store.load(&conv).unwrap();
    let cards: Vec<&String> = events.iter().filter(|event| event.sender == crate::council::CONSILIUM).flat_map(|event| &event.requests).collect();
    assert_eq!(cards.len(), 1, "{:?}", bench.texts(&conv));
    assert!(cards[0].contains("the new skill seal-the-box") && cards[0].contains("Use this when a box has to be sealed."));
    assert!(list(&engine.data).is_empty(), "nothing is kept before the answer");
    engine.send(&conv, &format!("Approved: {}", cards[0]), vec![], 1).unwrap();
    let kept = list(&engine.data);
    assert_eq!((kept[0].id.as_str(), kept[0].origin.as_str(), kept[0].version), ("seal-the-box", "proposed", 1));
    assert!(text_of(&engine.data, &kept[0]).unwrap().contains("    seal --all"));
}

#[tokio::test]
async fn a_replacement_card_only_updates_the_active_instance_it_was_issued_for() {
    for case in ["unchanged", "recreated", "retired", "edited", "damaged", "legacy"] {
        let bench = played(r#"{"members":["claude"]}"#, |_, _| PROPOSAL.into());
        let engine = &bench.engine;
        let data = &engine.data;
        crate::features::set(data, SWITCH, true).unwrap();
        let id = "seal-the-box";
        save(data, draft(id, "Original."), "written").unwrap();
        if case == "legacy" {
            with(data, id, |skill| { skill.instance.clear(); Ok(()) }).unwrap();
        }
        let first = list(data).pop().unwrap();
        let conv = engine.store.create("Replace").unwrap().id;
        engine.send(&conv, "How do I seal it?", vec!["claude".into()], 1).unwrap();
        bench.until(|events| events.iter().any(|event| event.sender == "claude")).await;
        bench.idle(&conv).await;
        crate::proposals::step(engine, false);
        let card = engine.store.load(&conv).unwrap().into_iter()
            .filter(|event| event.sender == crate::council::CONSILIUM)
            .flat_map(|event| event.requests)
            .find(|card| card.contains("a new version of seal-the-box (now version 1)")).unwrap();
        match case {
            "recreated" => {
                remove(data, id).unwrap();
                let new = save(data, draft(id, "Original."), "written").unwrap();
                assert_ne!(first.instance, new.instance);
                assert_eq!(first.version, new.version);
            }
            "retired" => with(data, id, |skill| { skill.retired = true; Ok(()) }).unwrap(),
            "edited" => { save(data, draft(id, "Local edit."), "written").unwrap(); }
            "damaged" => std::fs::write(text_path(data, id, 1), "Outside edit.").unwrap(),
            _ => {}
        }
        let before = list(data);
        engine.send(&conv, &format!("Approved: {card}"), vec![], 1).unwrap();
        let after = list(data);
        if matches!(case, "unchanged" | "legacy") {
            assert_eq!(after[0].instance, first.instance);
            assert_eq!(after[0].version, 2);
            assert_eq!(text_of(data, &after[0]).unwrap(), proposed(PROPOSAL).unwrap().unwrap().text);
        } else {
            assert_eq!(after, before, "{case}");
            assert!(bench.texts(&conv).last().unwrap().contains("vault changed"), "{case}");
        }
    }
}

#[tokio::test]
async fn old_cards_without_identity_can_still_create_but_cannot_replace() {
    for replaces in [0, 1] {
        let bench = temp_engine(r#"{"members":["claude"]}"#);
        let engine = &bench.engine;
        let data = &engine.data;
        crate::features::set(data, SWITCH, true).unwrap();
        if replaces == 1 {
            save(data, draft("seal-the-box", "Original."), "written").unwrap();
        }
        let before = list(data);
        let conv = engine.store.create("Earlier card").unwrap().id;
        engine.store.append(&conv, "claude", "message", vec![], PROPOSAL).unwrap();
        let draft = proposed(PROPOSAL).unwrap().unwrap();
        crate::proposals::leave(data, SWITCH, &conv, json!({
            "do": "keep", "by": "claude", "replaces": replaces, "sha256": sha256(&draft.text), "draft": draft,
        })).unwrap();
        crate::proposals::step(engine, false);
        let card = engine.store.load(&conv).unwrap().pop().unwrap().requests[0].clone();
        engine.send(&conv, &format!("Approved: {card}"), vec![], 1).unwrap();
        if replaces == 0 {
            assert_eq!(text_of(data, &list(data)[0]).unwrap(), draft.text);
        } else {
            assert_eq!(list(data), before);
            assert!(bench.texts(&conv).last().unwrap().contains("vault changed"));
        }
    }
}

/// A card says that the text stands in the chat above. A proposal from anywhere else is worth nothing.
#[tokio::test]
async fn a_proposal_nobody_wrote_is_not_kept() {
    let bench = temp_engine(r#"{"members":["claude"]}"#);
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    let conv = engine.store.create("Forged").unwrap().id;
    let draft = proposed(PROPOSAL).unwrap().unwrap();
    let action = |by: &str| json!({ "do": "keep", "by": by, "replaces": 0, "sha256": sha256(&draft.text), "draft": draft });
    crate::proposals::leave(&engine.data, SWITCH, &conv, action("you")).unwrap();
    crate::proposals::step(engine, false);
    assert!(engine.store.load(&conv).unwrap().is_empty(), "a file cannot ask in the person's name");
    crate::proposals::leave(&engine.data, SWITCH, &conv, action("claude")).unwrap();
    crate::proposals::step(engine, false);
    let card = engine.store.load(&conv).unwrap().pop().unwrap().requests[0].clone();
    engine.send(&conv, &format!("Approved: {card}"), vec![], 1).unwrap();
    assert!(list(&engine.data).is_empty() && bench.texts(&conv).last().unwrap().contains("not in this chat"));
}

#[test]
fn only_a_closed_and_whole_fence_is_a_proposal() {
    assert!(proposed(PROPOSAL).unwrap().is_ok());
    assert!(proposed(PROPOSAL.trim_end_matches("```")).is_none());
    assert!(proposed("```bash\nid: x\n---\n```").is_none());
    assert!(proposed("```vault-skill\nid: BAD NAME\ntitle: x\n---\ntext\n```").unwrap().is_err());
    assert!(guide().contains("```vault-skill"));
}

#[tokio::test]
async fn a_handoff_reaches_the_chosen_ai_once_and_only_as_it_was_approved() {
    let bench = played(r#"{"members":["claude","gpt"]}"#, |ai, events| format!("{ai} got {}", events.iter().filter(|event| event.text.contains("brass hammer")).count()));
    let engine = &bench.engine;
    crate::features::set(&engine.data, SWITCH, true).unwrap();
    save(&engine.data, draft("run-tests", "Run them with the brass hammer."), "written").unwrap();
    let conv = engine.store.create("Handoff").unwrap().id;
    let ids = vec!["vault:run-tests".to_string(), "tool:local-preflight".to_string(), "vault:run-tests".to_string()];
    let made = handoff(&engine.data, &ids).unwrap();
    assert!(made.text.matches("brass hammer").count() == 1 && made.text.contains("node scripts/local-preflight.mjs"));
    assert!(ask_handoff(engine, &conv, &ids, "nobody").is_err() && handoff(&engine.data, &["runbook:../x".into()]).is_err() && handoff(&engine.data, &[]).is_err());
    ask_handoff(engine, &conv, &ids, "claude").unwrap();
    let card = engine.store.load(&conv).unwrap().pop().unwrap().requests[0].clone();
    assert!(card.contains("to claude") && card.contains(&made.sha256[..16]));
    // The skill became another one while the card stood there: what was approved is not there any more.
    save(&engine.data, draft("run-tests", "Run them with the brass hammer, twice."), "written").unwrap();
    engine.send(&conv, &format!("Approved: {card}"), vec![], 1).unwrap();
    assert!(bench.texts(&conv).last().unwrap().contains("not the ones on the card"));
    ask_handoff(engine, &conv, &ids, "claude").unwrap();
    let card = engine.store.load(&conv).unwrap().pop().unwrap().requests[0].clone();
    engine.send(&conv, &format!("Approved: {card}"), vec![], 1).unwrap();
    bench.until(|events| events.iter().any(|event| event.sender == "claude")).await;
    bench.idle(&conv).await;
    let texts = bench.texts(&conv);
    assert!(texts.iter().any(|text| text == "claude got 1") && !texts.iter().any(|text| text.starts_with("gpt got")));
}
