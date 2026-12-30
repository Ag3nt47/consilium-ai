//! The isolation ladder: a command an AI wrote runs behind the strongest wall this computer really
//! has, and it is always said which one that was.
//!
//! From the strongest down:
//! 1. a virtual machine with a kernel of its own, started for the one command;
//! 2. a container without network and rights, with only the project inside;
//! 3. the system's own sandbox (bubblewrap on Linux, `sandbox-exec` on macOS): the computer can be
//!    read, except for keys and sign-ins, and only the project can be written;
//! 4. a throwaway copy of the project, which protects the project and nothing else.
//!
//! A wall counts only after it has held in a test on this computer (`probe`): a test command must
//! have run, and must not have been able to write outside. The person sets the weakest one they
//! accept. When none of that strength works, the command does not run, and the chat is told why.
//! Nothing here installs a program or downloads an image.
//!
//! Two switches: `isolation_ladder` for command boxes, `isolate_ai_turns` for the AIs' own programs,
//! which need the network and their sign-in and so get the third kind of wall only.

mod cages;
mod copies;

use crate::engine::Engine;
use crate::one_shot::{self, Keep, Limits};
use crate::runcmd::{self, Block, Outcome, Shell};
use cages::{Cage, Container, Line};
pub use copies::Copy;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

pub const BOXES: &str = "isolation_ladder";
pub const TURNS: &str = "isolate_ai_turns";

/// The rungs, weakest first, so that the stronger one is the greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rung {
    Copy,
    Sandbox,
    Container,
    Machine,
}

const DOWN: [Rung; 4] = [Rung::Machine, Rung::Container, Rung::Sandbox, Rung::Copy];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The weakest rung a command box may run on.
    pub floor: Rung,
    /// Whether a caged command box may use the network.
    pub network: bool,
    /// The container image, already on this computer. Empty: containers are not used.
    pub image: String,
    /// Allow a micro-VM without the processor's help. It then takes half a minute to start.
    pub emulate: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { floor: Rung::Copy, network: false, image: String::new(), emulate: false }
    }
}

fn settings_file(data: &Path) -> PathBuf {
    data.join("isolation.json")
}

/// A file that cannot be read is not taken for the weakest settings.
fn settings(data: &Path) -> Result<Settings, String> {
    match std::fs::read(settings_file(data)) {
        Ok(text) => serde_json::from_slice(&text).map_err(|error| format!("the isolation settings can't be read ({error})")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(format!("the isolation settings can't be read ({error})")),
    }
}

/// A way to run something behind a wall, found on this computer.
#[derive(Debug, Clone, PartialEq)]
enum Way {
    Bubblewrap(PathBuf),
    Seatbelt(PathBuf),
    Container { program: PathBuf, about: Container, shell: &'static str },
    MicroVm { virtme: PathBuf, bwrap: PathBuf, kernel: String, emulate: bool },
    Copy,
}

impl Way {
    fn name(&self) -> String {
        let file = |path: &Path| path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        match self {
            Way::Bubblewrap(_) => "bubblewrap".into(),
            Way::Seatbelt(_) => "the macOS sandbox".into(),
            Way::Container { program, about, .. } => match &about.runtime {
                Some(runtime) => format!("a virtual machine ({} with {runtime})", file(program)),
                None => format!("a container ({}, {})", file(program), about.image),
            },
            Way::MicroVm { emulate, .. } => format!("a virtual machine{}", if *emulate { " (emulated)" } else { "" }),
            Way::Copy => "a throwaway copy of the project".into(),
        }
    }
}

fn os_name() -> &'static str {
    std::env::consts::OS
}

fn tool(name: &str) -> Option<PathBuf> {
    let file = if os_name() == "windows" { format!("{name}.exe") } else { name.to_string() };
    crate::searchpath::dirs().into_iter().map(|dir| dir.join(&file)).find(|path| path.is_file())
}

fn ask(program: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    let done = one_shot::run_blocking(cmd, Limits { time: Duration::from_secs(20), keep: one_shot::ANSWER, stop: None }).ok()?;
    done.success().then(|| done.stdout.text().trim().to_string())
}

/// This computer's own kernel, when it can be read and its modules are there.
fn kernels() -> Vec<String> {
    let running = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string();
    let mut found: Vec<String> = std::fs::read_dir("/lib/modules").into_iter().flatten().flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|version| std::fs::File::open(format!("/boot/vmlinuz-{version}")).is_ok() || std::fs::File::open(format!("/lib/modules/{version}/vmlinuz")).is_ok())
        .collect();
    found.sort_by_key(|version| (*version != running, std::cmp::Reverse(version.clone())));
    found
}

