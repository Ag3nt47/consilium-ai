//! The skill library: markdown runbooks the flagship AIs (Claude, ChatGPT, Gemini) write for the
//! local models (Qwen, Llama, Phi through Ollama), which have small context windows and no tools.
//! Only a one-line index goes into a local AI's prompt; it pulls a whole runbook with a command box
//! when a task needs it (progressive disclosure), so the library can grow without filling its
//! context. The runbooks that match the request in front of it are named first, so it reads the
//! right one without being told to.
//!
//! Consilium ships a starter set, the `kit-*` runbooks in `docs/local-skills`: how to find code,
//! change files, run tests, use Git and GitHub, fix a failing build, debug, install packages,
//! calculate, start a project and look things up on the web.
//!
//! It also ships a toolbox (`TOOLS`, in `docs/local-skills/tools`): small scripts a local AI runs
//! in a command box in place of several commands of its own, each in a bash and a PowerShell
//! form so it needs nothing installed beyond the shell the command boxes already use. They are
//! written into `tools` inside the library, and the prompt gives the exact command for this
//! computer. Runbooks name a tool as `{tool:NAME}`; `render` fills that in when they are seeded.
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
    ("kit-debug.md", include_str!("../../docs/local-skills/kit-debug.md")),
    ("kit-dependencies.md", include_str!("../../docs/local-skills/kit-dependencies.md")),
    ("kit-edit-files.md", include_str!("../../docs/local-skills/kit-edit-files.md")),
    ("kit-find-code.md", include_str!("../../docs/local-skills/kit-find-code.md")),
    ("kit-fix-build-errors.md", include_str!("../../docs/local-skills/kit-fix-build-errors.md")),
    ("kit-git.md", include_str!("../../docs/local-skills/kit-git.md")),
    ("kit-github.md", include_str!("../../docs/local-skills/kit-github.md")),
    ("kit-quant.md", include_str!("../../docs/local-skills/kit-quant.md")),
    ("kit-run-tests.md", include_str!("../../docs/local-skills/kit-run-tests.md")),
    ("kit-start-a-project.md", include_str!("../../docs/local-skills/kit-start-a-project.md")),
    ("kit-task-handoff.md", include_str!("../../docs/local-skills/kit-task-handoff.md")),
    ("kit-toolbox.md", include_str!("../../docs/local-skills/kit-toolbox.md")),
    ("kit-web-resources.md", include_str!("../../docs/local-skills/kit-web-resources.md")),
    ("kit-work-loop.md", include_str!("../../docs/local-skills/kit-work-loop.md")),
];

/// A ready-made tool for local AIs that ships inside Consilium: the same script for each shell.
pub struct Tool {
    pub name: &'static str,
    /// What it is for, as the prompt says it.
    pub does: &'static str,
    /// It only reads and reports. `edit-file` and `hooks-setup` write a file, and `sandbox-run`
    /// runs the command it is given.
    pub read_only: bool,
    /// Its answer comes from somewhere else and changes by itself (checks still running), so
    /// running it again with nothing changed here is not a repeat.
    pub polls: bool,
    sh: &'static str,
    ps1: &'static str,
}

macro_rules! tool {
    ($name:literal, $does:literal, $read_only:literal, $polls:literal) => {
        Tool {
            name: $name,
            does: $does,
            read_only: $read_only,
            polls: $polls,
            sh: include_str!(concat!("../../docs/local-skills/tools/", $name, ".sh")),
            ps1: include_str!(concat!("../../docs/local-skills/tools/", $name, ".ps1")),
        }
    };
}

/// The toolbox, written into `tools` in the library on every start like the runbooks.
pub const TOOLS: &[Tool] = &[
    tool!("repo-status", "branch, files not committed, commits not pushed or not pulled", true, false),
    tool!("ci-status", "GitHub's checks for your commit, with the log of a failed one", true, true),
    tool!("project-check", "this project's build and test commands", true, false),
    tool!("tool-check", "which developer programs are installed", true, false),
    tool!("cheat-check", "lines in your change that silence a check instead of fixing it", true, false),
    tool!("docs-search", "where a name is defined in the installed packages", true, false),
    tool!("page-check", "load a page of this project: blank? script errors?", true, false),
    tool!("edit-file", "replace exact text in a file; how to use it is in kit-toolbox", false, false),
    tool!("hooks-setup", "add a commit hook that stops keys and silenced checks", false, false),
    tool!("sandbox-run", "run a command in a container with no network", false, false),
];
const TOOLS_DIR: &str = "tools";

/// The folder the tools are in, as a command box on `os` writes it.
fn tools_dir(dir: &Path, os: &str) -> String {
    // Joined by hand with the separator of `os`, so the text is the same whichever computer
    // builds it.
    let dir = dir.display().to_string();
    let dir = dir.trim_end_matches(['/', '\\']);
    if os == "windows" { format!("{}\\{TOOLS_DIR}", dir.replace('/', "\\")) } else { format!("{dir}/{TOOLS_DIR}") }
}

