//! The way back: chosen parts of a map, with everything they lead to, in the order to build them
//! in, and a copy of exactly those files in a new folder.
//!
//! The copy is made only with the person's approval, into a folder that is not there yet, and only
//! while every file is still the one that was mapped. What was made is read again afterwards, so
//! that a file that is missing from it is found here and not later.

use super::{image_copy, parts, scan, Map};
use serde::Serialize;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Stage {
    pub part: String,
    pub role: String,
    /// Whether the person chose it. The others are there because these lead to them.
    pub chosen: bool,
    pub files: Vec<String>,
    /// How many files the whole part has.
    pub of: usize,
    pub lines: u32,
    pub uses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub goal: String,
    /// The first stage needs none of the later ones.
    pub stages: Vec<Stage>,
    pub files: Vec<String>,
    pub bytes: u64,
    pub packages: Vec<scan::Package>,
    /// Named in the code and in no list of dependencies.
    pub unlisted: Vec<String>,
    /// Licence and settings files that go along.
    pub along: Vec<String>,
    /// Files that are gone or changed since the map was made.
    pub changed: Vec<String>,
    /// Neighbours the files name that were not there when the map was made either.
    pub missing: Vec<String>,
    /// Files they name that are there and do not go along, because they are not text or too large.
    pub beside: Vec<String>,
    /// Opt-in, referenced raster images. The digest covers both names and contents.
    pub images: std::collections::BTreeMap<String, image_copy::Image>,
    /// Stands for the list of files and what is in them.
    pub digest: String,
}

/// Files at the top, or beside a chosen file, that a build cannot do without.
fn goes_along(path: &str, folders: &BTreeSet<&str>) -> bool {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let upper = name.to_ascii_uppercase();
    folders.contains(dir) && (["LICENSE", "LICENCE", "COPYING", "NOTICE"].iter().any(|start| upper.starts_with(start))
        || ["package.json", "Cargo.toml", "pyproject.toml", "setup.py", "requirements.txt", "go.mod", "Gemfile", "composer.json", "tsconfig.json", "Makefile", "build.rs"].contains(&name))
}

pub fn plan(map: &Map, chosen: &[String], goal: &str) -> Result<Plan, String> {
    preview(map, chosen, goal, false)
}

pub fn preview(map: &Map, chosen: &[String], goal: &str, include_images: bool) -> Result<Plan, String> {
    // A part of the map, or any folder or file in it: what a person names is not always a part.
    let named = |name: &str| -> Vec<&str> {
        match map.parts.iter().find(|part| part.id == name) {
            Some(part) => part.files.iter().map(String::as_str).collect(),
            None => map.files.iter().map(|file| file.path.as_str()).filter(|path| path.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))).collect(),
        }
    };
    if let Some(unknown) = chosen.iter().find(|name| named(name).is_empty()) {
        return Err(format!("There is no part, folder or file called {unknown} in this map."));
    }
    let wanted: BTreeSet<&str> = if chosen.is_empty() {
        map.parts.iter().filter(|part| !["tests", "documents"].contains(&part.role.as_str())).flat_map(|part| part.files.iter().map(String::as_str)).collect()
    } else {
        chosen.iter().flat_map(|name| named(name)).collect()
    };
    if wanted.is_empty() {
        return Err("There is nothing in the chosen parts to put together.".into());
    }
    let mut files = parts::needed(&map.files, &wanted);
    // Every folder above a file: the package it belongs to is described in one of them.
    let folders: BTreeSet<&str> = files.iter().flat_map(|path| {
        let mut above = vec![""];
        above.extend(path.match_indices('/').map(|(at, _)| &path[..at]));
        above
    }).collect();
    let along: Vec<String> = map.files.iter().map(|file| &file.path).filter(|path| !files.contains(*path) && goes_along(path, &folders)).cloned().collect();
    files.extend(along.iter().cloned());
    let taken: Vec<&scan::FileFact> = map.files.iter().filter(|file| files.contains(&file.path)).collect();
    let mut stages: Vec<Stage> = map.parts.iter().map(|part| Stage {
        part: part.id.clone(), role: part.role.clone(), chosen: part.files.iter().any(|path| wanted.contains(path.as_str())),
        files: part.files.iter().filter(|path| files.contains(*path)).cloned().collect(), of: part.files.len(),
        lines: taken.iter().filter(|file| part.files.contains(&file.path)).map(|file| file.lines).sum(),
        uses: map.links.iter().filter(|link| link.from == part.id).map(|link| link.to.clone()).collect(),
    }).filter(|stage| !stage.files.is_empty()).collect();
    let level = |id: &str| map.parts.iter().find(|part| part.id == id).map_or(0, |part| part.level);
    stages.sort_by(|a, b| level(&a.part).cmp(&level(&b.part)).then(a.part.cmp(&b.part)));
    let there: BTreeSet<String> = stages.iter().map(|stage| stage.part.clone()).collect();
    stages.iter_mut().for_each(|stage| stage.uses.retain(|used| there.contains(used)));
    let root = image_copy::root(Path::new(&map.source.root))?;
    let changed: Vec<String> = taken.iter().filter(|file| {
        image_copy::read(&root, &file.path, file.bytes.min(scan::MAX_FILE_BYTES))
            .is_none_or(|(bytes, _)| scan::hash(&bytes) != file.hash)
    }).map(|file| file.path.clone()).collect();
    let images = if include_images && changed.is_empty() {
        image_copy::collect(&root, &taken)
    } else {
        Default::default()
    };
    files.extend(images.keys().cloned());
    let (packages, unlisted) = parts::packages(taken.iter().copied(), &map.packages);
    let mut list: String = taken.iter().map(|file| format!("{} {}\n", file.hash, file.path)).collect();
    for (path, image) in &images {
        list.push_str(&format!("image {} {path}\n", image.hash));
    }
    Ok(Plan {
        id: map.id.clone(), name: map.name.clone(), goal: goal.chars().take(300).collect(), stages,
        bytes: taken.iter().map(|file| file.bytes).chain(images.values().map(|image| image.bytes)).sum(), missing: taken.iter().flat_map(|file| file.missing.iter().map(|name| format!("{} names {name}", file.path))).take(40).collect(),
        beside: taken.iter().flat_map(|file| file.beside.iter().filter(|name| !images.contains_key(*name)).map(|name| format!("{} names {name}", file.path))).take(40).collect(),
        images, files: files.into_iter().collect(), packages, unlisted, along, changed, digest: scan::hash(list.as_bytes()),
    })
}

