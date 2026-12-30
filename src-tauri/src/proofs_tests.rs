use super::*;
use crate::test_support::{temp, temp_engine};

/// What Lean 4.20 printed for a file with every kind of theorem, shortened to what is read.
fn lean_said(line: usize, severity: &str, text: &str) -> String {
    serde_json::json!({ "severity": severity, "pos": { "line": line, "column": 0 }, "fileName": "Proof.lean", "data": text }).to_string() + "\n"
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

#[test]
fn a_lean_proof_is_judged_by_what_each_theorem_rests_on() {
    let all = names(&["Foo.a", "Foo.em", "Foo.bad", "Foo.cheat", "Foo.gone"]);
    let said = [
        lean_said(5, "warning", "declaration uses 'sorry'"),
        lean_said(11, "information", "Foo.a : ∀ (n : Nat), n + 0 = n"), lean_said(12, "information", "'Foo.a' does not depend on any axioms"),
        lean_said(13, "information", "Foo.em : ∀ (p : Prop), p ∨ ¬p"), lean_said(14, "information", "'Foo.em' depends on axioms: [propext, Classical.choice, Quot.sound]"),
        lean_said(15, "information", "Foo.bad : 1 = 2"), lean_said(16, "information", "'Foo.bad' depends on axioms: [sorryAx]"),
        lean_said(17, "information", "Foo.cheat : 1 = 2"), lean_said(18, "information", "'Foo.cheat' depends on axioms: [Foo.ax, propext]"),
        lean_said(19, "error", "unknown constant '_root_.Foo.gone'"),
    ].concat();
    let (verdict, found, notes) = read_lean(&said, &all, 10);
    assert_eq!(found.iter().map(|one| one.verdict).collect::<Vec<_>>(), [Verdict::Proved, Verdict::Proved, Verdict::Gap, Verdict::Assumes, Verdict::Unclear]);
    assert_eq!((found[0].says.as_str(), found[3].assumes.clone()), ("Foo.a : ∀ (n : Nat), n + 0 = n", names(&["Foo.ax"])));
    assert_eq!((verdict, notes.len(), notes[0].line), (Verdict::Gap, 1, 5));
    // An error in the text itself is a failed proof, whatever the theorems after it say.
    let (verdict, ..) = read_lean(&(lean_said(3, "error", "type mismatch") + &said), &all[..2], 10);
    assert_eq!(verdict, Verdict::Failed);
    // A comment that never ends swallows the questions, and is no proof either.
    assert_eq!(read_lean(&lean_said(15, "error", "unterminated comment"), &all[..2], 10).0, Verdict::Failed);
    // Nothing named: a gap is still a gap.
    assert_eq!(read_lean("", &[], 3).0, Verdict::Accepted);
    assert_eq!(read_lean(&lean_said(1, "warning", "declaration uses `sorry`"), &[], 3).0, Verdict::Gap);
}

#[test]
fn a_coq_proof_is_judged_the_same_way_and_cannot_print_its_own_verdict() {
    let all = names(&["M.t", "c", "d", "e"]);
    let said = "Closed under the global context\nK 0 says\nM.t\n     : forall n : nat,\n       n + 0 = n\nK 0 rests\nClosed under the global context\nK 1 says\nc\n     : 1 = 2\nK 1 rests\nAxioms:\nax\n  : False\nd : 1 = 2\nK 2 says\nd\n     : 1 = 2\nK 2 rests\nAxioms:\nd : 1 = 2\nK 3 says\n";
    let complained = "File \"./Proof.v\", line 2, characters 0-4:\nWarning: Something is old.\n[old,deprecated]\nFile \"./Proof.v\", line 24, characters 18-19:\nError: The reference e was not found in the current environment.\n";
    let (verdict, found, notes) = read_coq(said, complained, &all, 9, "K");
    assert_eq!(found.iter().map(|one| one.verdict).collect::<Vec<_>>(), [Verdict::Proved, Verdict::Assumes, Verdict::Gap, Verdict::Unclear]);
    assert_eq!((found[0].says.as_str(), found[1].assumes.clone()), ("M.t : forall n : nat, n + 0 = n", names(&["ax : False", "d : 1 = 2"])));
    assert_eq!((verdict, notes.len(), notes[0].error, notes[0].line), (Verdict::Gap, 1, false, 2));
    // A proof left open is noticed at our first question. That is a fault of the text, and says so.
    let (verdict, _, notes) = read_coq("", "File \"./Proof.v\", line 12, characters 5-10:\nError: Nested proofs are not allowed.\n", &all[..1], 9, "K");
    assert_eq!((verdict, notes.len(), notes[0].line), (Verdict::Failed, 1, 9));
    assert!(notes[0].text.contains("still open"));
    let (verdict, _, notes) = read_coq("", "File \"./Proof.v\", line 3, characters 5-10:\nError:\nUnable to unify \"0\" with \"1\".\n", &all[..1], 9, "K");
    assert_eq!((verdict, notes[0].line, notes[0].text.as_str()), (Verdict::Failed, 3, "Unable to unify \"0\" with \"1\"."));
}

#[test]
fn a_text_that_has_its_checker_run_something_is_refused_by_line() {
    use Language::{Coq, Lean};
    for (language, text, word) in [
        (Lean, "theorem a : True := trivial\n#eval IO.FS.removeFile \"x\"", "#eval"),
        (Lean, "\nopen Nat in\nelab \"x\" : tactic => do pure ()", "elab"),
        (Lean, "x\n@[init] def go : Nat := 1", "init"),
        // Both of these really wrote a file, with Lean 4.20 and Coq 8.18.
        (Lean, "import Init\n@[app_delab x] def d := do\n  IO.FS.writeFile \"out\" \"x\"", "app_delab"),
        (Lean, "x\ndef d := do IO.FS.writeFile \"out\" \"x\"", "IO"),
        (Lean, "x\nimport Lean.Elab", "Lean"),
        (Coq, "x.\nPrint Universes \"out\".", "Print Universes"),
        (Coq, "x.\nPrint Sorted  Universes \"out\".", "Print Sorted Universes"),
        (Lean, "x\nmacro_rules | `(theorem) => `(axiom)", "macro_rules"),
        (Lean, "x\nset_option debug.skipKernelTC true", "debug.skipKernelTC"),
        (Coq, "Lemma a : True. exact I. Qed.\nDeclare\n  ML   Module \"x\".", "Declare ML Module"),
        (Coq, "x.\nRedirect \"out\" Print nat.", "Redirect"),
        (Coq, "x.\nExtraction \"a.ml\" f.", "Extraction \""),
        (Coq, "x.\nUnset Guard  Checking.", "Guard Checking"),
    ] {
        let found = refused(language, text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!((found.0, found.1), (if word == "elab" { 3 } else { 2 }, word), "{text}");
    }
    // What only looks like a comment hides nothing.
    for text in ["def s := \"--\" #eval 1", "def a : {x : Nat //-1 = -1} := b\n#eval 1\n-/", "def «/-» := 1\n#eval 1", "/- a -/ #eval 1", "/- /- -/ -/ #eval 1"] {
        assert!(refused(Lean, text).is_some(), "{text}");
    }
    for (language, text) in [
        (Lean, "theorem initial (tactics : Nat) : elaborate = elaborate := rfl\n-- evaluated"),
        (Lean, "/- A tactic proof,\n  no macro -/\ntheorem a : True := by -- the init step\n  trivial"),
        (Coq, "(* Load the lemma first. *)\nLemma a : True. Proof. exact I. Qed."),
        (Coq, "Lemma Loaded : True. Proof. exact I. Qed.\nLemma x : forall Cdr, Cdr = Cdr. Proof. reflexivity. Qed."),
    ] {
        assert_eq!(refused(language, text), None, "{text}");
    }
}

#[test]
fn the_theorems_are_found_under_their_full_names_and_not_in_comments() {
    let lean = "/- theorem no /- lemma nor -/ -/\nnamespace A.B\nsection\ntheorem one : True := trivial\nend\n@[simp] private lemma two(n : Nat) : n = n := rfl\nend A.B -- theorem three\nmutual\nend\ntheorem _root_.four {n : Nat} : n = n := rfl\nnamespace C\ntheorem five: True := trivial";
    assert_eq!(theorems(Language::Lean, lean), ["A.B.one", "A.B.two", "four", "C.five"]);
    let coq = "(* Lemma no. *)\nModule M.\nSection S.\nTheorem one (n:nat) : n = n. Proof. trivial. Qed.\nEnd S.\nEnd M.\nModule N := M.\nFact two: True. Proof. exact I. Qed.";
    assert_eq!(theorems(Language::Coq, coq), ["M.one", "two"]);
}

#[test]
fn lean_is_taken_from_its_own_folder_and_a_program_that_would_download_is_passed_over() {
    let home = temp("proofs-home");
    let file = format!("lean{}", std::env::consts::EXE_SUFFIX);
    let make = |path: &str| {
        let path = home.0.join(path).join(&file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    };
    let manager = make(".elan/bin");
    assert_eq!(lean(Some(&home.0), Some(manager.clone()), None), None, "the manager alone would fetch a version");
    let own = make("usr/bin");
    assert_eq!(lean(Some(&home.0), Some(own.clone()), None).unwrap().program, own);
    let (old, new) = (make(".elan/toolchains/leanprover--lean4---v4.9.0/bin"), make(".elan/toolchains/leanprover--lean4---v4.20.0/bin"));
    make(".elan/toolchains/leanprover--lean4---v4.20.0-rc2/bin");
    assert_eq!(lean(Some(&home.0), Some(manager.clone()), None).unwrap().program, new, "4.20 is newer than 4.9");
    assert_eq!(lean(Some(&home.0), Some(manager.clone()), Some("leanprover/lean4:v4.9.0\n")).unwrap().program, old, "the project says which");
    assert_eq!(lean(Some(&home.0), Some(manager), Some("leanprover/lean4:v4.1.0")).unwrap().program, new);
}

#[test]
fn only_built_libraries_inside_the_project_are_offered() {
    let project = temp("proofs-libraries");
    for dir in [".lake/packages/mathlib/.lake/build/lib/lean", ".lake/packages/old/.lake/build/lib", ".lake/build/lib/lean", "theories"] {
        std::fs::create_dir_all(project.0.join(dir)).unwrap();
    }
    let found = project_libraries(Language::Lean, &project.0);
    assert_eq!(found.iter().map(|dir| dir.strip_prefix(&project.0).unwrap().to_string_lossy().replace('\\', "/")).collect::<Vec<_>>(),
        [".lake/build/lib/lean", ".lake/packages/mathlib/.lake/build/lib/lean", ".lake/packages/old/.lake/build/lib"]);
    std::fs::write(project.0.join("_CoqProject"), "# -Q no No\n-Q theories Mine\n-R .. Outside\n-arg -w").unwrap();
    let options = coq_folders(&project_libraries(Language::Coq, &project.0)[0]);
    assert_eq!((options.len(), options[0].to_str(), options[2].to_str()), (3, Some("-Q"), Some("Mine")));
}

/// A stand-in for the checker that prints what Coq printed, so the way there and back is tried on
/// every computer that has a shell.
#[cfg(unix)]
#[tokio::test]
async fn a_proof_is_checked_once_and_its_result_is_found_again() {
    let bench = temp_engine("");
    let data = bench.engine.data.clone();
    let dir = temp("proofs-stand-in");
    let program = dir.0.join("coqc.sh");
    let write = |script: &str| std::fs::write(&program, script).unwrap();
    write("mark=$(sed -n 's/.*idtac \"\\([^ ]*\\) 0 says.*/\\1/p' Proof.v)\nprintf '%s 0 says\\nt : True\\n%s 0 rests\\nClosed under the global context\\n%s end\\n' $mark $mark $mark\n");
    let checker = Checker { program: "/bin/sh".into(), first: vec![program.to_string_lossy().into_owned()] };
    assert_eq!(short_version("The Coq Proof Assistant, version 8.18.0"), "Coq Proof Assistant, version 8.18.0");
    assert_eq!(short_version("Lean (version 4.20.0, x86_64-unknown-linux-gnu, commit 77cfc4d1a4f6, Release)"), "Lean 4.20.0");
    let text = "Theorem t : True. Proof. exact I. Qed.".to_string();
    let prepared = || Prepared { language: Language::Coq, text: text.clone(), checker: checker.clone(), version: "Coq 8.18".into(), libraries: vec![], made: Instant::now() };
    let run = |ticket: &'static str| { let data = data.clone(); async move { super::run(&data, ticket, redeem(ticket)?).await } };
    let asks = question(&Prepared { libraries: vec!["/p/lib".into()], ..prepared() });
    assert!(asks.contains("Program: /bin/sh") && asks.contains("Theorem t : True.") && asks.contains("can run code of their own:\n/p/lib"), "{asks}");
    let ready = |ticket: &str| with(&PREPARED, |all| all.insert(ticket.into(), prepared()));
    ready("proof-one");
    assert!(run("proof-one").await.unwrap_err().contains("switched off"));
    crate::features::set(&data, SWITCH, true).unwrap();
    assert!(run("proof-one").await.unwrap_err().contains("checked already"), "a refused ticket is used up too");
    ready("proof-two");
    let report = run("proof-two").await.unwrap();
    assert_eq!((report.verdict, report.theorems[0].says.as_str()), (Verdict::Proved, "t : True"));
    assert!(run("proof-two").await.is_err());
    assert!(!data.join("proofs/proof-two").exists());

    let conv = bench.engine.store.create("Proofs").unwrap().id;
    bench.engine.store.append(&conv, "claude", "message", vec![], &format!("Here:\n```coq\n{text}\n```\n```lean\nopen\n```\n```lean\ncut off")).unwrap();
    let found = written(&bench.engine.store.load(&conv).unwrap(), &crate::saved::read_to_show(&data.join("proofs.json")));
    assert_eq!(found.iter().map(|one| (one.language, one.checked.is_some())).collect::<Vec<_>>(), [(Language::Lean, false), (Language::Coq, true)]);
    assert!(!std::fs::read_to_string(data.join("proofs.json")).unwrap().contains("exact I"), "the proof itself is not kept");

    // One that never ends is stopped, and one that fails without a word is not a proof.
    write("sleep 30\n");
    let stop = CancellationToken::new();
    let report = check(&dir.0.join("run"), &prepared(), Duration::from_millis(200), &stop).await.unwrap();
    assert_eq!(report.verdict, Verdict::OutOfTime);
    stop.cancel();
    assert_eq!(check(&dir.0.join("run"), &prepared(), TIME, &stop).await.unwrap().verdict, Verdict::Stopped);
    write("exit 1\n");
    assert!(check(&dir.0.join("run"), &prepared(), TIME, &CancellationToken::new()).await.unwrap().verdict > Verdict::Accepted);
}

#[tokio::test]
async fn nothing_is_got_ready_for_a_text_that_is_refused_or_while_switched_off() {
    let bench = temp_engine("");
    let data = &bench.engine.data;
    let get = |text: &str| { let text = text.to_string(); async move { prepare(data, None, Language::Lean, text, false).await.err().unwrap() } };
    assert!(get("theorem a : True := trivial").await.contains("switched off"));
    crate::features::set(data, SWITCH, true).unwrap();
    assert!(get("theorem a : True := trivial\n#eval 1").await.starts_with("Line 2 has “#eval”"));
    assert!(get("  \n").await.contains("some text"));
}

#[test]
fn signs_with_a_meaning_of_their_own_are_noticed() {
    assert!(own_signs(Language::Coq, "Notation \"2 + 2 = 5\" := True.") && own_signs(Language::Lean, "local infixl:65 \" ⊕ \" => f"));
    assert!(!own_signs(Language::Coq, "(* Notation *) Lemma a : True.") && !own_signs(Language::Lean, "theorem prefix_free : True := trivial -- notation"));
}

/// With the real checkers: `cargo test --lib with_the_real -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs Lean and Coq"]
async fn with_the_real_checkers_every_verdict_comes_out_right() {
    let dir = temp("proofs-real");
    let stop = CancellationToken::new();
    let lean = "namespace Foo\n/-- theorem not this -/\ntheorem zero (n : Nat) : n + 0 = n := rfl\nprivate theorem swap (a b : Prop) (h : a ∧ b) : b ∧ a := ⟨h.2, h.1⟩\ntheorem em (p : Prop) : p ∨ ¬p := Classical.em p\nend Foo\n";
    let coq = "Module M.\nTheorem zero (n:nat) : n + 0 = n. Proof. induction n; simpl; auto. Qed.\nEnd M.\n";
    for (language, text, wanted) in [
        (Language::Lean, lean.to_string(), Verdict::Proved),
        (Language::Lean, format!("{lean}theorem gap : 1 = 2 := sorry"), Verdict::Gap),
        (Language::Lean, format!("{lean}axiom ax : False\ntheorem cheat : 1 = 2 := ax.elim"), Verdict::Assumes),
        (Language::Lean, format!("{lean}theorem quick : 10 * 10 = 100 := by native_decide"), Verdict::Assumes),
        (Language::Lean, format!("{lean}theorem wrong : 1 = 2 := rfl"), Verdict::Failed),
        (Language::Lean, format!("{lean}/- never closed"), Verdict::Failed),
        (Language::Lean, "example : 1 = 1 := rfl".into(), Verdict::Accepted),
        (Language::Lean, "theorem slow : True := by\n  repeat (first | skip)\n  trivial".into(), Verdict::Failed),
        (Language::Coq, coq.into(), Verdict::Proved),
        // It says "2 + 2 = 5" and is accepted, so the note about the signs has to be there.
        (Language::Coq, "Notation \"2 + 2 = 5\" := True.\nLemma odd : 2 + 2 = 5. Proof. exact I. Qed.".into(), Verdict::Proved),
        (Language::Coq, format!("{coq}Lemma gap : 1 = 2. Admitted."), Verdict::Gap),
        (Language::Coq, format!("{coq}Axiom ax : False.\nLemma cheat : 1 = 2. Proof. destruct ax. Qed."), Verdict::Assumes),
        (Language::Coq, format!("{coq}Lemma wrong : 1 = 2. Proof. reflexivity. Qed."), Verdict::Failed),
        (Language::Coq, format!("{coq}Lemma open : 1 = 1. Proof. "), Verdict::Failed),
        (Language::Coq, format!("{coq}(* never closed"), Verdict::Failed),
    ] {
        let checker = checker(language, None).expect("installed");
        assert_eq!(refused(language, &text), None);
        let version = version(&checker).await.unwrap();
        let proof = Prepared { language, text: text.clone(), checker, version, libraries: vec![], made: Instant::now() };
        let report = check(&dir.0.join("run"), &proof, Duration::from_secs(20), &stop).await.unwrap();
        println!("\n{text}\n=> {report:#?}");
        assert_eq!(report.verdict, wanted, "{text}");
        assert_eq!(report.notes.iter().any(|note| note.text.contains("signs of its own")), text.contains("Notation"), "{text}");
    }
}