/// The command that runs a tool in a command box on `os`. PowerShell boxes already run with
/// scripts allowed, so the script is called directly.
pub fn tool_command(dir: &Path, os: &str, name: &str) -> String {
    let tools = tools_dir(dir, os);
    if os == "windows" { format!("& \"{tools}\\{name}.ps1\"") } else { format!("bash \"{tools}/{name}.sh\"") }
}

/// A shipped runbook as it is written into the library: `{tool:NAME}` becomes the command that
/// runs that tool on this computer, `{tools}` the folder, and `{shell}` the command box language.
fn render(text: &str, dir: &Path, os: &str) -> String {
    let mut out = text.replace("{shell}", if os == "windows" { "powershell" } else { "bash" });
    for tool in TOOLS {
        out = out.replace(&format!("{{tool:{}}}", tool.name), &tool_command(dir, os, tool.name));
    }
    out.replace("{tools}", &tools_dir(dir, os))
}

/// The library folder, created if missing and holding the built-in runbooks and tools. Falls back
/// to the data folder when it can't be made.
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
    let keep = |path: &Path, text: &str| {
        if std::fs::read_to_string(path).ok().as_deref() != Some(text) {
            let _ = crate::store::write_atomic(path, text.as_bytes());
        }
    };
    for (name, text) in BUILT_IN {
        keep(&dir.join(name), &render(text, dir, std::env::consts::OS));
    }
    let tools = dir.join(TOOLS_DIR);
    if std::fs::create_dir_all(&tools).is_err() {
        return;
    }
    for tool in TOOLS {
        // A script for the other system's shell is harmless here and is there if the library
        // folder is shared between computers.
        keep(&tools.join(format!("{}.sh", tool.name)), tool.sh);
        keep(&tools.join(format!("{}.ps1", tool.name)), tool.ps1);
    }
}

/// The part of a local AI's prompt that lists the toolbox with the command for this computer.
fn toolbox(dir: &Path, os: &str) -> String {
    let invocation = if os == "windows" { "In a powershell box use & and the quoted full path ending in .ps1." } else { "In a bash box use bash and the quoted full path ending in .sh." };
    let mut s = format!(
        "TOOLBOX\nReady-made tools are in {}. Select the actual tool name from this list only when the current task needs it. {invocation}\n",
        tools_dir(dir, os)
    );
    for tool in TOOLS {
        s.push_str(&format!("- {}: {}\n", tool.name, tool.does));
    }
    s
}

fn is_runbook(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

static INDEXED: crate::file_cache::FileCache<(String, Vec<String>)> = crate::file_cache::FileCache::new();

pub(crate) fn bundled_runbook(name: &str) -> bool {
    BUILT_IN.iter().any(|(file, _)| file.eq_ignore_ascii_case(name))
}

pub(crate) fn forget_runbook(path: &Path) {
    INDEXED.forget(path);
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
            // Every local request lists the runbooks; one is read again only when it changes.
            let (summary, keywords) = INDEXED.get(&path, |path| {
                let text = std::fs::read_to_string(path).unwrap_or_default();
                (summary(&text), keywords(&text))
            });
            Some(Skill { summary, keywords, name, path })
        })
        .collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

pub(crate) fn summary(text: &str) -> String {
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
pub(crate) fn keywords(text: &str) -> Vec<String> {
    text.lines()
        .take(12)
        .find_map(|line| crate::store::strip_prefix_ignore_ascii_case(line.trim(), "Keywords:"))
        .map(|list| list.split(',').map(|word| word.trim().to_lowercase()).filter(|word| !word.is_empty()).collect())
        .unwrap_or_default()
}

/// What a word can end in and still be the same word: "pager" is not a page.
const ENDINGS: [&str; 6] = ["", "s", "es", "d", "ed", "ing"];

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
            words.iter().any(|word| word.strip_prefix(keyword).is_some_and(|ending| ENDINGS.contains(&ending)))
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
    let mut s = runbooks_for_local(dir, skills, os, request);
    s.push_str(&toolbox(dir, os));
    s
}