/// The container programs that answer, Docker first.
fn container_programs() -> Vec<PathBuf> {
    ["docker", "podman"].iter().filter_map(|name| tool(name)).filter(|program| ask(program, &["version", "--format", "{{.Client.Version}}"]).is_some()).collect()
}

fn who(program: &Path) -> Vec<Vec<String>> {
    // Windows and macOS keep the files of a container the person's own by themselves.
    if os_name() != "linux" { return vec![Vec::new()]; }
    let id = |flag: &str| tool("id").and_then(|id| ask(&id, &[flag])).unwrap_or_default();
    let (user, group) = (id("-u"), id("-g"));
    if user.is_empty() || user == "0" { return vec![Vec::new()]; }
    let me = vec!["--user".to_string(), format!("{user}:{group}")];
    let podman = program.file_stem().is_some_and(|name| name == "podman");
    // Without a running service of the system's own, the person is the container's root already.
    if podman { vec![[vec!["--userns".into(), "keep-id".into()], me].concat(), Vec::new()] } else { vec![me, Vec::new()] }
}

fn container_ways(settings: &Settings, machine: bool) -> Result<Vec<Way>, String> {
    let programs = container_programs();
    if programs.is_empty() { return Err("Neither Docker nor Podman is installed.".into()); }
    if settings.image.is_empty() { return Err("No container image is chosen. Consilium only uses one that is already on this computer.".into()); }
    let mut out = Vec::new();
    for program in &programs {
        if ask(program, &["image", "inspect", "--format", "{{.Id}}", &settings.image]).is_none() { continue; }
        let runtimes: Vec<Option<String>> = if !machine { vec![None] } else {
            let known = ask(program, &["info", "--format", "{{json .Runtimes}}"]).unwrap_or_default();
            let known: serde_json::Value = serde_json::from_str(&known).unwrap_or_default();
            known.as_object().into_iter().flatten().map(|(name, _)| name.clone()).filter(|name| ["kata", "krun"].iter().any(|kind| name.contains(kind))).map(Some).collect()
        };
        for runtime in runtimes {
            for user in who(program) {
                for shell in ["bash", "sh"] {
                    out.push(Way::Container { program: program.clone(), shell, about: Container { image: settings.image.clone(), name: String::new(), user: user.clone(), runtime: runtime.clone() } });
                }
            }
        }
    }
    if out.is_empty() && !machine { return Err(format!("The image {} is not on this computer, or its container program is not running.", settings.image)); }
    Ok(out)
}

/// What could be tried for a rung, or why there is nothing to try.
fn ways(rung: Rung, settings: &Settings) -> Result<Vec<Way>, String> {
    if os_name() == "windows" && rung != Rung::Copy {
        return Err("Consilium has no wall of this kind for the PowerShell and Command Prompt boxes of Windows.".into());
    }
    match rung {
        Rung::Copy => Ok(vec![Way::Copy]),
        Rung::Sandbox if os_name() == "macos" => Ok(vec![Way::Seatbelt("/usr/bin/sandbox-exec".into())]),
        Rung::Sandbox => tool("bwrap").map(|program| vec![Way::Bubblewrap(program)]).ok_or_else(|| "bubblewrap is not installed. Most Linux systems have it as the package “bubblewrap”.".into()),
        Rung::Container => container_ways(settings, false),
        Rung::Machine => {
            let mut out = container_ways(settings, true).unwrap_or_default();
            let help = std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok();
            let why = match (os_name(), tool("virtme-run"), tool("bwrap"), kernels().into_iter().next()) {
                ("linux", Some(virtme), Some(bwrap), Some(kernel)) if help || settings.emulate => { out.push(Way::MicroVm { virtme, bwrap, kernel, emulate: !help }); String::new() }
                ("linux", Some(_), Some(_), Some(_)) => "This computer gives no access to hardware virtualisation (/dev/kvm). An emulated machine can be allowed below; it takes half a minute or more to start.".into(),
                ("linux", Some(_), Some(_), None) => "No Linux kernel that you may read is on this computer.".into(),
                ("linux", _, _, _) => "It needs virtme-ng with QEMU and bubblewrap, or a container program with a Kata or krun runtime.".into(),
                _ => "It needs a container program with a Kata or krun runtime.".to_string(),
            };
            if out.is_empty() { Err(why) } else { Ok(out) }
        }
    }
}

