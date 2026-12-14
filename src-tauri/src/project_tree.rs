//! Folder browser for the update button's "Choose GitHub project" menu.
//!
//! Lists one folder level at a time inside the council's workspace, so the menu can expand
//! deeper folders on hover without scanning the whole tree up front. Only plain file reads are
//! used (no `git` processes), and every path is confined to the workspace.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// Folders never worth showing: build output, dependencies and tool caches.
const SKIP: &[&str] = &[
    "node_modules", "target", "dist", "build", "out", "__pycache__", "venv", ".venv", "vendor",
];
/// Upper bound per level, so a huge folder can't stall the menu.
const MAX_ENTRIES: usize = 400;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProjectEntry {
    pub name: String,
    pub path: String,
    /// A git checkout (its own repository or a worktree of one).
    pub repo: bool,
    /// `owner/name` when the checkout's `origin` points at GitHub.
    pub github: Option<String>,
    /// Has sub-folders worth expanding.
    pub has_children: bool,
    /// For a main repository: the paths of its worktrees that sit in the listed folder.
    pub worktrees: Vec<String>,
}

fn visible(name: &str) -> bool {
    !name.starts_with('.') && !SKIP.contains(&name)
}

/// The main repository's `.git` directory for a worktree (whose `.git` is a file), if any.
fn worktree_main(dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join(".git")).ok()?;
    let gitdir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    // <main>/.git/worktrees/<name> → <main>/.git
    let common = gitdir.parent()?.parent()?;
    (common.file_name()? == ".git").then(|| common.to_path_buf())
}

/// `owner/name` from `origin`'s URL in a git config, when it is a GitHub remote.
fn github_from_config(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if in_origin {
            if let Some(url) = line.strip_prefix("url").map(str::trim).and_then(|r| r.strip_prefix('=')) {
                let url = url.trim();
                let rest = url
                    .strip_prefix("https://github.com/")
                    .or_else(|| url.strip_prefix("git@github.com:")) // consilium-allow-secret-scan (GitHub SSH remote prefix)
                    .or_else(|| url.strip_prefix("ssh://git@github.com/"))?; // consilium-allow-secret-scan (GitHub SSH remote prefix)
                let slug = rest.trim_end_matches('/').trim_end_matches(".git");
                return (slug.split('/').count() == 2 && !slug.contains("..")).then(|| slug.to_string());
            }
        }
    }
    None
}

fn github_of(git_dir: &Path) -> Option<String> {
    github_from_config(&std::fs::read_to_string(git_dir.join("config")).ok()?)
}

fn has_subfolders(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|r| {
            r.flatten().any(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && e.file_name().to_str().is_some_and(visible)
            })
        })
        .unwrap_or(false)
}

/// Canonical `path`, only when it is the workspace or inside it.
fn confine(workspace: &Path, path: Option<&str>) -> Result<(PathBuf, PathBuf), String> {
    let root = std::fs::canonicalize(workspace).map_err(|e| format!("workspace: {e}"))?;
    let target = match path.filter(|p| !p.is_empty()) {
        Some(p) => std::fs::canonicalize(p).map_err(|e| format!("{p}: {e}"))?,
        None => root.clone(),
    };
    if !target.starts_with(&root) {
        return Err("That folder is outside the council's workspace.".into());
    }
    Ok((root, target))
}

