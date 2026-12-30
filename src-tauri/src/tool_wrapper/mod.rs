//! Makes a wrapper for a command line tool: from the help text of a program on this computer, or
//! from the source of a project that was taken apart with `/deconstruct`.
//!
//! 1. READ. A program's help is read by running it with `--help` and `--version`, which asks first:
//!    the card names the exact file and arguments. A project's own tool is read from its source,
//!    and nothing of it is run.
//! 2. CHOOSE. The person ticks the options and commands the wrapper may pass on, and sees the
//!    files before they are written.
//! 3. SAVE. Two small scripts (one for each kind of shell) go into Consilium's data folder, and
//!    their description into the skill vault when that is on, so that the AIs find them.
//!
//! A wrapper is never run by this module. An AI that uses one writes a command box, which waits
//! for the person like every other.

mod describe;
mod write;

use crate::engine::Engine;
use crate::feature_approval::Approved;
use crate::one_shot::{self, End, Keep};
use describe::Described;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SWITCH: &str = "tool_wrappers";
const CHANGED: &str = "tool_wrappers/changed";
const FOLDER: &str = "tool-wrappers";
const TIME: Duration = Duration::from_secs(10);
const HELP_BYTES: usize = 256 * 1024;
const MAX_TOOLS: usize = 60;
/// A wrapper round one of these would pass on anything whatever, so it would promise what it cannot keep.
const NOT_WRAPPED: &[&str] = &["sh", "bash", "zsh", "dash", "fish", "cmd", "powershell", "pwsh", "sudo", "doas", "su", "runas", "env", "eval", "xargs", "ssh", "node", "python", "perl", "ruby",
    "ksh", "csh", "tcsh", "busybox", "nodejs", "deno", "bun", "npx", "bunx", "uvx", "pypy", "php", "lua", "awk", "gawk", "mawk", "nohup", "nice", "time", "timeout", "exec", "command", "wsl", "cscript", "wscript", "mshta", "rundll", "start"];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Tool {
    pub id: String,
    pub name: String,
    /// The whole path of the program that is started.
    pub program: String,
    /// What stands in front of the person's arguments, such as the script Node runs.
    pub before: Vec<String>,
    pub version: String,
    /// `its --help` or the files of the project it was read from.
    pub read_from: String,
    pub described: Described,
    /// The first names of what was chosen. Empty until it was saved.
    pub allowed: Vec<String>,
    pub at: u64,
}

static WRITE: Mutex<()> = Mutex::new(());

fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

fn list(data: &Path) -> Vec<Tool> {
    crate::saved::read_to_show(&folder(data).join("tools.json"))
}

fn change<T>(data: &Path, act: impl FnOnce(&mut Vec<Tool>) -> Result<T, String>) -> Result<T, String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(folder(data)).map_err(|e| format!("The wrapper could not be saved: {e}"))?;
    let path = folder(data).join("tools.json");
    let mut all: Vec<Tool> = crate::saved::read_to_change(&path)?;
    let done = act(&mut all)?;
    crate::store::write_atomic(&path, &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| format!("The wrapper could not be saved: {e}"))?;
    Ok(done)
}

fn keep(data: &Path, tool: Tool) -> Result<Tool, String> {
    change(data, |all| {
        let mut tool = tool;
        // Read again, the wrapper that is there goes on as it is, as long as all it passes on is still known.
        if let Some(known) = all.iter().find(|known| known.id == tool.id && known.program == tool.program && known.before == tool.before) {
            if tool.allowed.is_empty() && !known.allowed.is_empty() && write::chosen(&tool, &known.allowed).is_ok() { tool.allowed = known.allowed.clone(); }
        }
        all.retain(|known| known.id != tool.id);
        if all.len() >= MAX_TOOLS {
            return Err("Remove a wrapper first: there are as many as are kept.".into());
        }
        all.insert(0, tool.clone());
        Ok(tool)
    })
}

/// A name for files and for the vault, from a program's name.
fn id_of(name: &str) -> Result<String, String> {
    let id: String = name.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let id = format!("tool-{}", id.trim_matches('-')).chars().take(48).collect::<String>().trim_end_matches('-').to_string();
    if crate::skill_vault::valid_id(&id) && id.len() > 5 { Ok(id) } else { Err("That is not the name of a program.".into()) }
}

