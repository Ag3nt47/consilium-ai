//! What a command line tool takes, read from its help text or from the source that defines it.
//!
//! Neither is a contract. A help text says what its author wrote there, so an option it leaves out
//! is not found, and that is said beside the wrapper.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const MAX_OPTIONS: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Opt {
    /// Every way to write it, such as `-o` and `--output`.
    pub names: Vec<String>,
    /// What its value is called, when it takes one.
    pub value: String,
    pub does: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Described {
    pub usage: String,
    pub options: Vec<Opt>,
    pub commands: Vec<Opt>,
}

fn pattern(text: &'static str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

/// A name a wrapper can hold without any quoting question.
pub fn plain_name(name: &str) -> bool {
    let rest = name.trim_start_matches('-');
    name.len() <= 60 && name.len() - rest.len() <= 2 && rest.starts_with(|c: char| c.is_ascii_alphanumeric()) && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(200).collect()
}

/// Reads the help of a tool.
pub fn help(text: &str) -> Described {
    static OPTION: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s{0,12}(-{1,2}[A-Za-z0-9?][^\s,=\[<]*(?:(?:,\s*|\s+\|\s+|\s+or\s+|/|\s+)-{1,2}[A-Za-z0-9][^\s,=\[<]*)*)(.*)$"));
    static NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"-{1,2}[A-Za-z0-9][A-Za-z0-9_.:-]*"));
    static VALUE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:\[?=|\s)\s*(<[^>]+>|\[[^\]]+\]|\{[^}]+\}|[A-Z][A-Z0-9_|:-]*|[a-z][a-z0-9_-]*)(?:\]|\.\.\.)*(?:\s{2,}|\s*$)"));
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s{1,8}([a-z][a-z0-9:_-]*)(?:,\s*[a-z][a-z0-9:_-]*)*(?:\s{2,}|\s+-\s+|\t)(\S.*)$"));
    let mut out = Described::default();
    let mut in_commands = false;
    let mut last: Option<(bool, usize)> = None;
    for line in text.lines() {
        // Colours and bold are for a terminal.
        let line = line.replace('\t', "    ");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            last = None;
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let lower = trimmed.to_ascii_lowercase();
        if out.usage.is_empty() && lower.starts_with("usage") {
            out.usage = tidy(trimmed[5..].trim_start_matches(':'));
            continue;
        }
        if indent <= 2 && trimmed.ends_with(':') && !trimmed.starts_with('-') {
            in_commands = lower.contains("command") || lower.contains("subcommand");
            last = None;
            if out.usage.is_empty() && lower == "synopsis:" { continue }
            continue;
        }
        // Git and a few others put a sentence in front of a group of commands, and Cobra a bare title.
        if indent == 0 && lower.contains("commands") && !trimmed.starts_with('-') {
            in_commands = true;
            continue;
        }
        if let Some(found) = OPTION.captures(&line).filter(|_| out.options.len() < MAX_OPTIONS) {
            let names: Vec<String> = NAME.find_iter(&found[1]).map(|name| name.as_str().trim_end_matches(['.', ':']).to_string()).filter(|name| plain_name(name)).collect();
            if !names.is_empty() {
                let rest = &found[2];
                let value = VALUE.captures(rest).map(|value| value[1].trim_matches(['<', '>', '[', ']', '=']).to_string()).unwrap_or_default();
                let does = rest.trim_start().split_once("  ").filter(|_| !value.is_empty()).map_or_else(|| if value.is_empty() { rest.trim() } else { "" }, |(_, does)| does);
                if !out.options.iter().any(|known| known.names.iter().any(|name| names.contains(name))) {
                    out.options.push(Opt { names, value: value.chars().take(40).collect(), does: tidy(does) });
                    last = Some((true, indent));
                } else {
                    last = None;
                }
                continue;
            }
        }
        if in_commands {
            if let Some(found) = COMMAND.captures(&line).filter(|_| out.commands.len() < MAX_OPTIONS && last.is_none_or(|(option, at)| option || indent <= at)) {
                if !out.commands.iter().any(|known| known.names[0] == found[1]) {
                    out.commands.push(Opt { names: vec![found[1].to_string()], value: String::new(), does: tidy(&found[2]) });
                }
                last = Some((false, indent));
                continue;
            }
        }
        // A line further in goes on with what the line before it said.
        if let Some((option, at)) = last.filter(|(_, at)| indent > *at) {
            let list = if option { &mut out.options } else { &mut out.commands };
            if let Some(entry) = list.last_mut() {
                entry.does = tidy(&format!("{} {trimmed}", entry.does));
            }
            last = Some((option, at));
        }
    }
    // Git and others name some options only in their usage: `[-v | --version] [-C <path>]`.
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| pattern(r"\[(-{1,2}[A-Za-z][\w-]*(?:\s*\|\s*-{1,2}[A-Za-z][\w-]*)*)(?:\[?[= ]?\s*<([^>]+)>\]?)?\]"));
    let usage: String = text.lines().skip_while(|line| !line.trim().to_ascii_lowercase().starts_with("usage")).take_while(|line| !line.trim().is_empty()).collect::<Vec<_>>().join(" ");
    for found in BRACKET.captures_iter(&usage) {
        let names: Vec<String> = found[1].split('|').map(|name| name.trim().to_string()).filter(|name| plain_name(name)).collect();
        if !names.is_empty() && out.options.len() < MAX_OPTIONS && !out.options.iter().any(|known| known.names.iter().any(|name| names.contains(name))) {
            out.options.push(Opt { names, value: found.get(2).map_or("", |value| value.as_str()).chars().take(40).collect(), does: String::new() });
        }
    }
    out
}

