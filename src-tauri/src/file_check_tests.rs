use crate::work_check::{plan, run, Verdict, LAST_COMMIT};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// A small project as it was, and what the AIs then wrote. The list was written before the
/// checks were, and holds faults no reading of the files can show, so the share caught means
/// something.
struct Case {
    what: &'static str,
    write: &'static [(&'static str, &'static str)],
}

const PAGE: &str = "<!doctype html>\n<html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\n<body><h1>Tides</h1><script src=\"app.js\"></script></body></html>\n";
const BEFORE: &[(&str, &str)] = &[
    ("index.html", PAGE),
    ("style.css", "h1 { color: navy; }\n"),
    ("app.js", "const total = (list) => list.reduce((sum, n) => sum + n, 0);\ndocument.title = String(total([1, 2]));\n"),
    ("data/tides.json", "{ \"high\": [4, 5], \"low\": [1, 2] }\n"),
    ("tools/report.py", "def total(rows):\n    return sum(rows)\n"),
    ("notes.md", "# Tides\n"),
];

const FAULTS: &[Case] = &[
    Case { what: "a page's script does not parse", write: &[("app.js", "const total = (list) => {\n  return list.reduce((sum, n) => sum + n, 0);\n")] },
    Case { what: "a script inside the page does not parse", write: &[("index.html", "<!doctype html>\n<h1>Tides</h1>\n<script>\nfunction draw() { return 1;\n</script>\n")] },
    Case { what: "a page loads a script nobody wrote", write: &[("index.html", "<!doctype html>\n<h1>Tides</h1>\n<script src=\"chart.js\"></script>\n")] },
    Case { what: "a page loads a style nobody wrote", write: &[("index.html", "<!doctype html>\n<link rel=\"stylesheet\" href=\"css/main.css\">\n<h1>Tides</h1>\n")] },
    Case { what: "a page shows a picture that is not there", write: &[("index.html", "<!doctype html>\n<h1>Tides</h1>\n<img src=\"img/moon.png\" alt=\"Moon\">\n")] },
    Case { what: "a page links to a page that is not there", write: &[("index.html", "<!doctype html>\n<h1>Tides</h1>\n<a href=\"about.html\">About</a>\n")] },
    Case { what: "a module imports a file nobody wrote", write: &[("app.js", "import { draw } from \"./draw.js\";\ndraw();\n")] },
    Case { what: "a data file is cut off", write: &[("data/tides.json", "{ \"high\": [4, 5], \"low\": [1, 2\n")] },
    Case { what: "a data file has a comma too many", write: &[("data/tides.json", "{ \"high\": [4, 5], \"low\": [1, 2], }\n")] },
    Case { what: "a Python tool does not parse", write: &[("tools/report.py", "def total(rows)\n    return sum(rows)\n")] },
    Case { what: "a Python tool is indented wrongly", write: &[("tools/report.py", "def total(rows):\nreturn sum(rows)\n")] },
    Case { what: "a merge was left half done", write: &[("style.css", "<<<<<<< HEAD\nh1 { color: navy; }\n=======\nh1 { color: teal; }\n>>>>>>> night\n")] },
    Case { what: "the rest of the file was left out", write: &[("app.js", "const total = (list) => list.reduce((sum, n) => sum + n, 0);\n// ... rest of the code stays the same ...\n")] },
    Case { what: "the rest of the page was left out", write: &[("index.html", "<!doctype html>\n<h1>Tides</h1>\n<!-- ... existing content ... -->\n")] },
    Case { what: "a style never closes", write: &[("style.css", "h1 { color: navy;\np { color: teal; }\n")] },
    Case { what: "a script was emptied", write: &[("app.js", "")] },
    Case { what: "a failure is swallowed", write: &[("app.js", "try { document.title = \"Tides\"; } catch (e) {}\n")] },
    // Only running or reading it with the job in mind can show these.
    Case { what: "the sum is wrong", write: &[("app.js", "const total = (list) => list.reduce((sum, n) => sum - n, 0);\ndocument.title = String(total([1, 2]));\n")] },
    Case { what: "a name is misspelt", write: &[("app.js", "const total = (list) => list.reduce((sum, n) => sum + n, 0);\ndocument.title = String(totl([1, 2]));\n")] },
    Case { what: "the text cannot be read on its background", write: &[("style.css", "body { background: navy; }\nh1 { color: navy; }\n")] },
    Case { what: "the heading says something else", write: &[("index.html", "<!doctype html>\n<h1>Trains</h1>\n")] },
    Case { what: "the data has the wrong numbers", write: &[("data/tides.json", "{ \"high\": [1, 2], \"low\": [4, 5] }\n")] },
];

