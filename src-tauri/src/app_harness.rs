//! The app harness: one way for the AIs to drive creative and game software on this computer
//! (Blender, ffmpeg, Godot, Unreal Engine, FreeCAD, GIMP, Inkscape and others, and whatever the
//! person adds).
//!
//! Each app has a small adapter, and an adapter is data and nothing else. It answers the same
//! five questions for every app: is it installed and which version, what can it do, how is it
//! handed a script or a file, how does the result come back, and what should the person know
//! before approving. Adding an app means adding an adapter file, not changing Consilium.
//!
//! What this module does with an adapter is small on purpose:
//! - it looks for the app (file names on the search path and in well-known install folders);
//! - it tells the AIs which apps are here and the exact command form for each;
//! - it shows the person the same thing in Settings.
//!
//! It never runs a script and never starts an app to do work. An AI writes the script to a file
//! in the project folder and puts the command in a command box, which the person approves like
//! any other command. Installing an app stays the toolbox's separate, approved `REQUEST`.
//!
//! The one thing it runs is a built-in adapter's version question (`blender --version`,
//! `ffmpeg -version`), with a short time limit, as the local scout asks `nvidia-smi`. The
//! program names and arguments of those are compiled in. An adapter file the person added names
//! programs too, and those are never run from here: a file dropped into a folder must not be a
//! way to start a program without an approval. Their version is read from the install folder's
//! name when it has one, and is otherwise unknown.

use crate::config::Access;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The folder inside Consilium's data folder that holds the person's own adapters.
const FOLDER: &str = "app-harness";
/// The same cap a runbook has: an adapter is a page of data, not a program.
const MAX_FILE_BYTES: u64 = 16 * 1024;
/// The person's own adapters that are read. More than this is a mistake, not a setup.
pub(crate) const MAX_OWN: usize = 32;
/// Entries of the adapters folder looked at, so a folder full of other things costs little.
const MAX_FOLDER_ENTRIES: usize = 256;
/// Entries of an install folder looked at for a `*` (one folder for each installed version).
const MAX_STAR_ENTRIES: usize = 512;
/// Installed versions tried for a `*`, newest first.
const MAX_STAR_TRIES: usize = 16;
const MAX_NAMES: usize = 6;
const MAX_LOCATIONS: usize = 8;
const MAX_LOCATION_CHARS: usize = 260;
const MAX_CAN: usize = 8;
const MAX_CAUTIONS: usize = 6;
const MAX_ARGS: usize = 24;
const MAX_ARG_CHARS: usize = 120;
/// All the arguments of one command form together, so a form always fits on a line or two.
const MAX_ARGS_CHARS: usize = 400;
const MAX_VERSION_ARGS: usize = 4;
/// Long enough for a large app to start, print its version and leave.
const VERSION_TIMEOUT: Duration = Duration::from_secs(4);
/// What is kept of a version answer. The version is on its first lines.
const VERSION_OUTPUT_BYTES: usize = 4 * 1024;
/// A program that prints more than this is not saying its version.
const VERSION_PRINTED_BYTES: usize = 64 * 1024;
/// The most the AIs are ever told about apps, whatever is installed and whatever the adapters
/// say. Apps that do not fit are named or counted in a closing note and stay listed in Settings.
pub(crate) const MAX_GUIDANCE_CHARS: usize = 2_000;
/// Where the details stop. Names and command forms may use the rest of the cap, so a computer
/// with many apps costs every prompt little more than one with a few.
const GUIDANCE_DETAIL_CHARS: usize = 1_600;
/// What an app can do, as one line names it. The whole list is in Settings.
const GUIDANCE_CAN_CHARS: usize = 110;
const GUIDANCE_CAUTION_CHARS: usize = 120;
/// The names of the apps that did not fit, in the closing note.
const GUIDANCE_REST_CHARS: usize = 120;

/// The doors into an app, most dependable first. Screen control is not one of them here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Door {
    /// The app's own scripting (Blender Python, Unreal Python, Unity batch mode, Resolve).
    Scripting,
    /// Its command line (ffmpeg, Godot with no window).
    CommandLine,
    /// An interface the running app listens on (obs-websocket). Described, never called from here.
    RemoteControl,
}

impl Door {
    fn words(self) -> &'static str {
        match self {
            Door::Scripting => "scripting",
            Door::CommandLine => "command line",
            Door::RemoteControl => "remote control",
        }
    }
}

/// Where to look on one operating system. Names are looked up on the search path; locations are
/// whole paths to the program in the places its installer uses. Neither is ever a shell string.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Where {
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Find {
    #[serde(default)]
    pub windows: Where,
    #[serde(default)]
    pub macos: Where,
    #[serde(default)]
    pub linux: Where,
}

impl Find {
    /// The rules for `os` as `std::env::consts::OS` names it. Anything else is treated as Linux.
    fn on(&self, os: &str) -> &Where {
        match os {
            "windows" => &self.windows,
            "macos" => &self.macos,
            _ => &self.linux,
        }
    }
}

/// The arguments that make the program print its version, or none when it has no such argument.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionAsk {
    #[serde(default)]
    pub args: Vec<String>,
}

/// How the app is handed a script or a file: the arguments that follow the program, one list
/// entry for each argument. `{script}`, `{input}` and `{output}` stand for paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandOver {
    pub args: Vec<String>,
    /// What the script is and what each placeholder stands for, in a few words.
    pub script: String,
}