/// The program a person means by `name`: a name on the search path and nothing else. A path is not
/// taken, so that the card always names something the person has installed.
fn locate(name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 60 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c)) || name.starts_with(['-', '.']) {
        return Err("Give the name of a program, such as ffmpeg.".into());
    }
    let bare = name.to_ascii_lowercase();
    // python3 and python3.12 are python.
    let bare = bare.trim_end_matches(".exe");
    if NOT_WRAPPED.contains(&bare.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-')) {
        return Err(format!("{name} runs anything it is given, so a wrapper round it could not hold anything back."));
    }
    for dir in crate::searchpath::dirs().into_iter().filter(|dir| dir.is_absolute()) {
        for ending in ["", ".exe"] {
            let path = dir.join(format!("{name}{ending}"));
            if crate::agents::is_executable(&path) {
                return Ok(path);
            }
        }
    }
    Err(format!("There is no program called {name} on this computer's search path."))
}

fn digest(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(|e| format!("The program could not be read: {e}"))?;
    let mut hash = sha2::Sha256::new();
    let mut piece = vec![0u8; 64 * 1024];
    loop {
        match std::io::Read::read(&mut file, &mut piece).map_err(|e| e.to_string())? {
            0 => break,
            read => hash.update(&piece[..read]),
        }
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

// ---- Reading a program's help, once it is allowed ----

fn ask(engine: &Engine, conversation: &str, name: &str) -> Result<String, String> {
    let path = locate(name)?;
    id_of(name)?;
    crate::feature_approval::ask(engine, conversation, SWITCH, json!({ "name": name.trim(), "program": path.display().to_string(), "sha256": digest(&path)? }))
}

pub fn approval_words(action: &Value) -> Result<String, String> {
    let text = |field: &str| action[field].as_str().filter(|text| !text.is_empty()).ok_or("This is not something it does.");
    Ok(format!("run \"{}\" with --help and then with --version, in an empty folder and for at most {} seconds each, to read which options it takes (file checksum {})",
        text("program")?, TIME.as_secs(), text("sha256")?.chars().take(16).collect::<String>()))
}

pub fn approved(engine: &Arc<Engine>, ok: Approved) {
    let engine = engine.clone();
    engine.clone().background(async move {
        let conversation = ok.conversation().to_string();
        let said = match read_help(&ok).await.and_then(|tool| keep(&engine.data, tool)) {
            Ok(tool) => format!("Read the help of {}: {} options and {} commands. Choose in the Control Room, under Tool wrappers, which of them its wrapper may pass on.", tool.name, tool.described.options.len(), tool.described.commands.len()),
            Err(why) => format!("No wrapper was made: {why}"),
        };
        let _ = engine.note(&conversation, &said);
        engine.ui.signal(CHANGED, &json!({}));
    });
}

async fn read_help(ok: &Approved) -> Result<Tool, String> {
    let action = ok.action();
    let (name, program) = (action["name"].as_str().unwrap_or(""), PathBuf::from(action["program"].as_str().unwrap_or("")));
    if action["sha256"].as_str() != Some(&digest(&program)?) {
        return Err("the program is another one than when you were asked.".into());
    }
    let empty = std::env::temp_dir().join(format!("consilium-wrapper-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&empty).map_err(|e| e.to_string())?;
    let run = |argument: &'static str| {
        let mut command = crate::agents::command(&program);
        command.arg(argument).current_dir(&empty);
        // Nothing of Consilium's own keys is of any concern to it.
        for key in ["XAI_API_KEY", "DEEPSEEK_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY"] { command.env_remove(key); }
        async move {
            let limits = one_shot::Limits { time: TIME, keep: Keep::Ends(HELP_BYTES), stop: None };
            let done = one_shot::run(command, None, limits).await.map_err(|e| format!("it could not be started: {e}"))?;
            match done.end {
                End::OutOfTime | End::Stopped => Err(format!("it did not answer {argument} in {} seconds and was stopped.", TIME.as_secs())),
                // Many tools print their help on the error output, or end with an error after it.
                _ => { let (out, err) = (done.stdout.text(), done.stderr.text()); Ok(if out.trim().len() >= err.trim().len() { out } else { err }) }
            }
        }
    };
    let help = run("--help").await;
    let version = if help.is_ok() { run("--version").await.unwrap_or_default() } else { String::new() };
    let _ = std::fs::remove_dir_all(&empty);
    let described = describe::help(&crate::redact::scrub(&help?));
    if described.options.is_empty() && described.commands.is_empty() {
        return Err(format!("no options were found in what {name} prints for --help."));
    }
    let version: String = version.lines().map(str::trim).find(|line| line.chars().any(|c| c.is_ascii_digit())).unwrap_or("").chars().filter(|c| !c.is_control()).take(80).collect();
    Ok(Tool { id: id_of(name)?, name: name.into(), program: program.display().to_string(), version, read_from: "its --help".into(), described, at: crate::store::now_ms(), ..Tool::default() })
}

// ---- Reading a project's own tool ----

/// A program a mapped project has, as far as its files say.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Found {
    pub map: String,
    pub project: String,
    pub name: String,
    /// The file that is started, inside the project.
    pub file: String,
}

fn project_tools(data: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    for map in crate::deconstruct::kept(data, 12) {
        for (name, file) in map.programs() {
            if !out.iter().any(|known: &Found| known.name == name && known.project == map.name) {
                out.push(Found { map: map.id.clone(), project: map.name.clone(), name, file });
            }
        }
    }
    out
}

/// What starts a script of this kind. A program that has to be built first has no wrapper before it is.
fn runner(file: &str) -> Result<&'static str, String> {
    match file.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js" | "mjs" | "cjs") => Ok("node"),
        Some("py") => Ok(if cfg_windows() { "python" } else { "python3" }),
        _ => Err("Only a JavaScript or Python tool can be started straight from its source. Build this one, put it on the search path and wrap it by its name.".into()),
    }
}

