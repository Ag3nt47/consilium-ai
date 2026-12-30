//! The packages a project's lock files name, as a CycloneDX list. Only what a lock file says:
//! nothing is looked up, so it works without a network and holds no guesses.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

const MOST: u64 = 40 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// The kind of package address: cargo, npm, pypi or golang.
    pub kind: &'static str,
    pub name: String,
    pub version: String,
    /// CycloneDX's name of the hash, and the hash in hex.
    pub hash: Option<(&'static str, String)>,
}

pub struct Found {
    pub components: Vec<Component>,
    /// The lock files that were read.
    pub read: Vec<String>,
    /// Lists of packages that could not be read, in plain words.
    pub problems: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Cargo.lock, poetry.lock and uv.lock: `[[package]]` with plain `name = "x"` lines.
fn packages(text: &str, kind: &'static str) -> Vec<Component> {
    let value = |block: &str, name: &str| block.lines().find_map(|line| line.strip_prefix(name)?.trim_start().strip_prefix('=')?.trim().strip_prefix('"')?.strip_suffix('"').map(str::to_string));
    text.split("[[package]]").skip(1).filter_map(|block| {
        // What follows a second heading is about something else.
        let own = block.split("\n[").next().unwrap_or(block);
        // A package without a source is the project itself, not something it uses.
        if kind == "cargo" && value(own, "source").is_none() { return None; }
        Some(Component { kind, name: value(own, "name")?, version: value(own, "version")?, hash: value(own, "checksum").filter(|sum| sum.len() == 64).map(|sum| ("SHA-256", sum)) })
    }).collect()
}

fn npm(text: &str) -> Result<Vec<Component>, String> {
    use base64::Engine as _;
    let all: Value = serde_json::from_str(text).map_err(|_| "it is not JSON")?;
    let packages = all["packages"].as_object().ok_or("it is of an old version without a list of packages")?;
    Ok(packages.iter().filter(|(path, entry)| path.contains("node_modules/") && entry["link"] != true).filter_map(|(path, entry)| {
        let name = entry["name"].as_str().or_else(|| path.rsplit("node_modules/").next())?;
        let hash = entry["integrity"].as_str().and_then(|sum| sum.strip_prefix("sha512-")).and_then(|sum| base64::engine::general_purpose::STANDARD.decode(sum).ok()).filter(|sum| sum.len() == 64);
        Some(Component { kind: "npm", name: name.into(), version: entry["version"].as_str()?.into(), hash: hash.map(|sum| ("SHA-512", hex(&sum))) })
    }).collect())
}

fn go(text: &str) -> Vec<Component> {
    text.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let (name, version) = (parts.next()?, parts.next()?);
        (!version.ends_with("/go.mod")).then(|| Component { kind: "golang", name: name.into(), version: version.into(), hash: None })
    }).collect()
}

fn pinned(text: &str) -> Vec<Component> {
    text.lines().filter_map(|line| {
        let line = line.split(['#', ';', ' ']).next()?.trim_end_matches('\\');
        let (name, version) = line.split_once("==")?;
        Some(Component { kind: "pypi", name: name.split('[').next()?.to_ascii_lowercase(), version: version.trim().into(), hash: None })
    }).filter(|component| !component.name.is_empty() && !component.version.is_empty()).collect()
}

/// The packages of a requirements.txt that have no exact version.
fn loose(text: &str) -> usize {
    text.lines().map(str::trim).filter(|line| line.starts_with(|c: char| c.is_ascii_alphanumeric()) && !line.contains("==")).count()
}

/// Reads the lock files among `paths` (from the top of the project, with `/`).
pub fn read<'a>(project: &Path, paths: impl Iterator<Item = &'a str>) -> Found {
    let mut found = Found { components: vec![], read: vec![], problems: vec![] };
    let mut all: BTreeMap<(&'static str, String, String), Component> = BTreeMap::new();
    for path in paths {
        let name = path.rsplit('/').next().unwrap_or(path);
        if ["yarn.lock", "pnpm-lock.yaml", "bun.lockb", "bun.lock", "Gemfile.lock", "composer.lock", "Pipfile.lock", "packages.lock.json", "gradle.lockfile", "Package.resolved", "pubspec.lock", "mix.lock"].contains(&name) {
            found.problems.push(format!("{path} is of a kind that is not read here, so its packages are missing."));
            continue;
        }
        if !["Cargo.lock", "package-lock.json", "npm-shrinkwrap.json", "poetry.lock", "uv.lock", "go.sum", "requirements.txt"].contains(&name) { continue; }
        let file = project.join(path);
        let text = match std::fs::symlink_metadata(&file) {
            Ok(meta) if meta.is_file() && meta.len() <= MOST => std::fs::read_to_string(&file).map_err(|_| "it could not be opened as text".to_string()),
            Ok(_) => Err("it is a link or too large".into()),
            // Deleted in the open work.
            Err(_) => continue,
        };
        let listed = text.and_then(|text| match name {
            "Cargo.lock" => Ok(packages(&text, "cargo")),
            "poetry.lock" | "uv.lock" => Ok(packages(&text, "pypi")),
            "go.sum" => Ok(go(&text)),
            "requirements.txt" => {
                let loose = loose(&text);
                if loose > 0 { found.problems.push(format!("{path}: {loose} without an exact version, so not listed.")); }
                Ok(pinned(&text))
            }
            _ => npm(&text),
        });
        match listed {
            Ok(listed) => {
                found.read.push(path.to_string());
                all.extend(listed.into_iter().map(|one| ((one.kind, one.name.clone(), one.version.clone()), one)));
            }
            Err(why) => found.problems.push(format!("{path} was not read: {why}.")),
        }
    }
    found.components = all.into_values().collect();
    found
}

fn address(component: &Component) -> String {
    let safe = |text: &str| text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    format!("pkg:{}/{}@{}", component.kind, safe(&component.name), safe(&component.version))
}

/// CycloneDX 1.5. `serial` is a UUID, `when` an ISO 8601 time.
pub fn cyclone(found: &Found, name: &str, version: &str, serial: &str, when: &str) -> Value {
    let components: Vec<Value> = found.components.iter().map(|component| {
        let address = address(component);
        let mut one = json!({ "type": "library", "bom-ref": address, "name": component.name, "version": component.version, "purl": address });
        if let Some((alg, content)) = &component.hash { one["hashes"] = json!([{ "alg": alg, "content": content }]); }
        one
    }).collect();
    json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "serialNumber": format!("urn:uuid:{serial}"), "version": 1,
        "metadata": { "timestamp": when, "component": { "type": "application", "bom-ref": "project", "name": name, "version": version },
            "properties": [{ "name": "consilium:lock-files", "value": found.read.join(", ") }] },
        "components": components,
    })
}

#[cfg(test)]
#[path = "evidence_components_tests.rs"]
mod tests;