/// One app, as an adapter file describes it. Built-in adapters use the same format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub door: Door,
    pub find: Find,
    #[serde(default)]
    pub version: VersionAsk,
    /// On Windows the program is a windowed one. PowerShell does not wait for such a program, so
    /// a job would look finished, and successful, while it still runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub windowed_on_windows: bool,
    /// What the app can do, as short phrases.
    pub can: Vec<String>,
    pub hand_over: HandOver,
    /// How the result comes back: a file, a picture, a log.
    pub result: String,
    /// What the person should know before approving.
    #[serde(default)]
    pub cautions: Vec<String>,
    /// Set when a part of the command form is not certain, saying which part. It is shown
    /// wherever the adapter is shown.
    #[serde(default)]
    pub unverified: Option<String>,
}

/// How far a built-in adapter's command form was tried when it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tried {
    /// The command form was run on a real job.
    Ran,
    /// A script was run with the app's own scripting module; the command line was not.
    ScriptOnly,
    /// Written from the app's documentation and not run.
    NotRun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    BuiltIn,
    Own,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VersionFrom {
    /// The program said so.
    Asked,
    /// The name of its install folder says so.
    Folder,
}

/// One adapter with what was found for it on this computer, as Settings shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub door: Door,
    pub source: Source,
    /// The program's path, when the app is on this computer.
    pub found: Option<String>,
    pub version: Option<String>,
    pub version_from: Option<VersionFrom>,
    pub can: Vec<String>,
    /// The command form, with the program found here (or its usual name when it was not found).
    /// None for an app that is only described.
    pub command: Option<String>,
    pub script: String,
    pub result: String,
    pub cautions: Vec<String>,
    pub unverified: Option<String>,
    pub tried: Tried,
}

/// An adapter file that was not accepted, and why. It is never shown to an AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refused {
    pub file: String,
    pub reason: String,
}

/// Everything the last look found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct View {
    /// The folder the person's own adapters are read from.
    pub folder: String,
    /// When this look was taken, in milliseconds since 1970.
    pub scanned_at: u64,
    pub adapters: Vec<Entry>,
    pub refused: Vec<Refused>,
    /// Exactly what the AIs are told, so the person can read it. Empty when no app was found.
    pub guidance: String,
}

/// The adapters that ship inside Consilium: `(id, file, how far it was tried)`. The ones marked
/// `Ran` were run on Linux when they were written; the rest are from each app's documentation
/// and say so wherever they are shown.
const BUILT_IN: &[(&str, &str, Tried)] = &[
    ("blender", include_str!("../builtin-adapters/blender.json"), Tried::ScriptOnly),
    ("ffmpeg", include_str!("../builtin-adapters/ffmpeg.json"), Tried::Ran),
    ("godot", include_str!("../builtin-adapters/godot.json"), Tried::NotRun),
    ("unreal", include_str!("../builtin-adapters/unreal.json"), Tried::NotRun),
    ("unity", include_str!("../builtin-adapters/unity.json"), Tried::NotRun),
    ("davinci-resolve", include_str!("../builtin-adapters/davinci-resolve.json"), Tried::NotRun),
    ("obs", include_str!("../builtin-adapters/obs.json"), Tried::NotRun),
    ("freecad", include_str!("../builtin-adapters/freecad.json"), Tried::Ran),
    ("openscad", include_str!("../builtin-adapters/openscad.json"), Tried::Ran),
    ("imagemagick", include_str!("../builtin-adapters/imagemagick.json"), Tried::Ran),
    ("inkscape", include_str!("../builtin-adapters/inkscape.json"), Tried::Ran),
    ("gimp", include_str!("../builtin-adapters/gimp.json"), Tried::Ran),
    ("mlt", include_str!("../builtin-adapters/mlt.json"), Tried::Ran),
    ("krita", include_str!("../builtin-adapters/krita.json"), Tried::Ran),
    ("libreoffice", include_str!("../builtin-adapters/libreoffice.json"), Tried::Ran),
    ("after-effects", include_str!("../builtin-adapters/after-effects.json"), Tried::NotRun),
    ("autocad", include_str!("../builtin-adapters/autocad.json"), Tried::NotRun),
    ("artex", include_str!("../builtin-adapters/artex.json"), Tried::NotRun),
    ("strix", include_str!("../builtin-adapters/strix.json"), Tried::NotRun),
    ("decepticon", include_str!("../builtin-adapters/decepticon.json"), Tried::NotRun),
    ("pent-agi", include_str!("../builtin-adapters/pent-agi.json"), Tried::NotRun),
];

struct Known {
    adapter: Adapter,
    source: Source,
    tried: Tried,
}

