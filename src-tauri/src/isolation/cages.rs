//! How a command is put behind each kind of wall: the exact command lines of bubblewrap, macOS's
//! `sandbox-exec`, a container program and a micro-VM. Nothing here runs anything.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Folders of the home folder that hold keys and sign-ins. A caged command does not see them.
pub const SECRET: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".password-store", ".netrc", ".npmrc", ".pypirc", ".git-credentials", ".pgpass", ".boto", ".s3cfg", ".terraform.d",
    ".config/gh", ".config/gcloud", ".config/git/credentials", ".config/op", ".config/hub", ".cargo/credentials.toml", ".cargo/credentials", ".gem/credentials", ".m2/settings.xml",
    ".claude", ".claude.json", ".codex", ".gemini", ".antigravity", ".config/google-chrome", ".config/chromium", ".mozilla", ".thunderbird", ".local/share/keyrings",
    "Library/Keychains", "Library/Cookies", "Library/Application Support/Google/Chrome", "Library/Application Support/Firefox", "Library/Messages", "Library/Mail",
];

/// What one caged command may reach.
#[derive(Debug, Clone, PartialEq)]
pub struct Cage {
    /// Folders it may write in, the working folder among them.
    pub write: Vec<PathBuf>,
    /// Folders and files it must not even see.
    pub hidden: Vec<PathBuf>,
    /// Folders inside `write` that may be written in but not moved away, or another could take the
    /// place of what is `fixed` below them. Outer ones first.
    pub pinned: Vec<PathBuf>,
    /// Places inside `write` that stay as they are: what Git would run later by itself.
    pub fixed: Vec<PathBuf>,
    pub cwd: PathBuf,
    /// The script to run, which lies outside of what it may write.
    pub script: Option<PathBuf>,
    pub network: bool,
    /// The computer's own temporary folder, instead of an empty one of its own.
    pub shared_temp: bool,
}

impl Cage {
    /// What is hidden inside a folder that can be written, as when the project is the home folder.
    /// It must be hidden after that folder is opened.
    fn hidden_within(&self) -> impl Iterator<Item = &PathBuf> {
        self.hidden.iter().filter(|hidden| self.write.iter().any(|folder| hidden.starts_with(folder)))
    }
}

/// A program and its arguments.
pub type Line = (OsString, Vec<OsString>);

/// Variables a caged command does not inherit: names that carry secrets, and the ways to the
/// desktop session, over which a program could ask one outside the cage to act for it.
pub fn secret_variable(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "APIKEY", "API_KEY", "ACCESS_KEY", "PRIVATE_KEY", "CREDENTIAL", "AUTH_SOCK", "SESSION_KEY"].iter().any(|part| name.contains(part))
        || name.ends_with("_KEY") || name.ends_with("_PAT")
        || ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "SSH_AGENT_PID", "GPG_AGENT_INFO", "DOCKER_HOST", "CONSILIUM_DATA"].contains(&name.as_str())
}

fn os(text: &str) -> OsString {
    text.into()
}

/// bubblewrap: a view of this computer that can only be read, with the project as the one place to
/// write. It has its own processes, and no network unless asked.
pub fn bubblewrap(program: &Path, cage: &Cage, inner: &Line) -> Line {
    let mut args: Vec<OsString> = ["--die-with-parent", "--new-session", "--unshare-all"].map(os).into();
    if cage.network { args.push(os("--share-net")); }
    args.extend(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"].map(os));
    if !cage.shared_temp { args.extend(["--tmpfs", "/tmp", "--tmpfs", "/var/tmp"].map(os)); }
    // The sockets of other programs live in /run. With the network its name server's file is there too.
    if !cage.network { args.extend(["--tmpfs", "/run"].map(os)); }
    let hide = |hidden: &PathBuf| if hidden.is_dir() { vec![os("--tmpfs"), hidden.into()] } else if hidden.exists() { vec![os("--ro-bind"), os("/dev/null"), hidden.into()] } else { Vec::new() };
    args.extend(cage.hidden.iter().flat_map(hide));
    // A mount cannot be renamed, so a pinned folder is mounted onto itself.
    for folder in cage.write.iter().chain(cage.pinned.iter().filter(|folder| folder.exists())) { args.extend([os("--bind"), folder.into(), folder.into()]); }
    args.extend(cage.hidden_within().flat_map(hide));
    for fixed in cage.fixed.iter().filter(|fixed| fixed.exists()) { args.extend([os("--ro-bind"), fixed.into(), fixed.into()]); }
    if let Some(script) = &cage.script { args.extend([os("--ro-bind"), script.into(), script.into()]); }
    args.extend([os("--chdir"), cage.cwd.as_os_str().into(), os("--"), inner.0.clone()]);
    args.extend(inner.1.iter().cloned());
    (program.into(), args)
}

fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}

