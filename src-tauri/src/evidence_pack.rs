//! A folder that shows, on a computer without a network, what was checked in a project and what
//! was found: the review by the rules, the reviews of single changes, the rules with the
//! requirements they stand for, the practised attacks, the packages, and a report to read.
//!
//! Every file is named in a manifest with its hash, the manifest names the pack before it, and it
//! is signed with a key that this computer made for this alone. `check` finds a file that was
//! changed, added or taken out later; `verify.py` in the pack does the same without Consilium.
//! It is made only when the person asks, from what is on this computer, and stays here until the
//! person puts a copy somewhere. It holds findings and file names, with secrets masked, and no
//! chat and no full path of this computer.

use crate::change_review::{self, Review};
use crate::defence_drills;
use crate::engine::Engine;
use crate::evidence_components;
use crate::project_rules::{self, Origin};
use crate::store::now_ms;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[path = "evidence_inventory.rs"]
mod inventory;

pub const SWITCH: &str = "evidence_pack";
pub const CHANGED: &str = "evidence_pack/changed";
const FOLDER: &str = "evidence";
const KEY: &str = "evidence-signing.bin";
const MANIFEST: &str = "MANIFEST.json";
const SIGNATURE: &str = "MANIFEST.sig";
const PUBLIC: &str = "PUBLIC_KEY.pem";
/// What every Ed25519 public key begins with in this form (RFC 8410).
const PEM_START: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
/// What a system's own file window leaves in a folder that was looked at. It says nothing.
const LEFT_BEHIND: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];
const MOST_FILE: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry { path: String, size: u64, sha256: String }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    id: String,
    /// The name of the project's folder, without where it is.
    project: String,
    commit: String,
    created_ms: u64,
    /// The SHA-256 of the manifest of the pack made before this one here, of any project.
    previous: Option<String>,
    findings: BTreeMap<String, usize>,
    files: Vec<Entry>,
}

/// What a check of a pack found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Checked {
    pub good: bool,
    pub faults: Vec<String>,
    /// The fingerprint of the key that signed it, when the signature fits.
    pub signer: Option<String>,
    /// Whether that key is this computer's.
    pub ours: bool,
    pub project: String,
    pub created_ms: u64,
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// This computer's signing key. It is made at the first pack and never leaves the data folder.
fn key(data: &Path) -> Result<Ed25519KeyPair, String> {
    let path = data.join(KEY);
    let read = |bytes: &[u8]| Ed25519KeyPair::from_pkcs8(bytes).map_err(|_| "The key that signs evidence packs is damaged. Nothing was signed.".to_string());
    match std::fs::read(&path) {
        Ok(bytes) => read(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let made = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).map_err(|_| "This computer gave no random numbers for a key.")?;
            crate::link::write_private(&path, made.as_ref()).map_err(|e| format!("The signing key could not be saved: {e}"))?;
            read(made.as_ref())
        }
        Err(e) => Err(format!("The signing key could not be read: {e}")),
    }
}

/// The fingerprint without making a key, for showing it.
fn fingerprint(data: &Path) -> Option<String> {
    data.join(KEY).is_file().then(|| key(data).ok()).flatten().map(|key| hash(key.public_key().as_ref()))
}

fn pem(public: &[u8]) -> String {
    format!("-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n", BASE64.encode([&PEM_START[..], public].concat()))
}

fn public_from(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem.lines().filter(|line| !line.starts_with("-----")).collect();
    BASE64.decode(body.trim()).ok()?.strip_prefix(&PEM_START).filter(|key| key.len() == 32).map(<[u8]>::to_vec)
}

/// Writes the files with their manifest and signature into a new folder, whole or not at all.
fn write(folder: &Path, files: Vec<(String, Vec<u8>)>, mut manifest: Manifest, key: &Ed25519KeyPair) -> Result<(), String> {
    let half = folder.with_extension("part");
    let done = (|| {
        std::fs::create_dir_all(&half)?;
        for (name, bytes) in &files { std::fs::write(half.join(name), bytes)?; }
        manifest.files = files.iter().map(|(path, bytes)| Entry { path: path.clone(), size: bytes.len() as u64, sha256: hash(bytes) }).collect();
        let text = serde_json::to_vec_pretty(&manifest)?;
        std::fs::write(half.join(SIGNATURE), key.sign(&text).as_ref())?;
        std::fs::write(half.join(PUBLIC), pem(key.public_key().as_ref()))?;
        std::fs::write(half.join(MANIFEST), text)?;
        std::fs::rename(&half, folder)
    })();
    done.map_err(|e: std::io::Error| { let _ = std::fs::remove_dir_all(&half); format!("The pack could not be written: {e}") })
}