/// The plan as the AIs and the person read it in the chat.
pub fn words(plan: &Plan) -> String {
    let mut out = format!("Plan to put {} together again: {} files in {} parts, the ones others lean on first.\n", plan.name, plan.files.len(), plan.stages.len());
    if !plan.goal.is_empty() {
        out.push_str(&format!("Goal: {}\n", plan.goal));
    }
    for (at, stage) in plan.stages.iter().enumerate().take(24) {
        let why = if stage.chosen { "" } else { ", needed by the chosen parts" };
        let uses = if stage.uses.is_empty() { "leans on nothing else here".into() } else { format!("uses {}", stage.uses.join(", ")) };
        out.push_str(&format!("{}. {} ({}, {} of {} files{why}): {uses}\n", at + 1, stage.part, stage.role, stage.files.len(), stage.of));
    }
    if !plan.packages.is_empty() {
        let names: Vec<String> = plan.packages.iter().take(30).map(|package| format!("{} {}", package.name, package.version).trim().to_string()).collect();
        out.push_str(&format!("Packages it uses: {}{}\n", names.join(", "), if plan.packages.len() > 30 { " and more" } else { "" }));
    }
    if !plan.unlisted.is_empty() {
        out.push_str(&format!("Named in the code but in no dependency list: {}\n", plan.unlisted.iter().take(12).cloned().collect::<Vec<_>>().join(", ")));
    }
    if !plan.changed.is_empty() {
        out.push_str(&format!("Changed since it was mapped, so map it again before a copy is made: {}\n", plan.changed.iter().take(6).cloned().collect::<Vec<_>>().join(", ")));
    }
    if !plan.images.is_empty() {
        out.push_str(&format!("The copy includes {} referenced images, with any embedded metadata.\n", plan.images.len()));
    }
    if !plan.beside.is_empty() {
        out.push_str(&format!("These references are outside the copy: {}{}\n", plan.beside.iter().take(8).cloned().collect::<Vec<_>>().join("; "), if plan.beside.len() > 8 { "; and more" } else { "" }));
    }
    if !plan.missing.is_empty() {
        out.push_str(&format!("Already missing in the original: {}\n", plan.missing.iter().take(6).cloned().collect::<Vec<_>>().join("; ")));
    }
    out
}