/// The rules for macOS's own sandbox. The last rule that fits decides.
pub fn seatbelt_rules(cage: &Cage) -> String {
    let mut rules = String::from("(version 1)\n(allow default)\n(deny file-write*)\n");
    let list = |paths: &[PathBuf]| paths.iter().map(|path| format!(" ({} {})", if path.is_file() { "literal" } else { "subpath" }, quoted(path))).collect::<String>();
    rules.push_str("(allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/stdout\") (literal \"/dev/stderr\") (subpath \"/dev/fd\") (subpath \"/private/tmp\") (subpath \"/private/var/folders\"))\n");
    // The project comes after what is hidden: it may lie in a hidden folder and is seen all the same.
    if !cage.hidden.is_empty() { rules.push_str(&format!("(deny file-read* file-write*{})\n", list(&cage.hidden))); }
    if !cage.write.is_empty() { rules.push_str(&format!("(allow file-read* file-write*{})\n", list(&cage.write))); }
    let within: Vec<PathBuf> = cage.hidden_within().cloned().collect();
    if !within.is_empty() { rules.push_str(&format!("(deny file-read* file-write*{})\n", list(&within))); }
    // The folder itself, not what is in it.
    if !cage.pinned.is_empty() { rules.push_str(&format!("(deny file-write*{})\n", cage.pinned.iter().map(|path| format!(" (literal {})", quoted(path))).collect::<String>())); }
    if !cage.fixed.is_empty() { rules.push_str(&format!("(deny file-write*{})\n", list(&cage.fixed))); }
    if let Some(script) = &cage.script { rules.push_str(&format!("(allow file-read* (literal {}))\n", quoted(script))); }
    if !cage.network { rules.push_str("(deny network*)\n"); }
    rules
}

pub fn seatbelt(program: &Path, cage: &Cage, inner: &Line) -> Line {
    let mut args = vec![os("-p"), seatbelt_rules(cage).into(), inner.0.clone()];
    args.extend(inner.1.iter().cloned());
    (program.into(), args)
}

/// What a container is started with, beside the cage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Container {
    /// Already on this computer. `--pull never` keeps it so.
    pub image: String,
    pub name: String,
    /// `--user 1000:1000` and the like, so that new files belong to the person.
    pub user: Vec<String>,
    /// A runtime that gives the container a kernel of its own (Kata, krun).
    pub runtime: Option<String>,
}

/// A path as Docker's `--mount` wants it. A comma would end the field.
fn mount(from: &Path, to: &str, read_only: bool) -> OsString {
    format!("type=bind,\"src={}\",\"dst={to}\"{}", from.to_string_lossy().replace('"', "\"\""), if read_only { ",readonly" } else { "" }).into()
}

/// Where the project is in a container. Its path on this computer may not be possible there.
pub const WORK: &str = "/work";
pub const SCRIPT: &str = "/consilium-script";

