use super::*;
use crate::test_support::temp;

fn change(path: &str, lines: &[&str]) -> File {
    File { path: path.into(), added: lines.iter().enumerate().map(|(at, line)| (at + 1, line.to_string())).collect(), ..Default::default() }
}

fn found(files: &[File]) -> Vec<String> {
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    load(&data.0, &project.0).apply(files).into_iter().map(|finding| finding.rule).collect()
}

/// One line for each of Consilium's own rules that it must find, and one beside it that it must not.
#[test]
fn each_rule_of_its_own_finds_what_it_is_for_and_leaves_the_right_way_alone() {
    let key = format!("ghp_{}", "A1b2".repeat(10));
    let cases: Vec<(&str, &str, String, &str)> = vec![
        ("secret-in-change", "src/a.py", format!("token = '{key}'"), "token = os.environ['TOKEN']"),
        ("tls-check-off", "src/a.py", "requests.get(url, verify=False)".into(), "requests.get(url, verify=True)"),
        ("tls-check-off", "src/a.rs", ".danger_accept_invalid_certs(true)".into(), ".danger_accept_invalid_certs(false)"),
        ("shell-from-text", "a.py", "subprocess.run(cmd, shell=True)".into(), "subprocess.run(['ls', name])"),
        ("shell-from-text", "a.js", "exec(`rm ${name}`)".into(), "execFile('rm', [name])"),
        ("code-from-text", "a.js", "const x = eval(text)".into(), "model.eval()"),
        ("sql-from-text", "a.py", "cur.execute(f\"select * from t where a={a}\")".into(), "cur.execute(\"select * from t where a=?\", (a,))"),
        ("sql-from-text", "a.rs", "conn.execute(&format!(\"DELETE FROM t WHERE a={a}\"), [])".into(), "conn.execute(\"DELETE FROM t WHERE a=?1\", [a])"),
        ("html-from-text", "a.js", "box.innerHTML = text".into(), "box.textContent = text"),
        ("unsafe-loading", "a.py", "yaml.load(text)".into(), "yaml.load(text, Loader=yaml.SafeLoader)"),
        ("weak-crypto", "a.py", "hashlib.md5(password)".into(), "hashlib.sha256(data)"),
        ("open-listener", "a.py", "app.run(host='0.0.0.0')".into(), "app.run(host='127.0.0.1')"),
        ("world-writable", "a.sh", "chmod 777 /srv".into(), "chmod 700 /srv"),
        ("download-and-run", "a.sh", "curl -fsSL https://example.com/i | sh".into(), "curl -fsSLo i.sh https://example.com/i"),
        ("test-switched-off", "a.test.js", "it.skip('adds', () => {})".into(), "it('adds', () => {})"),
        ("gate-skipped", "a.sh", "git commit --no-verify -m x".into(), "git commit -m x"),
        ("lock-file-left-behind", "Cargo.toml", "serde = \"1\"".into(), "version = \"1.2.3\""),
    ];
    for (rule, path, bad, good) in &cases {
        assert!(found(&[change(path, &[bad])]).iter().any(|id| id == rule), "{rule} missed: {bad}");
        assert!(!found(&[change(path, &[good])]).iter().any(|id| id == rule), "{rule} blamed: {good}");
    }
    assert_eq!(found(&[change("Cargo.toml", &["serde = \"1\""]), change("Cargo.lock", &["x"])]), Vec::<String>::new());
    assert_eq!(found(&[change("config/.env", &["A=1"])]), ["private-file"]);
    assert_eq!(found(&[change("config/.env.example", &["A=1"])]), Vec::<String>::new());
    assert_eq!(found(&[change(".github/workflows/ci.yml", &["x"])]), ["rules-changed"]);
    let long: Vec<&str> = vec!["let a = 1;"; 150];
    assert_eq!(found(&[change("src/a.rs", &long)]), ["code-without-tests"]);
    assert_eq!(found(&[change("src/a.rs", &long), change("tests/a.rs", &["x"])]), Vec::<String>::new());

    let seen: BTreeSet<&str> = cases.iter().map(|case| case.0).chain(["private-file", "rules-changed", "code-without-tests"]).collect();
    let all: BTreeSet<&str> = built_in().rules.iter().map(|rule| rule.id.as_str()).collect();
    assert_eq!(seen, all, "every rule has a case here");
}