fn git(project: &Path, args: &[&str]) {
    let done = std::process::Command::new("git").arg("-C").arg(project).args(["-c", "user.name=t", "-c", "user.email=t@example.com"]).args(args).output().unwrap();
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

pub(crate) struct Project(pub PathBuf);
impl Drop for Project {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn write(project: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = project.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

pub(crate) fn project(files: &[(&str, &str)]) -> Project {
    let dir = Project(std::env::temp_dir().join(format!("consilium-file-check-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&dir.0).unwrap();
    git(&dir.0, &["init", "--quiet"]);
    write(&dir.0, files);
    git(&dir.0, &["add", "--all"]);
    git(&dir.0, &["commit", "--quiet", "-m", "Before"]);
    dir
}

/// What the checks say about each fault, run as they are when work is claimed done.
async fn caught(cases: &'static [Case]) -> Vec<(&'static str, Option<String>)> {
    let data = Project(std::env::temp_dir().join(format!("consilium-file-check-data-{}", uuid::Uuid::new_v4())));
    let library = crate::skills::ensure_library(&data.0);
    let mut out = Vec::new();
    for case in cases {
        let project = project(BEFORE);
        write(&project.0, case.write);
        let checks = plan(&project.0, std::env::consts::OS, &library);
        let verdict = run(&checks, &project.0, &data.0.join("run"), std::env::consts::OS, &CancellationToken::new(), Some(LAST_COMMIT), |_| {}).await.unwrap();
        out.push((case.what, match verdict { Verdict::Failed { check, evidence } => Some(format!("{check}: {evidence}")), _ => None }));
    }
    out
}

/// Those above the comment are caught, each with the file named; none of the others is claimed.
#[tokio::test]
async fn faults_that_can_be_read_are_caught() {
    let node = std::process::Command::new("node").arg("--version").output().is_ok_and(|out| out.status.success());
    let python = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" }).args(["-c", "print(1)"]).output().is_ok_and(|out| out.status.success());
    let readable = FAULTS.iter().position(|case| case.what == "the sum is wrong").unwrap();
    for (at, (what, said)) in caught(FAULTS).await.into_iter().enumerate() {
        let needs = FAULTS[at].write[0].0;
        let parses = what.contains("does not parse") || what.contains("indented");
        if parses && ((needs.ends_with(".py") && !python) || (!needs.ends_with(".py") && !node)) { continue; }
        assert_eq!(said.is_some(), at < readable, "{what}: {said:?}");
        if let Some(said) = said { assert!(said.contains(needs), "{what}: {said}"); }
    }
}

#[test]
fn what_is_in_doubt_or_was_there_before_is_left_alone() {
    let project = project(&[
        ("old.html", "<img src=\"gone.png\">\n"),
        ("old.json", "{ \"a\": 1, }\n"),
        ("src/shape.ts", "export const one = 1;\n"),
        ("public/logo.svg", "<svg/>\n"),
        (".gitignore", "bundle/\n"),
    ]);
    write(&project.0, &[
        ("old.html", "<h1>New heading</h1>\n<img src=\"gone.png\">\n"),
        ("old.json", "{ \"a\": 2, }\n"),
        ("page.html", concat!(
            "<!-- <img src=\"not-yet.png\"> -->\n<img src=\"logo.svg\"><img src=\"https://example.com/a.png\"><img src=\"data:image/png;base64,AA\">\n",
            "<script src=\"bundle/app.js\"></script><script src=\"/src/main.tsx\"></script><a href=\"#top\">Top</a><a href=\"about\">About</a><a href=\"mailto:a@example.com\">Write</a>\n",
            "<script>const row = '<img src=\"row.png\">'; document.body.innerHTML += row;</script>\n<script type=\"text/x-template\">{ not a script</script>\n<script type=\"module\">import { one } from \"./src/shape.js\"; await one;</script>\n",
        )),
        ("mail.html", "<p>{{ name }}</p><img src=\"{{ picture }}\"><img src=\"later.png\">\n"),
        ("src/use.ts", "import { one } from \"./shape\";\nimport two from \"./shape.js\";\nconst text = `\nimport x from \"./never.js\";\n`;\n"),
        ("loose.js", "// Not a module and not strict: both ways are tried.\nreturn 1;\n"),
        ("module.js", "import fs from \"node:fs\";\nexport default await fs.promises.readdir(\".\");\n"),
        ("tsconfig.json", "{ /* yes */ \"strict\": true, }\n"),
        ("log.json", "{\"n\": 1}\n{\"n\": 2}\n"),
        ("tests/fixtures/bad.json", "{ \"wrong on purpose\": \n"),
        ("style.css", "/* { */ a::before { content: \"{\"; }\n@media print { a { color: black; } }\n"),
        ("words.js", "// The rest of the list is sorted by name.\n// ...and so on\nconst rest = [...[1, 2]];\n"),
        ("notes.md", "=======\nHeading\n=======\n"),
        ("empty.txt", ""),
        ("pkg/__init__.py", ""),
    ]);
    let python = if cfg!(windows) { "python" } else { "python3" };
    assert_eq!(crate::file_check::faults(&project.0, "HEAD", python).unwrap(), Vec::<String>::new());
    // Nothing to compare with is said, and not taken for "nothing wrong".
    assert!(crate::file_check::faults(&project.0, "no-such-commit", python).is_err());
}

/// By hand: cargo test --lib measure_the_faults_caught -- --ignored --nocapture
#[tokio::test]
#[ignore = "a measurement, not a check"]
async fn measure_the_faults_caught() {
    let found = caught(FAULTS).await;
    for (what, said) in &found { println!("{} {what}{}", if said.is_some() { "CAUGHT" } else { "missed" }, said.as_ref().map_or(String::new(), |said| format!(" | {}", said.replace('\n', " / ")))); }
    println!("{} of {} caught", found.iter().filter(|(_, said)| said.is_some()).count(), found.len());
}

/// Finished work of real projects, commit by commit: whatever is said here is a false alarm until
/// someone has looked. By hand, with a clone that may be checked out at will:
///   CORPUS=/path/to/clone COMMITS=150 cargo test --lib measure_false_alarms -- --ignored --nocapture
#[test]
#[ignore = "a measurement, not a check"]
fn measure_false_alarms_on_finished_work() {
    let clone = PathBuf::from(std::env::var("CORPUS").unwrap());
    let ask = |args: &[&str]| String::from_utf8_lossy(&std::process::Command::new("git").arg("-C").arg(&clone).args(args).output().unwrap().stdout).trim().to_owned();
    let commits = ask(&["rev-list", "--no-merges", &format!("--max-count={}", std::env::var("COMMITS").unwrap_or("150".into())), "HEAD"]);
    let (mut looked, mut files, mut alarms, mut slowest) = (0, 0, 0, 0.0f64);
    for commit in commits.lines() {
        let base = ask(&["rev-parse", "--verify", "--quiet", &format!("{commit}^")]);
        if base.is_empty() { continue; }
        ask(&["checkout", "--quiet", "--force", commit]);
        let started = std::time::Instant::now();
        let said = crate::file_check::faults(&clone, &base, "python3").unwrap();
        slowest = slowest.max(started.elapsed().as_secs_f64());
        looked += 1;
        files += ask(&["diff", "--name-only", "--diff-filter=d", &base, commit]).lines().count();
        alarms += usize::from(!said.is_empty());
        for said in said { println!("SAID {} {said}", &commit[..8]); }
    }
    println!("{looked} commits, {files} changed files: {alarms} commits with something said; slowest {slowest:.1} s");
}

/// Every file of a finished project, as if all of it were new, a part at a time.
///   TREES=/path/one:/path/two cargo test --lib measure_whole_projects -- --ignored --nocapture
#[test]
#[ignore = "a measurement, not a check"]
fn measure_whole_projects_as_if_new() {
    for tree in std::env::split_paths(&std::env::var_os("TREES").unwrap()) {
        let listed = std::process::Command::new("git").arg("-C").arg(&tree).args(["ls-files", "-z"]).output().unwrap().stdout;
        let paths: Vec<String> = String::from_utf8_lossy(&listed).split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect();
        let mut said = Vec::new();
        for part in paths.chunks(25) { said.extend(crate::file_check::look(&tree, part.iter().cloned().collect(), None, "python3")); }
        println!("{}: {} files, {} said", tree.display(), paths.len(), said.len());
        for said in said { println!("  SAID {said}"); }
    }
}