/// One level of folders under `path` (the workspace itself when `None`). Repositories come
/// first; a repository's worktrees are folded under it instead of listed beside it.
pub fn list(workspace: &Path, path: Option<&str>) -> Result<Vec<ProjectEntry>, String> {
    let (_, dir) = confine(workspace, path)?;
    let mut entries: Vec<ProjectEntry> = Vec::new();
    // Worktree folder → its main repository's `.git` directory.
    let mut folded: Vec<(PathBuf, String)> = Vec::new();
    let read = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in read.flatten().take(MAX_ENTRIES * 2) {
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
        if !visible(&name) {
            continue;
        }
        let p = e.path();
        let git = p.join(".git");
        let (repo, github) = if git.is_dir() {
            (true, github_of(&git))
        } else if git.is_file() {
            let main = worktree_main(&p);
            let github = main.as_deref().and_then(github_of);
            if let Some(main) = main {
                folded.push((main, p.to_string_lossy().into_owned()));
            }
            (true, github)
        } else {
            (false, None)
        };
        entries.push(ProjectEntry {
            name,
            path: p.to_string_lossy().into_owned(),
            repo,
            github,
            // A project is the last level: only its worktrees open beside it, never its
            // source folders.
            has_children: !repo && has_subfolders(&p),
            worktrees: Vec::new(),
        });
    }
    // Fold worktrees under their main repository when it is listed here too.
    let mut hidden: Vec<String> = Vec::new();
    for (main, wt) in folded {
        let Some(owner) = main.parent().and_then(|o| std::fs::canonicalize(o).ok()) else { continue };
        if let Some(entry) = entries.iter_mut().find(|x| Path::new(&x.path) == owner) {
            entry.worktrees.push(wt.clone());
            hidden.push(wt);
        }
    }
    entries.retain(|e| !hidden.contains(&e.path));
    for e in &mut entries {
        e.worktrees.sort();
        e.has_children |= !e.worktrees.is_empty();
    }
    entries.sort_by(|a, b| b.repo.cmp(&a.repo).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    entries.truncate(MAX_ENTRIES);
    Ok(entries)
}

/// A GitHub project found for "Update All": its main checkout and `owner/name`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GithubProject {
    pub path: String,
    pub github: String,
}

/// A repository owned by the signed-in GitHub user. A checkout is optional.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GithubAccountProject {
    pub github: String,
    pub branch: String,
    pub path: Option<String>,
}

pub async fn github_account_projects(
    data: &Path,
    workspace: Option<PathBuf>,
) -> Result<Vec<GithubAccountProject>, String> {
    let slugs = crate::ci::github_output(data, &[
        "api", "--hostname", "github.com", "--paginate",
        "/user/repos?affiliation=owner&per_page=100", "--jq", ".[] | [.full_name, .default_branch] | @tsv",
    ]).await?;
    let local = tokio::task::spawn_blocking(move || {
        let Some(root) = workspace.and_then(|path| std::fs::canonicalize(path).ok()) else {
            return Vec::new();
        };
        let mut projects = github_projects(&root).unwrap_or_default();
        if let Some(github) = github_of(&worktree_main(&root).unwrap_or_else(|| root.join(".git"))) {
            projects.push(GithubProject { github, path: root.to_string_lossy().into_owned() });
        }
        projects
    })
    .await
    .map_err(|_| "Could not look up local project folders.")?;
    Ok(account_projects(&slugs, local))
}

pub(crate) fn valid_slug(github: &str) -> bool {
    let valid = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    github.split_once('/').is_some_and(|(owner, name)| valid(owner) && valid(name))
}

fn account_projects(slugs: &str, local: Vec<GithubProject>) -> Vec<GithubAccountProject> {
    let paths: std::collections::HashMap<_, _> =
        local.into_iter().map(|entry| (entry.github.to_ascii_lowercase(), entry.path)).collect();
    let mut projects = std::collections::BTreeMap::new();
    for (github, branch) in slugs.lines().filter_map(|line| line.split_once('\t')) {
        if !valid_slug(github) {
            continue;
        }
        let key = github.to_ascii_lowercase();
        projects.entry(key.clone()).or_insert_with(|| GithubAccountProject {
            github: github.to_string(),
            branch: branch.to_string(),
            path: paths.get(&key).cloned(),
        });
    }
    projects.into_values().collect()
}

/// Folder levels below the root searched for projects (root's children are level 1).
const INVENTORY_DEPTH: usize = 2;
/// Directory entries examined in total, and projects listed, at most (more is an error).
const INVENTORY_ENTRIES: usize = 4000;
const INVENTORY_PROJECTS: usize = 200;
const INVENTORY_TIME: std::time::Duration = std::time::Duration::from_secs(3);