fn built_in() -> Vec<Known> {
    BUILT_IN
        .iter()
        // A built-in file that does not pass is a mistake in Consilium, caught by a test. It is
        // left out here rather than shown half-checked.
        .filter_map(|(id, file, tried)| Some(Known { adapter: parse(file.as_bytes(), id).ok()?, source: Source::BuiltIn, tried: *tried }))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Checking an adapter file

fn valid_id(id: &str) -> bool {
    let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (1..=32).contains(&id.len())
        && id.bytes().next().is_some_and(alphanumeric)
        && id.bytes().last().is_some_and(alphanumeric)
        && id.bytes().all(|byte| alphanumeric(byte) || byte == b'-')
}

/// A character a person can see on one line. Control characters, line breaks and the invisible
/// characters that reorder or hide text are not: this text is read by the person and by AIs.
fn printable(character: char) -> bool {
    !character.is_control()
        && !matches!(character, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// `value` trimmed, when it is a line of plain text no longer than `max` characters.
fn plain(value: &str, label: &str, max: usize) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{label} is empty"));
    }
    if value.chars().count() > max {
        return Err(format!("{label} is longer than {max} characters"));
    }
    if !value.chars().all(printable) {
        return Err(format!("{label} has a character that is not plain printable text"));
    }
    Ok(value.to_owned())
}

fn plain_list(values: &[String], label: &str, most: usize, max: usize) -> Result<Vec<String>, String> {
    if values.len() > most {
        return Err(format!("{label} has more than {most} entries"));
    }
    values.iter().map(|value| plain(value, label, max)).collect()
}

/// A program name to look up on the search path: a bare file name, never a path or a command.
fn program_name(name: &str) -> Result<(), String> {
    let ok = (1..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'));
    if ok { Ok(()) } else { Err(format!("program name `{}` must be a bare file name of letters, digits and . _ + -", shown(name))) }
}

/// The start of `text`, safe to put in a message about a file that was refused.
fn shown(text: &str) -> String {
    text.chars().filter(|c| printable(*c)).take(60).collect()
}

/// An error from the system or the JSON reader, as a reason: one line of bounded length.
fn reason(error: &dyn std::fmt::Display) -> String {
    error.to_string().chars().filter(|c| printable(*c)).take(240).collect()
}

/// The starts a Windows location may have besides a drive letter. They are filled in from the
/// environment when Consilium looks; no other variable is read.
const WINDOWS_ROOTS: [&str; 3] = ["%ProgramFiles%\\", "%ProgramFiles(x86)%\\", "%LocalAppData%\\"];

/// Whether `location` is a whole path to a program as `os` writes one, with at most one `*` for
/// the part of a folder name that changes with the version.
fn location_ok(location: &str, os: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("location `{}` {why}", shown(location)));
    if location.chars().count() > MAX_LOCATION_CHARS {
        return bad("is too long");
    }
    // A found path is shown inside a command form, so nothing a shell would act on may be in it.
    if !location.chars().all(printable) || location.contains(['"', '\'', '`', '$', ';', '|', '&', '<', '>']) {
        return bad("has a character that is not allowed in a path here");
    }
    if location.matches('*').count() > 1 {
        return bad("has more than one *");
    }
    let (rest, separator) = if os == "windows" {
        let rest = WINDOWS_ROOTS.iter().find_map(|root| location.strip_prefix(*root)).or_else(|| {
            let (drive, rest) = location.split_once(":\\")?;
            (drive.len() == 1 && drive.chars().all(|c| c.is_ascii_alphabetic())).then_some(rest)
        });
        let Some(rest) = rest else {
            return bad("must start with a drive such as C:\\, or with %ProgramFiles%\\, %ProgramFiles(x86)%\\ or %LocalAppData%\\");
        };
        if rest.contains(['/', ':', '%']) {
            return bad("must use \\ between folders and no other variable");
        }
        (rest, '\\')
    } else {
        let Some(rest) = location.strip_prefix("~/").or_else(|| location.strip_prefix('/')) else {
            return bad("must start with / or ~/");
        };
        if rest.contains('\\') {
            return bad("must use / between folders");
        }
        (rest, '/')
    };
    if rest.split(separator).any(|segment| segment.is_empty() || segment == "." || segment == "..") {
        return bad("must name each folder and the program, with no empty part, . or ..");
    }
    Ok(())
}

fn where_ok(place: &Where, os: &str) -> Result<(), String> {
    if place.names.len() > MAX_NAMES {
        return Err(format!("find.{os} has more than {MAX_NAMES} names"));
    }
    if place.locations.len() > MAX_LOCATIONS {
        return Err(format!("find.{os} has more than {MAX_LOCATIONS} locations"));
    }
    place.names.iter().try_for_each(|name| program_name(name))?;
    place.locations.iter().try_for_each(|location| location_ok(location, os))
}

/// The paths a command form has room for. No other placeholder exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Script,
    Input,
    Output,
}

enum Piece<'a> {
    Text(&'a str),
    Slot(Slot),
}