/// Windows writes a resolved path with a mark in front that Node and Python do not all take.
fn without_mark(path: &str) -> String {
    path.strip_prefix(r"\\?\").filter(|rest| rest.as_bytes().get(1) == Some(&b':')).unwrap_or(path).to_string()
}

/// Asked of the system's own name at run time, so this file has no line for one system only.
fn cfg_windows() -> bool {
    std::env::consts::OS == "windows"
}

fn read_project(data: &Path, map: &str, name: &str) -> Result<Tool, String> {
    let map = crate::deconstruct::load(data, map)?;
    let (_, file) = map.programs().into_iter().find(|(known, _)| known == name).ok_or("That project has no such program.")?;
    let runner = runner(&file)?;
    let interpreter = crate::searchpath::dirs().into_iter().filter(|dir| dir.is_absolute()).flat_map(|dir| [dir.join(runner), dir.join(format!("{runner}.exe"))]).find(|path| crate::agents::is_executable(path))
        .ok_or_else(|| format!("{runner} is not on this computer, and this tool needs it."))?;
    let root = PathBuf::from(&map.source.root).canonicalize().map_err(|_| "The project is not there any more.")?;
    // The options stand in the file that is started or in one it leads to.
    let mut options = Vec::new();
    let mut read = Vec::new();
    for path in map.leading_from(&file).into_iter().take(60) {
        let Ok(there) = root.join(&path).canonicalize() else { continue };
        let Some(text) = there.starts_with(&root).then(|| std::fs::read_to_string(&there).ok()).flatten() else { continue };
        let found: Vec<_> = describe::source(&text).into_iter().filter(|option| !options.iter().any(|known: &describe::Opt| known.names.iter().any(|name| option.names.contains(name)))).collect();
        if !found.is_empty() {
            read.push(path);
            options.extend(found);
        }
    }
    if options.is_empty() {
        return Err(format!("No options were found in the source of {name}. If it is installed, wrap it by its name instead."));
    }
    let script = root.join(&file).canonicalize().map_err(|_| "The program's file is not there any more.")?;
    if !script.starts_with(&root) {
        return Err("The program's file is outside the project.".into());
    }
    Ok(Tool {
        id: id_of(name)?, name: name.into(), program: interpreter.display().to_string(), before: vec![without_mark(&script.display().to_string())], version: map.source.commit.clone().unwrap_or_default(),
        read_from: format!("{} of {}", read.into_iter().take(3).collect::<Vec<_>>().join(", "), map.source.label), described: Described { options, ..Described::default() }, at: crate::store::now_ms(), ..Tool::default()
    })
}

// ---- Choosing and saving ----

/// The files as they would be written, for the person to read first.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Files {
    pub sh_path: String,
    pub sh: String,
    pub ps1_path: String,
    pub ps1: String,
    pub skill: String,
    /// Stands for all three. Saving takes it, so that what is saved is what was shown.
    pub sha256: String,
}

fn files(data: &Path, tool: &Tool, allowed: &[String]) -> Result<Files, String> {
    let (options, commands) = write::chosen(tool, allowed)?;
    let place = |ending: &str| folder(data).join(format!("{}.{ending}", tool.id)).display().to_string();
    let (sh_path, ps1_path) = (place("sh"), place("ps1"));
    if std::iter::once(&tool.program).chain(&tool.before).any(|word| word.chars().any(char::is_control)) {
        return Err("The path of the program has a character in it that a script cannot hold.".into());
    }
    let (sh, ps1) = (write::posix(tool, &options, &commands), write::powershell(tool, &options, &commands));
    let skill = write::skill(tool, &options, &commands, &sh_path, &ps1_path);
    Ok(Files { sha256: crate::skill_vault::sha256(&format!("{sh}\0{ps1}\0{skill}")), sh_path, sh, ps1_path, ps1, skill })
}

