//! The skill library: markdown runbooks the flagship AIs (Claude, ChatGPT, Gemini) write for the
//! local models (Qwen, Llama, Phi through Ollama), which have small context windows and no tools.
//! Only a one-line index goes into a local AI's prompt; it pulls a whole runbook with a command box
//! when a task needs it (progressive disclosure), so the library can grow without filling its
//! context. The runbooks that match the request in front of it are named first, so it reads the
//! right one without being told to.
//!
//! Consilium ships a starter set, the `kit-*` runbooks in `docs/local-skills`: how to find code,
//! change files, run tests, use Git, fix a failing build, calculate, start a project and look things
//! up on the web.
//!
//! Where it lives: `CONSILIUM_SKILLS_DIR` if set; on Windows `F:\Consilium\skills` when an F: drive
//! exists (a big data drive, apart from the system drive); otherwise `skills` in Consilium's data
//! folder.

use std::path::{Path, PathBuf};

/// The most runbooks listed in a prompt; the rest are still on disk for `ls`.
const MAX_LISTED: usize = 60;
const MAX_INDEX_CHARS: usize = 1_800;
const SUMMARY_CHARS: usize = 140;
/// The most runbooks named as matching the request.
const MAX_MATCHED: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub summary: String,
    /// Words that say what requests it is for, from its `Keywords:` line.
    pub keywords: Vec<String>,
    pub path: PathBuf,
}

pub fn library_dir(data: &Path) -> PathBuf {
    if let Some(d) = std::env::var_os("CONSILIUM_SKILLS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if cfg!(windows) && Path::new(r"F:\").is_dir() {
        return PathBuf::from(r"F:\Consilium\skills");
    }
    data.join("skills")
}

/// Runbooks that ship with Consilium, written into the library on every start (replaced when an
/// update changes them): `(file name, contents)`.
const BUILT_IN: &[(&str, &str)] = &[
    ("consilium-known-issues.md", include_str!("../../docs/known-issues.md")),
    ("kit-calculate-and-generate.md", include_str!("../../docs/local-skills/kit-calculate-and-generate.md")),
    ("kit-edit-files.md", include_str!("../../docs/local-skills/kit-edit-files.md")),
    ("kit-find-code.md", include_str!("../../docs/local-skills/kit-find-code.md")),
    ("kit-fix-build-errors.md", include_str!("../../docs/local-skills/kit-fix-build-errors.md")),
    ("kit-git.md", include_str!("../../docs/local-skills/kit-git.md")),
    ("kit-run-tests.md", include_str!("../../docs/local-skills/kit-run-tests.md")),
    ("kit-start-a-project.md", include_str!("../../docs/local-skills/kit-start-a-project.md")),
    ("kit-web-resources.md", include_str!("../../docs/local-skills/kit-web-resources.md")),
    ("kit-work-loop.md", include_str!("../../docs/local-skills/kit-work-loop.md")),
];

/// The library folder, created if missing and holding the built-in runbooks. Falls back to the
/// data folder when it can't be made.
pub fn ensure_library(data: &Path) -> PathBuf {
    let mut dir = library_dir(data);
    if std::fs::create_dir_all(&dir).is_err() {
        dir = data.join("skills");
        let _ = std::fs::create_dir_all(&dir);
    }
    seed_built_ins(&dir);
    dir
}

fn seed_built_ins(dir: &Path) {
    for (name, text) in BUILT_IN {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(*text) {
            let _ = crate::store::write_atomic(&path, text.as_bytes());
        }
    }
}

fn is_runbook(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// The runbooks in `dir` (`*.md`, by name), each with its summary: the first line of text that
/// isn't a heading, or the first heading when there is none.
pub fn index(dir: &Path) -> Vec<Skill> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Skill> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|path| is_runbook(path))
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            Some(Skill { summary: summary(&text), keywords: keywords(&text), name, path })
        })
        .collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

