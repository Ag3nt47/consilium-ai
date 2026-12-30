//! Puts the files of a scan together into parts, and works out how the parts hang together: which
//! leans on which, which stand in a circle, and in what order they could be built again.

use super::scan::{FileFact, Package};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A picture with more boxes than this is no longer read.
const MAX_PARTS: usize = 24;
/// A project this small is shown file by file.
const FILE_BY_FILE: usize = 10;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Part {
    /// The folder it stands for, or the file. `src/*` is what lies in src itself.
    pub id: String,
    /// What most of it is: code, interface, tests, documents, settings, scripts or styles.
    pub role: String,
    pub language: String,
    pub files: Vec<String>,
    pub lines: u32,
    /// Files a person or a system starts it by.
    pub entries: Vec<String>,
    pub packages: Vec<String>,
    /// 0 leans on nothing else here; each level leans only on lower ones, circles apart.
    pub level: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub count: u32,
    /// Up to three of the files behind it, as `a uses b`.
    pub examples: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Together {
    pub parts: Vec<Part>,
    pub links: Vec<Link>,
    /// Parts that lean on each other in a circle.
    pub circles: Vec<Vec<String>>,
}

fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.split('/').rev().skip(1).any(|dir| ["test", "tests", "__tests__", "spec", "e2e"].contains(&dir))
        || [".test.", ".spec.", "_test.", "_tests."].iter().any(|mark| name.contains(mark)) || name.starts_with("test_") || name == "tests.rs"
}

fn role(file: &FileFact) -> &'static str {
    match file.language.as_str() {
        _ if is_test(&file.path) => "tests",
        "Text" => "documents",
        "Settings" => "settings",
        "CSS" => "styles",
        "Shell" | "PowerShell" => "scripts",
        "HTML" | "Vue" | "Svelte" => "interface",
        _ if file.path.ends_with(".tsx") || file.path.ends_with(".jsx") => "interface",
        _ => "code",
    }
}

fn is_entry(path: &str) -> bool {
    if is_test(path) {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.split('.').next().unwrap_or(name);
    let depth = path.matches('/').count();
    matches!(name, "main.rs" | "lib.rs" | "main.go" | "__main__.py" | "main.py" | "app.py" | "manage.py" | "index.html" | "Program.cs" | "Main.java" | "Main.kt" | "main.dart" | "main.c" | "main.cpp" | "main.lua" | "Dockerfile")
        || (["main", "index", "server", "cli"].contains(&stem) && depth <= 2 && ["TypeScript", "JavaScript"].contains(&super::scan::language(path)))
        || path.contains("src/bin/")
}

/// Which part each file belongs to. The largest part is split by its folders for as long as the
/// picture stays readable.
fn group(files: &[FileFact]) -> BTreeMap<String, Vec<usize>> {
    if files.len() <= FILE_BY_FILE {
        return files.iter().enumerate().map(|(at, file)| (file.path.clone(), vec![at])).collect();
    }
    let split = |name: &str, members: &[usize]| -> Option<BTreeMap<String, Vec<usize>>> {
        if name.ends_with('*') {
            return None;
        }
        let start = if name.is_empty() { 0 } else { name.len() + 1 };
        let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for at in members {
            let rest = &files[*at].path[start..];
            let key = match rest.split_once('/') {
                Some((dir, _)) => format!("{}{dir}", &files[*at].path[..start]),
                None => format!("{}*", &files[*at].path[..start]),
            };
            out.entry(key).or_default().push(*at);
        }
        Some(out)
    };
    let mut groups = split("", &(0..files.len()).collect::<Vec<_>>()).unwrap_or_default();
    // More folders at the top than fit: the small ones stand together, so nothing is left out.
    while groups.len() > MAX_PARTS {
        let smallest: Vec<String> = {
            let mut names: Vec<(&String, usize)> = groups.iter().filter(|(name, _)| *name != "*").map(|(name, members)| (name, members.len())).collect();
            names.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(b.0)));
            names.into_iter().take(1).map(|(name, _)| name.clone()).collect()
        };
        for name in smallest {
            let members = groups.remove(&name).unwrap_or_default();
            groups.entry("*".into()).or_default().extend(members);
        }
    }
    let enough = (files.len() / 12).max(6);
    let mut whole: BTreeSet<String> = BTreeSet::new();
    loop {
        let Some(name) = groups.iter().filter(|(name, members)| members.len() > enough && !whole.contains(*name) && !name.ends_with('*'))
            .max_by(|a, b| a.1.len().cmp(&b.1.len()).then(b.0.cmp(a.0))).map(|(name, _)| name.clone()) else { return groups };
        match split(&name, &groups[&name]) {
            Some(pieces) if groups.len() - 1 + pieces.len() <= MAX_PARTS => {
                groups.remove(&name);
                groups.extend(pieces);
            }
            _ => { whole.insert(name); }
        }
    }
}