/// One argument of a command form, cut into its fixed text and its placeholders. Anything in
/// braces that is not one of the three placeholders is refused, as is a brace left open.
fn pieces(arg: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = arg;
    while let Some(open) = rest.find(['{', '}']) {
        if rest.as_bytes()[open] == b'}' {
            return Err(format!("argument `{}` has a }} with no placeholder before it", shown(arg)));
        }
        if open > 0 {
            out.push(Piece::Text(&rest[..open]));
        }
        let Some(close) = rest[open..].find('}') else {
            return Err(format!("argument `{}` has a {{ that is never closed", shown(arg)));
        };
        let slot = match &rest[open + 1..open + close] {
            "script" => Slot::Script,
            "input" => Slot::Input,
            "output" => Slot::Output,
            other => return Err(format!("`{{{}}}` is not a placeholder; only {{script}}, {{input}} and {{output}} are", shown(other))),
        };
        out.push(Piece::Slot(slot));
        rest = &rest[open + close + 1..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    Ok(out)
}

/// The fixed text of an argument: letters, digits and the few marks a flag or a value needs.
/// No space, quote or shell mark, so an argument can be shown in a command form as it is.
fn arg_text_ok(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=' | '.' | ',' | ':' | '/' | '+' | '@' | '[' | ']'))
}

fn args_ok(args: &[String], label: &str, most: usize, slots: bool) -> Result<(), String> {
    if args.len() > most {
        return Err(format!("{label} has more than {most} arguments"));
    }
    if args.iter().map(|arg| arg.chars().count()).sum::<usize>() > MAX_ARGS_CHARS {
        return Err(format!("{label} is longer than {MAX_ARGS_CHARS} characters in all"));
    }
    for arg in args {
        if arg.is_empty() || arg.chars().count() > MAX_ARG_CHARS {
            return Err(format!("{label} has an empty argument or one longer than {MAX_ARG_CHARS} characters"));
        }
        for piece in pieces(arg)? {
            match piece {
                Piece::Slot(_) if !slots => return Err(format!("{label} cannot hold a placeholder")),
                Piece::Text(text) if !arg_text_ok(text) => {
                    return Err(format!("argument `{}` may hold only letters, digits and - _ = . , : / + @ [ ]", shown(arg)));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The paths that go into a command form.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Paths<'a> {
    pub script: Option<&'a str>,
    pub input: Option<&'a str>,
    pub output: Option<&'a str>,
}

/// The arguments of a command form with its placeholders filled in: still one list entry for
/// each argument, whatever a path holds, so nothing in a path can become a second argument or a
/// second command. A placeholder the form uses must have a path, and nothing else in braces is
/// accepted.
pub(crate) fn fill(args: &[String], paths: &Paths) -> Result<Vec<String>, String> {
    args.iter()
        .map(|arg| {
            let mut filled = String::new();
            for piece in pieces(arg)? {
                match piece {
                    Piece::Text(text) => filled.push_str(text),
                    Piece::Slot(slot) => {
                        let (path, name) = match slot {
                            Slot::Script => (paths.script, "script"),
                            Slot::Input => (paths.input, "input"),
                            Slot::Output => (paths.output, "output"),
                        };
                        filled.push_str(path.ok_or_else(|| format!("the command form needs a path for {{{name}}}"))?);
                    }
                }
            }
            Ok(filled)
        })
        .collect()
}

fn check(mut adapter: Adapter, expect_id: &str) -> Result<Adapter, String> {
    if adapter.schema_version != 1 {
        return Err(format!("unsupported schema_version {}; expected 1", adapter.schema_version));
    }
    if !valid_id(&adapter.id) || adapter.id != expect_id {
        return Err("id must be lowercase letters, digits and hyphens, up to 32, and the same as the file name".into());
    }
    adapter.name = plain(&adapter.name, "name", 40)?;
    for (os, place) in [("windows", &adapter.find.windows), ("macos", &adapter.find.macos), ("linux", &adapter.find.linux)] {
        where_ok(place, os)?;
    }
    let find = &adapter.find;
    if [&find.windows, &find.macos, &find.linux].iter().all(|place| place.names.is_empty() && place.locations.is_empty()) {
        return Err("find needs a program name or a location for at least one operating system".into());
    }
    args_ok(&adapter.version.args, "version.args", MAX_VERSION_ARGS, false)?;
    if adapter.can.is_empty() {
        return Err("can is empty: say what the app can do".into());
    }
    adapter.can = plain_list(&adapter.can, "can", MAX_CAN, 80)?;
    args_ok(&adapter.hand_over.args, "hand_over.args", MAX_ARGS, true)?;
    match (adapter.door, adapter.hand_over.args.is_empty()) {
        (Door::RemoteControl, false) => return Err("a remote-control adapter is described only: hand_over.args must be empty".into()),
        (Door::Scripting | Door::CommandLine, true) => return Err("hand_over.args is empty: give the arguments that hand the app a script or a file".into()),
        _ => {}
    }
    adapter.hand_over.script = plain(&adapter.hand_over.script, "hand_over.script", 200)?;
    adapter.result = plain(&adapter.result, "result", 240)?;
    adapter.cautions = plain_list(&adapter.cautions, "cautions", MAX_CAUTIONS, 200)?;
    adapter.unverified = adapter.unverified.as_deref().map(|note| plain(note, "unverified", 300)).transpose()?;
    Ok(adapter)
}

/// An adapter file's bytes as an adapter, or why it is refused. Unknown fields are refused, so
/// a misspelt caution is not silently dropped.
fn parse(bytes: &[u8], expect_id: &str) -> Result<Adapter, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text".to_string())?;
    let adapter: Adapter = serde_json::from_str(text).map_err(|error| format!("not a valid adapter: {}", reason(&error)))?;
    check(adapter, expect_id)
}

/// The person's own adapters in `folder`, and the files that were refused. A missing folder is
/// no adapters; a file that fails never hides the ones beside it.
fn read_own(folder: &Path) -> (Vec<Adapter>, Vec<Refused>) {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (Vec::new(), Vec::new()),
        Err(error) => return (Vec::new(), vec![Refused { file: FOLDER.into(), reason: format!("the folder could not be read: {}", reason(&error)) }]),
    };
    let mut names: Vec<String> = entries
        .take(MAX_FOLDER_ENTRIES)
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".json"))
        .collect();
    names.sort_unstable();
    let (mut adapters, mut refused) = (Vec::new(), Vec::new());
    for name in names {
        let stem = name.trim_end_matches(".json");
        let result = if adapters.len() >= MAX_OWN {
            Err(format!("only {MAX_OWN} of your own adapters are read; remove one to use this one"))
        } else if BUILT_IN.iter().any(|(id, ..)| *id == stem) {
            Err("this name belongs to a built-in adapter; give yours a different file name and id".into())
        } else {
            read_file(&folder.join(&name)).and_then(|bytes| parse(&bytes, stem))
        };
        match result {
            Ok(adapter) => adapters.push(adapter),
            Err(reason) => refused.push(Refused { file: shown(&name), reason }),
        }
    }
    (adapters, refused)
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let too_big = || format!("an adapter is a regular file of up to {} KiB", MAX_FILE_BYTES / 1024);
    // A link is not followed: the file in the folder is the one that is read.
    let metadata = fs::symlink_metadata(path).map_err(|error| reason(&error))?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| reason(&error))?;
    if bytes.len() as u64 > MAX_FILE_BYTES { Err(too_big()) } else { Ok(bytes) }
}

// ---------------------------------------------------------------------------------------------
// Finding an app

/// The folders a location can start from on this computer.
#[derive(Debug, Clone, Default)]
pub(crate) struct Roots {
    /// Where a location that starts at the top of the disk is looked for. None is the disk
    /// itself; a test puts a temporary folder here so it never depends on what is installed.
    pub root: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub program_files: Option<PathBuf>,
    pub program_files_x86: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
}

impl Roots {
    fn here() -> Self {
        let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        Roots {
            root: None,
            home: dirs::home_dir(),
            program_files: folder("ProgramFiles"),
            program_files_x86: folder("ProgramFiles(x86)"),
            local_app_data: folder("LOCALAPPDATA"),
        }
    }
}

/// The computer as the search sees it. Tests give it a temporary folder and another system's
/// name, so each system's rules are tried on whichever one runs the tests.
pub(crate) struct Host<'a> {
    pub os: &'a str,
    /// The search path, in order.
    pub dirs: &'a [PathBuf],
    pub roots: &'a Roots,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    path: PathBuf,
    /// The version the install folder's name gives, when a `*` stood for it.
    folder_version: Option<String>,
}