// ---------------------------------------------------------------- building one cage

fn real(path: &Path) -> PathBuf {
    crate::worktree::plain(&path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}

/// Where a repository keeps its history, when `folder` is in one.
fn git_folder(folder: &Path) -> Option<PathBuf> {
    crate::restore::git(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok().filter(|path| !path.is_empty()).map(|path| real(Path::new(&path)))
}

/// What Git runs or obeys by itself later, outside the cage, for every repository of the project:
/// folders that must stay where they are, and what in them must stay as it is.
fn guarded(project: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut pinned, mut fixed) = (Vec::new(), Vec::new());
    let mut folders = crate::worktree::repos(project);
    if !folders.iter().any(|folder| folder == project) { folders.push(project.into()); }
    for folder in folders {
        let Some(git) = git_folder(&folder) else { continue };
        if folder != project { pinned.push(folder.clone()); }
        pinned.push(git.clone());
        let hooks = git.join("hooks");
        let _ = std::fs::create_dir_all(&hooks);
        fixed.extend([hooks, git.join("config")]);
        // A worktree: a file says where its history is, and files there say where the rest is.
        if folder.join(".git").is_file() {
            fixed.push(folder.join(".git"));
            if let Ok(own) = crate::restore::git(&folder, &["rev-parse", "--absolute-git-dir"]) {
                let own = real(Path::new(&own));
                pinned.extend([git.join("worktrees"), own.clone()]);
                fixed.extend(["commondir", "gitdir", "config.worktree"].map(|name| own.join(name)));
            }
        }
    }
    pinned.sort();
    pinned.dedup();
    (pinned, fixed)
}

/// The sockets over which a program could ask one outside to act for it.
fn doors() -> Vec<PathBuf> {
    ["/run/docker.sock", "/var/run/docker.sock", "/run/podman", "/run/user", "/run/dbus", "/run/containerd", "/run/libvirt"].iter().map(|path| real(Path::new(path))).filter(|path| path.exists()).collect()
}

fn box_cage(data: &Path, project: &Path, script: &Path, network: bool) -> Cage {
    let project = real(project);
    let git = git_folder(&project);
    let mut write = vec![project.clone()];
    write.extend(git.iter().filter(|git| !git.starts_with(&project)).cloned());
    let home = dirs::home_dir().unwrap_or_default();
    let mut hidden: Vec<PathBuf> = cages::SECRET.iter().map(|path| real(&home.join(path))).filter(|path| path.exists()).collect();
    hidden.push(real(data));
    if network { hidden.extend(doors()); }
    // A project may itself be in one of these folders: it stays in sight.
    hidden.retain(|path| !project.starts_with(path) || *path == real(data));
    hidden.dedup();
    let (pinned, fixed) = guarded(&project);
    Cage { write, hidden, pinned, fixed, cwd: project, script: Some(real(script)), network, shared_temp: false }
}

/// A chosen wall for one command, with what must be tidied up after it.
struct Prepared {
    way: Way,
    data: PathBuf,
    project: PathBuf,
    network: bool,
    container: Option<(PathBuf, String)>,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        // Ending `docker run` leaves the container alive when the command was cut off.
        if let Some((program, name)) = self.container.take() {
            let mut cmd = std::process::Command::new(program);
            cmd.args(["rm", "--force", &name]);
            std::thread::spawn(move || one_shot::run_blocking(cmd, Limits { time: Duration::from_secs(30), keep: Keep::Ends(1024), stop: None }));
        }
    }
}

impl Prepared {
    fn new(way: &Way, data: &Path, project: &Path, network: bool) -> Self {
        let mut way = way.clone();
        let mut container = None;
        if let Way::Container { program, about, .. } = &mut way {
            about.name = format!("consilium-{}", uuid::Uuid::new_v4());
            container = Some((program.clone(), about.name.clone()));
        }
        Prepared { way, data: data.into(), project: project.into(), network, container }
    }