/// Docker or Podman, with nothing but the project folder and the script inside. `shell` is the
/// program that reads the script there.
pub fn container(program: &Path, about: &Container, cage: &Cage, shell: &str) -> Line {
    let mut args: Vec<OsString> = ["run", "--rm", "--init", "--pull", "never", "--name", &about.name].map(os).into();
    if let Some(runtime) = &about.runtime { args.extend([os("--runtime"), runtime.into()]); }
    if !cage.network { args.extend(["--network", "none"].map(os)); }
    args.extend(["--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--pids-limit", "1024", "--memory", "4g"].map(os));
    args.extend(about.user.iter().map(OsString::from));
    args.extend(["--env", "HOME=/tmp"].map(os));
    args.extend([os("--mount"), mount(&cage.cwd, WORK, false)]);
    let inside = |path: &Path| path.strip_prefix(&cage.cwd).ok().filter(|rest| path.exists() && !rest.as_os_str().is_empty()).map(|rest| format!("{WORK}/{}", rest.to_string_lossy().replace('\\', "/")));
    for (pinned, to) in cage.pinned.iter().filter_map(|path| Some((path, inside(path)?))) { args.extend([os("--mount"), mount(pinned, &to, false)]); }
    for (hidden, to) in cage.hidden_within().filter_map(|path| Some((path, inside(path)?))) {
        args.extend([os("--mount"), if hidden.is_dir() { format!("type=tmpfs,\"dst={to}\"").into() } else { mount(Path::new("/dev/null"), &to, true) }]);
    }
    for (fixed, to) in cage.fixed.iter().filter_map(|path| Some((path, inside(path)?))) { args.extend([os("--mount"), mount(fixed, &to, true)]); }
    if let Some(script) = &cage.script { args.extend([os("--mount"), mount(script, SCRIPT, true)]); }
    args.extend(["--workdir", WORK, &about.image, shell, SCRIPT].map(os));
    (program.into(), args)
}

/// A virtual machine started for this one command by `virtme-run` (virtme-ng) and QEMU, with this
/// computer's own kernel, its files to read and the project to write. It is itself started inside
/// bubblewrap, so that what is hidden there is not shared with the machine either.
pub fn micro_vm(virtme: &Path, bwrap: &Path, cage: &Cage, inner: &Line, emulate: bool, kernel: &str, variables: &[(&str, OsString)]) -> Line {
    let text = |word: &OsString| format!("'{}'", word.to_string_lossy().replace('\'', r"'\''"));
    // The machine starts with an environment of its own, so the folders programs look for are named.
    let mut script = String::new();
    for (name, value) in variables { script.push_str(&format!("export {name}={}; ", text(value))); }
    script.push_str(&format!("cd {} && exec {}", text(&cage.cwd.as_os_str().into()), text(&inner.0)));
    for arg in &inner.1 { script.push(' '); script.push_str(&text(arg)); }
    let mut args: Vec<OsString> = vec![os("--kimg"), kernel.into(), os("--force-9p"), os("--memory"), os("2G"), os("--cpus"), os("2")];
    if emulate { args.push(os("--disable-kvm")); }
    if cage.network { args.extend(["--net", "user"].map(os)); }
    for folder in &cage.write { args.push(format!("--rwdir={}", folder.display()).into()); }
    // The machine puts an empty /tmp over this computer's, and the script may lie in there.
    if let Some(folder) = cage.script.as_deref().and_then(Path::parent) { args.push(format!("--rodir={}", folder.display()).into()); }
    args.extend([os("--script-sh"), script.into()]);
    // The machine program needs its own temporary folder and the virtualisation device. The
    // network rule is the machine's: without `--net` it has no network card at all.
    let (program, mut line) = bubblewrap(bwrap, &Cage { network: false, ..cage.clone() }, &(virtme.into(), args));
    let at = line.iter().position(|arg| arg == "--proc").unwrap_or(0);
    if !emulate { line.splice(at..at, ["--dev-bind", "/dev/kvm", "/dev/kvm"].map(os)); }
    if cage.network { line.insert(3, os("--share-net")); }
    (program, line)
}