/// A path that can be put in a command form as it is. One holding a quote or a shell mark is
/// passed over, as if the program were not there.
fn showable(path: &Path) -> bool {
    path.to_str().is_some_and(|text| text.chars().all(printable) && !text.contains(['"', '`', '$']))
}

/// The first version number in `text`: digits and dots, with a short ending such as `f1` kept
/// (`6.1.1` in `ffmpeg version 6.1.1-3ubuntu5`, `4.2.1` in `Blender 4.2.1 LTS`,
/// `2022.3.45f1` in a Unity folder name).
pub(crate) fn version_in(text: &str) -> Option<String> {
    static NUMBER: OnceLock<Option<regex::Regex>> = OnceLock::new();
    let number = NUMBER.get_or_init(|| regex::Regex::new(r"[0-9]+(?:\.[0-9]+)+[A-Za-z0-9]{0,8}").ok()).as_ref()?;
    // The version is on the first lines; a build's long list of options comes after it.
    let head: String = text.lines().take(8).collect::<Vec<_>>().join("\n").chars().take(VERSION_OUTPUT_BYTES).collect();
    number.find(&head).map(|found| found.as_str().to_owned())
}

/// The version the part of an install folder's name that a `*` stood for gives. Some apps name
/// the folder after a year or one number alone (`Adobe After Effects 2024`), which is a version
/// there and would not be one in a program's answer.
fn folder_version(middle: &str) -> Option<String> {
    let number = (1..=4).contains(&middle.len()) && middle.bytes().all(|byte| byte.is_ascii_digit());
    if number { Some(middle.to_owned()) } else { version_in(middle) }
}

/// The numbers in a name, for putting installed versions in order (`Blender 4.10` after `4.2`).
fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit()).filter_map(|run| run.parse().ok()).collect()
}

fn newest_first(left: &str, right: &str) -> Ordering {
    numbers(right).cmp(&numbers(left)).then_with(|| right.cmp(left))
}

/// What `*` stands for when `name` fits `before*after`. Windows file names ignore case.
fn star<'a>(name: &'a str, before: &str, after: &str, fold_case: bool) -> Option<&'a str> {
    if name.len() < before.len() + after.len() || !name.is_char_boundary(before.len()) || !name.is_char_boundary(name.len() - after.len()) {
        return None;
    }
    let (start, end) = (&name[..before.len()], &name[name.len() - after.len()..]);
    let same = |a: &str, b: &str| if fold_case { a.eq_ignore_ascii_case(b) } else { a == b };
    (same(start, before) && same(end, after)).then(|| &name[before.len()..name.len() - after.len()])
}

/// The program a location names, when it is there. A `*` is matched against the folders that
/// exist, and the newest version with the program in it is the one found.
fn locate(location: &str, host: &Host) -> Option<Found> {
    let roots = host.roots;
    let (base, rest, separator) = if host.os == "windows" {
        let named = [&roots.program_files, &roots.program_files_x86, &roots.local_app_data];
        match WINDOWS_ROOTS.iter().zip(named).find_map(|(prefix, root)| Some((root, location.strip_prefix(*prefix)?))) {
            Some((root, rest)) => (root.clone()?, rest, '\\'),
            None => {
                let (drive, rest) = location.split_once(":\\")?;
                (roots.root.as_ref().map_or_else(|| PathBuf::from(format!("{drive}:\\")), |root| root.join(drive)), rest, '\\')
            }
        }
    } else if let Some(rest) = location.strip_prefix("~/") {
        (roots.home.clone()?, rest, '/')
    } else {
        (roots.root.clone().unwrap_or_else(|| PathBuf::from("/")), location.strip_prefix('/')?, '/')
    };
    let segments: Vec<&str> = rest.split(separator).collect();
    let mut current = base;
    for (index, segment) in segments.iter().enumerate() {
        if let Some((before, after)) = segment.split_once('*') {
            let mut fits: Vec<(String, String)> = fs::read_dir(&current)
                .ok()?
                .take(MAX_STAR_ENTRIES)
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .filter_map(|name| star(&name, before, after, host.os == "windows").map(str::to_owned).map(|middle| (name, middle)))
                .collect();
            fits.sort_by(|left, right| newest_first(&left.1, &right.1));
            // A location has one `*` at most, so everything after it is plain folder names.
            return fits.into_iter().take(MAX_STAR_TRIES).find_map(|(name, middle)| {
                let path = segments[index + 1..].iter().fold(current.join(name), |path, next| path.join(next));
                (path.is_file() && showable(&path)).then(|| Found { path, folder_version: folder_version(&middle) })
            });
        }
        current.push(segment);
    }
    (current.is_file() && showable(&current)).then_some(Found { path: current, folder_version: None })
}