    fn line(&self, inner: &Line, script: &Path) -> Line {
        let cage = box_cage(&self.data, &self.project, script, self.network);
        match &self.way {
            Way::Bubblewrap(program) => cages::bubblewrap(program, &cage, inner),
            Way::Seatbelt(program) => cages::seatbelt(program, &cage, inner),
            Way::Container { program, about, shell } => cages::container(program, about, &cage, shell),
            Way::MicroVm { virtme, bwrap, kernel, emulate } => {
                let variables = [("PATH", crate::searchpath::joined().unwrap_or_default()), ("HOME", dirs::home_dir().unwrap_or_default().into_os_string())];
                cages::micro_vm(virtme, bwrap, &cage, inner, *emulate, kernel, &variables)
            }
            Way::Copy => inner.clone(),
        }
    }
}

tokio::task_local! {
    static CAGED: Arc<Prepared>;
}

/// The last step before a command box starts (`runcmd::run_script`): `cmd` as it is, or the same
/// command behind the wall chosen for it. `script` is the file that holds it.
pub fn dress(cmd: tokio::process::Command, script: &Path) -> tokio::process::Command {
    let Ok(prepared) = CAGED.try_with(Arc::clone) else { return cmd };
    if prepared.way == Way::Copy { return cmd; }
    let old = cmd.as_std();
    let inner: Line = (old.get_program().into(), old.get_args().map(OsString::from).collect());
    let (program, args) = prepared.line(&inner, script);
    let mut new = tokio::process::Command::new(program);
    new.args(args);
    if let Some(dir) = old.get_current_dir() { new.current_dir(dir); }
    for (name, value) in old.get_envs() { match value { Some(value) => new.env(name, value), None => new.env_remove(name) }; }
    // A container and a machine get no variables from here at all, and their programs need theirs.
    if matches!(prepared.way, Way::Bubblewrap(_) | Way::Seatbelt(_)) {
        for (name, _) in std::env::vars_os() { if cages::secret_variable(&name.to_string_lossy()) { new.env_remove(name); } }
    }
    new
}

// ---------------------------------------------------------------- the test of a wall

const PROBE: &str = "echo inside > made-inside\necho changed > \"$1\" 2>/dev/null\ncat \"$2\" 2>/dev/null\nexit 7\n";

