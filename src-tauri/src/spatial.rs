//! What the 3D view draws of a project: which file uses which, and how its Git history branches.
//! Both are read from the project folder and nothing in it is changed or run.

use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

/// Files read for the map. The largest projects are cut here, and the view says so.
const MOST_FILES: usize = 3_000;
const MOST_BYTES: u64 = 600 * 1024;
const MOST_COMMITS: usize = 500;

#[derive(Debug, PartialEq, Serialize)]
pub struct CodeFile { pub path: String, pub lines: usize }
#[derive(Debug, PartialEq, Serialize)]
pub struct Code {
    pub files: Vec<CodeFile>,
    /// Pairs of places in `files`: the first uses the second.
    pub uses: Vec<(usize, usize)>,
    /// Source files that were not read: one too many, too large, a link, or gone.
    pub left_out: usize,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Commit { pub id: String, pub parents: Vec<String>, pub ts: u64, pub by: String, pub subject: String, pub refs: Vec<String> }
#[derive(Debug, PartialEq, Serialize)]
pub struct History { pub commits: Vec<Commit>, pub cut: bool }

static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)(?:\bfrom\s*|\bimport\s*\(?\s*|\brequire\s*\(\s*|^\s*@import\s+)["'](\.{1,2}/[^"'\n?]+)"#).expect("a fixed pattern"));
static RUST_MOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([a-z_][a-z0-9_]*)\s*;").expect("a fixed pattern"));
static RUST_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(crate|super|self)((?:::[A-Za-z_][A-Za-z0-9_]*)+)").expect("a fixed pattern"));
static PYTHON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*(?:from\s+(\.*[A-Za-z0-9_.]*)\s+import\s+([A-Za-z0-9_, ]+)|import\s+([A-Za-z0-9_.]+))").expect("a fixed pattern"));

const SCRIPTS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "css", "vue", "svelte"];

fn ending(path: &str) -> &str { path.rsplit_once('.').map_or("", |(_, ending)| ending) }
fn folder(path: &str) -> &str { path.rsplit_once('/').map_or("", |(folder, _)| folder) }

/// `a/b` and `../c` as one path, or nothing when it leaves the project.
fn joined(base: &str, rest: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in rest.split('/') {
        match part { "" | "." => {} ".." => { parts.pop()?; } part => parts.push(part) }
    }
    Some(parts.join("/"))
}

type Known<'a> = HashMap<&'a str, usize>;

fn script(path: &str, wanted: &str, known: &Known) -> Option<usize> {
    let at = joined(folder(path), wanted)?;
    if let Some(found) = known.get(at.as_str()) { return Some(*found) }
    // TypeScript names the file it will become: "./a.js" is "./a.ts".
    let stem = at.strip_suffix(".js").or_else(|| at.strip_suffix(".mjs")).unwrap_or(&at);
    SCRIPTS.iter().flat_map(|ending| [format!("{stem}.{ending}"), format!("{at}.{ending}"), format!("{at}/index.{ending}")]).find_map(|path| known.get(path.as_str()).copied())
}

/// The folder a Rust file's own modules are in: `a/b/` for `a/b.rs`, and `a/` for its roots.
fn rust_home(path: &str) -> String {
    let stem = path.strip_suffix(".rs").unwrap_or(path);
    match stem.rsplit_once('/').map_or(stem, |(_, name)| name) { "mod" | "lib" | "main" => folder(path).to_owned(), _ => stem.to_owned() }
}

fn rust(path: &str, text: &str, known: &Known) -> Vec<usize> {
    let module = |folder: &str, name: &str| joined(folder, name).and_then(|at| known.get(format!("{at}.rs").as_str()).or_else(|| known.get(format!("{at}/mod.rs").as_str())).copied());
    let home = rust_home(path);
    let root = path.find("src/").map(|at| path[..at + 3].to_owned()).unwrap_or_default();
    let mut found: Vec<usize> = RUST_MOD.captures_iter(text).filter_map(|name| module(&home, &name[1])).collect();
    for used in RUST_PATH.captures_iter(text) {
        let mut at = match &used[1] { "crate" => root.clone(), "super" => folder(&home).to_owned(), _ => home.clone() };
        let mut last = None;
        for part in used[2].split("::").filter(|part| !part.is_empty()) {
            if part == "super" { at = folder(&at).to_owned(); continue }
            match module(&at, part) { Some(file) => last = Some(file), None => break }
            at = joined(&at, part).unwrap_or_default();
        }
        found.extend(last);
    }
    found
}

fn python(path: &str, text: &str, known: &Known) -> Vec<usize> {
    let mut found = Vec::new();
    for used in PYTHON.captures_iter(text) {
        let name = used.get(1).or(used.get(3)).map_or("", |name| name.as_str());
        let up = name.chars().take_while(|c| *c == '.').count();
        let inner = name[up..].replace('.', "/");
        // A plain name is looked for beside the file and from the top; a dotted one from its own package.
        let mut bases = Vec::new();
        if up > 0 { bases.extend(joined(folder(path), &"../".repeat(up - 1))); } else { bases.extend([folder(path).to_owned(), String::new(), "src".to_owned()]); }
        let file = |at: &str| known.get(format!("{at}.py").as_str()).or_else(|| known.get(format!("{at}/__init__.py").as_str())).copied();
        for base in bases {
            let Some(at) = joined(&base, &inner) else { continue };
            let names: Vec<usize> = used.get(2).map_or("", |names| names.as_str()).split(',').filter_map(|name| file(&joined(&at, name.trim())?)).collect();
            if !names.is_empty() { found.extend(names); break }
            if let Some(one) = file(&at) { found.push(one); break }
        }
    }
    found
}

/// Build the dependency graph only from eligible source files. Apply project and
/// generated-file exclusions before choosing the files to read or resolving imports.
pub fn code(folder: &Path) -> Result<Code, String> {
    let listed = crate::restore::index_paths(folder)
        .map_err(|_| "The map is made from the files Git knows, and this project is not a Git project.".to_string())?;
    let excluded = crate::project_ignore::index_filter(&crate::project_ignore::patterns(folder))
        .map_err(|_| "The map could not apply the project's file exclusions.".to_string())?;
    let mut paths: Vec<&str> = listed.split(|byte| *byte == 0)
        .filter_map(|path| std::str::from_utf8(path).ok())
        .filter(|path| !excluded.is_match(path))
        .filter(|path| matches!(ending(path), "rs" | "py") || SCRIPTS.contains(&ending(path)))
        .filter(|path| !path.contains("node_modules/") && !path.contains(".min.") && !path.ends_with(".d.ts")).collect::<BTreeSet<_>>().into_iter().collect();
    let all = paths.len();
    // The files nearest the top are the ones a person knows.
    paths.sort_by_key(|path| (path.matches('/').count(), *path));
    paths.truncate(MOST_FILES);
    paths.sort_unstable();
    let read: Vec<(&str, String)> = paths.into_iter().filter_map(|path| {
        let full = folder.join(path);
        let info = std::fs::symlink_metadata(&full).ok()?;
        // A link can lead out of the project.
        if !info.is_file() || info.len() > MOST_BYTES { return None }
        Some((path, String::from_utf8_lossy(&std::fs::read(full).ok()?).into_owned()))
    }).collect();
    let known: Known = read.iter().enumerate().map(|(at, (path, _))| (*path, at)).collect();
    let mut uses = BTreeSet::new();
    for (at, (path, text)) in read.iter().enumerate() {
        let found = match ending(path) {
            "rs" => rust(path, text, &known),
            "py" => python(path, text, &known),
            _ => SCRIPT.captures_iter(text).filter_map(|used| script(path, &used[1], &known)).collect(),
        };
        uses.extend(found.into_iter().filter(|to| *to != at).map(|to| (at, to)));
    }
    Ok(Code { left_out: all - read.len(), uses: uses.into_iter().collect(), files: read.iter().map(|(path, text)| CodeFile { path: (*path).to_owned(), lines: text.lines().count() }).collect() })
}

/// The newest commits of every branch, a child always before its parents.
pub fn history(folder: &Path) -> Result<History, String> {
    let most = format!("-n{}", MOST_COMMITS + 1);
    let log = crate::restore::git(folder, &["log", "--branches", "--remotes", "--tags", "HEAD", "--topo-order", &most, "--decorate=short", "--format=%H%x1f%P%x1f%ct%x1f%an%x1f%s%x1f%D"])
        .map_err(|_| "This project has no Git history to draw.".to_string())?;
    let mut commits: Vec<Commit> = log.lines().filter_map(|line| {
        let mut parts = line.split('\u{1f}');
        let mut next = || parts.next();
        Some(Commit {
            id: next()?.to_owned(), parents: next()?.split_whitespace().map(str::to_owned).collect(), ts: next()?.parse::<u64>().ok()? * 1000, by: next()?.to_owned(),
            subject: crate::redact::scrub(next()?), refs: next()?.split(", ").map(|name| name.trim_start_matches("HEAD -> ").trim_start_matches("tag: ").to_owned()).filter(|name| !name.is_empty()).collect(),
        })
    }).collect();
    let cut = commits.len() > MOST_COMMITS;
    commits.truncate(MOST_COMMITS);
    Ok(History { commits, cut })
}

#[tauri::command]
pub async fn spatial_code(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<Code, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || code(&crate::command_workspace(&engine, &conversation)?)).await
}

#[tauri::command]
pub async fn spatial_history(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<History, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || history(&crate::command_workspace(&engine, &conversation)?)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> crate::test_support::Folder {
        let dir = crate::test_support::temp("spatial");
        crate::restore::git(&dir.0, &["init", "--quiet"]).unwrap();
        for (path, text) in files {
            let at = dir.0.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        dir
    }

    fn pairs(code: &Code) -> Vec<String> {
        code.uses.iter().map(|(a, b)| format!("{} {}", code.files[*a].path, code.files[*b].path)).collect()
    }

    #[test]
    fn a_file_is_joined_to_what_it_uses_in_three_languages() {
        let dir = project(&[
            (".gitignore", "hidden/\n"),
            ("hidden/x.ts", "import '../src/main'"),
            ("src/main.tsx", "import { a } from './lib/a';\nimport './main.css';\nconst late = import(\"./late.mjs\");\nimport react from 'react';\nimport out from '../../out';"),
            ("src/main.css", "@import './base.css';"), ("src/base.css", ""),
            ("src/late.mjs", "export { b } from '../src/lib/index.js'"),
            ("src/lib/a.ts", ""), ("src/lib/index.ts", "export * from './a.js'"),
            ("core/src/lib.rs", "mod store;\npub(crate) mod web;\nfn f() { crate::web::run::go(); std::fs::read(\"x\"); }"),
            ("core/src/store.rs", "use crate::web::Page;\n#[cfg(test)] mod tests;"),
            ("core/src/web/mod.rs", "mod run;"), ("core/src/web/run.rs", "use super::super::store::Thing; use super::Page;"),
            ("tool/run.py", "import help\nfrom .pack import deep\nimport os"), ("tool/help.py", ""), ("tool/pack/__init__.py", "from .deep import x"), ("tool/pack/deep.py", ""),
        ]);
        let code = code(&dir.0).unwrap();
        assert_eq!(pairs(&code), [
            "core/src/lib.rs core/src/store.rs", "core/src/lib.rs core/src/web/mod.rs", "core/src/lib.rs core/src/web/run.rs",
            "core/src/store.rs core/src/web/mod.rs", "core/src/web/mod.rs core/src/web/run.rs", "core/src/web/run.rs core/src/store.rs",
            "src/late.mjs src/lib/index.ts", "src/lib/index.ts src/lib/a.ts", "src/main.css src/base.css",
            "src/main.tsx src/late.mjs", "src/main.tsx src/lib/a.ts", "src/main.tsx src/main.css",
            "tool/pack/__init__.py tool/pack/deep.py", "tool/run.py tool/help.py", "tool/run.py tool/pack/deep.py",
        ]);
        assert!(!code.files.iter().any(|file| file.path.contains("hidden")));
        assert_eq!(code.files.iter().find(|file| file.path == "src/main.tsx").unwrap().lines, 5);
        assert!(super::code(&crate::test_support::temp("no-git").0).unwrap_err().contains("not a Git project"));
    }

    #[test]
    fn project_and_generated_exclusions_apply_to_files_and_edges_on_each_scan() {
        let dir = project(&[
            (".gitattributes", "src/generated.ts linguist-generated\n"),
            (".consilium/ignore", "src/**/draft?.ts\n/private/\n"),
            ("src/main.ts", "import './generated'; import './deep/draft1'; import '../private/x'; import './kept';"),
            ("src/generated.ts", "import './kept';"),
            ("src/deep/draft1.ts", "import '../kept';"),
            ("private/x.ts", "import '../src/main';"),
            ("src/kept.ts", ""),
        ]);
        crate::restore::git(&dir.0, &["add", "src/generated.ts", "private/x.ts"]).unwrap();
        let first = code(&dir.0).unwrap();
        assert_eq!(first.files.len(), 2);
        assert_eq!(pairs(&first), ["src/main.ts src/kept.ts"]);
        std::fs::write(dir.0.join(".consilium/ignore"), "kept.ts\n").unwrap();
        let next = code(&dir.0).unwrap();
        assert_eq!(next.files.len(), 3);
        assert_eq!(pairs(&next), ["private/x.ts src/main.ts", "src/main.ts private/x.ts", "src/main.ts src/deep/draft1.ts"]);
    }

    #[test]
    fn the_history_holds_every_branch_and_its_joins() {
        let dir = project(&[]);
        let git = |args: &[&str]| crate::restore::git(&dir.0, args).unwrap();
        assert!(history(&dir.0).unwrap_err().contains("no Git history"));
        git(&["checkout", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "First"]);
        git(&["checkout", "-q", "-b", "side"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Beside"]);
        git(&["checkout", "-q", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Second"]);
        git(&["merge", "-q", "--no-ff", "side", "-m", "Join"]);
        git(&["tag", "v1"]);
        let all = history(&dir.0).unwrap();
        assert!(!all.cut && all.commits.len() == 4);
        assert_eq!((all.commits[0].subject.as_str(), all.commits[0].parents.len(), all.commits[0].by.as_str()), ("Join", 2, "Consilium"));
        assert_eq!(all.commits[0].refs, ["main", "v1"]);
        assert_eq!(all.commits.iter().find(|one| one.subject == "Beside").unwrap().refs, ["side"]);
        let place = |id: &String| all.commits.iter().position(|one| one.id == *id).unwrap();
        for (at, one) in all.commits.iter().enumerate() { assert!(one.parents.iter().all(|parent| place(parent) > at), "a child comes first"); }
    }

    #[test]
    #[ignore = "reads this whole repository; run it to see how long a large project takes"]
    fn this_repository_is_read() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let start = std::time::Instant::now();
        let map = super::code(root).unwrap();
        let place = |path: &str| map.files.iter().position(|file| file.path == path).unwrap();
        assert!(map.uses.contains(&(place("src/App.tsx"), place("src/api.ts"))));
        assert!(map.uses.contains(&(place("src-tauri/src/lib.rs"), place("src-tauri/src/spatial.rs"))));
        let commits = history(root).unwrap().commits.len();
        eprintln!("{} files, {} uses, {} left out, {commits} commits, {:?}", map.files.len(), map.uses.len(), map.left_out, start.elapsed());
    }
}