/// What saving did, in the person's words.
fn save(data: &Path, id: &str, allowed: &[String], shown: &str) -> Result<String, String> {
    let tool = list(data).into_iter().find(|tool| tool.id == id).ok_or("There is no such tool.")?;
    let made = files(data, &tool, allowed)?;
    if made.sha256 != shown {
        return Err("The files are not the ones that were shown. Look at them again.".into());
    }
    let write = |path: &str, text: &str| crate::store::write_atomic(Path::new(path), text.as_bytes()).map_err(|e| format!("The wrapper could not be saved: {e}"));
    write(&made.sh_path, &made.sh)?;
    // Windows PowerShell reads a file without this mark in the system's old character set, and a
    // folder with an accent in its name would not be found.
    write(&made.ps1_path, &format!("\u{FEFF}{}", made.ps1))?;
    change(data, |all| { if let Some(tool) = all.iter_mut().find(|tool| tool.id == id) { tool.allowed = allowed.to_vec(); } Ok(()) })?;
    if !crate::features::is_on(data, crate::skill_vault::SWITCH) {
        return Ok("The wrapper is saved. The skill vault is off, so the AIs are not told of it.".into());
    }
    let mut keywords = vec![tool.name.to_ascii_lowercase()];
    keywords.extend(tool.name.to_ascii_lowercase().split(['-', '_', '.']).filter(|word| word.len() > 3).map(str::to_string));
    keywords.dedup();
    let kept = crate::skill_vault::save_wrapper(data, crate::skill_vault::Draft { id: tool.id.clone(), title: format!("Use {} through its wrapper", tool.name), keywords, about: tool.name.clone(), licence: String::new(), text: made.skill })?;
    Ok(format!("The wrapper is saved, and the vault has it as {} version {}.", kept.id, kept.version))
}

fn forget(data: &Path, id: &str) -> Result<(), String> {
    change(data, |all| {
        let at = all.iter().position(|tool| tool.id == id).ok_or("There is no such tool.")?;
        let tool = all.remove(at);
        for ending in ["sh", "ps1"] { let _ = std::fs::remove_file(folder(data).join(format!("{}.{ending}", tool.id))); }
        Ok(())
    })?;
    // Nobody is told to use a script that is gone.
    crate::skill_vault::retire_wrapper(data, id)
}

// ---- For the window ----

#[derive(Serialize)]
pub struct View {
    tools: Vec<Tool>,
    /// Programs of projects that were taken apart.
    projects: Vec<Found>,
    vault_on: bool,
}

fn on(engine: &Engine) -> Result<(), String> {
    if crate::features::is_on(&engine.data, SWITCH) { Ok(()) } else { Err("Tool wrappers are switched off.".into()) }
}

#[tauri::command]
pub async fn tool_wrapper_view(state: tauri::State<'_, crate::AppState>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(View { tools: list(&engine.data), projects: project_tools(&engine.data), vault_on: crate::features::is_on(&engine.data, crate::skill_vault::SWITCH) })).await
}

/// Puts the question whether the program may be run for its help into the chat.
#[tauri::command]
pub async fn tool_wrapper_ask(state: tauri::State<'_, crate::AppState>, conversation: String, name: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if !crate::store::valid_id(&conversation) { return Err("Open a conversation first.".into()); }
        ask(&engine, &conversation, &name)
    }).await
}

#[tauri::command]
pub async fn tool_wrapper_read_project(state: tauri::State<'_, crate::AppState>, map: String, name: String) -> Result<Tool, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        on(&engine)?;
        let tool = keep(&engine.data, read_project(&engine.data, &map, &name)?)?;
        engine.ui.signal(CHANGED, &json!({}));
        Ok(tool)
    }).await
}

#[tauri::command]
pub async fn tool_wrapper_files(state: tauri::State<'_, crate::AppState>, id: String, allowed: Vec<String>) -> Result<Files, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || files(&engine.data, &list(&engine.data).into_iter().find(|tool| tool.id == id).ok_or("There is no such tool.")?, &allowed)).await
}

#[tauri::command]
pub async fn tool_wrapper_save(state: tauri::State<'_, crate::AppState>, id: String, allowed: Vec<String>, sha256: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        on(&engine)?;
        let said = save(&engine.data, &id, &allowed, &sha256)?;
        engine.ui.signal(CHANGED, &json!({}));
        engine.ui.signal("skill_vault/changed", &json!({}));
        Ok(said)
    }).await
}

#[tauri::command]
pub async fn tool_wrapper_forget(state: tauri::State<'_, crate::AppState>, id: String) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        forget(&engine.data, &id)?;
        engine.ui.signal(CHANGED, &json!({}));
        engine.ui.signal("skill_vault/changed", &json!({}));
        Ok(())
    }).await
}

#[cfg(test)]
mod tests;