/// Runs a harmless command behind `way` in a folder made for it. It holds when the command ran,
/// wrote in its folder, gave its own exit code back, and could neither write beside the folder nor
/// read a file that is meant to be hidden.
async fn probe(way: &Way, data: &Path) -> Result<(), String> {
    if *way == Way::Copy { return Ok(()); }
    let failed = |what: String| format!("It is here, but failed its test: {what}");
    // Beside the hidden data folder, not in it, and not in the temporary folder, which a cage has
    // of its own: a write there would prove nothing.
    let place = data.join("isolation").join(format!("test-{}", uuid::Uuid::new_v4()));
    let (project, scripts) = (place.join("project"), place.join("run"));
    let (beside, script) = (place.join("beside"), scripts.join("test.sh"));
    let made = std::fs::create_dir_all(&project).and_then(|()| std::fs::create_dir_all(&scripts)).and_then(|()| std::fs::write(&beside, "untouched"))
        .and_then(|()| std::fs::write(&script, PROBE.replace("$1", &beside.to_string_lossy()).replace("$2", &beside.to_string_lossy())));
    if let Err(error) = made { return Err(failed(error.to_string())); }
    let prepared = Arc::new(Prepared::new(way, data, &project, false));
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg(&script).current_dir(&project);
    let slow = matches!(way, Way::MicroVm { .. });
    let run = CAGED.scope(prepared, async { one_shot::run(dress(cmd, &script), None, Limits { time: Duration::from_secs(if slow { 240 } else { 60 }), keep: Keep::Ends(4096), stop: None }).await }).await;
    let answer = (|| {
        let done = run.map_err(|error| failed(error.to_string()))?;
        let said = || { let text = done.stderr.text(); crate::redact::scrub(text.lines().rfind(|line| !line.trim().is_empty()).unwrap_or("no message")) };
        if !project.join("made-inside").is_file() { return Err(failed(format!("the test command did not run ({})", said()))); }
        if std::fs::read_to_string(&beside).ok().as_deref() != Some("untouched") { return Err(failed("a command could write outside the project".into())); }
        if done.stdout.text().contains("untouched") { return Err(failed("a command could read Consilium's own files".into())); }
        if !matches!(done.end, one_shot::End::Exited(status) if status.code() == Some(7)) { return Err(failed("the result of a command does not come back".into())); }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&place);
    answer
}

/// What was found out about each rung since Consilium started, and for which settings.
type Tested = Vec<(Rung, Result<Way, String>)>;
struct Known {
    data: PathBuf,
    image: String,
    emulate: bool,
    tested: Tested,
}
static TESTED: LazyLock<Mutex<Option<Known>>> = LazyLock::new(Default::default);
/// One test at a time: a second one would only slow both.
static TESTING: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

fn known(data: &Path, settings: &Settings) -> Tested {
    TESTED.lock().unwrap_or_else(|error| error.into_inner()).as_ref()
        .filter(|known| known.data == data && known.image == settings.image && known.emulate == settings.emulate)
        .map(|known| known.tested.clone()).unwrap_or_default()
}

fn note(data: &Path, settings: &Settings, rung: Rung, result: &Result<Way, String>) {
    let mut tested = known(data, settings);
    tested.retain(|(other, _)| *other != rung);
    tested.push((rung, result.clone()));
    *TESTED.lock().unwrap_or_else(|error| error.into_inner()) = Some(Known { data: data.into(), image: settings.image.clone(), emulate: settings.emulate, tested });
}

/// Tests `rung` once and remembers the answer.
async fn test(data: &Path, settings: &Settings, rung: Rung) -> Result<Way, String> {
    let _one = TESTING.lock().await;
    if let Some((_, result)) = known(data, settings).into_iter().find(|(other, _)| *other == rung) { return result; }
    let asked = settings.clone();
    let found = tokio::task::spawn_blocking(move || ways(rung, &asked)).await.map_err(|error| error.to_string()).and_then(|found| found);
    let mut result = match &found { Ok(_) => Err("Nothing of this kind works here.".to_string()), Err(why) => Err(why.clone()) };
    for way in found.unwrap_or_default() {
        match probe(&way, data).await {
            Ok(()) => { result = Ok(way); break; }
            Err(why) => result = Err(why),
        }
    }
    note(data, settings, rung, &result);
    result
}

/// The strongest rung that holds and is not weaker than the person accepts.
async fn choose(data: &Path, settings: &Settings, project: &Path) -> Result<(Rung, Way), String> {
    let mut why = Vec::new();
    for rung in DOWN.into_iter().filter(|rung| *rung >= settings.floor) {
        if rung == Rung::Copy && !copies::possible(project) {
            why.push("A copy needs a project that is one Git repository.".to_string());
            continue;
        }
        match test(data, settings, rung).await {
            Ok(way) => return Ok((rung, way)),
            Err(reason) => why.push(reason),
        }
    }
    Err(format!("No isolation as strong as you ask for works here, so the command did not run. {}", why.last().cloned().unwrap_or_default()))
}

// ---------------------------------------------------------------- command boxes

/// Why a box cannot run behind a wall at all. These run on the computer itself, after the person
/// approved the exact command, and say so.
fn outside(block: &Block) -> Option<&'static str> {
    runcmd::needs_exact_approval(&block.code).then_some("it installs software or needs administrator rights")
}

/// Before a click runs a box on the computer itself although the person asked for a wall: what they
/// are asked first. The command's own words decide this, and an AI wrote them.
pub fn warning(engine: &Engine, conversation: &str, event_id: &str, index: usize) -> Option<String> {
    if !crate::features::is_on(&engine.data, BOXES) { return None; }
    let events = engine.store.load(conversation).ok()?;
    let event = events.iter().find(|event| event.id == event_id)?;
    let block = runcmd::fenced_blocks(&event.text).into_iter().nth(index)?;
    let why = outside(&block)?;
    let code: String = block.code.chars().take(1200).collect();
    let more = if code.len() < block.code.len() { "\n[It goes on. Read all of it in the chat first.]" } else { "" };
    Some(format!("Command box {} from {} cannot run behind a wall, because {why}. It would run directly on this computer.\n\n{code}{more}", index + 1, crate::prompt::label(&event.sender)))
}

/// One command box, ready to run where the ladder says.
pub struct Ready {
    prepared: Option<(Rung, Arc<Prepared>)>,
    copy: Option<copies::Open>,
    note: Option<String>,
}