/// Reads the options a program defines in its own source. Nothing of it is run.
pub fn source(text: &str) -> Vec<Opt> {
    static COMMANDER: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\.(?:option|requiredOption)\(\s*['"`]([^'"`]+)['"`]\s*(?:,\s*['"`]([^'"`]*)['"`])?"#));
    static ARGPARSE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?s)(?:add_argument|click\.option|typer\.Option|parser\.add_option)\(([^()]*(?:\([^()]*\)[^()]*)*)\)"#));
    static QUOTED_FLAG: LazyLock<Regex> = LazyLock::new(|| pattern(r#"['"](--?[A-Za-z0-9][\w-]*)(?:/--[\w-]+)?['"]"#));
    static HELP: LazyLock<Regex> = LazyLock::new(|| pattern(r#"help\s*=\s*\(?\s*[frb]?(?:"([^"]*)"|'([^']*)')"#));
    static GO: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\b(?:flag|flags|fs|pflag)\.(String|Bool|Int|Int64|Uint|Float64|Duration)(?:Var)?P?\(\s*(?:&[\w.]+\s*,\s*)?"([\w-]+)"\s*,\s*[^,\n]+,\s*"([^"]*)""#));
    static CLAP: LazyLock<Regex> = LazyLock::new(|| pattern(r#"((?:[ \t]*///[^\n]*\n)*)[ \t]*#\[(?:arg|clap)\(([^\]]*\blong\b[^\]]*)\)\]\s*(?:pub\s+)?([a-z_]\w*)\s*:\s*([\w<>: ]+)"#));
    static YARGS: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\.option\(\s*['"]([\w-]+)['"]\s*,\s*\{([^}]*)\}"#));
    let mut out: Vec<Opt> = Vec::new();
    let mut add = |names: Vec<String>, value: &str, does: &str| {
        if !names.is_empty() && names.iter().all(|name| plain_name(name)) && out.len() < MAX_OPTIONS && !out.iter().any(|known| known.names.iter().any(|name| names.contains(name))) {
            out.push(Opt { names, value: value.to_string(), does: tidy(does) });
        }
    };
    for found in YARGS.captures_iter(text) {
        let field = |name: &str| Regex::new(&format!(r#"\b{name}\s*:\s*['"]([^'"]*)['"]"#)).ok().and_then(|field| Some(field.captures(&found[2])?[1].to_string())).unwrap_or_default();
        let alias = field("alias");
        let names = std::iter::once(format!("--{}", &found[1])).chain((!alias.is_empty()).then(|| if alias.len() == 1 { format!("-{alias}") } else { format!("--{alias}") })).collect();
        let kind = field("type");
        add(names, if kind == "boolean" { "" } else { "value" }, &field("describe"));
    }
    // Before Commander's: `click.option(` holds `.option(` too.
    for found in ARGPARSE.captures_iter(text) {
        let names: Vec<String> = QUOTED_FLAG.captures_iter(&found[1]).map(|name| name[1].to_string()).collect();
        let flag = ["store_true", "store_false", "is_flag=True", "is_flag = True", "action=\"count\"", "action='count'"].iter().any(|mark| found[1].contains(mark));
        let does = HELP.captures(&found[1]).and_then(|help| help.get(1).or(help.get(2)).map(|help| help.as_str().to_string())).unwrap_or_default();
        add(names, if flag { "" } else { "value" }, &does);
    }
    for found in COMMANDER.captures_iter(text).filter(|found| found[1].starts_with('-')) {
        let value = found[1].split_once(['<', '[']).map_or("", |(_, value)| value.trim_end_matches(['>', ']', '.']));
        add(found[1].split([',', '|', ' ']).filter(|part| part.starts_with('-')).map(str::to_string).collect(), value, found.get(2).map_or("", |does| does.as_str()));
    }
    for found in GO.captures_iter(text) {
        add(vec![format!("-{}", &found[2]), format!("--{}", &found[2])], if &found[1] == "Bool" { "" } else { "value" }, &found[3]);
    }
    for found in CLAP.captures_iter(text) {
        let given = |name: &str| Regex::new(&format!(r#"\b{name}\s*=\s*['"]([\w-]+)['"]"#)).ok().and_then(|field| Some(field.captures(&found[2])?[1].to_string()));
        let mut names = vec![format!("--{}", given("long").unwrap_or_else(|| found[3].replace('_', "-")))];
        if let Some(short) = given("short").or_else(|| found[2].split(',').any(|part| part.trim() == "short").then(|| found[3][..1].to_string())) {
            names.insert(0, format!("-{short}"));
        }
        let does: String = found[1].lines().map(|line| line.trim().trim_start_matches('/').trim()).collect::<Vec<_>>().join(" ");
        add(names, if found[4].trim() == "bool" { "" } else { "value" }, &does);
    }
    out
}
