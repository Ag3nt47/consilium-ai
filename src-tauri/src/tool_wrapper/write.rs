//! Writes the wrapper of a tool: a small script for each kind of shell that passes on only the
//! options and commands the person chose, and the skill that tells an AI how to call it.
//!
//! The scripts refuse, they do not repair. An option that was not chosen ends them before the tool
//! starts. They are a fence against mistakes. They are no prison: a value can still name any file,
//! so whoever approves a command still reads it.

use super::describe::{plain_name, Opt};
use super::Tool;

fn sh_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn ps_quoted(text: &str) -> String {
    // PowerShell also ends a string at the curly kinds of the same quote.
    let doubled: String = text.chars().flat_map(|c| if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') { vec![c, c] } else { vec![c] }).collect();
    format!("'{doubled}'")
}

/// The options and commands that were chosen, each checked for characters that a script would read.
pub fn chosen<'a>(tool: &'a Tool, allowed: &[String]) -> Result<(Vec<&'a Opt>, Vec<&'a Opt>), String> {
    if let Some(bad) = allowed.iter().find(|name| !plain_name(name) || !tool.described.options.iter().chain(&tool.described.commands).any(|known| known.names[0] == **name)) {
        return Err(format!("{bad} is not an option or a command that was found."));
    }
    let pick = |list: &'a [Opt]| list.iter().filter(|known| allowed.contains(&known.names[0])).collect::<Vec<_>>();
    let (options, commands) = (pick(&tool.described.options), pick(&tool.described.commands));
    if options.is_empty() && commands.is_empty() {
        return Err("Choose at least one option or command that the wrapper may pass on.".into());
    }
    Ok((options, commands))
}

fn words(list: &[&Opt]) -> String {
    list.iter().flat_map(|known| &known.names).map(String::as_str).collect::<Vec<_>>().join(" ")
}

// Only the native Git executable has this fixed prefix grammar. Never
// infer argument consumption from arbitrary help text or an option alias.
fn git_directory(tool: &Tool, options: &[&Opt]) -> bool {
    tool.before.is_empty()
        && matches!(tool.name.to_ascii_lowercase().as_str(), "git" | "git.exe")
        && std::path::Path::new(&tool.program).file_name().and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("git") || name.eq_ignore_ascii_case("git.exe"))
        && options.iter().any(|option| option.names[0] == "-C")
}

pub fn posix(tool: &Tool, options: &[&Opt], commands: &[&Opt]) -> String {
    let start = std::iter::once(&tool.program).chain(&tool.before).map(|word| sh_quoted(word)).collect::<Vec<_>>().join(" ");
    let id = &tool.id;
    let prefix = if git_directory(tool, options) { r#"if [ "$first" = "-C" ]; then
  case "${2-}" in ''|-*) echo "Expected a directory after -C." >&2; exit 64 ;; esac
  first=${3-}
fi
"# } else { "" };
    let gate = if commands.is_empty() { String::new() } else { format!(r#"first=${{1-}}
{prefix}case "$first" in
  ''|*' '*) echo "{id}: choose one command from:$commands" >&2; exit 64 ;;
esac
case "$commands" in
  *" $first "*) ;;
  *) echo "{id}: $first is not a command this wrapper passes on." >&2; exit 64 ;;
esac
"#) };
    let no_words = format!(r#"echo "{id}: $word could be a command, and none was chosen for this wrapper." >&2; exit 64"#);
    let (end, other) = if only_options(tool, commands) { (no_words.as_str(), no_words.as_str()) } else { ("break", "") };
    format!(r#"#!/bin/sh
# {id}: passes on only the options and commands that were chosen in Consilium.
# Write a value apart from its option, or after "=". Short options one by one.
# A negative number such as -5 counts as a value. What stands after "--" is no option.
options=' {options} '
commands=' {commands} '
{gate}for word in "$@"; do
  case "$word" in
    --) {end} ;;
    -|-[0-9]*) ;;
    -*)
      name=${{word%%=*}}
      case "$name" in *' '*) echo "{id}: $name is not one option." >&2; exit 64 ;; esac
      case "$options" in
        *" $name "*) ;;
        *) echo "{id}: $name is not an option this wrapper passes on." >&2; exit 64 ;;
      esac ;;
    *) {other} ;;
  esac
done
exec {start} "$@"
"#, options = words(options), commands = words(commands))
}

/// Whether the tool has commands and none was chosen, so that every word that is no option is refused.
fn only_options(tool: &Tool, commands: &[&Opt]) -> bool {
    commands.is_empty() && !tool.described.commands.is_empty()
}