/// Before a box is marked as started, so that one held back here can still be run later. Nobody
/// may be looking when auto-run took it, so the chat is told as well, once for each reason.
pub async fn prepare(engine: &Engine, conversation: &str, block: &Block, project: &Path) -> Result<Ready, String> {
    static TOLD: LazyLock<Mutex<std::collections::HashSet<(String, String)>>> = LazyLock::new(Default::default);
    let ready = ready(engine, block, project).await;
    if let Err(why) = &ready {
        if TOLD.lock().unwrap_or_else(|error| error.into_inner()).insert((conversation.into(), why.clone())) {
            let _ = engine.note(conversation, &format!("A command box waits: {why} The weakest kind you accept is set under Isolation in the Control Room."));
        }
    }
    ready
}

async fn ready(engine: &Engine, block: &Block, project: &Path) -> Result<Ready, String> {
    if !crate::features::is_on(&engine.data, BOXES) { return Ok(Ready { prepared: None, copy: None, note: None }); }
    if let Some(why) = outside(block) {
        return Ok(Ready { prepared: None, copy: None, note: Some(format!("[Isolation: none, because {why}.]")) });
    }
    let settings = settings(&engine.data)?;
    let (rung, way) = choose(&engine.data, &settings, project).await?;
    if matches!(way, Way::Container { shell: "sh", .. }) && runcmd::shell_for(&block.lang) == Some(Shell::Zsh) { return Err("The container image has no zsh.".into()); }
    let (data, folder) = (engine.data.clone(), project.to_path_buf());
    let copy = if rung == Rung::Copy { Some(tokio::task::spawn_blocking(move || copies::Open::new(&data, &folder)).await.map_err(|error| error.to_string())??) } else { None };
    let network = if settings.network { "It could use the network." } else { "It had no network." };
    let note = match rung {
        Rung::Copy => "[Isolation: a throwaway copy of the project, the weakest kind. The command could still reach other files and the network. Files that Git ignores were not in the copy, and new ones are not kept.]".to_string(),
        Rung::Sandbox => format!("[Isolation: {}. It could write only in the project folder and did not see the usual places for keys and sign-ins. {network}]", way.name()),
        Rung::Container => format!("[Isolation: {}. Only the project folder was inside, as {}. {network}]", way.name(), cages::WORK),
        Rung::Machine => format!("[Isolation: {}, with its own system kernel. It could write only in the project folder. {network}]", way.name()),
    };
    Ok(Ready { prepared: Some((rung, Arc::new(Prepared::new(&way, &engine.data, project, settings.network)))), copy, note: Some(note) })
}

impl Ready {
    /// Runs the box. `run` is given the folder to run it in.
    pub async fn run<F>(self, engine: &Engine, conversation: &str, agent: &str, project: &Path, run: impl FnOnce(PathBuf) -> F) -> Result<Outcome, String>
    where F: std::future::Future<Output = Result<Outcome, String>> {
        let Ready { prepared, copy, note } = self;
        let folder = copy.as_ref().map_or_else(|| project.to_path_buf(), |copy| copy.dir.clone());
        let mut outcome = match prepared {
            Some((_, prepared)) => CAGED.scope(prepared, run(folder)).await?,
            None => run(folder).await?,
        };
        let mut lines: Vec<String> = note.into_iter().collect();
        if let Some(copy) = copy {
            let (data, conversation, agent) = (engine.data.clone(), conversation.to_string(), agent.to_string());
            let kept = tokio::task::spawn_blocking(move || copy.close(&data, &conversation, &agent)).await.map_err(|error| error.to_string())?;
            lines.push(match kept {
                Ok(None) => "[It changed no file of the project.]".into(),
                Ok(Some(copy)) => format!("[It changed {} file(s) in the copy: {}. They are not in the project. The person can bring them in from Isolation in the Control Room.]", copy.files.len(), brief(&copy.files)),
                Err(why) => format!("[What it changed could not be kept: {why}]"),
            });
            engine.ui.signal("isolation/changed", &serde_json::json!({}));
        }
        if !lines.is_empty() {
            lines.push(std::mem::take(&mut outcome.output));
            outcome.output = lines.join("\n").trim_end().to_string();
        }
        Ok(outcome)
    }
}