/// Every GitHub-backed main checkout under `root`, at most two levels deep, deduplicated by
/// `owner/name`. A project whose main checkout lives elsewhere but has a worktree here is listed
/// through that worktree (the first one by path), so it isn't silently left out. Repositories
/// without a GitHub `origin` are skipped. Fails rather
/// than returning a partial list when the entry or time budget runs out, so "review every
/// project" is never silently narrowed.
pub fn github_projects(root: &Path) -> Result<Vec<GithubProject>, String> {
    let root = std::fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let started = std::time::Instant::now();
    let mut seen = 0usize;
    let mut found: Vec<GithubProject> = Vec::new();
    // Worktrees seen, used only for projects with no main checkout under `root`.
    let mut via_worktree: Vec<GithubProject> = Vec::new();
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = [(root.clone(), 0)].into();
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for e in read.flatten() {
            seen += 1;
            if seen > INVENTORY_ENTRIES || started.elapsed() > INVENTORY_TIME {
                return Err("The project folder is too large to list every project; choose a narrower default folder.".into());
            }
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            if !visible(&name) {
                continue;
            }
            let p = e.path();
            let git = p.join(".git");
            if git.is_dir() {
                if let Some(slug) = github_of(&git) {
                    if !found.iter().any(|f| f.github.eq_ignore_ascii_case(&slug)) {
                        if found.len() == INVENTORY_PROJECTS {
                            return Err(format!(
                                "The project folder has more than {INVENTORY_PROJECTS} GitHub projects; choose a narrower default folder."
                            ));
                        }
                        found.push(GithubProject { path: p.to_string_lossy().into_owned(), github: slug });
                    }
                }
            } else if git.is_file() {
                if let Some(slug) = worktree_main(&p).as_deref().and_then(github_of) {
                    via_worktree.push(GithubProject { path: p.to_string_lossy().into_owned(), github: slug });
                }
            } else if !git.exists() && depth + 1 < INVENTORY_DEPTH {
                queue.push_back((p, depth + 1));
            }
        }
    }
    via_worktree.sort_by(|a, b| a.path.cmp(&b.path));
    // Folders that hold the main checkouts of worktrees found here but live outside `root`
    // (e.g. a suite cloned under Documents, worked on through worktrees in Projects). Their other
    // GitHub repositories sit beside that main checkout, so list them too, one level deep.
    let mut homes: Vec<PathBuf> = Vec::new();
    for wt in &via_worktree {
        let Some(home) = worktree_main(Path::new(&wt.path))
            .and_then(|git| git.parent()?.parent().map(Path::to_path_buf))
            .and_then(|home| std::fs::canonicalize(home).ok())
        else {
            continue;
        };
        if !home.starts_with(&root) && !homes.contains(&home) {
            homes.push(home);
        }
    }
    let mut beside: Vec<GithubProject> = Vec::new();
    for home in homes {
        let Ok(read) = std::fs::read_dir(&home) else { continue };
        for e in read.flatten() {
            seen += 1;
            if seen > INVENTORY_ENTRIES || started.elapsed() > INVENTORY_TIME {
                return Err("The project folder is too large to list every project; choose a narrower default folder.".into());
            }
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            let p = e.path();
            if !visible(&name) || !e.file_type().is_ok_and(|t| t.is_dir()) || !p.join(".git").is_dir() {
                continue;
            }
            if let Some(slug) = github_of(&p.join(".git")) {
                beside.push(GithubProject { path: p.to_string_lossy().into_owned(), github: slug });
            }
        }
    }
    beside.sort_by(|a, b| a.path.cmp(&b.path));
    // Worktrees first, so a project worked on here keeps its path inside the workspace.
    for wt in via_worktree.into_iter().chain(beside) {
        if !found.iter().any(|f| f.github.eq_ignore_ascii_case(&wt.github)) {
            if found.len() == INVENTORY_PROJECTS {
                return Err(format!(
                    "The project folder has more than {INVENTORY_PROJECTS} GitHub projects; choose a narrower default folder."
                ));
            }
            found.push(wt);
        }
    }
    found.sort_by_key(|a| a.github.to_lowercase());
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_projects_include_repositories_without_a_checkout() {
        let local = vec![
            GithubProject { path: "/work/app".into(), github: "owner/App".into() },
            GithubProject { path: "/work/external".into(), github: "other/External".into() },
        ];
        let projects = account_projects(
            "Owner/App\tmain\nowner/app\tmain\nOwner/.github\tdefault\nOwner/Remote\ttrunk\ninvalid/../path\tmain\n",
            local,
        );
        assert_eq!(projects, vec![
            GithubAccountProject { github: "Owner/.github".into(), branch: "default".into(), path: None },
            GithubAccountProject { github: "Owner/App".into(), branch: "main".into(), path: Some("/work/app".into()) },
            GithubAccountProject { github: "Owner/Remote".into(), branch: "trunk".into(), path: None },
        ]);
    }

    #[test]
    fn reads_github_slugs_from_origin_only() {
        let cfg = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = https://github.com/a/b.git\n[remote \"origin\"]\n\turl = git@github.com:Me/proj.git\n"; // consilium-allow-secret-scan (GitHub SSH remote in a test)
        assert_eq!(github_from_config(cfg).as_deref(), Some("Me/proj"));
        assert_eq!(github_from_config("[remote \"origin\"]\n url = https://github.com/x/y\n").as_deref(), Some("x/y"));
        assert_eq!(github_from_config("[remote \"origin\"]\n url = https://gitlab.com/x/y\n"), None);
        assert_eq!(github_from_config("[remote \"origin\"]\n url = https://github.com/x/y/z\n"), None);
    }

    #[test]
    fn lists_repos_first_folds_worktrees_and_stays_in_the_workspace() {
        let root = std::env::temp_dir().join(format!("consilium-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let main = root.join("app");
        std::fs::create_dir_all(main.join(".git/worktrees/app-fix")).unwrap();
        std::fs::write(main.join(".git/config"), "[remote \"origin\"]\n\turl = https://github.com/o/app.git\n").unwrap();
        std::fs::create_dir_all(main.join("src")).unwrap();
        let wt = root.join("app-fix");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees/app-fix").display())).unwrap();
        std::fs::create_dir_all(root.join("notes/deeper")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();

        let got = list(&root, None).unwrap();
        let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["app", "notes"]);
        assert_eq!(got[0].github.as_deref(), Some("o/app"));
        assert_eq!(got[0].worktrees.len(), 1);
        assert!(got[0].worktrees[0].ends_with("app-fix"));
        assert!(got[1].has_children && !got[1].repo);
        // The project opens only its worktree, not `src/`.
        assert!(got[0].has_children);

        let deeper = list(&root, Some(root.join("notes").to_str().unwrap())).unwrap();
        assert_eq!(deeper[0].name, "deeper");
        assert!(list(&root, Some(std::env::temp_dir().to_str().unwrap())).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn inventory_refuses_rather_than_dropping_projects_past_the_cap() {
        let root = std::env::temp_dir().join(format!("consilium-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let make = |n: usize| {
            for i in 0..n {
                let dir = root.join(format!("p{i:03}"));
                if dir.exists() {
                    continue;
                }
                std::fs::create_dir_all(dir.join(".git")).unwrap();
                let cfg = format!("[remote \"origin\"]\n\turl = https://github.com/o/p{i}.git\n");
                std::fs::write(dir.join(".git/config"), cfg).unwrap();
            }
        };
        make(INVENTORY_PROJECTS);
        assert_eq!(github_projects(&root).unwrap().len(), INVENTORY_PROJECTS);
        make(INVENTORY_PROJECTS + 1);
        assert!(github_projects(&root).unwrap_err().contains("narrower"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn inventory_finds_github_main_checkouts_two_levels_deep() {
        let root = std::env::temp_dir().join(format!("consilium-inv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = |dir: &Path, url: &str| {
            std::fs::create_dir_all(dir.join(".git")).unwrap();
            std::fs::write(dir.join(".git/config"), format!("[remote \"origin\"]\n\turl = {url}\n")).unwrap();
        };
        repo(&root.join("app"), "https://github.com/o/app.git");
        repo(&root.join("group/lib"), "https://github.com/o/lib");
        repo(&root.join("group/deep/too-far"), "https://github.com/o/far");
        repo(&root.join("local-only"), "https://gitlab.com/o/x");
        repo(&root.join("app-copy"), "https://github.com/O/App.git");
        let wt = root.join("app-fix");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: /elsewhere\n").unwrap();

        let got = github_projects(&root).unwrap();
        let slugs: Vec<&str> = got.iter().map(|p| p.github.as_str()).collect();
        assert_eq!(slugs.len(), 2, "{slugs:?}");
        assert!(slugs.iter().any(|s| s.eq_ignore_ascii_case("o/app")));
        assert!(slugs.contains(&"o/lib"));
        assert!(github_projects(&root.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn inventory_lists_a_project_whose_main_checkout_is_elsewhere_through_its_worktree() {
        let base = std::env::temp_dir().join(format!("consilium-wt-inv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("Projects");
        let worktree = |dir: &Path, main: &Path, name: &str| {
            std::fs::create_dir_all(main.join(".git/worktrees").join(name)).unwrap();
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees").join(name).display())).unwrap();
        };
        // Main checkout outside the workspace, two worktrees inside it.
        let suite = base.join("elsewhere/Suite");
        std::fs::create_dir_all(suite.join(".git")).unwrap();
        std::fs::write(suite.join(".git/config"), "[remote \"origin\"]\n\turl = https://github.com/o/Suite.git\n").unwrap();
        worktree(&root.join("suite-b"), &suite, "suite-b");
        worktree(&root.join("suite-a"), &suite, "suite-a");
        // Main checkout inside the workspace: listed by it, not by its worktree.
        let app = root.join("app");
        std::fs::create_dir_all(app.join(".git")).unwrap();
        std::fs::write(app.join(".git/config"), "[remote \"origin\"]\n\turl = https://github.com/o/app.git\n").unwrap();
        worktree(&root.join("app-fix"), &app, "app-fix");

        let got = github_projects(&root).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        let app_entry = got.iter().find(|p| p.github == "o/app").unwrap();
        assert!(app_entry.path.ends_with("app"), "{}", app_entry.path);
        let suite_entry = got.iter().find(|p| p.github == "o/Suite").unwrap();
        assert!(suite_entry.path.ends_with("suite-a"), "{}", suite_entry.path);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn inventory_lists_repositories_beside_an_outside_main_checkout() {
        let base = std::env::temp_dir().join(format!("consilium-wt-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("Projects");
        let repo = |dir: &Path, slug: &str| {
            std::fs::create_dir_all(dir.join(".git")).unwrap();
            std::fs::write(dir.join(".git/config"), format!("[remote \"origin\"]\n\turl = https://github.com/{slug}.git\n")).unwrap();
        };
        let home = base.join("elsewhere");
        let suite = home.join("Suite");
        repo(&suite, "o/Suite");
        repo(&home.join("Support"), "o/Support");
        std::fs::create_dir_all(home.join("notes")).unwrap(); // not a repository: skipped
        std::fs::create_dir_all(suite.join(".git/worktrees/suite-a")).unwrap();
        std::fs::create_dir_all(root.join("suite-a")).unwrap();
        std::fs::write(
            root.join("suite-a/.git"),
            format!("gitdir: {}\n", suite.join(".git/worktrees/suite-a").display()),
        )
        .unwrap();
        // A folder with no worktree pointing into it is never scanned.
        repo(&base.join("unrelated/Other"), "o/Other");

        let got = github_projects(&root).unwrap();
        let slugs: Vec<&str> = got.iter().map(|p| p.github.as_str()).collect();
        assert_eq!(slugs, vec!["o/Suite", "o/Support"], "{got:?}");
        assert!(got[0].path.ends_with("suite-a"), "{}", got[0].path);
        assert!(got[1].path.ends_with("Support"), "{}", got[1].path);
        let _ = std::fs::remove_dir_all(&base);
    }
}