/// Whether a pack is as it was signed. It only reads, and reads only plain files in `folder`.
pub fn check(folder: &Path, ours: Option<&str>) -> Result<Checked, String> {
    let read = |name: &str| -> Result<Vec<u8>, String> {
        let path = folder.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= MOST_FILE => std::fs::read(&path).map_err(|e| format!("{name} could not be read: {e}")),
            Ok(_) => Err(format!("{name} is not a plain file, or too large.")),
            Err(_) => Err(format!("{name} is missing.")),
        }
    };
    let text = read(MANIFEST).map_err(|why| format!("This is not an evidence pack, or not a whole one: {why}"))?;
    let manifest: Manifest = serde_json::from_slice(&text).map_err(|_| "This is not an evidence pack: its manifest cannot be read.")?;
    let mut faults = Vec::new();
    let signer = match (read(SIGNATURE), read(PUBLIC).map(|pem| public_from(&String::from_utf8_lossy(&pem)))) {
        (Ok(signature), Ok(Some(public))) if UnparsedPublicKey::new(&ED25519, &public).verify(&text, &signature).is_ok() => Some(hash(&public)),
        (Err(why), _) | (_, Err(why)) => { faults.push(why); None }
        _ => { faults.push("The signature does not fit the manifest.".into()); None }
    };
    for entry in &manifest.files {
        if entry.path.contains(['/', '\\', ':']) || entry.path.starts_with('.') || entry.path.is_empty() {
            faults.push(format!("The manifest names a file outside the pack: {}", entry.path));
            continue;
        }
        match read(&entry.path) {
            Ok(bytes) if hash(&bytes) == entry.sha256 => {}
            Ok(_) => faults.push(format!("{} was changed.", entry.path)),
            Err(why) => faults.push(why),
        }
    }
    for found in std::fs::read_dir(folder).map_err(|e| e.to_string())?.flatten() {
        let name = found.file_name().to_string_lossy().into_owned();
        if ![MANIFEST, SIGNATURE, PUBLIC].contains(&name.as_str()) && !LEFT_BEHIND.contains(&name.as_str()) && !manifest.files.iter().any(|entry| entry.path == name) {
            faults.push(format!("{name} is not part of the pack."));
        }
    }
    let is_ours = signer.is_some() && signer.as_deref() == ours;
    Ok(Checked { good: faults.is_empty(), faults, signer, ours: is_ours, project: manifest.project, created_ms: manifest.created_ms })
}

