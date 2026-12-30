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

pub fn posix(tool: &Tool, options: &[&Opt], commands: &[&Opt]) -> String {
    let start = std::iter::once(&tool.program).chain(&tool.before).map(|word| sh_quoted(word)).collect::<Vec<_>>().join(" ");
    format!(r#"#!/bin/sh
# {name}: passes on only the options and commands that were chosen in Consilium.
# Write a value apart from its option, or after "=". Short options one by one.
options=' {options} '
commands=' {commands} '
first=yes
for word in "$@"; do
  case "$word" in
    --) break ;;
    -|-[0-9]*) ;;
    -*)
      case "$options" in
        *" ${{word%%=*}} "*) ;;
        *) echo "{name}: ${{word%%=*}} is not an option this wrapper passes on." >&2; exit 64 ;;
      esac ;;
    *)
      if [ "$first" = yes ] && [ "$commands" != '  ' ]; then
        case "$commands" in
          *" $word "*) ;;
          *) echo "{name}: $word is not a command this wrapper passes on." >&2; exit 64 ;;
        esac
      fi
      first=no ;;
  esac
done
if [ "$first" = yes ] && [ "$commands" != '  ' ]; then
  echo "{name}: say which command:$commands" >&2; exit 64
fi
exec {start} "$@"
"#, name = tool.id, options = words(options), commands = words(commands))
}

pub fn powershell(tool: &Tool, options: &[&Opt], commands: &[&Opt]) -> String {
    let list = |all: &[&Opt]| all.iter().flat_map(|known| &known.names).map(|name| ps_quoted(name)).collect::<Vec<_>>().join(", ");
    let before = tool.before.iter().map(|word| ps_quoted(word)).collect::<Vec<_>>().join(", ");
    format!(r#"# {name}: passes on only the options and commands that were chosen in Consilium.
# Write a value apart from its option, or after "=". Short options one by one.
$options = @({options})
$commands = @({commands})
$before = @({before})
$first = $true
foreach ($word in $args) {{
  $text = [string]$word
  if ($text -ceq '--') {{ break }}
  if ($text -match '^-[^0-9]') {{
    $name = $text.Split('=')[0]
    if ($options -cnotcontains $name) {{ [Console]::Error.WriteLine("{name}: $name is not an option this wrapper passes on."); exit 64 }}
  }} else {{
    if ($first -and $commands.Count -gt 0 -and $commands -cnotcontains $text) {{ [Console]::Error.WriteLine("{name}: $text is not a command this wrapper passes on."); exit 64 }}
    $first = $false
  }}
}}
if ($first -and $commands.Count -gt 0) {{ [Console]::Error.WriteLine("{name}: say which command: $commands"); exit 64 }}
& {program} @before @args
exit $LASTEXITCODE
"#, name = tool.id, options = list(options), commands = list(commands), program = ps_quoted(&tool.program))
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
    out.push_str(&format!("\nWrite a value apart from its option, and short options one by one. Read from {}{}. Every run still needs the human's approval like any other command.\n",
        tool.read_from, if tool.version.is_empty() { String::new() } else { format!(", version {}", tool.version) }));
    out
}
