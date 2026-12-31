use super::*;

fn page(pane: &str, now: &str) -> Shown { Shown { pane: pane.into(), now: now.into() } }
fn action(plan: &PanePlan) -> Value { json!({ "plan": plan, "by": "claude" }) }

#[test]
fn a_plan_is_for_one_open_page_and_the_card_says_all_of_it() {
    let open = [page("https://mail.example.com/", "https://mail.example.com/inbox?id=7"), page("https://other.example.com/", "https://other.example.com/")];
    let plan = read(r#"{"pane":"https://mail.example.com/inbox","also":["accounts.example.com"],"steps":[{"click":"Drafts"},{"fill":"To","text":"Ada"},{"open":"https://help.example.com/a"},{"shot":"after"}]}"#, &open).unwrap();
    assert_eq!((plan.pane.as_str(), plan.from.as_str()), ("https://mail.example.com/", "https://mail.example.com/inbox"));
    assert_eq!(plan.places, ["accounts.example.com:443", "help.example.com:443", "mail.example.com:443"]);
    let said = words(&action(&plan)).unwrap();
    for part in ["YOUR open web page https://mail.example.com/inbox (the end of its address is not shown)", "with YOUR sign-ins", "only while it is on accounts.example.com, help.example.com, mail.example.com:",
        "(1) click “Drafts”", "(2) type “Ada” into “To”", "(3) open https://help.example.com/a", "(4) take the picture “after”", "text and pictures to the AIs"] {
        assert!(said.contains(part), "{part} is not in {said}");
    }
    assert!(!said.contains("id=7"));
}

#[test]
fn what_is_not_for_an_open_page_is_refused_and_no_open_address_is_given_away() {
    let open = [page("https://a.example.com/1", "https://a.example.com/x?one"), page("https://a.example.com/2", "https://a.example.com/x?two")];
    let plan = |pane: &str, steps: &str| read(&format!(r#"{{"pane":"{pane}","steps":[{steps}]}}"#), &open);
    for (pane, steps, why) in [
        ("https://b.example.com/", r#"{"click":"Go"}"#, "No open web pane"),
        ("https://a.example.com/x", r#"{"click":"Go"}"#, "More than one"),
        ("https://a.example.com/1", "", "1 to 25"),
        ("https://a.example.com/1", r#"{"size":[390,844]}"#, "separate browser"),
        ("https://a.example.com/1", r#"{"expect_response":"/api"}"#, "separate browser"),
        ("https://a.example.com/1", r#"{"open":"http://example.com/"}"#, "public https"),
        ("https://a.example.com/1", r#"{"open":"https://192.168.1.1/"}"#, "public https"),
        ("https://a.example.com/1", r#"{"run":"alert(1)"}"#, "unknown field"),
    ] {
        let told = plan(pane, steps).unwrap_err();
        assert!(told.contains(why) && !told.contains("?one"), "{pane} {steps}: {told}");
    }
    assert!(plan("https://a.example.com/x?two", r#"{"click":"Go"}"#).is_ok_and(|plan| plan.pane == "https://a.example.com/2"));
}

#[test]
fn one_plan_works_in_a_page_at_a_time_and_stop_finds_it() {
    let turn = Turn::take("https://turn.example.com/").unwrap();
    assert!(Turn::take("https://turn.example.com/").is_err());
    assert!(super::super::stop(Some("pane:https://turn.example.com/")) && turn.stop.is_cancelled());
    drop(turn);
    assert!(Turn::take("https://turn.example.com/").is_ok());
}

/// The steps themselves, in whatever page there is to try them on: `Page` is all they know of it.
pub(in crate::web_agent) async fn steps_stay_on_the_card(page: &impl Page, site: &str, away: &str) {
    let place = |address: &str| plan::address(address).unwrap().1;
    let plan = |steps: &str, whole: &str| PanePlan { pane: site.into(), from: bare(site), whole: mark(whole), places: vec![place(site)],
        steps: plan::read_steps(serde_json::from_str(steps).unwrap()).unwrap() };
    run::go(page, site).await.unwrap();

    let moved = carry_out(page, &plan(r#"[{"click":"Join"}]"#, "https://elsewhere.example.com/"), |_, _| {}).await;
    assert!(moved.unwrap_err().contains("not the one you approved"));

    let report = carry_out(page, &plan(r#"[{"fill":"Name","text":"Ada"},{"choose":"Plan","option":"Paid"},{"click":"Join"},{"wait":"Welcome, Ada on Paid"},{"expect_address":"/home"},{"shot":"after"}]"#, site), |_, _| {}).await.unwrap();
    assert!(report.ok, "{report:#?}");
    assert!(report.outline.text.contains("Welcome, Ada on Paid") && report.shots[0].png.starts_with(b"\x89PNG"));
    assert!(run::told(&report, "Claude").starts_with("Run in your open web page for Claude: all 6 steps done"));

    run::go(page, site).await.unwrap();
    let report = carry_out(page, &plan(r#"[{"fill":"Password","text":"made up"}]"#, site), |_, _| {}).await.unwrap();
    assert!(!report.ok && report.steps[0].detail.contains("Passwords are typed by the person"), "{report:#?}");

    // The page goes to a place that is not on the card: nothing more is done or read.
    let mut left = plan(&format!(r#"[{{"open":"{away}"}},{{"click":"Join"}},{{"shot":"never"}}]"#), site);
    left.places = vec![place(site)];
    let report = carry_out(page, &left, |_, _| {}).await.unwrap();
    let told = run::told(&report, "Claude");
    assert!(!report.ok && report.left == 1 && report.steps[1].detail.contains("not on the card"), "{report:#?}");
    assert!(report.shots.is_empty() && report.outline.text.is_empty() && report.title.is_empty() && !told.contains("Join us"), "{told}");

    // It leaves while a step waits for its control, and the other page has one of that name.
    let later = format!("{site}later");
    run::go(page, &later).await.unwrap();
    let unguarded = run::act(page, &plan(r#"[{"click":"Join"}]"#, &later).steps[0], false, &mut Vec::new()).await;
    assert!(unguarded.is_ok() && page.whereabouts().await.unwrap().0.starts_with(away), "the other page has to offer it: {unguarded:?}");
    for step in [r#"{"click":"Join"}"#, r#"{"fill":"Name","text":"Ada"}"#, r#"{"choose":"Plan","option":"Paid"}"#, r#"{"wait":"Join us"}"#] {
        run::go(page, &later).await.unwrap();
        let mut leaves = plan(&format!("[{step}]"), &later);
        leaves.from = bare(&later);
        let report = carry_out(page, &leaves, |_, _| {}).await.unwrap();
        assert!(!report.ok && report.steps[0].detail.contains("not on the card"), "{step}: {report:#?}");
        assert!(report.shots.is_empty() && report.outline.text.is_empty(), "{step}: {report:#?}");
    }
}

/// With a real WebView2 page in a small window. It needs a desktop, so it is run by hand:
/// `cargo test --lib a_real_web_view -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "opens a window"]
fn a_real_web_view_does_the_same_and_only_while_it_is_in_view() {
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    let ((site, other), data) = (super::super::tests::site(), crate::test_support::temp("pane-live"));
    let address = |site: &super::super::tests::Site| format!("http://127.0.0.1:{}/", site.port);
    let (here, away) = (address(&site), address(&other));
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default().any_thread().build(context).unwrap();
    let window = WebviewWindowBuilder::new(&app, "pane-live", WebviewUrl::External("about:blank".parse().unwrap()))
        .title("Consilium test").inner_size(700.0, 600.0).focused(false).data_directory(data.0.clone()).build().unwrap();
    let handle = app.handle().clone();
    let work = std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tauri::async_runtime::block_on(async {
            let pane = Pane { view: window.as_ref().clone(), stop: CancellationToken::new() };
            pane.begin().await.unwrap();
            steps_stay_on_the_card(&pane, &here, &away).await;
            pane.view.hide().unwrap();
            assert!(pane.call("Page.getFrameTree", json!({})).await.unwrap_err().contains("out of view"));
            pane.view.show().unwrap();
            assert!(pane.call("Page.getFrameTree", json!({})).await.is_ok());
            assert!(pane.call("Page.noSuchThing", json!({})).await.unwrap_err().contains("noSuchThing"));
        })));
        handle.exit(0);
        result
    });
    app.run_return(|_, _| {});
    if let Err(why) = work.join().unwrap() { std::panic::resume_unwind(why) }
}