/// The app's program on this computer: on the search path first, as the person's own terminal
/// would find it, then in the well-known places. Only whether a file is there is looked at.
fn find(place: &Where, host: &Host) -> Option<Found> {
    let endings: &[&str] = if host.os == "windows" { &[".exe", ".cmd", ".bat"] } else { &[""] };
    place
        .names
        .iter()
        .flat_map(|name| host.dirs.iter().flat_map(move |dir| endings.iter().map(move |ending| dir.join(format!("{name}{ending}")))))
        .find(|path| path.is_file() && showable(path))
        .map(|path| Found { path, folder_version: None })
        .or_else(|| place.locations.iter().find_map(|location| locate(location, host)))
}

/// Asks a program its version. Only ever called for a built-in adapter, whose program names and
/// arguments are compiled in. The program has a few seconds, and one that prints more than
/// `VERSION_PRINTED_BYTES` is stopped, so the answer is small.
fn ask_version(program: &Path, args: &[String]) -> Option<String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let keep = crate::one_shot::Keep::Whole(VERSION_PRINTED_BYTES);
    let output = crate::ci::capped_run_with_timeout(program, &std::env::temp_dir(), &args, VERSION_TIMEOUT, keep).ok()?;
    Some(output.chars().take(VERSION_OUTPUT_BYTES).collect())
}

/// A program path as a command form shows it: in quotes when it holds a space or a bracket.
fn quoted(program: &str) -> String {
    let bare = program.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '\\' | ':' | '.' | '_' | '-' | '+' | '~'));
    if bare { program.to_owned() } else { format!("\"{program}\"") }
}

/// The command form as text: the program, then each argument, with the placeholders left for
/// the AI to replace. For reading only; nothing here ever runs it.
fn command_form(program: &str, args: &[String]) -> Option<String> {
    let stand_ins = Paths { script: Some("{script}"), input: Some("{input}"), output: Some("{output}") };
    let args = fill(args, &stand_ins).ok().filter(|args| !args.is_empty())?;
    Some(format!("{} {}", quoted(program), args.join(" ")))
}

/// Ends the form of a windowed program on Windows: PowerShell waits for a program whose output it
/// passes on, and the box then ends as the program did. Tried on Windows by a test.
const WAIT_ON_WINDOWS: &str = " | Out-Default; if ($LASTEXITCODE) { exit $LASTEXITCODE }";

/// The program's usual name, for showing the command form of an app that was not found. An app
/// that does not exist for `os` is shown by the name it has on a system it does exist for.
fn usual_name(adapter: &Adapter, os: &str) -> String {
    let name = |place: &Where| {
        place.names.first().cloned().or_else(|| {
            let last = place.locations.first()?.rsplit(['/', '\\']).next()?;
            (!last.contains('*')).then(|| last.to_owned())
        })
    };
    let find = &adapter.find;
    [find.on(os), &find.macos, &find.linux, &find.windows].into_iter().find_map(name).unwrap_or_else(|| adapter.id.clone())
}

type Ask<'a> = &'a (dyn Fn(&Path, &[String]) -> Option<String> + Sync);

