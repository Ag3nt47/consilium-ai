//! Asks a language's own program whether a file parses, for the languages that have one: shell,
//! Go, PHP and Ruby. None of them runs the file. One that is not installed is not asked, and an
//! answer that names no line is taken for no answer: a wrong alarm costs the AIs a round.
//! scripts/syntax-programs.mjs does the same on the command line.

use crate::one_shot::{self, End, Limits};
use regex::Regex;
use std::path::Path;
use std::time::Duration;

const QUICK: Duration = Duration::from_secs(20);

struct Program {
    name: &'static str,
    args: &'static [&'static str],
    /// `line` and `why` in what it says.
    says: &'static str,
}

fn program(kind: &str, text: &str) -> Option<Program> {
    Some(match kind {
        "sh" | "bash" => {
            let first = text.lines().next().unwrap_or_default();
            if first.starts_with("#!") && ["zsh", "fish", "ksh", "csh", "tcsh"].iter().any(|other| first.contains(other)) { return None; }
            // Extended patterns are allowed, because a script may switch them on further down.
            // The bash of macOS is 3.2 and calls newer syntax an error.
            if std::env::consts::OS == "macos" && [";;&", ";&", "|&", "&>>", "coproc "].iter().any(|new| text.contains(new)) { return None; }
            Program { name: "bash", args: &["-O", "extglob", "-n", "--"], says: r"line (?P<line>\d+): (?P<why>syntax error.*|unexpected EOF.*)" }
        }
        "go" => Program { name: "gofmt", args: &["-e", "-l", "--"], says: r":(?P<line>\d+):\d+: (?P<why>.+)" },
        "php" => Program { name: "php", args: &["-n", "-l"], says: r"Parse error: +(?P<why>.+) in .+ on line (?P<line>\d+)" },
        "rb" => Program { name: "ruby", args: &["--disable=gems", "-c"], says: r":(?P<line>\d+): (?P<why>.*(?:syntax error|unexpected|expected|unterminated).*)" },
        _ => return None,
    })
}

/// Whether a file of this kind is one a program here could read.
pub fn reads(kind: &str) -> bool { program(kind, "").is_some() }

/// The line and what is wrong there; None when it parses, or when nothing could tell.
/// `file` is a name inside `folder`, which holds nothing but copies.
pub fn fault(kind: &str, text: &str, folder: &Path, file: &str) -> Option<(usize, String)> {
    let program = program(kind, text)?;
    let name = format!("{}{}", program.name, std::env::consts::EXE_SUFFIX);
    let place = crate::searchpath::dirs().into_iter()
        // There, bash.exe only starts Linux, which may not be installed and takes long.
        .filter(|dir| !(program.name == "bash" && std::env::consts::OS == "windows" && ["system32", "windowsapps"].iter().any(|end| dir.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase().ends_with(end))))
        .map(|dir| dir.join(&name)).find(|place| place.is_file())?;
    let mut command = std::process::Command::new(place);
    command.current_dir(folder).args(program.args).arg(format!("./{file}")).env("LC_ALL", "C");
    for loads in ["RUBYOPT", "RUBYLIB", "BASH_ENV", "ENV", "PHPRC"] { command.env_remove(loads); }
    let out = one_shot::run_blocking(command, Limits { time: QUICK, keep: one_shot::ANSWER, stop: None }).ok()?;
    match out.end {
        End::Exited(status) if !status.success() => {}
        _ => return None,
    }
    let said = format!("{}\n{}", out.stderr.text(), String::from_utf8_lossy(&out.stdout.into_bytes()));
    let found = Regex::new(program.says).ok()?.captures(&said)?;
    Some((found["line"].parse().ok()?, format!("{} says: {}", program.name, found["why"].trim())))
}

#[cfg(test)]
#[path = "syntax_programs_tests.rs"]
mod tests;