fn summary(text: &str) -> String {
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("---"));
    let line = lines()
        .find(|l| !l.starts_with('#'))
        .or_else(|| lines().next())
        .unwrap_or("")
        .trim_start_matches('#')
        .trim();
    let mut s: String = line.chars().take(SUMMARY_CHARS).collect();
    if line.chars().count() > SUMMARY_CHARS {
        s.push('…');
    }
    s
}

/// The words of a runbook's `Keywords:` line (in its first lines), lower case.
fn keywords(text: &str) -> Vec<String> {
    text.lines()
        .take(12)
        .find_map(|line| crate::store::strip_prefix_ignore_ascii_case(line.trim(), "Keywords:"))
        .map(|list| list.split(',').map(|word| word.trim().to_lowercase()).filter(|word| !word.is_empty()).collect())
        .unwrap_or_default()
}

/// The runbooks that are about `request`, best first: those whose keywords, or the words of
/// whose name, the request uses. A one-word keyword also matches the word with an ending
/// ("test" matches "tests" and "testing", never "latest").
pub fn matching<'a>(skills: &'a [Skill], request: &str) -> Vec<&'a Skill> {
    let request = request.to_lowercase();
    let words: Vec<&str> = request.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let uses = |keyword: &str| {
        if keyword.contains(|c: char| !c.is_alphanumeric()) {
            request.contains(keyword)
        } else {
            words.iter().any(|word| word.strip_prefix(keyword).is_some_and(|ending| ending.len() <= 3))
        }
    };
    let mut scored: Vec<(usize, &Skill)> = skills
        .iter()
        .filter_map(|skill| {
            let name = skill.name.to_lowercase();
            let named = name.split('-').filter(|part| part.len() >= 4 && uses(part)).count();
            let score = named + skill.keywords.iter().filter(|keyword| uses(keyword)).count();
            (score > 0).then_some((score, skill))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
    scored.into_iter().take(MAX_MATCHED).map(|(_, skill)| skill).collect()
}

/// The prompt section for a local AI: what is in the library and how to pull a runbook. With the
/// `request` it is answering, the runbooks about that request come first with what they cover,
/// and the rest are only named.
pub fn for_local(dir: &Path, skills: &[Skill], os: &str, request: Option<&str>) -> String {
    let d = dir.display();
    let (shell, read, list) = if os == "windows" {
        ("powershell", "Get-Content -Raw", format!("Get-ChildItem \"{d}\" -Filter *.md"))
    } else {
        ("bash", "cat", format!("ls \"{d}\""))
    };
    let mut s = format!(
        "\n\nSKILL LIBRARY\nRunbooks for you are in {d}: exact commands to copy for finding code, changing files, testing, \
         Git, calculating and looking things up. Before a task one of them covers, pull it with a command box and follow it, \
         rather than working it out from scratch:\n```{shell}\n{read} \"{}\"\n```\n",
        dir.join("NAME.md").display()
    );
    if skills.is_empty() {
        s.push_str("The library is empty for now.\n");
        return s;
    }
    let matched = request.map(|request| matching(skills, request)).unwrap_or_default();
    if !matched.is_empty() {
        s.push_str("For this request, read first:\n");
        for skill in &matched {
            s.push_str(&format!("- {}: {}\n", skill.name, skill.summary));
        }
        let rest: Vec<&str> =
            skills.iter().filter(|skill| !matched.iter().any(|m| m.name == skill.name)).map(|skill| skill.name.as_str()).collect();
        if !rest.is_empty() {
            let mut names = String::new();
            let mut left = rest.len();
            for name in rest.iter().take(MAX_LISTED) {
                if names.chars().count() + name.chars().count() + 2 > MAX_INDEX_CHARS / 3 {
                    break;
                }
                if !names.is_empty() {
                    names.push_str(", ");
                }
                names.push_str(name);
                left -= 1;
            }
            s.push_str(&format!("Also there: {names}"));
            if left > 0 {
                s.push_str(&format!(", and {left} more (`{list}`)"));
            }
            s.push_str(".\n");
        }
        return s;
    }
    s.push_str("Available (name: what it covers):\n");
    let mut budget = MAX_INDEX_CHARS;
    let mut listed = 0;
    for skill in skills.iter().take(MAX_LISTED) {
        let line = format!("- {}: {}\n", skill.name, skill.summary);
        let Some(remaining) = budget.checked_sub(line.chars().count()) else { break };
        budget = remaining;
        s.push_str(&line);
        listed += 1;
    }
    if listed < skills.len() {
        s.push_str(&format!("…and {} more; list them with `{list}`.\n", skills.len() - listed));
    }
    s
}

/// The prompt section for a flagship AI when local AIs share its council: write runbooks for them.
pub fn for_flagship(dir: &Path, locals: &[String]) -> String {
    format!(
        "\n\nSKILL LIBRARY FOR THE LOCAL AIs\n{} run offline on small local models with short context and no tools of their own. \
         When you solve something they would struggle with (a tricky build step, a parser, a repo's conventions, a fix that keeps \
         coming back), save a runbook for them in {} as `short-name.md`: first line a one-sentence summary, then concrete steps, \
         exact commands and code to copy. Keep each under about 150 lines, one topic per file, and update a runbook rather than \
         adding a near-copy. Before debugging Consilium itself, read \
         `consilium-known-issues.md` there: the problems already seen and their fixes.",
        locals.join(", "),
        dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("consilium-skills-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn large_skill_indexes_fit_the_local_prompt_budget() {
        let dir = Path::new("skills");
        let skills: Vec<_> = (0..60).map(|id| Skill {
            name: format!("runbook-{id:02}"),
            summary: "é".repeat(SUMMARY_CHARS),
            keywords: Vec::new(),
            path: dir.join(format!("runbook-{id:02}.md")),
        }).collect();
        let prompt = for_local(dir, &skills, "windows", None);
        let rows: Vec<_> = prompt.lines().filter(|line| line.starts_with("- runbook-")).collect();
        assert!(!rows.is_empty() && rows.len() < skills.len());
        assert!(rows.iter().map(|row| row.chars().count() + 1).sum::<usize>() <= MAX_INDEX_CHARS);
        assert!(prompt.contains(&format!("{} more; list them", skills.len() - rows.len())));
        assert!(prompt.contains("Get-ChildItem"));
    }

    #[test]
    fn indexes_runbooks_with_a_one_line_summary_and_tells_local_ais_how_to_pull_them() {
        let d = tmp();
        std::fs::write(d.join("rust-tests.md"), "# Rust tests\n\nRun cargo test for one module and read the first failure.\n\nsteps…").unwrap();
        std::fs::write(d.join("Git-branch.md"), "# Work on a branch and commit").unwrap();
        std::fs::write(d.join("notes.txt"), "not a runbook").unwrap();
        let skills = index(&d);
        assert_eq!(skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Git-branch", "rust-tests"]);
        assert_eq!(skills[1].summary, "Run cargo test for one module and read the first failure.");
        assert_eq!(skills[0].summary, "Work on a branch and commit");

        let win = for_local(&d, &skills, "windows", None);
        assert!(win.contains("```powershell") && win.contains("Get-Content -Raw") && win.contains("- rust-tests: Run cargo test"));
        let mac = for_local(&d, &[], "macos", Some("fix the tests"));
        assert!(mac.contains("```bash") && mac.contains("cat \"") && mac.contains("empty for now"));

        let flag = for_flagship(&d, &["Qwen Coder".into(), "Llama".into()]);
        assert!(flag.contains("Qwen Coder, Llama") && flag.contains("consilium-known-issues.md"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_shipped_toolkits_are_named_for_the_requests_they_cover() {
        let d = tmp();
        seed_built_ins(&d);
        let skills = index(&d);
        let kits: Vec<&Skill> = skills.iter().filter(|skill| skill.name.starts_with("kit-")).collect();
        assert_eq!(kits.len(), BUILT_IN.len() - 1);
        for kit in &kits {
            let text = std::fs::read_to_string(&kit.path).unwrap();
            assert!(!kit.summary.ends_with('…') && kit.summary.chars().count() <= 100, "{}: {}", kit.name, kit.summary);
            assert!(kit.keywords.len() >= 8, "{} needs keywords to be found by", kit.name);
            assert!(text.lines().count() <= 150, "{} is too long for a small context", kit.name);
            // Every runbook another one points to is shipped.
            for word in text.split(|c: char| !(c.is_alphanumeric() || c == '-')).filter(|word| word.starts_with("kit-")) {
                assert!(kits.iter().any(|other| other.name == word), "{} points to {word}", kit.name);
            }
        }
        let first = |request: &str| matching(&skills, request).first().map(|skill| skill.name.clone()).unwrap_or_default();
        for (request, kit) in [
            ("Fix the off-by-one error in src/pager.rs so the last page is shown", "kit-edit-files"),
            ("Run the tests and tell me which are failing", "kit-run-tests"),
            ("Where is the page count worked out? Find the function", "kit-find-code"),
            ("Commit this on a new branch", "kit-git"),
            ("The build is broken: error[E0425] cannot find value", "kit-fix-build-errors"),
            ("Calculate 17.5 percent of 2,340 and give me a sha256 hash of the file", "kit-calculate-and-generate"),
            ("Scaffold a new project with a readme and a gitignore", "kit-start-a-project"),
            ("Look up the documentation for the newest version of the serde library", "kit-web-resources"),
            ("Keep working through the todo list on your own", "kit-work-loop"),
        ] {
            assert_eq!(first(request), kit, "{request}");
        }
        assert!(matching(&skills, "Hello there").is_empty());
        assert!(matching(&skills, "What is the latest news?").iter().all(|skill| skill.name != "kit-run-tests"), "latest is not test");

        // The ones about the request come first with what they cover; the rest are only named.
        let prompt = for_local(&d, &skills, "linux", Some("Run the tests and fix what fails"));
        let read_first = prompt.find("For this request, read first:\n- kit-").unwrap();
        let also = prompt.find("Also there: ").unwrap();
        assert!(read_first < also && prompt[read_first..also].contains("- kit-run-tests: Which command builds and tests"));
        assert!(prompt[also..].contains("consilium-known-issues") && !prompt[also..].contains("kit-run-tests"));
        assert_eq!(prompt.matches("\n- ").count(), MAX_MATCHED);
        assert!(prompt.chars().count() < 1_300, "{} characters", prompt.chars().count());
        // Nothing matches: the whole index, as before.
        let plain = for_local(&d, &skills, "linux", Some("Hello there"));
        assert!(plain.contains("Available (name: what it covers):") && plain.matches("\n- kit-").count() == kits.len());

        // Links are https and carry nothing private.
        let web = std::fs::read_to_string(d.join("kit-web-resources.md")).unwrap();
        let links: Vec<&str> = web.split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '|')).filter(|word| word.contains("://")).collect();
        assert!(links.len() >= 50 && links.iter().all(|link| link.starts_with("https://")), "{links:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_known_issues_log_ships_in_the_library_and_is_refreshed_on_update() {
        let d = tmp();
        seed_built_ins(&d);
        let path = d.join("consilium-known-issues.md");
        let shipped = std::fs::read_to_string(&path).unwrap();
        assert!(shipped.contains("Antigravity") && shipped.contains("stall.log"));
        std::fs::write(&path, "old version").unwrap();
        seed_built_ins(&d);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), shipped);
        let k = index(&d);
        assert_eq!(k[0].summary, "Symptoms seen before, their causes, and the fix: check here before debugging Consilium itself.");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn long_summaries_are_cut_and_a_missing_folder_is_an_empty_library() {
        assert_eq!(summary(&"x".repeat(300)).chars().count(), SUMMARY_CHARS + 1);
        assert!(index(Path::new("/no/such/consilium/skills")).is_empty());
    }
}
