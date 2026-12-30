use super::*;
use crate::test_support::temp_engine;

fn a_named_step() -> &'static str {
    let work = || 1;
    fn name<F>(_: &F) -> &'static str { std::any::type_name::<F>() }
    name(&work)
}

/// One test, because the counting is one for the whole program.
#[test]
fn it_counts_by_command_only_while_it_is_on_and_gives_a_job_its_evidence() {
    assert_eq!(named(a_named_step()), "a_named_step");
    assert_eq!(named("consilium_lib::evolve::evolve_view::{{closure}}::{{closure}}"), "evolve_view");

    let bench = temp_engine("");
    let project = crate::test_support::temp("steps");
    std::fs::create_dir_all(project.0.join("src-tauri/src")).unwrap();
    std::fs::write(project.0.join("src-tauri/src/step_times.rs"), "").unwrap();
    timed(Instant::now(), || ());
    assert!(report(&bench.engine.data).rows.is_empty(), "off, it keeps nothing");

    crate::features::set(&bench.engine.data, SWITCH, true).unwrap();
    step(&bench.engine, true);
    assert_eq!(timed(Instant::now(), || 7), 7);
    for ran in [1.0; 19] { add("slow_view", 0.5, ran * 60.0); }
    assert_eq!(evidence(&bench.engine.data, &project.0), "", "too few to say anything");
    add("slow_view", 9.0, 700.0);
    let rows = report(&bench.engine.data).rows;
    let slow = rows.iter().find(|row| row.name == "slow_view").unwrap();
    assert_eq!((slow.count, slow.p95_ms, slow.most_ms, slow.waited_ms, slow.mean_ms), (20, 64.0, 700.0, 9.0, 92.0));
    assert_eq!(rows[0].name, "slow_view", "the one that took the most time altogether comes first");
    let said = evidence(&bench.engine.data, &project.0);
    assert!(said.contains("`slow_view`: 20 times, 92 ms on average, 95 in 100 under 64 ms, longest 700 ms"), "{said}");
    assert_eq!(evidence(&bench.engine.data, &bench.engine.data), "", "another project gets none of it");

    // It is kept over a restart of the same build.
    step(&bench.engine, false);
    let kept: Kept = serde_json::from_slice(&std::fs::read(bench.engine.data.join(FILE)).unwrap()).unwrap();
    assert_eq!(kept.steps["slow_view"].count, 20);
    assert!(bench.ui.signals().iter().any(|(topic, _)| topic == "step-times/changed"));
    ON.store(false, Ordering::Relaxed);
}