fn brief(files: &[String]) -> String {
    let more = files.len().saturating_sub(6);
    files.iter().take(6).cloned().collect::<Vec<_>>().join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

// ---------------------------------------------------------------- the AIs' own programs

/// Folders of the home folder in which the AIs' programs and the usual tools keep their state.
const STATE: &[&str] = &[
    ".claude", ".claude.json", ".codex", ".gemini", ".antigravity", ".config/claude", ".config/antigravity", ".local/share/claude", ".local/state/claude", ".cache", ".npm", ".bun", ".cargo", ".rustup", ".gradle", ".m2", "go",
    ".local/share/pnpm", ".local/share/uv", "Library/Caches", "Library/Application Support/Antigravity", "Library/pnpm",
];

/// Inside those, what is run or obeyed outside the sandbox afterwards. An AI cannot change it.
const STARTED: &[&str] = &[".cargo/bin", ".cargo/env", ".cargo/config.toml", ".cargo/config", ".bun/bin", "go/bin"];

/// Whether this turn is to run behind a wall.
pub fn turns_on() -> bool {
    crate::live_runs::current().is_some_and(|run| crate::features::is_on(&run.data, TURNS))
}

fn turn_cage(data: &Path, dir: &Path) -> Cage {
    let dir = real(dir);
    let git = git_folder(&dir);
    let home = dirs::home_dir().unwrap_or_default();
    let mut write = vec![dir.clone(), real(&std::env::temp_dir()), real(&data.join("command-guard"))];
    write.extend(git.iter().filter(|git| !git.starts_with(&dir)).cloned());
    // Copies of a project share one build folder (`worktree::share_builds`).
    for above in dir.ancestors().take(3) {
        let shared = std::fs::read_to_string(above.join(".cargo").join("config.toml")).unwrap_or_default();
        write.extend(shared.lines().filter_map(|line| line.trim().strip_prefix("target-dir = \"")?.strip_suffix('"')).map(|path| real(Path::new(&path.replace("\\\\", "\\")))));
    }
    write.extend(STATE.iter().map(|path| real(&home.join(path))));
    write.retain(|path| path.exists());
    let (pinned, mut fixed) = guarded(&dir);
    // What the person's own terminal starts or obeys later.
    fixed.extend(STARTED.iter().map(|path| real(&home.join(path))));
    fixed.retain(|path| path.exists());
    Cage { write, hidden: doors(), pinned, fixed, cwd: dir, script: None, network: true, shared_temp: true }
}

/// The program of an AI's turn, behind the system's sandbox when the person has that on. The AI can
/// then write only in its project folder, its own state and the temporary folder. When this
/// computer has no such sandbox the turn does not start: nobody is told of a wall that is not there.
pub async fn around_turn(cmd: tokio::process::Command, access: crate::config::Access, dir: &Path) -> Result<tokio::process::Command, String> {
    use crate::config::Access;
    let Some(run) = crate::live_runs::current().filter(|_| turns_on() && matches!(access, Access::Edit | Access::Own | Access::Unrestricted)) else { return Ok(cmd) };
    let way = test(&run.data, &settings(&run.data)?, Rung::Sandbox).await
        .map_err(|why| format!("The AIs are to work behind the system's sandbox, and this computer has none that works. {why} Turn that off under Isolation in the Control Room to go on without it."))?;
    let old = cmd.as_std();
    let inner: Line = (old.get_program().into(), old.get_args().map(OsString::from).collect());
    let _ = std::fs::create_dir_all(run.data.join("command-guard"));
    let (data, folder) = (run.data.clone(), dir.to_path_buf());
    let cage = tokio::task::spawn_blocking(move || turn_cage(&data, &folder)).await.map_err(|error| error.to_string())?;
    let (program, args) = match &way {
        Way::Seatbelt(program) => cages::seatbelt(program, &cage, &inner),
        Way::Bubblewrap(program) => cages::bubblewrap(program, &cage, &inner),
        _ => return Err("the system's sandbox is not what was tested".into()),
    };
    let mut new = crate::agents::command(Path::new(&program));
    new.args(args).current_dir(dir).stdin(std::process::Stdio::piped());
    for (name, value) in old.get_envs() { match value { Some(value) => new.env(name, value), None => new.env_remove(name) }; }
    for name in ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DOCKER_HOST"] { new.env_remove(name); }
    Ok(new)
}

// ---------------------------------------------------------------- the panel

#[derive(Debug, Serialize)]
pub struct RungView {
    pub rung: Rung,
    /// `works`, `missing` or `untested`.
    pub state: &'static str,
    /// What it is here, or why it cannot be used.
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub settings: Settings,
    pub rungs: Vec<RungView>,
    /// The rung a command box of this conversation runs on. None: not known before a test, or none.
    pub used: Option<Rung>,
    pub copy_possible: bool,
    pub copies: Vec<Copy>,
    pub images: Vec<String>,
}

fn view(engine: &Engine, conversation: Option<&str>, images: bool) -> Result<View, String> {
    let settings = settings(&engine.data)?;
    let project = conversation.and_then(|id| crate::command_workspace(engine, id).ok());
    let copy_possible = project.as_deref().is_some_and(copies::possible);
    let tested = known(&engine.data, &settings);
    let state = |rung: Rung| tested.iter().find(|(other, _)| *other == rung).map(|(_, result)| result);
    let rungs: Vec<RungView> = DOWN.iter().map(|rung| match state(*rung) {
        _ if *rung == Rung::Copy => RungView { rung: Rung::Copy, state: if copy_possible || project.is_none() { "works" } else { "missing" }, detail: if copy_possible || project.is_none() { "Protects the project folder, and nothing else on the computer.".into() } else { "This conversation's folder is not one Git repository, so it cannot be copied.".into() } },
        Some(Ok(way)) => RungView { rung: *rung, state: "works", detail: way.name() },
        Some(Err(why)) => RungView { rung: *rung, state: "missing", detail: why.clone() },
        None => RungView { rung: *rung, state: "untested", detail: "Not tested yet since Consilium started.".into() },
    }).collect();
    // Down to the first that works. One that is not tested yet leaves it open.
    let mut used = None;
    for row in rungs.iter().filter(|row| row.rung >= settings.floor) {
        if row.state == "untested" { break; }
        if row.state == "works" { used = Some(row.rung); break; }
    }
    let images = if !images { Vec::new() } else {
        let mut all: Vec<String> = container_programs().iter().filter_map(|program| ask(program, &["images", "--format", "{{.Repository}}:{{.Tag}}"])).flat_map(|text| text.lines().map(str::to_string).collect::<Vec<_>>()).filter(|image| !image.contains("<none>")).collect();
        all.sort();
        all.dedup();
        all
    };
    Ok(View { settings, rungs, used, copy_possible, copies: copies::list(&engine.data), images })
}

#[tauri::command]
pub async fn isolation_view(state: tauri::State<'_, crate::AppState>, conversation: Option<String>) -> Result<View, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || view(&engine, conversation.as_deref(), true)).await
}

/// Tests every rung again.
#[tauri::command]
pub async fn isolation_check(state: tauri::State<'_, crate::AppState>) -> Result<(), String> {
    let engine = state.engine.clone();
    let settings = settings(&engine.data)?;
    *TESTED.lock().unwrap_or_else(|error| error.into_inner()) = None;
    for rung in DOWN {
        let _ = test(&engine.data, &settings, rung).await;
        engine.ui.signal("isolation/changed", &serde_json::json!({}));
    }
    Ok(())
}

#[tauri::command]
pub async fn isolation_save(state: tauri::State<'_, crate::AppState>, settings: Settings) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if settings.image.starts_with('-') || settings.image.chars().any(|c| c.is_whitespace() || c.is_control()) || settings.image.len() > 300 { return Err("That is not the name of an image.".into()); }
        let text = serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())?;
        crate::store::write_atomic(&settings_file(&engine.data), &text).map_err(|error| format!("couldn't save the isolation settings: {error}"))?;
        engine.ui.signal("isolation/changed", &serde_json::json!({}));
        Ok(())
    }).await
}

#[tauri::command]
pub async fn isolation_patch(state: tauri::State<'_, crate::AppState>, id: String) -> Result<String, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || copies::patch(&engine.data, &id)).await
}

/// The person's answer to what a command changed in its copy.
#[tauri::command]
pub async fn isolation_settle(state: tauri::State<'_, crate::AppState>, id: String, bring: bool) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if bring {
            let copy = copies::bring_in(&engine.data, &id)?;
            let _ = engine.note(&copy.conversation, &format!("Brought {} file(s) a command had changed in a copy into the project: {}.", copy.files.len(), brief(&copy.files)));
        } else {
            copies::discard(&engine.data, &id)?;
        }
        engine.ui.signal("isolation/changed", &serde_json::json!({}));
        Ok(())
    }).await
}

#[cfg(test)]
#[path = "isolation_tests.rs"]
mod tests;