/// Every adapter with what was found for it. The version questions run side by side, so the
/// whole look takes as long as the slowest one.
fn entries(known: &[Known], host: &Host, ask: Ask) -> Vec<Entry> {
    let found: Vec<Option<Found>> = known.iter().map(|known| find(known.adapter.find.on(host.os), host)).collect();
    let asked: Vec<Option<String>> = std::thread::scope(|scope| {
        let questions: Vec<_> = known
            .iter()
            .zip(&found)
            .map(|(known, found)| {
                // Only a built-in adapter's program is ever started (see the top of this file).
                let found = found.as_ref().filter(|_| known.source == Source::BuiltIn && !known.adapter.version.args.is_empty())?;
                Some(scope.spawn(move || ask(&found.path, &known.adapter.version.args).and_then(|answer| version_in(&answer))))
            })
            .collect();
        questions.into_iter().map(|question| question.and_then(|question| question.join().ok().flatten())).collect()
    });
    known
        .iter()
        .zip(found)
        .zip(asked)
        .map(|((known, found), asked)| {
            let adapter = &known.adapter;
            let folder_version = found.as_ref().and_then(|found| found.folder_version.clone());
            let (version, version_from) = match (asked, folder_version) {
                (Some(version), _) => (Some(version), Some(VersionFrom::Asked)),
                (None, Some(version)) => (Some(version), Some(VersionFrom::Folder)),
                (None, None) => (None, None),
            };
            let path = found.map(|found| found.path.display().to_string());
            let program = path.clone().unwrap_or_else(|| usual_name(adapter, host.os));
            Entry {
                id: adapter.id.clone(),
                name: adapter.name.clone(),
                door: adapter.door,
                source: known.source,
                found: path,
                version,
                version_from,
                can: adapter.can.clone(),
                command: command_form(&program, &adapter.hand_over.args)
                    .map(|form| if adapter.windowed_on_windows && host.os == "windows" { form + WAIT_ON_WINDOWS } else { form }),
                script: adapter.hand_over.script.clone(),
                result: adapter.result.clone(),
                cautions: adapter.cautions.clone(),
                unverified: adapter.unverified.clone(),
                tried: known.tried,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// What the AIs are told

const GUIDANCE_HEAD: &str = "\n\nApps on this computer you can drive:";
const GUIDANCE_RULE: &str = "\nTo drive one, even with tools of your own: write the script to a file in the project folder, show it, \
say where the result will be written, and run the form in a command box with real paths for the {placeholders}; the person \
approves it like any command. A box stops after 10 minutes. An app not listed is not installed.";
const GUIDANCE_POWERSHELL: &str = " In PowerShell, put `& ` before a quoted program path.";

/// `text` cut to `max` characters at a word, with a mark that it was cut.
fn clipped(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |(start, _)| start).trim_end_matches(['.', ',', ';', ':']))
}

/// How much one app's line says, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Detail {
    /// The name, the version, a mark when the command form is not proven, and the command form.
    Bare,
    /// How it is reached and what the placeholders stand for as well.
    Short,
    /// What it can do and the first caution as well.
    Full,
}

/// One found app as a line.
fn guidance_line(entry: &Entry, detail: Detail) -> String {
    let full = detail == Detail::Full;
    let version = entry.version.as_deref().map(|version| format!(" {version}")).unwrap_or_default();
    if detail == Detail::Bare {
        let mark = match (entry.source, entry.unverified.is_some(), entry.tried) {
            (Source::Own, false, _) => " (own adapter)",
            (Source::Own, true, _) => " (own adapter, unverified)",
            (_, true, _) => " (unverified)",
            (_, _, Tried::Ran) => "",
            _ => " (untested)",
        };
        let form = entry.command.as_deref().map_or_else(|| format!("{}, no command form", entry.door.words()), |command| format!("`{command}`"));
        return format!("\n- {}{version}{mark}: {form}", entry.name);
    }
    let mut marks = vec![entry.door.words()];
    match (entry.source, entry.tried) {
        (Source::Own, _) => marks.push("the person's own adapter"),
        (_, Tried::ScriptOnly) => marks.push("command line untested"),
        (_, Tried::NotRun) => marks.push("untested"),
        (_, Tried::Ran) => {}
    }
    if entry.unverified.is_some() {
        marks.push("unverified arguments: check its help first");
    }
    let mut line = format!("\n- {}{version} ({})", entry.name, marks.join(", "));
    if full {
        let mut can = String::new();
        for phrase in &entry.can {
            if !can.is_empty() && can.chars().count() + phrase.chars().count() + 2 > GUIDANCE_CAN_CHARS {
                break;
            }
            if !can.is_empty() {
                can.push_str("; ");
            }
            can.push_str(phrase);
        }
        line.push_str(&format!(": {}.", clipped(&can, GUIDANCE_CAN_CHARS)));
    } else {
        line.push('.');
    }
    match &entry.command {
        Some(command) => line.push_str(&format!(" `{command}`; {}.", entry.script)),
        None => {
            // With no command before it, the note starts its own sentence.
            let mut note = entry.script.chars();
            let first: String = note.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
            line.push_str(&format!(" {first}{}.", note.as_str()));
        }
    }
    if let Some(caution) = entry.cautions.first().filter(|_| full) {
        line.push_str(&format!(" Caution: {}", clipped(caution, GUIDANCE_CAUTION_CHARS)));
    }
    line
}

/// The closing note for the apps whose lines did not fit: their names, as many as are short
/// enough, and a count of the rest.
fn guidance_rest(rest: &[&Entry]) -> String {
    let mut names = String::new();
    let mut left = rest.len();
    for entry in rest {
        if names.chars().count() + entry.name.chars().count() + 2 > GUIDANCE_REST_CHARS {
            break;
        }
        names.push_str(&format!("{}, ", entry.name));
        left -= 1;
    }
    let count = if left > 0 { format!("{left} more, ") } else { String::new() };
    format!("\n- and {names}{count}listed under App harness in Settings.")
}

/// What an AI is told about the apps in `entries` that were found: each with its version, what
/// it can do and its exact command form, then the rule for using one. Nothing at all when none
/// was found. Never longer than `MAX_GUIDANCE_CHARS`: every app gets its name and command form
/// first, then details are added in the adapters' order up to `GUIDANCE_DETAIL_CHARS`. Apps whose bare
/// lines do not fit are named or counted in a closing note.
pub(crate) fn guidance_text(entries: &[&Entry], os: &str) -> String {
    let found: Vec<&Entry> = entries.iter().copied().filter(|entry| entry.found.is_some()).collect();
    if found.is_empty() {
        return String::new();
    }
    let quoted_path = os == "windows" && found.iter().any(|entry| entry.command.as_deref().is_some_and(|command| command.starts_with('"')));
    let rule = format!("{GUIDANCE_RULE}{}", if quoted_path { GUIDANCE_POWERSHELL } else { "" });
    let count = |text: &str| text.chars().count();
    let room = MAX_GUIDANCE_CHARS - count(GUIDANCE_HEAD) - count(&rule);
    let mut lines: Vec<String> = found.iter().map(|entry| guidance_line(entry, Detail::Bare)).collect();
    let mut used: usize = lines.iter().map(|line| count(line)).sum();
    let mut note = String::new();
    // The last apps in the adapters' order are the ones that give way.
    while used + count(&note) > room {
        let Some(line) = lines.pop() else { break };
        used -= count(&line);
        note = guidance_rest(&found[lines.len()..]);
    }
    used += count(&note);
    let detailed = GUIDANCE_DETAIL_CHARS - count(GUIDANCE_HEAD) - count(&rule);
    for detail in [Detail::Short, Detail::Full] {
        for (line, entry) in lines.iter_mut().zip(&found) {
            let longer = guidance_line(entry, detail);
            let after = used - count(line) + count(&longer);
            if after <= detailed {
                used = after;
                *line = longer;
            }
        }
    }
    format!("{GUIDANCE_HEAD}{}{note}{rule}", lines.concat())
}

/// Whether an AI with this access and project folder is told about the apps. It needs a project
/// folder to write a script into, and a way to change files there: its own tools, or command
/// boxes that run in that folder.
pub(crate) fn told(has_project: bool, access: Access) -> bool {
    has_project && matches!(access, Access::Edit | Access::Own | Access::Unrestricted)
}

// ---------------------------------------------------------------------------------------------
// The look that is kept, and the commands Settings calls

/// The last look. Prompts read this and never look themselves, so building a prompt costs no
/// file checks and the text stays the same from one turn to the next.
static LAST: Mutex<Option<Arc<View>>> = Mutex::new(None);
/// One look at a time: the window opening while the first look runs waits for it.
static LOOKING: Mutex<()> = Mutex::new(());

fn last() -> Option<Arc<View>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

fn look(folder: &Path, host: &Host, ask: Ask) -> View {
    let (own, refused) = read_own(folder);
    let mut known = built_in();
    known.extend(own.into_iter().map(|adapter| Known { adapter, source: Source::Own, tried: Tried::NotRun }));
    let adapters = entries(&known, host, ask);
    let guidance = guidance_text(&adapters.iter().collect::<Vec<_>>(), host.os);
    let scanned_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
    View { folder: folder.display().to_string(), scanned_at, adapters, refused, guidance }
}

fn look_here(data: &Path) -> Arc<View> {
    let dirs = crate::searchpath::dirs();
    let roots = Roots::here();
    let host = Host { os: std::env::consts::OS, dirs: &dirs, roots: &roots };
    let view = Arc::new(look(&folder(data), &host, &ask_version));
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(view.clone());
    view
}

/// Looks again now: the adapters folder is read and every app looked for afresh.
pub fn refresh(data: &Path) -> Arc<View> {
    let _one = LOOKING.lock().unwrap_or_else(|e| e.into_inner());
    look_here(data)
}

/// The last look, or a first one when there has been none.
fn current(data: &Path) -> Arc<View> {
    let _one = LOOKING.lock().unwrap_or_else(|e| e.into_inner());
    last().unwrap_or_else(|| look_here(data))
}

/// Takes the first look off the caller's thread, when Consilium starts. Until it finishes the
/// AIs are told nothing about apps, which is also what they are told when none is installed.
pub fn warm(data: &Path) {
    let data = data.to_path_buf();
    let _ = std::thread::Builder::new().name("app-harness-look".into()).spawn(move || {
        current(&data);
    });
}

/// What an AI with this access is told about the apps on this computer, from the last look.
pub fn guidance_for(has_project: bool, access: Access) -> String {
    if told(has_project, access) { guidance() } else { String::new() }
}

/// What every AI that drives apps is told, from the last look.
pub fn guidance() -> String {
    last().map(|view| view.guidance.clone()).unwrap_or_default()
}

/// Whether `topic` (lower case) names `needle` as a word of its own: `unity`, not `community`.
fn mentions(topic: &str, needle: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    topic.match_indices(needle).any(|(at, found)| edge(topic[..at].chars().next_back()) && edge(topic[at + found.len()..].chars().next()))
}

fn about<'a>(view: &'a View, topic: &str) -> Vec<&'a Entry> {
    view.adapters.iter().filter(|entry| mentions(topic, &entry.id) || mentions(topic, &entry.name.to_lowercase())).collect()
}