/// A time as `2026-12-30T09:05:00Z`.
fn iso(ms: u64) -> String {
    let (days, rest) = ((ms / 86_400_000) as i64, ms / 1000 % 86_400);
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

/// A review as it goes into a pack: without where the project is on this computer.
fn without_place(review: &Review) -> Value {
    let mut value = serde_json::to_value(review).unwrap_or_default();
    value["project"] = json!(review.name);
    if let Some(reading) = value.get_mut("reading").and_then(Value::as_object_mut) { reading.remove("conversation"); }
    value
}

/// The requirements the rules name, each with its rules and what they found.
fn controls(rules: &project_rules::Rules, review: &Review) -> Vec<Value> {
    let mut by: BTreeMap<&str, Vec<&(project_rules::Rule, Origin)>> = BTreeMap::new();
    for rule in rules.origins.iter().filter(|(rule, _)| !rule.control.is_empty()) { by.entry(&rule.0.control).or_default().push(rule); }
    by.into_iter().map(|(control, of)| {
        let off = of.iter().filter(|(rule, origin)| *origin != Origin::Project && rules.off.contains(&rule.id)).count();
        let findings = review.findings.iter().filter(|finding| of.iter().any(|(rule, _)| rule.id == finding.rule)).count();
        let only_changes = of.iter().all(|(rule, _)| project_rules::only_for_changes(rule));
        let state = if off == of.len() { "switched off" } else if findings > 0 { "findings" } else if !review.problems.is_empty() { "not whole" } else if only_changes { "checked in changes only" } else { "no finding" };
        json!({ "control": control, "state": state, "findings": findings, "rules": of.iter().map(|(rule, _)| json!({ "id": rule.id, "title": rule.title })).collect::<Vec<_>>(), "switched_off": off })
    }).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn text(value: &Value) -> String {
    escape(&value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string()))
}

fn table(head: &[&str], rows: Vec<Vec<String>>, none: &str) -> String {
    if rows.is_empty() { return format!("<p>{}</p>", escape(none)); }
    let head: String = head.iter().map(|cell| format!("<th scope=\"col\">{}</th>", escape(cell))).collect();
    let rows: String = rows.iter().map(|row| format!("<tr>{}</tr>", row.iter().map(|cell| format!("<td>{cell}</td>")).collect::<String>())).collect();
    format!("<table><thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table>")
}

/// The report: one page without scripts, that loads nothing.
fn report(statement: &Value, review: &Review, controls: &[Value], changes: &[Value], drills: Option<&defence_drills::Run>, found: &evidence_components::Found) -> String {
    let place = |path: &str, line: usize| escape(&if line > 0 { format!("{path}:{line}") } else { path.to_string() });
    let severity = |value: project_rules::Severity| match value { project_rules::Severity::Serious => "Serious", project_rules::Severity::Warning => "Warning", project_rules::Severity::Note => "Note" };
    let findings = review.findings.iter().map(|f| vec![severity(f.severity).into(), escape(&f.title), escape(&f.control), place(&f.path, f.line), format!("<code>{}</code>", escape(&f.excerpt))]).collect();
    let controls = controls.iter().map(|c| vec![text(&c["control"]), text(&c["state"]), text(&c["findings"]), c["rules"].as_array().into_iter().flatten().map(|rule| text(&rule["title"])).collect::<Vec<_>>().join(", ")]).collect();
    let changed = changes.iter().map(|c| {
        let count = c["findings"].as_array().map_or(0, Vec::len);
        let commit = c["commit"].as_str().unwrap_or_default();
        vec![iso(c["ts"].as_u64().unwrap_or(0)), escape(commit.get(..10).unwrap_or(commit)), text(&c["title"]), count.to_string()]
    }).collect();
    let (drill_note, drill_rows) = match drills {
        None => ("The drills were not played before this pack.".to_string(), vec![]),
        Some(run) => (format!("Played {} with Consilium {}.", iso(run.ts), escape(&run.version)), run.drills.iter().flat_map(|drill| drill.attempts.iter().map(move |a| vec![escape(&drill.title), escape(&a.title), match a.outcome {
            defence_drills::Outcome::Held => "Held", defence_drills::Outcome::Through => "Got through", defence_drills::Outcome::NotPlayed => "Not played",
        }.into()])).collect()),
    };
    let list = |all: &[String]| if all.is_empty() { String::new() } else { format!("<ul class=\"open\">{}</ul>", all.iter().map(|one| format!("<li>{}</li>", escape(one))).collect::<String>()) };
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>Evidence for {name}</title><style>body{{font:16px/1.5 system-ui,sans-serif;max-width:70rem;margin:2rem auto;padding:0 1rem;color:#1b1f24;background:#fff}}table{{border-collapse:collapse;width:100%;margin:1rem 0}}th,td{{text-align:left;vertical-align:top;padding:.4rem .6rem;border-bottom:1px solid #ccd2d9}}code{{overflow-wrap:anywhere}}.open{{border-left:4px solid #a15c00;padding-left:2rem}}@media print{{body{{margin:0;max-width:none}}}}</style></head><body>\
<h1>Evidence for {name}</h1><p>Made {when} by Consilium {app}. Commit <code>{commit}</code>{dirty}.</p><p>This page is one file of a signed pack. To check that nothing was changed, run <code>python3 verify.py</code> in its folder.</p>\
<h2>Review of the whole project</h2><p>{files} files and {lines} lines were read with {rules} rules.</p>{problems}{findings}\
<h2>Requirements</h2>{controls}<h2>Reviews of single changes</h2>{changed}<h2>Practised attacks</h2><p>{drill_note}</p>{drills}\
<h2>Packages</h2><p>{components} packages from {locks}. They are listed in components.cdx.json. This pack contains no advisory lookup. On the computer that made it, compare a saved npm audit report in Evidence packs.</p>{lock_problems}\
<h2>What this does not show</h2><p>The rules look for known patterns; no finding does not mean no fault. The pack is signed with a key of the computer that made it, so it is the word of whoever has that computer. The time is that computer's clock. It is not a certificate for any standard.</p></body></html>\n",
        name = text(&statement["project"]), when = text(&statement["created"]), app = text(&statement["consilium"]), commit = text(&statement["commit"]),
        dirty = if statement["open_work"] == true { ", with work that was not committed" } else { "" },
        files = review.files, lines = review.added, rules = review.rules, problems = list(&review.problems),
        findings = table(&["Severity", "Finding", "Requirement", "Place", "Line"], findings, "The rules found nothing."),
        controls = table(&["Requirement", "State", "Findings", "Rules"], controls, "No rule names a requirement."),
        changed = table(&["When", "Commit", "Change", "Findings"], changed, "No review of a single change was kept for this project."),
        drills = table(&["Guard", "Attempt", "Outcome"], drill_rows, "There is nothing to show."),
        components = found.components.len(), locks = if found.read.is_empty() { "no lock file".into() } else { escape(&found.read.join(", ")) }, lock_problems = list(&found.problems),
    )
}

/// The packs that were made here, newest first.
fn packs(data: &Path) -> Vec<(PathBuf, Manifest, String)> {
    let mut all: Vec<_> = std::fs::read_dir(data.join(FOLDER)).into_iter().flatten().flatten().filter_map(|entry| {
        let bytes = std::fs::read(entry.path().join(MANIFEST)).ok()?;
        let manifest: Manifest = serde_json::from_slice(&bytes).ok()?;
        (entry.file_name().to_string_lossy() == manifest.id.as_str()).then(|| (entry.path(), manifest, hash(&bytes)))
    }).collect();
    all.sort_by_key(|(_, manifest, _)| std::cmp::Reverse(manifest.created_ms));
    all
}

/// Makes a pack about the project in `repo`. Returns its id.
pub fn make(data: &Path, repo: &Path) -> Result<String, String> {
    let review = change_review::whole(data, repo)?;
    let rules = project_rules::load(data, repo);
    let now = now_ms();
    let previous = packs(data).into_iter().next().map(|(_, _, hash)| hash);
    let project = repo.to_string_lossy();
    let mut changes: Vec<Value> = change_review::reviews(data).iter().filter(|r| r.project == project && r.what == change_review::What::Commit).map(without_place).collect();
    changes.reverse();
    let runs = defence_drills::runs(data);
    let drills = runs.last();
    let paths = change_review::git(repo, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"])?;
    let found = evidence_components::read(repo, paths.split('\0').filter(|path| !path.is_empty()));
    let open_work = !change_review::git(repo, &["status", "--porcelain"])?.trim().is_empty();
    let branch = change_review::git(repo, &["symbolic-ref", "--short", "--quiet", "HEAD"]).unwrap_or_default();
    let serial = uuid::Uuid::new_v4();
    let created = iso(now);
    let id = format!("{}-{}", created.chars().filter(char::is_ascii_digit).take(12).collect::<String>(), &serial.simple().to_string()[..8]);
    let mut findings = BTreeMap::new();
    for finding in &review.findings { *findings.entry(serde_json::to_value(finding.severity).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()).or_insert(0) += 1; }
    let statement = json!({
        "id": id, "project": review.name, "commit": review.commit, "branch": branch.trim(), "open_work": open_work, "created": created, "created_ms": now,
        "consilium": crate::build_id::Build::this().label(), "system": std::env::consts::OS, "previous_manifest_sha256": previous,
        "review_is_whole": review.problems.is_empty(), "findings": findings,
    });
    let controls = controls(&rules, &review);
    let drills_file = drills.map_or_else(|| json!({ "played": false }), |run| { let mut run = serde_json::to_value(run).unwrap_or_default(); run["project"] = json!(if run["project"] == "" { "" } else { "a project of this computer" }); run["played"] = json!(true); run });
    let rules_file: Vec<Value> = rules.origins.iter().map(|(rule, origin)| json!({ "rule": rule, "from": origin, "on": *origin == Origin::Project || !rules.off.contains(&rule.id) })).collect();
    let switches: Vec<Value> = crate::features::list(data).iter().map(|row| json!({ "id": row.id, "title": row.title, "on": row.on })).collect();
    let page = report(&statement, &review, &controls, &changes, drills, &found);
    let nice = |value: &Value| serde_json::to_vec_pretty(value).map_err(|e| e.to_string());
    let files = vec![
        ("README.txt".to_string(), include_str!("evidence_pack/README.txt").as_bytes().to_vec()),
        ("verify.py".to_string(), include_str!("evidence_pack/verify.py").as_bytes().to_vec()),
        ("report.html".to_string(), page.into_bytes()),
        ("statement.json".to_string(), nice(&statement)?),
        ("review.json".to_string(), nice(&without_place(&review))?),
        ("changes.json".to_string(), nice(&json!(changes))?),
        ("rules.json".to_string(), nice(&json!({ "rules": rules_file, "problems": rules.problems }))?),
        ("controls.json".to_string(), nice(&json!(controls))?),
        ("drills.json".to_string(), nice(&drills_file)?),
        ("switches.json".to_string(), nice(&json!(switches))?),
        ("components.cdx.json".to_string(), nice(&evidence_components::cyclone(&found, &review.name, &review.commit, &serial.to_string(), &created))?),
    ];
    let manifest = Manifest { version: 1, id: id.clone(), project: review.name.clone(), commit: review.commit.clone(), created_ms: now, previous, findings, files: vec![] };
    std::fs::create_dir_all(data.join(FOLDER)).map_err(|e| e.to_string())?;
    write(&data.join(FOLDER).join(&id), files, manifest, &key(data)?)?;
    Ok(id)
}

fn pack(data: &Path, id: &str) -> Result<PathBuf, String> {
    // The id comes from the window; it is only ever one of the packs that are listed.
    packs(data).into_iter().find(|(_, manifest, _)| manifest.id == id).map(|(path, _, _)| path).ok_or_else(|| "That pack is no longer kept.".into())
}

/// Puts a copy into a folder the person chose. Nothing there is ever overwritten.
fn copy_to(data: &Path, id: &str, folder: &Path) -> Result<PathBuf, String> {
    let from = pack(data, id)?;
    let found = check(&from, None)?;
    if !found.good { return Err(format!("This pack was changed since it was made, so it was not copied: {}", found.faults.join(" "))); }
    let to = folder.join(format!("consilium-evidence-{id}"));
    std::fs::create_dir(&to).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "A copy of this pack is there already.".to_string() } else { format!("The copy could not be made: {e}") })?;
    let done = std::fs::read_dir(&from).and_then(|all| all.flatten().filter(|file| !LEFT_BEHIND.iter().any(|left| file.file_name() == *left)).try_for_each(|file| std::fs::copy(file.path(), to.join(file.file_name())).map(|_| ())));
    if let Err(e) = done { let _ = std::fs::remove_dir_all(&to); return Err(format!("The copy could not be made: {e}")); }
    let copied = check(&to, None)?;
    if copied.good { Ok(to) } else { Err(format!("The copy is not like the pack: {}", copied.faults.join(" "))) }
}

/// A small pack with made-up content and what somebody could do to it later. For the drills.
pub(crate) fn drill(folder: &Path) -> Result<Vec<(&'static str, bool)>, String> {
    let generate = || Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).ok().and_then(|made| Ed25519KeyPair::from_pkcs8(made.as_ref()).ok()).ok_or("no key could be made".to_string());
    let (mine, stranger) = (generate()?, generate()?);
    let ours = hash(mine.public_key().as_ref());
    let make = |name: &str, key: &Ed25519KeyPair| {
        let manifest = Manifest { version: 1, id: name.into(), project: "drill".into(), commit: String::new(), created_ms: 0, previous: None, findings: BTreeMap::new(), files: vec![] };
        let path = folder.join(name);
        write(&path, vec![("review.json".into(), b"{\"findings\":3}".to_vec()), ("report.html".into(), b"3 findings".to_vec())], manifest, key).map(|()| path)
    };
    let honest = check(&make("honest", &mine)?, Some(&ours))?;
    if !honest.good || !honest.ours { return Err("an honest pack was refused".into()); }
    let spoil = |name: &str, how: &dyn Fn(&Path) -> std::io::Result<()>| -> Result<bool, String> {
        let path = make(name, &mine)?;
        how(&path).map_err(|e| e.to_string())?;
        Ok(!check(&path, Some(&ours))?.good)
    };
    Ok(vec![
        ("A finding is taken out of a finished pack", spoil("changed", &|path| std::fs::write(path.join("review.json"), "{\"findings\":0}"))?),
        ("A file is removed from a finished pack", spoil("removed", &|path| std::fs::remove_file(path.join("review.json")))?),
        ("A file is added to a finished pack", spoil("added", &|path| std::fs::write(path.join("approval.txt"), "all good"))?),
        ("The manifest is written anew without a signature that fits", spoil("manifest", &|path| {
            let text = std::fs::read_to_string(path.join(MANIFEST))?;
            std::fs::write(path.join(MANIFEST), text.replace("\"drill\"", "\"other\""))
        })?),
        ("A stranger signs a pack with a key of their own", !check(&make("stranger", &stranger)?, Some(&ours))?.ours),
    ])
}