/// A name for a folder from a project's name.
pub fn folder_name(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let plain = plain.trim_matches('-').chars().take(48).collect::<String>();
    // Names that Windows keeps for devices.
    let upper = plain.to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str()) || (upper.len() == 4 && (upper.starts_with("COM") || upper.starts_with("LPT")) && upper.ends_with(|c: char| c.is_ascii_digit()));
    if plain.is_empty() { "project".into() } else if device { format!("{plain}-project") } else { plain }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Made {
    pub folder: PathBuf,
    pub files: usize,
    /// Links of the original that lead nowhere in the copy. Always checked, and meant to be none.
    pub broken: Vec<String>,
    /// The name of the note that says where it all comes from.
    pub note: String,
}

/// Copies the files of `plan` into `to`, which must not exist. On any failure what was copied is
/// taken away again.
pub fn write(map: &Map, plan: &Plan, to: &Path) -> Result<Made, String> {
    if !plan.changed.is_empty() {
        return Err(format!("{} changed since it was mapped. Map the project again first.", plan.changed.iter().take(3).cloned().collect::<Vec<_>>().join(", ")));
    }
    let parent = to.parent().ok_or("There is no such place.")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("The folder could not be made: {e}"))?;
    // The card names a place in the project. A link there would take the copy somewhere else.
    if std::fs::symlink_metadata(parent).map_or(true, |meta| meta.file_type().is_symlink()) {
        return Err(format!("{} is a link to another place, so nothing was copied into it.", parent.display()));
    }
    // Not create_dir_all: a folder that is there belongs to somebody.
    std::fs::create_dir(to).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "That folder is there already, and nothing in it was touched.".to_string() } else { format!("The folder could not be made: {e}") })?;
    let done = copy(map, plan, to);
    if done.is_err() {
        let _ = std::fs::remove_dir_all(to);
    }
    done
}

fn copy(map: &Map, plan: &Plan, to: &Path) -> Result<Made, String> {
    let root = image_copy::root(Path::new(&map.source.root))?;
    for path in &plan.files {
        let image = plan.images.get(path);
        let (limit, hash) = if let Some(asset) = image {
            (asset.bytes, &asset.hash)
        } else {
            let source = map.files.iter().find(|file| &file.path == path).ok_or("A file is not in the approved map.")?;
            (source.bytes.min(scan::MAX_FILE_BYTES), &source.hash)
        };
        let (bytes, rights) = image_copy::read(&root, path, limit)
            .filter(|(bytes, _)| &scan::hash(bytes) == hash)
            .ok_or_else(|| format!("{path} changed since it was mapped or reviewed. Check the project again."))?;
        let target = to.join(path);
        std::fs::create_dir_all(target.parent().unwrap_or(to)).map_err(|e| e.to_string())?;
        let mut output = std::fs::File::create_new(&target).map_err(|e| format!("{path} could not be created: {e}"))?;
        output.write_all(&bytes).map_err(|e| format!("{path} could not be written: {e}"))?;
        // Never inherit executable permissions on images.
        if image.is_none() && !rights.readonly() {
            let _ = output.set_permissions(rights);
        }
    }
    // Read it again, as if it were somebody else's.
    let again = scan::folder(to)?;
    let mut broken = Vec::new();
    for file in &again.files {
        let before = map.files.iter().find(|known| known.path == file.path);
        for used in before.into_iter().flat_map(|known| &known.uses).filter(|used| !file.uses.contains(used) && !to.join(used).is_file()) {
            broken.push(format!("{} names {used}", file.path));
        }
    }
    let source = if map.source.kind == "repo" { format!("{} at {}", map.source.label, map.source.commit.as_deref().unwrap_or("an unknown commit")) } else { map.source.label.clone() };
    let licence = map.licence.as_deref().unwrap_or("none was found, so ask its owner before you share this");
    let note = format!("# {}\n\nPut together by Consilium from {source}. Licence of the original: {licence}.\n\n{}\nNothing in here was run or installed. Every file is a copy, unchanged.\n", plan.name, words(plan).replace('\n', "\n\n"));
    // What was copied once and is taken apart again has such a note already, and that one is a copy.
    let name = (1..).map(|count| if count == 1 { "REASSEMBLY.md".to_string() } else { format!("REASSEMBLY-{count}.md") }).find(|name| !to.join(name).exists()).unwrap_or_default();
    std::fs::write(to.join(&name), note).map_err(|e| e.to_string())?;
    Ok(Made { folder: to.to_path_buf(), files: plan.files.len(), broken, note: name })
}