/// For a local model, whose instructions are kept short: the same text, for the found apps the
/// request names (`topic` is the request in lower case), and nothing when it names none.
pub fn guidance_about(topic: &str) -> String {
    last().map(|view| guidance_text(&about(&view, topic), std::env::consts::OS)).unwrap_or_default()
}

fn data_dir() -> Result<PathBuf, String> {
    crate::data_dir().ok_or_else(|| "Consilium's data folder isn't available".into())
}

/// Settings → Tools → App harness: every adapter with what the last look found.
#[tauri::command]
pub async fn app_harness_list() -> Result<View, String> {
    let data = data_dir()?;
    crate::ui_request::blocking(move || Ok(current(&data).as_ref().clone())).await
}

/// Reads the adapters folder and looks for every app again.
#[tauri::command]
pub async fn app_harness_refresh() -> Result<View, String> {
    let data = data_dir()?;
    crate::ui_request::blocking(move || Ok(refresh(&data).as_ref().clone())).await
}

/// Opens the folder the person's own adapters go in, in the system's file manager.
#[tauri::command]
pub fn app_harness_open_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = folder(&data_dir()?);
    // It may not exist yet; an empty folder still shows where an adapter file goes.
    fs::create_dir_all(&folder).map_err(|e| format!("couldn't make the adapters folder: {e}"))?;
    app.opener().open_path(folder.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "app_harness_tests.rs"]
mod tests;