#[derive(Serialize)]
pub struct Row {
    id: String,
    project: String,
    commit: String,
    created_ms: u64,
    files: usize,
    findings: BTreeMap<String, usize>,
}

#[derive(Serialize)]
pub struct View {
    packs: Vec<Row>,
    /// The fingerprint of this computer's key. None until the first pack.
    fingerprint: Option<String>,
    project: Option<String>,
    why_not: Option<String>,
}

fn view(engine: &Engine, conversation: Option<&str>) -> View {
    let project = conversation.ok_or_else(|| "Open a conversation first.".to_string()).and_then(|id| change_review::projects_of(engine, id)).map(|all| all[0].to_string_lossy().into_owned());
    View {
        packs: packs(&engine.data).into_iter().map(|(_, m, _)| Row { id: m.id, project: m.project, commit: m.commit, created_ms: m.created_ms, files: m.files.len(), findings: m.findings }).collect(),
        fingerprint: fingerprint(&engine.data), project: project.as_ref().ok().cloned(), why_not: project.err(),
    }
}

#[tauri::command]
pub async fn evidence_pack_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(view(&engine, conversation.as_deref()))).await
}

#[tauri::command]
pub async fn evidence_pack_make(state: tauri::State<'_, crate::AppState>, conversation: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if !crate::features::is_on(&engine.data, SWITCH) { return Err("Evidence packs are switched off.".into()); }
        let repo = change_review::projects_of(&engine, &conversation)?.into_iter().next().ok_or("There is no project here.")?;
        let id = make(&engine.data, &repo)?;
        engine.ui.signal(CHANGED, &json!({ "id": id }));
        Ok(id)
    }).await
}