/// The circles of a graph (its strongly connected groups), each after all it leans on.
fn circles(count: usize, out: &[BTreeSet<usize>]) -> Vec<Vec<usize>> {
    // Tarjan's walk, without recursion so that a long chain does not run out of stack.
    let (mut index, mut low, mut on, mut next) = (vec![usize::MAX; count], vec![0; count], vec![false; count], 0);
    let (mut stack, mut found) = (Vec::new(), Vec::new());
    for root in 0..count {
        if index[root] != usize::MAX {
            continue;
        }
        let mut path = vec![(root, out[root].iter().copied().collect::<Vec<_>>(), 0usize)];
        index[root] = next; low[root] = next; next += 1;
        stack.push(root); on[root] = true;
        while let Some((node, to, at)) = path.last_mut() {
            let node = *node;
            if let Some(there) = to.get(*at).copied() {
                *at += 1;
                if index[there] == usize::MAX {
                    index[there] = next; low[there] = next; next += 1;
                    stack.push(there); on[there] = true;
                    path.push((there, out[there].iter().copied().collect(), 0));
                } else if on[there] {
                    low[node] = low[node].min(index[there]);
                }
                continue;
            }
            path.pop();
            if let Some((parent, _, _)) = path.last() {
                low[*parent] = low[*parent].min(low[node]);
            }
            if low[node] == index[node] {
                let mut group = Vec::new();
                while let Some(member) = stack.pop() {
                    on[member] = false;
                    group.push(member);
                    if member == node { break; }
                }
                group.sort_unstable();
                found.push(group);
            }
        }
    }
    found
}

pub fn together(files: &[FileFact]) -> Together {
    let groups = group(files);
    let names: Vec<&String> = groups.keys().collect();
    let mut part_of: HashMap<&str, usize> = HashMap::new();
    for (at, name) in names.iter().enumerate() {
        for file in &groups[*name] {
            part_of.insert(files[*file].path.as_str(), at);
        }
    }
    let mut out: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); names.len()];
    let mut links: BTreeMap<(usize, usize), Link> = BTreeMap::new();
    for file in files {
        let from = part_of[file.path.as_str()];
        for used in &file.uses {
            let Some(to) = part_of.get(used.as_str()).copied().filter(|to| *to != from) else { continue };
            out[from].insert(to);
            let link = links.entry((from, to)).or_insert_with(|| Link { from: names[from].clone(), to: names[to].clone(), ..Link::default() });
            link.count += 1;
            if link.examples.len() < 3 {
                link.examples.push(format!("{} uses {used}", file.path));
            }
        }
    }
    let rings = circles(names.len(), &out);
    let mut level = vec![0; names.len()];
    for ring in &rings {
        // Each ring comes after everything it leans on, so those levels are known.
        let height = ring.iter().flat_map(|part| &out[*part]).filter(|to| !ring.contains(to)).map(|to| level[*to] + 1).max().unwrap_or(0);
        ring.iter().for_each(|part| level[*part] = height);
    }
    let parts = names.iter().enumerate().map(|(at, name)| {
        let members: Vec<&FileFact> = groups[*name].iter().map(|file| &files[*file]).collect();
        let most = |of: &dyn Fn(&FileFact) -> String| {
            let mut sums: BTreeMap<String, u32> = BTreeMap::new();
            for file in &members {
                *sums.entry(of(file)).or_default() += file.lines.max(1);
            }
            sums.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(name, _)| name).unwrap_or_default()
        };
        Part {
            id: (*name).clone(), role: most(&|file| role(file).to_string()), language: most(&|file| file.language.clone()),
            files: members.iter().map(|file| file.path.clone()).collect(), lines: members.iter().map(|file| file.lines).sum(),
            entries: members.iter().map(|file| file.path.clone()).filter(|path| is_entry(path)).take(6).collect(),
            packages: members.iter().flat_map(|file| file.packages.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect(),
            level: level[at],
        }
    }).collect();
    Together {
        parts, links: links.into_values().collect(),
        circles: rings.into_iter().filter(|ring| ring.len() > 1).map(|ring| ring.into_iter().map(|part| names[part].clone()).collect()).collect(),
    }
}

/// The files of `wanted` parts and every file they lead to, however far.
pub fn needed(files: &[FileFact], wanted: &BTreeSet<&str>) -> BTreeSet<String> {
    let known: HashMap<&str, &FileFact> = files.iter().map(|file| (file.path.as_str(), file)).collect();
    let mut open: Vec<&str> = files.iter().map(|file| file.path.as_str()).filter(|path| wanted.contains(path)).collect();
    let mut out: BTreeSet<String> = open.iter().map(|path| path.to_string()).collect();
    while let Some(path) = open.pop() {
        for used in &known[path].uses {
            if let Some(file) = known.get(used.as_str()) {
                if out.insert(used.clone()) {
                    open.push(&file.path);
                }
            }
        }
    }
    out
}

/// The packages `files` name, split into those the project lists and those it does not.
pub fn packages<'a>(files: impl Iterator<Item = &'a FileFact>, listed: &[Package]) -> (Vec<Package>, Vec<String>) {
    let mut found: BTreeMap<(String, String), Package> = BTreeMap::new();
    let mut unlisted = BTreeSet::new();
    for file in files {
        for name in &file.packages {
            // The manifest nearest to the file speaks for it.
            let near = listed.iter().filter(|package| package.name == *name)
                .max_by_key(|package| { let dir = package.manifest.rsplit_once('/').map_or("", |(dir, _)| dir); (file.path.starts_with(dir), dir.len()) });
            match near {
                Some(package) => { found.entry((package.kind.clone(), package.name.clone())).or_insert_with(|| package.clone()); }
                None => { unlisted.insert(name.clone()); }
            }
        }
    }
    (found.into_values().collect(), unlisted.into_iter().collect())
}