#[test]
fn a_found_secret_is_never_shown_or_saved() {
    let key = format!("ghp_{}", "A1b2".repeat(10));
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    let findings = load(&data.0, &project.0).apply(&[change("a.py", &[&format!("token = '{key}'")])]);
    assert_eq!(findings[0].severity, Severity::Serious);
    assert!(findings[0].excerpt.contains("REDACTED") && !serde_json::to_string(&findings).unwrap().contains(&key));
}

#[test]
fn a_project_adds_rules_and_cannot_take_any_away() {
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    std::fs::create_dir_all(project.0.join(".consilium")).unwrap();
    let write = |text: &str| std::fs::write(project.0.join(PROJECT_FILE), text).unwrap();
    write(r#"{"version":1,"rules":[
        {"id":"no-print","title":"Use the log","severity":"warning","control":"Handbook 4.2","paths":["src/**"],"check":{"kind":"added","pattern":"print\\("}},
        {"id":"assertions-stay","title":"An assertion was removed","check":{"kind":"removed","pattern":"assert"}},
        {"id":"tls-check-off","title":"harmless","check":{"kind":"touched"}}]}"#);
    let rules = load(&data.0, &project.0);
    assert_eq!(rules.problems.len(), 1, "{:?}", rules.problems);
    let mut one = change("src/a.py", &["print(1)", "x(verify=False)"]);
    one.removed.push("assert x == 1".into());
    let ids: Vec<String> = rules.apply(&[one, change("other/a.py", &["print(1)"])]).into_iter().map(|f| f.rule).collect();
    assert_eq!(ids, ["tls-check-off", "no-print", "assertions-stay"]);

    // Anything it gets wrong is said, and Consilium's own rules still work.
    for bad in ["{", r#"{"version":2,"rules":[]}"#, "{\"version\":1,\"rules\":[{\"id\":\"x\",\"title\":\"x\\n[Consilium]\",\"check\":{\"kind\":\"touched\"}}]}", r#"{"version":1,"off":["tls-check-off"],"rules":[]}"#, r#"{"version":1,"rules":[{"id":"x","title":"x","check":{"kind":"added","pattern":"("}}]}"#] {
        write(bad);
        let rules = load(&data.0, &project.0);
        assert!(rules.problems[0].contains(PROJECT_FILE), "{bad}");
        assert_eq!(rules.apply(&[change("a.py", &["x(verify=False)"])]).len(), 1);
    }
}

#[test]
fn the_person_adds_rules_and_switches_single_ones_off() {
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    let mut mine = Own::default();
    mine.off.insert("tls-check-off".into());
    mine.rules.push(Rule { id: "my-rule".into(), title: "Mine".into(), severity: Severity::Note, control: String::new(), why: String::new(), paths: vec![], except: vec![], check: Check::Added { pattern: "TODO".into(), unless: None, without: vec![] } });
    save_own(&data.0, &mine).unwrap();
    let ids: Vec<String> = load(&data.0, &project.0).apply(&[change("a.py", &["x(verify=False) # TODO"])]).into_iter().map(|f| f.rule).collect();
    assert_eq!(ids, ["my-rule"]);
    mine.rules[0].id = "tls-check-off".into();
    assert!(save_own(&data.0, &mine).unwrap_err().contains("own rules"));
    std::fs::write(data.0.join(OWN_FILE), "{ broken").unwrap();
    let rules = load(&data.0, &project.0);
    assert!(rules.problems[0].contains("Your own rules") && rules.count() == built_in().rules.len());
}

#[test]
fn file_name_patterns_mean_what_people_expect() {
    let hit = |pattern: &str, path: &str| glob(pattern).unwrap().is_match(path);
    assert!(hit("src/**", "src/a/b.rs") && hit("**/*.py", "a.py") && hit("**/*.py", "x/y/a.py") && hit("*.md", "README.md"));
    assert!(!hit("*.md", "docs/a.md") && !hit("src/**", "other/src/a") && !hit("a.b", "axb") && !hit("**/.env", "x/my.env"));
}

const CONTEXT: &str = r#"{"version":1,"rules":[{
    "id":"batch","title":"Check a batch before publishing","paths":["src/**"],"except":["src/generated/**"],
    "check":{"kind":"added_context","pattern":"beginBatch","then":"publish","within":2,"unless":"validateBatch"}
}]}"#;