fn runbooks_for_local(dir: &Path, skills: &[Skill], os: &str, request: Option<&str>) -> String {
    let d = dir.display();
    let (shell, read, list) = if os == "windows" {
        ("powershell", "Get-Content -Raw", format!("Get-ChildItem \"{d}\" -Filter *.md"))
    } else {
        ("bash", "cat", format!("ls \"{d}\""))
    };
    let mut s = format!(
        "\n\nSKILL LIBRARY\nRunbooks for you are in {d}: exact commands to copy for finding code, changing files, testing, \
         Git, calculating and looking things up. Before a task one of them covers, use {read} in a {shell} box with the full path of the actual .md file listed below, then follow it.\n"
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

/// The prompt section that gives a cloud AI the same ready-made tools and runbooks.
pub fn for_cloud(dir: &Path, os: &str) -> String {
    let names: Vec<&str> = TOOLS.iter().map(|tool| tool.name).collect();
    format!(
        "\n\nCONSILIUM TOOLBOX\nReady-made tools that come with Consilium are yours to run as well: {}. Each prints one \
         short report: the state of the repository and its branch, the checks on a commit and why one failed, the project's \
         own build and tests, which tools are installed. Run one as `{}` with its name for NAME; the first lines of each script say how to \
         call it. The runbooks in {} (`kit-github`, `kit-git`, `kit-run-tests` and the rest) hold the exact commands for \
         pushing, pulling, branches and pull requests.",
        names.join(", "),
        tool_command(dir, os, "NAME").replace('"', "'"),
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
        assert!(win.contains("powershell box") && win.contains("Get-Content -Raw") && win.contains("- rust-tests: Run cargo test"));
        assert!(!win.contains("NAME.md") && !win.contains("NAME.ps1"));
        let mac = for_local(&d, &[], "macos", Some("fix the tests"));
        assert!(mac.contains("bash box") && mac.contains("cat") && mac.contains("empty for now"));
        assert!(!mac.contains("NAME.md") && !mac.contains("NAME.sh"));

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
            ("Push my branch to GitHub and open a pull request", "kit-github"),
            ("Did the CI checks pass on GitHub for the last push?", "kit-github"),
            ("The app crashes with a traceback when the list is empty, debug it", "kit-debug"),
            ("It says cannot find module express, install the dependencies", "kit-dependencies"),
            ("Use Quant to find a color picker", "kit-quant"),
            ("Which ready-made tools come with Consilium?", "kit-toolbox"),
            ("Resume a numbered task from a handoff", "kit-task-handoff"),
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
        assert_eq!(prompt.matches("\n- kit-").count(), MAX_MATCHED);
        // The budget is for what Consilium writes. The library's own path, which the prompt
        // repeats, is as long as the computer makes it (a macOS temporary folder is 100 characters).
        let written = prompt.replace(&d.display().to_string(), "").chars().count();
        assert!(written < 1_800, "{written} characters besides the library path");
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

    #[tokio::test]
    async fn cloud_toolbox_reaches_only_a_prompt_with_project_tools() {
        use crate::agents::{Agent, Kind};
        use crate::config::Access;
        use crate::council::Host;
        use crate::test_support::{temp, temp_engine};
        use tokio_util::sync::CancellationToken;

        let bench = temp_engine("");
        let engine = &bench.engine;
        let chat = engine.store.create("Toolbox").unwrap().id;
        let project = temp("toolbox-project");
        engine.store.set_workspace(&chat, Some(project.0.to_str().unwrap())).unwrap();
        engine.store.append(&chat, "human", "message", vec![], "What would you check first?").unwrap();

        // Kind controls the prompt's native tools. An explicit provider routes even
        // the CLI-shaped fixture to our loopback recorder, never an installed CLI.
        const KEY: &str = "CONSILIUM_TEST_TOOLBOX_KEY";
        std::env::set_var(KEY, "test");
        let (url, sent) = crate::engine::model_server(vec!["The branch."; 4]).await;
        let provider: &'static _ = Box::leak(Box::new(crate::apiagent::Provider {
            base_url: Box::leak(url.into_boxed_str()), env_var: KEY, key_page: "", prefer: &["test-model"], family: "", local: false,
        }));
        let expected = for_cloud(&engine.skill_library, std::env::consts::OS);
        assert!(expected.contains("repo-status") && expected.contains("kit-run-tests"));
        for (kind, access, available, shown) in [
            (Kind::ClaudeCode, Access::Read, true, true),
            (Kind::ClaudeCode, Access::Chat, true, false),
            (Kind::CustomApi, Access::Read, true, false),
            (Kind::ClaudeCode, Access::Read, false, false),
        ] {
            if !available {
                // Clearing the selection would create a usable temporary chat folder.
                let missing = temp("removed-project");
                engine.store.set_workspace(&chat, Some(missing.0.to_str().unwrap())).unwrap();
                drop(missing);
            }
            engine.config.set_default_access(access).unwrap();
            let agent: &'static Agent = Box::leak(Box::new(Agent {
                id: "toolboxprompt", name: "ToolboxPrompt", company: "Test", kind, provider: Some(provider),
            }));
            let host = crate::engine::trial_host(engine, &chat, agent);
            let events = engine.store.load(&chat).unwrap();
            let done = host.ask(agent, 1, 1, events, CancellationToken::new()).await.unwrap();
            assert_eq!(done.reply.unwrap().text, "The branch.");
            let request = sent.lock().unwrap().pop().unwrap();
            let system = request["messages"][0]["content"].as_str().unwrap();
            assert_eq!(system.matches("CONSILIUM TOOLBOX").count(), usize::from(shown), "{kind:?} {access:?} available={available}");
            assert_eq!(system.contains(&expected), shown);
        }
    }

    #[test]
    fn the_toolbox_ships_in_both_shells_and_the_prompt_gives_the_command_for_this_computer() {
        let d = tmp();
        seed_built_ins(&d);
        for tool in TOOLS {
            for (ext, text) in [("sh", tool.sh), ("ps1", tool.ps1)] {
                let seeded = std::fs::read_to_string(d.join(TOOLS_DIR).join(format!("{}.{ext}", tool.name))).unwrap();
                assert_eq!(seeded, text);
                let head: Vec<&str> = text.lines().take(3).collect();
                assert!(head.iter().any(|line| line.starts_with(&format!("# {}: ", tool.name))), "{}.{ext} says what it is", tool.name);
                assert!(text.contains("Usage:"), "{}.{ext} says how to call it", tool.name);
                // A tool that only reports must not write or delete. (It may print the command to
                // push or install with, as advice.)
                if tool.read_only {
                    // The one thing such a tool may remove is the temporary folder it made itself.
                    let text: String = text.lines().filter(|line| !line.ends_with("# its own temporary folder")).collect::<Vec<_>>().join("\n");
                    for banned in ["rm -", "Remove-Item", "git commit", "git reset", "git checkout", "git clean", "Set-Content", "Out-File", "WriteAllText", " > \"$"] {
                        assert!(!text.contains(banned), "{}.{ext} contains {banned}", tool.name);
                    }
                }
            }
            assert!(tool.does.chars().count() <= 70, "{} is one short line in the prompt", tool.name);
        }
        assert_eq!(TOOLS.iter().filter(|tool| !tool.read_only).map(|tool| tool.name).collect::<Vec<_>>(), ["edit-file", "hooks-setup", "sandbox-run"]);
        // The tools folder holds no runbook, so the index is not padded with scripts.
        assert!(index(&d).iter().all(|skill| skill.name.starts_with("kit-") || skill.name == "consilium-known-issues"));

        let unix = Path::new("/srv/consilium/skills");
        assert_eq!(tool_command(unix, "linux", "repo-status"), "bash \"/srv/consilium/skills/tools/repo-status.sh\"");
        let prompt = for_local(unix, &[], "macos", None);
        assert!(prompt.contains("TOOLBOX\n") && prompt.contains("/srv/consilium/skills/tools") && prompt.contains("In a bash box use bash") && !prompt.contains("NAME.sh"), "{prompt}");
        for tool in TOOLS {
            assert!(prompt.contains(&format!("\n- {}: {}\n", tool.name, tool.does)));
        }
        let windows = for_local(Path::new("C:/Users/me/skills"), &[], "windows", None);
        assert!(windows.contains("C:\\Users\\me\\skills\\tools") && windows.contains("In a powershell box use &") && !windows.contains("NAME.ps1"), "{windows}");
        assert!(toolbox(unix, "linux").chars().count() < 900, "the toolbox costs a small prompt little");

        // A shipped runbook names a tool by a placeholder; what is written to disk is the command.
        let text = "```{shell}\n{tool:ci-status}\n```\nbash \"{tools}/edit-file.sh\" FILE";
        assert_eq!(render(text, unix, "linux"), "```bash\nbash \"/srv/consilium/skills/tools/ci-status.sh\"\n```\nbash \"/srv/consilium/skills/tools/edit-file.sh\" FILE");
        assert_eq!(render("```{shell}\n{tool:ci-status}\n```", Path::new("C:/s"), "windows"), "```powershell\n& \"C:\\s\\tools\\ci-status.ps1\"\n```");
        for skill in index(&d) {
            let seeded = std::fs::read_to_string(&skill.path).unwrap();
            assert!(!seeded.contains("{tool:") && !seeded.contains("{tools}") && !seeded.contains("{shell}"), "{} has an unfilled placeholder", skill.name);
        }
        let github = std::fs::read_to_string(d.join("kit-github.md")).unwrap();
        assert!(github.contains(&tool_command(&d, std::env::consts::OS, "ci-status")) && github.contains(&tool_command(&d, std::env::consts::OS, "repo-status")));
        let _ = std::fs::remove_dir_all(d);
    }

    /// Runs a shipped tool the way a command box on this computer does; gives its output and
    /// whether it succeeded.
    fn run_tool(library: &Path, project: &Path, name: &str, args: &[&str], stdin: &str) -> (String, bool) {
        run_tool_with(library, project, name, args, stdin, &[])
    }

    /// `run_tool`, with environment variables set for the tool.
    fn run_tool_with(library: &Path, project: &Path, name: &str, args: &[&str], stdin: &str, env: &[(&str, &Path)]) -> (String, bool) {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let windows = std::env::consts::OS == "windows";
        let script = library.join(TOOLS_DIR).join(format!("{name}.{}", if windows { "ps1" } else { "sh" }));
        let mut command = if windows {
            let mut command = Command::new("powershell.exe");
            command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]);
            // As in a command box: the text piped to the script, then its exit code passed on.
            let call = format!("$input | & '{}' {}; exit $LASTEXITCODE", script.display(), args.join(" "));
            command.arg(call);
            command
        } else {
            let mut command = Command::new("/bin/bash");
            command.arg(&script).args(args);
            command
        };
        command.envs(env.iter().copied());
        let mut child = command.current_dir(project).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        (text.replace("\r\n", "\n"), output.status.success())
    }

    fn git(project: &Path, args: &[&str]) {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(project)
            .output()
            .unwrap();
        assert!(done.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&done.stderr));
    }

    #[test]
    fn ci_status_reads_checks_and_fetches_only_the_failed_job_log() {
        use serde_json::{json, Value};
        let library = tmp();
        seed_built_ins(&library);
        let project = tmp();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["commit", "--allow-empty", "-q", "-m", "Fixture"]);
        git(&project, &["remote", "add", "origin", "https://github.com/example/fixture.git"]);
        git(&project, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        // The offline CLI returns JSON to PowerShell and gh's projected TSV to Bash.
        // A quoted jq expression breaks under Windows PowerShell 5.1.
        std::fs::write(library.join(TOOLS_DIR).join("check-fixture.ps1"), r#"
function gh {
    $global:LASTEXITCODE = 0
    if ($args.Count -eq 2 -and $args[0] -eq 'api') {
        if ($args[1] -like 'repos/example/fixture/commits/*/check-runs?per_page=100') {
            Get-Content -LiteralPath checks.json
            return
        }
        if ($args[1] -eq 'repos/example/fixture/actions/jobs/9876543210/logs') {
            'fixture failure detail'
            return
        }
        if ($args[1] -eq 'repos/example/fixture/actions/jobs/14/logs') {
            $global:LASTEXITCODE = 1
            return
        }
    }
    $global:LASTEXITCODE = 1
    'unexpected request'
}
& (Join-Path $PSScriptRoot 'ci-status.ps1')
exit $LASTEXITCODE
"#).unwrap();
        std::fs::write(library.join(TOOLS_DIR).join("check-fixture.sh"), r#"
gh() {
    case "$2" in
        repos/example/fixture/commits/*/check-runs?per_page=100)
            [ "$3" = --jq ] && cat checks.tsv ;;
        repos/example/fixture/actions/jobs/9876543210/logs) echo 'fixture failure detail' ;;
        repos/example/fixture/actions/jobs/14/logs) return 1 ;;
        *) echo 'unexpected request'; return 1 ;;
    esac
}
source "$(dirname "$0")/ci-status.sh"
"#).unwrap();
        let check = |rows: &[Value], expected: &str| {
            let tsv = rows.iter().map(|r| format!("{}\t{}\t{}\t{}\t{}\n", r["id"],
                r["status"].as_str().unwrap(), r["conclusion"].as_str().unwrap_or("-"),
                r["name"].as_str().unwrap(), r["html_url"].as_str().unwrap_or("-"))).collect::<String>();
            std::fs::write(project.join("checks.tsv"), tsv).unwrap();
            std::fs::write(project.join("checks.json"), json!({"check_runs": rows}).to_string()).unwrap();
            let (said, ok) = run_tool(&library, &project, "check-fixture", &[], "");
            assert!(ok && said.contains(expected) && !said.contains("unexpected request"), "{said}");
            said
        };
        let pending = json!({"id":12,"status":"in_progress","conclusion":null,"name":"Mac build"});
        let passed = json!({"id":13,"status":"completed","conclusion":"success","name":"Linux"});
        let failed = json!({"id":9876543210_u64,"status":"completed","conclusion":"failure","name":"Windows tests"});
        check(&[], "none have started");
        check(std::slice::from_ref(&passed), "ALL PASSED (1)");
        let running = check(std::slice::from_ref(&pending), "STILL RUNNING (1 of 1)");
        assert!(running.contains("in_progress  -") && running.contains("Mac build"), "{running}");
        let report = check(&[passed, pending, failed], "FAILED (1 of 3)");
        assert!(report.contains("Windows tests") && report.contains("fixture failure detail"), "{report}");
        let missing = json!({"id":14,"status":"completed","conclusion":"failure","name":"Build",
            "html_url":"https://github.com/example/fixture/actions/runs/1/job/14"});
        check(&[missing], "Log unavailable for Build. See https://github.com/example/fixture/actions/runs/1/job/14");
        if std::env::consts::OS == "windows" {
            std::fs::write(project.join("checks.json"), "{}").unwrap();
            let (said, ok) = run_tool(&library, &project, "check-fixture", &[], "");
            assert!(!ok && said.contains("Could not read") && !said.contains("ALL PASSED"), "{said}");
        }
        let _ = std::fs::remove_dir_all(library);
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn the_shipped_tools_run_in_this_computers_own_shell() {
        let library = tmp();
        seed_built_ins(&library);
        let project = tmp();
        std::fs::write(project.join("Cargo.toml"), "[package]\nname = \"pager\"\n").unwrap();
        std::fs::write(project.join("pager.rs"), "fn last(pages: usize) -> usize {\n    let last = pages - 1;\n    last\n}\n").unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["add", "."]);
        git(&project, &["commit", "-q", "-m", "Start the pager"]);

        // edit-file changes the one place, keeps characters a shell would otherwise read, and
        // refuses when the text is not there or is there twice.
        let (said, ok) = run_tool(&library, &project, "edit-file", &["pager.rs"],
            "    let last = pages - 1;\n---- replace with ----\n    let last = pages; // 100% & $HOME \\1\n");
        assert!(ok && said.contains("Changed pager.rs at line 2."), "{said}");
        assert_eq!(std::fs::read_to_string(project.join("pager.rs")).unwrap(), "fn last(pages: usize) -> usize {\n    let last = pages; // 100% & $HOME \\1\n    last\n}\n");
        let (said, ok) = run_tool(&library, &project, "edit-file", &["pager.rs"], "let last = pages - 1;\n---- replace with ----\nx\n");
        assert!(!ok && said.contains("Not found in pager.rs, so nothing was changed."), "{said}");
        let (said, ok) = run_tool(&library, &project, "edit-file", &["pager.rs"], "last\n---- replace with ----\nx\n");
        assert!(!ok && said.contains("times in pager.rs, so nothing was changed."), "{said}");
        let (said, ok) = run_tool(&library, &project, "edit-file", &["pager.rs"], "no middle line\n");
        assert!(!ok && said.contains("is missing between the old text and the new text"), "{said}");
        // Nothing after the middle line deletes the line, line end included; Windows line ends are kept.
        std::fs::write(project.join("crlf.txt"), "one\r\ntwo\r\nthree\r\n").unwrap();
        let (said, ok) = run_tool(&library, &project, "edit-file", &["crlf.txt"], "two\n---- replace with ----\n");
        assert!(ok, "{said}");
        let (said, ok) = run_tool(&library, &project, "edit-file", &["crlf.txt"], "one\nthree\n---- replace with ----\n1\n3\n");
        assert!(ok, "{said}");
        assert_eq!(std::fs::read(project.join("crlf.txt")).unwrap(), b"1\r\n3\r\n");

        // repo-status: the branch, what is not committed, and that nothing can be pushed yet.
        let (said, ok) = run_tool(&library, &project, "repo-status", &[], "");
        assert!(ok, "{said}");
        for expected in ["Branch: main", "Remote: none.", "not committed:", "pager.rs", "Last commits:", "Start the pager"] {
            assert!(said.contains(expected), "repo-status should say {expected:?}:\n{said}");
        }
        let (said, ok) = run_tool(&library, &library, "repo-status", &[], "");
        assert!(!ok && said.contains("This folder is not a Git project."), "{said}");

        // project-check knows a Rust project; tool-check finds at least Git.
        let (said, ok) = run_tool(&library, &project, "project-check", &[], "");
        assert!(ok && said.contains("Rust (Cargo.toml)") && said.contains("test:  cargo test"), "{said}");
        let (said, ok) = run_tool(&library, &project, "tool-check", &[], "");
        assert!(ok && said.contains("Installed:") && said.contains("git version"), "{said}");
        // cheat-check: the edit above silences nothing; a skipped test and an ignored type error do.
        let (said, ok) = run_tool(&library, &project, "cheat-check", &[], "");
        assert!(ok && said.contains("RESULT: CLEAN (") && said.contains("since HEAD"), "{said}");
        std::fs::write(project.join("pager.test.ts"), "test.skip(\"last\", () => {\n  // @ts-ignore\n  expect(last(3)).toBe(2);\n});\n").unwrap();
        std::fs::write(project.join("notes.md"), "Never write @ts-ignore.\n").unwrap();
        let (said, ok) = run_tool(&library, &project, "cheat-check", &[], "");
        assert!(!ok, "{said}");
        for expected in ["pager.test.ts:1: skips a test", "pager.test.ts:2: silences a TypeScript error", "RESULT: 2 FOUND in the change since HEAD."] {
            assert!(said.contains(expected), "cheat-check should say {expected:?}:\n{said}");
        }
        assert!(!said.contains("notes.md"), "what a document says about a check is not a silenced check:\n{said}");
        let (said, ok) = run_tool(&library, &project, "cheat-check", &["no-such-branch"], "");
        assert!(!ok && said.contains("There is no commit named no-such-branch to compare with."), "{said}");
        std::fs::remove_file(project.join("pager.test.ts")).unwrap();
        // docs-search reads the installed packages: a definition, a name that is only used, and
        // one that does not exist in the installed version.
        let package = project.join("node_modules").join("pagerkit");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("index.d.ts"), "export declare function lastPage(pages: number, size?: number): number;\nexport { firstPage } from './first';\n").unwrap();
        let (said, ok) = run_tool(&library, &project, "docs-search", &["lastPage"], "");
        assert!(ok && said.contains("node_modules/pagerkit/index.d.ts:1:") && said.contains("size?: number") && said.contains("RESULT: 1 definition(s) of lastPage"), "{said}");
        let (said, ok) = run_tool(&library, &project, "docs-search", &["lastPage", "pager"], "");
        assert!(ok && said.contains("RESULT: 1 definition(s)"), "{said}");
        let (said, ok) = run_tool(&library, &project, "docs-search", &["firstPage"], "");
        assert!(ok && said.contains("RESULT: MENTIONED ONLY") && said.contains("index.d.ts:2:"), "{said}");
        let (said, ok) = run_tool(&library, &project, "docs-search", &["lastPageOrNone"], "");
        assert!(!ok && said.contains("RESULT: NOT FOUND") && said.contains("do not call it"), "{said}");
        let (said, ok) = run_tool(&library, &project, "docs-search", &["lastPage", "nosuchpackage"], "");
        assert!(!ok && said.contains("No installed package here has nosuchpackage in its name."), "{said}");
        let (said, ok) = run_tool(&library, &project, "docs-search", &[], "");
        assert!(!ok && said.contains("Usage: docs-search NAME"), "{said}");

        // page-check: a page that renders, one a script error leaves blank, and addresses it
        // will not open. Where no browser is installed it says so and nothing more is tried.
        std::fs::write(
            project.join("list.html"),
            "<!doctype html><html lang=\"en\"><head><meta name=\"viewport\" content=\"width=device-width\"><title>Shop list</title></head>\n<body><h1>Shop</h1><p>Three items.</p><input type=\"text\"><script>document.body.insertAdjacentHTML('beforeend', '<p>added by script</p>');</script></body></html>\n",
        )
        .unwrap();
        std::fs::write(project.join("blank.html"), "<!doctype html><html><head><title>Blank</title></head><body><div id=\"root\"></div><script>renderApp();</script></body></html>\n").unwrap();
        let (said, ok) = run_tool(&library, &project, "page-check", &["https://example.com/"], "");
        assert!(!ok && said.contains("opens this project's own pages only"), "{said}");
        let (said, ok) = run_tool(&library, &project, "page-check", &["http://localhost:80@example.com/"], "");
        assert!(!ok && said.contains("opens this project's own pages only"), "{said}");
        let (said, ok) = run_tool(&library, &project, "page-check", &["missing.html"], "");
        assert!(!ok && said.contains("No such file: missing.html"), "{said}");
        let (said, ok) = run_tool(&library, &project, "page-check", &[], "");
        assert!(!ok && said.contains("Usage: page-check FILE.html"), "{said}");
        // A browser's first start on a busy CI machine can outlast page-check's own limit, so that
        // one answer is asked for once more. Any other answer is judged as it is.
        let (mut said, mut ok) = run_tool(&library, &project, "page-check", &["list.html"], "");
        if said.contains("The browser did not finish loading") {
            (said, ok) = run_tool(&library, &project, "page-check", &["list.html"], "");
        }
        if said.contains("No browser that can run without a window was found") {
            assert!(!ok, "{said}");
        } else {
            assert!(ok, "{said}");
            for expected in ["Page: Shop list", "Text: 6 words. Starts: Shop Three items. added by script", "Script errors: none", "1 form fields have no id", "RESULT: OK"] {
                assert!(said.contains(expected), "page-check should say {expected:?}:\n{said}");
            }
            let (said, ok) = run_tool(&library, &project, "page-check", &["blank.html"], "");
            assert!(!ok, "{said}");
            for expected in ["Page: Blank", "Text: none. The page is blank", "Uncaught ReferenceError: renderApp is not defined", "No lang on <html>.", "RESULT: PROBLEMS (2)"] {
                assert!(said.contains(expected), "page-check should say {expected:?}:\n{said}");
            }
        }
        // A browser's helper programs can outlive it by a moment and still hold the files it
        // wrote to. page-check reads them all the same. The stand-in browser here prints a page
        // and one script error, and leaves a helper running that holds both files open.
        let stand_in = tmp();
        std::fs::write(
            stand_in.join("held.html"),
            "<!doctype html><html lang=\"en\"><head><meta name=\"viewport\" content=\"width=device-width\"><title>Held open</title></head><body><h1>Held</h1><p>Still here.</p></body></html>\n",
        )
        .unwrap();
        std::fs::write(stand_in.join("held.log"), "[1220/083000.000000:INFO:CONSOLE(1)] \"Uncaught ReferenceError: renderApp is not defined\", source: file:///held.html (1)\n").unwrap();
        let browser = if std::env::consts::OS == "windows" {
            let browser = stand_in.join("browser.cmd");
            std::fs::write(
                &browser,
                "@echo off\r\ntype \"%~dp0held.html\"\r\ntype \"%~dp0held.log\" 1>&2\r\nstart \"\" /b powershell.exe -NoProfile -NonInteractive -Command \"Start-Sleep -Milliseconds 1500\"\r\n",
            )
            .unwrap();
            browser
        } else {
            let browser = stand_in.join("browser");
            std::fs::write(&browser, "#!/bin/sh\nhere=$(dirname \"$0\")\ncat \"$here/held.html\"\ncat \"$here/held.log\" >&2\nsleep 2 &\n").unwrap();
            assert!(std::process::Command::new("chmod").arg("+x").arg(&browser).status().unwrap().success());
            browser
        };
        let (said, ok) = run_tool_with(&library, &project, "page-check", &["list.html"], "", &[("PAGE_CHECK_BROWSER", &browser)]);
        assert!(!ok, "{said}");
        for expected in ["Page: Held open", "Text: 3 words. Starts: Held Still here.", "Uncaught ReferenceError: renderApp is not defined", "RESULT: PROBLEMS (1)"] {
            assert!(said.contains(expected), "page-check should say {expected:?}:\n{said}");
        }
        // A failed process can still leave valid-looking HTML in its output.
        // Keep the exit status check independent of parsing the DOM.
        if std::env::consts::OS == "windows" {
            std::fs::write(&browser, "@echo off\r\ntype \"%~dp0held.html\"\r\nexit /b 7\r\n").unwrap();
        } else {
            std::fs::write(&browser, "#!/bin/sh\ncat \"$(dirname \"$0\")/held.html\"\nexit 7\n").unwrap();
        }
        let (said, ok) = run_tool_with(&library, &project, "page-check", &["list.html"], "", &[("PAGE_CHECK_BROWSER", &browser)]);
        assert!(!ok && said.contains("The browser failed while checking list.html.") && !said.contains("RESULT: OK"), "{said}");
        std::fs::remove_file(project.join("list.html")).unwrap();
        std::fs::remove_file(project.join("blank.html")).unwrap();

        // hooks-setup: after it, a commit that holds a token or silences a check is stopped by
        // Git itself, and a clean one goes through.
        std::fs::write(project.join(".gitignore"), "node_modules/\ncrlf.txt\n").unwrap();
        let (said, ok) = run_tool(&library, &project, "hooks-setup", &[], "");
        assert!(ok && said.contains("Added the pre-commit hook"), "{said}");
        let commit = |message: &str| {
            let done = std::process::Command::new("git")
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-m", message])
                .current_dir(&project)
                .output()
                .unwrap();
            (format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)), done.status.success())
        };
        // Put together here, so no file in this repository holds anything shaped like a token.
        let token = format!("gh{}_{}", "p", "a1B2c3D4".repeat(5));
        std::fs::write(project.join("deploy.sh"), format!("curl -H \"Authorization: token {token}\" https://example.com\n")).unwrap();
        git(&project, &["add", "-A"]);
        let (said, ok) = commit("Add deploy");
        assert!(!ok && said.contains("Commit stopped: the staged change looks like it holds a key or token in:") && said.contains("deploy.sh"), "{said}");
        assert!(!said.contains(&token), "the token itself is not printed: {said}");
        std::fs::write(project.join("deploy.sh"), "curl -H \"Authorization: token $DEPLOY_TOKEN\" https://example.com\n").unwrap();
        std::fs::write(project.join("pager.test.ts"), "// @ts-ignore\nexpect(last(3)).toBe(2);\n").unwrap();
        git(&project, &["add", "-A"]);
        let (said, ok) = commit("Add deploy");
        assert!(!ok && said.contains("silences a TypeScript error") && said.contains("Commit stopped: fix what cheat-check lists above"), "{said}");
        std::fs::write(project.join("pager.test.ts"), "expect(last(3)).toBe(3);\n").unwrap();
        git(&project, &["add", "-A"]);
        let (said, ok) = commit("Add deploy");
        assert!(ok, "{said}");
        // Asked twice it writes the same hook; a hook someone else wrote is left alone.
        let (said, ok) = run_tool(&library, &project, "hooks-setup", &[], "");
        assert!(ok && said.contains("Added the pre-commit hook"), "{said}");
        let (said, ok) = run_tool(&library, &project, "hooks-setup", &["remove"], "");
        assert!(ok && said.contains("Removed the Consilium hook"), "{said}");
        let hook = project.join(".git").join("hooks").join("pre-commit");
        assert!(!hook.exists());
        std::fs::write(&hook, "#!/bin/sh\nexit 0\n").unwrap();
        let (said, ok) = run_tool(&library, &project, "hooks-setup", &[], "");
        assert!(!ok && said.contains("already has a pre-commit hook that Consilium did not write"), "{said}");
        assert_eq!(std::fs::read_to_string(&hook).unwrap(), "#!/bin/sh\nexit 0\n");
        let (said, ok) = run_tool(&library, &project, "hooks-setup", &["remove"], "");
        assert!(ok && said.contains("There is no Consilium hook in this project.") && hook.exists(), "{said}");

        // sandbox-run never runs a command outside a container and never downloads an image:
        // without a container program, a running one, or the image, it says which and stops.
        let marker = project.join("ran-outside");
        let (said, ok) = run_tool(&library, &project, "sandbox-run", &["--image", "consilium-no-such-image:0", "touch", "ran-outside"], "");
        assert!(!ok && said.contains("so the command was not run"), "{said}");
        assert!(!marker.exists());
        let (said, ok) = run_tool(&library, &project, "sandbox-run", &[], "");
        assert!(!ok && said.contains("Usage: sandbox-run"), "{said}");

        // ci-status has no GitHub project here and says so without asking the network anything.
        let (said, ok) = run_tool(&library, &project, "ci-status", &[], "");
        assert!(!ok && (said.contains("not on github.com") || said.contains("gh) is not installed")), "{said}");
        let _ = std::fs::remove_dir_all(library);
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn a_word_that_only_begins_with_a_keyword_is_not_about_it() {
        let skill = |name: &str, words: &[&str]| Skill {
            name: name.into(), summary: String::new(), keywords: words.iter().map(|word| word.to_string()).collect(), path: PathBuf::new(),
        };
        let all = [skill("web-ui", &["page", "form", ".css"]), skill("kit-run-tests", &["test"])];
        let names = |request: &str| matching(&all, request).iter().map(|skill| skill.name.clone()).collect::<Vec<_>>();
        assert!(names("The pager drops an item; keep the format of the latest list").is_empty());
        assert_eq!(names("Fix both pages"), ["web-ui"]);
        assert_eq!(names("Tidy style.css"), ["web-ui"]);
        assert_eq!(names("It was tested; keep testing"), ["kit-run-tests"]);
    }
}