pub fn powershell(tool: &Tool, options: &[&Opt], commands: &[&Opt]) -> String {
    let list = |all: &[&Opt]| all.iter().flat_map(|known| &known.names).map(|name| ps_quoted(name)).collect::<Vec<_>>().join(", ");
    let before = tool.before.iter().map(|word| ps_quoted(word)).collect::<Vec<_>>().join(", ");
    let id = &tool.id;
    let prefix = if git_directory(tool, options) { r#"if ([string]::Equals($first, '-C', [StringComparison]::Ordinal)) {
  if ($args.Count -lt 3 -or !([string]$args[1]) -or ([string]$args[1]).StartsWith('-')) { Refuse 'Expected a directory and command after -C.' }
  $first = [string]$args[2]
}
"# } else { "" };
    let gate = if commands.is_empty() { String::new() } else { format!(r#"$first = ''
if ($args.Count -gt 0) {{ $first = [string]$args[0] }}
{prefix}if ($commands -cnotcontains $first) {{ Refuse "choose one command from: $commands" }}
"#) };
    let other = if only_options(tool, commands) { "Refuse \"$text could be a command, and none was chosen for this wrapper.\"" } else { "" };
    let end = if only_options(tool, commands) { other } else { "break" };
    format!(r#"# {id}: passes on only the options and commands that were chosen in Consilium.
# Write a value apart from its option, or after "=". Short options one by one.
# A negative number such as -5 counts as a value.
function Refuse($why) {{ [Console]::Error.WriteLine('{id}: ' + $why); exit 64 }}
$options = @({options})
$commands = @({commands})
$before = @({before})
foreach ($word in $args) {{
  # A list such as a,b would reach the tool as several words, of which only the first was looked at.
  if ($word -isnot [string] -and $word -isnot [ValueType]) {{ Refuse 'write each word by itself, without commas between them.' }}
  # Older PowerShells hand such a word on in pieces.
  if ([string]$word -match '"|\s.*\\$') {{ Refuse 'a word with a double quote, or with a space and a backslash at its end, cannot be passed on whole.' }}
}}
{gate}foreach ($word in $args) {{
  $text = [string]$word
  if ($text -ceq '--') {{ {end} }}
  if ($text -match '^-[^0-9]') {{
    $name = $text.Split('=')[0]
    if ($options -cnotcontains $name) {{ Refuse "$name is not an option this wrapper passes on." }}
  }} elseif ($text -notmatch '^-') {{
    {other}
  }}
}}
& {program} @before @args
exit $LASTEXITCODE
"#, options = list(options), commands = list(commands), program = ps_quoted(&tool.program))
}

/// The skill: when to use it, how to call it, and what it passes on.
pub fn skill(tool: &Tool, options: &[&Opt], commands: &[&Opt], sh: &str, ps1: &str) -> String {
    let line = |known: &Opt| {
        let value = if known.value.is_empty() { String::new() } else { format!(" <{}>", known.value) };
        format!("- `{}{value}`{}\n", known.names.join(", "), if known.does.is_empty() { String::new() } else { format!(": {}", known.does) })
    };
    let mut out = format!("Use {} through its wrapper, which refuses options that were not chosen for it.\n\nIn a bash box:\n\n    sh \"{sh}\" <arguments>\n\nIn a powershell box:\n\n    & \"{ps1}\" <arguments>\n", tool.name);
    if !tool.described.usage.is_empty() {
        out.push_str(&format!("\nIts own usage line: {}\n", tool.described.usage));
    }
    for (title, list) in [("Commands", commands), ("Options", options)] {
        if !list.is_empty() {
            out.push_str(&format!("\n{title} it passes on:\n\n"));
            list.iter().for_each(|known| out.push_str(&line(known)));
        }
    }
    if !commands.is_empty() && git_directory(tool, options) {
        out.push_str("\nThe chosen Git command can follow one `-C <directory>` pair. Use a nonempty path that starts with a letter, a dot or a path separator.\n");
    } else if !commands.is_empty() {
        out.push_str("\nThe command is the first word, before any option.\n");
    } else if only_options(tool, commands) {
        out.push_str("\nIt passes on options only: a word that is no option is refused, because it could be a command.\n");
    }
    out.push_str(&format!("\nWrite a value apart from its option, and short options one by one. Read from {}{}. Every run still needs the human's approval like any other command.\n",
        tool.read_from, if tool.version.is_empty() { String::new() } else { format!(", version {}", tool.version) }));
    out
}