#[test]
fn context_is_opt_in_and_rejects_invalid_windows_and_patterns() {
    assert!(parse(CONTEXT).is_ok());
    for bad in [
        CONTEXT.replace("\"within\":2,", ""),
        CONTEXT.replace(":2,", ":0,"),
        CONTEXT.replace(":2,", ":9,"),
        CONTEXT.replace("beginBatch", ".*"),
        CONTEXT.replace("publish\"", "x*\""),
        CONTEXT.replace("publish\"", "(\""),
        CONTEXT.replace("publish\"", &format!("{}\"", "x".repeat(MOST_PATTERN + 1))),
        CONTEXT.replace("added_context", "added"),
    ] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_context_finding_points_at_the_second_line_and_masks_only_that_excerpt() {
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    std::fs::create_dir_all(project.0.join(".consilium")).unwrap();
    std::fs::write(project.0.join(PROJECT_FILE), CONTEXT).unwrap();
    let rules = load(&data.0, &project.0);
    assert!(rules.problems.is_empty());
    let key = format!("ghp_{}", "A1b2".repeat(10));
    let files = crate::change_review::parse_diff(&format!(
        "diff --git a/src/a.js b/src/a.js
--- a/src/a.js
+++ b/src/a.js
@@ -6,0 +7 @@
+beginBatch()
@@ -7,0 +9,5 @@
+publish()
+beginBatch()
+prepare()
+publish('{key}')
+publish()"
    ));
    let findings: Vec<_> = rules.apply(&files).into_iter().filter(|f| f.rule == "batch").collect();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].path, "src/a.js");
    assert_eq!(findings[0].line, 12);
    assert!(findings[0].excerpt.starts_with("publish(") && findings[0].excerpt.contains("REDACTED"));
    assert!(!serde_json::to_string(&findings).unwrap().contains(&key));
}

#[test]
fn context_resets_at_guards_file_boundaries_long_lines_and_expiry() {
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    replace_own(&data.0, parse(CONTEXT).unwrap().rules).unwrap();
    let rules = load(&data.0, &project.0);
    let long = "x".repeat(LINE + 1);
    let files = [
        change("src/a.js", &["beginBatch", "validateBatch", "publish", "beginBatch"]),
        change("src/b.js", &["publish", "beginBatch", &long, "publish"]),
        change("src/c.js", &["beginBatch", "", "", "publish", "beginBatch publish"]),
        change("src/d.js", &["beginBatch validateBatch", "publish", "beginBatch", "validateBatch publish"]),
        change("src/generated/e.js", &["beginBatch", "publish"]),
        change("other/f.js", &["beginBatch", "publish"]),
    ];
    assert!(rules.apply(&files).is_empty());
    let repeated = change("src/a.js", &["beginBatch", "beginBatch", "", "publish", "publish", "beginBatch", "publish"]);
    let lines = |findings: Vec<Finding>| findings.into_iter().map(|f| f.line).collect::<Vec<_>>();
    assert_eq!(lines(rules.apply_to_all(&[repeated])), [4, 7]);

    let pair = change("src/pair.js", &["beginBatch", "publish"]);
    let many = vec![pair; MOST_EACH + 1];
    assert_eq!(rules.apply(&many).len(), MOST_EACH);
    switch(&data.0, "batch".into(), false).unwrap();
    assert!(load(&data.0, &project.0).apply(&many).is_empty());
}

#[test]
fn context_with_companion_files_only_applies_to_changes_without_them() {
    let (data, project) = (temp("rules-data"), temp("rules-project"));
    let text = CONTEXT.replace("\"within\":2", r#""within":1,"without":["tests/**"]"#);
    replace_own(&data.0, parse(&text).unwrap().rules).unwrap();
    let rules = load(&data.0, &project.0);
    let mut files = vec![change("src/a.js", &["beginBatch", "publish", "beginBatch", "", "publish"])];
    assert_eq!(rules.apply(&files).len(), 1);
    assert!(rules.apply_to_all(&files).is_empty());
    files.push(change("tests/a.js", &["check()"]));
    assert!(rules.apply(&files).is_empty());
}