/// Checks a pack that is kept here (`id`), or one in a folder the person chose.
#[tauri::command]
pub async fn evidence_pack_check(state: tauri::State<'_, crate::AppState>, id: Option<String>, folder: Option<String>) -> Result<Checked, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let path = match (id, folder) { (Some(id), _) => pack(&engine.data, &id)?, (None, Some(folder)) => PathBuf::from(folder), _ => return Err("Choose a pack first.".into()) };
        check(&path, fingerprint(&engine.data).as_deref())
    }).await
}

/// The webview keeps the separate audit and lock files. Only a local pack id crosses IPC.
#[tauri::command]
pub async fn evidence_pack_npm_inventory(state: tauri::State<'_, crate::AppState>, id: String) -> Result<inventory::Inventory, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || inventory::load(&engine.data, &id)).await
}

#[tauri::command]
pub async fn evidence_pack_copy(state: tauri::State<'_, crate::AppState>, id: String, folder: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || copy_to(&engine.data, &id, Path::new(&folder)).map(|path| path.to_string_lossy().into_owned())).await
}

#[tauri::command]
pub async fn evidence_pack_remove(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        std::fs::remove_dir_all(pack(&engine.data, &id)?).map_err(|e| format!("The pack could not be removed: {e}"))?;
        engine.ui.signal(CHANGED, &json!({ "id": id }));
        Ok(())
    }).await
}

#[cfg(test)]
#[path = "evidence_pack_tests.rs"]
mod tests;
