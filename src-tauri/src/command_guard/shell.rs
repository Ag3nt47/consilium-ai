//! Takes a command apart the way its shell would, without running any of it.
//!
//! The words come out with quotes, backslashes and known variables taken away, so that `r"m" -rf
//! "$HOME"` reads as what it does. What cannot be known before the command runs (the output of
//! another program, a variable nobody set) is not guessed: it is marked with `UNKNOWN`, and the
//! judge decides what that means where it stands.
//!
//! This is a reader for judging, not a shell. Where a line could be read in two ways it takes the
//! one in which more is executed.

use std::collections::HashMap;

/// Stands in a word for a part that nobody can know before the command runs.
pub const UNKNOWN: char = '\u{1}';
/// Stands for a `*` or `?` that is not quoted, so that a file whose name holds one is not a pattern.
pub const ANY: char = '\u{2}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Posix,
    Pwsh,
    Cmd,
}

/// One program and what it is given.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Simple {
    pub words: Vec<String>,
    /// Files the output goes into, replacing what was there.
    pub writes: Vec<String>,
    /// Text given on its input with `<<` or `<<<`.
    pub input: Option<String>,
    /// It reads what the command before it prints.
    pub piped: bool,
    /// Commands that run while its words are worked out: `$(..)`, backticks, `<(..)`.
    pub inner: Vec<String>,
    /// The line as it was written, for the person.
    pub written: String,
}

/// What variables hold while the script is read. Names are compared as the shell does.
pub type Vars = HashMap<String, String>;

struct Reader<'a> {
    chars: Vec<char>,
    at: usize,
    dialect: Dialect,
    vars: &'a mut Vars,
}

/// Reads the next command; `None` at the end. `vars` learns what the script sets on the way, so the
/// caller judges each command before asking for the next.
pub struct Script<'a> {
    reader: Reader<'a>,
    piped: bool,
}

impl<'a> Script<'a> {
    pub fn new(text: &str, dialect: Dialect, vars: &'a mut Vars) -> Self {
        let text = text.replace("\r\n", "\n");
        Script { reader: Reader { chars: text.chars().collect(), at: 0, dialect, vars }, piped: false }
    }

    pub fn vars(&mut self) -> &mut Vars {
        self.reader.vars
    }
}

impl Iterator for Script<'_> {
    type Item = Simple;

    fn next(&mut self) -> Option<Simple> {
        loop {
            if self.reader.at >= self.reader.chars.len() {
                return None;
            }
            let (command, pipes_on) = self.reader.simple(self.piped);
            self.piped = pipes_on;
            if !command.words.is_empty() || !command.writes.is_empty() || !command.inner.is_empty() {
                return Some(command);
            }
        }
    }
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Words that only say how the commands around them follow each other.
const JOINERS: &[&str] = &["if", "then", "else", "elif", "fi", "do", "done", "while", "until", "!", "time", "{", "}", "in", "esac", "try", "finally"];

impl Reader<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    /// One command, up to what ends it. The second value: whether its output goes to the next one.
    fn simple(&mut self, piped: bool) -> (Simple, bool) {
        let mut out = Simple { piped, ..Simple::default() };
        let start = self.at;
        let mut heredocs: Vec<(String, bool, bool)> = Vec::new();
        let mut pipes_on = false;
        let mut end = None;
        while let Some(c) = self.peek(0) {
            match c {
                '\n' => {
                    end = Some(self.at);
                    self.at += 1;
                    self.bodies(&mut heredocs, &mut out);
                    break;
                }
                ' ' | '\t' | '\r' => self.at += 1,
                '#' if self.dialect != Dialect::Cmd => {
                    while self.peek(0).is_some_and(|c| c != '\n') { self.at += 1; }
                }
                ';' if self.dialect != Dialect::Cmd => { end = Some(self.at); self.at += 1; break; }
                '&' if self.peek(1) == Some('>') && self.dialect == Dialect::Posix => self.at += 1,
                '&' if self.dialect == Dialect::Pwsh && out.words.is_empty() && self.peek(1) != Some('&') => self.at += 1,
                '|' | '&' => {
                    end = Some(self.at);
                    let double = self.peek(1) == Some(c);
                    pipes_on = c == '|' && !double;
                    self.at += if double || (c == '|' && self.peek(1) == Some('&')) { 2 } else { 1 };
                    break;
                }
                '(' | ')' => { self.at += 1; if !out.words.is_empty() && !out.words.last().is_some_and(String::is_empty) { end = Some(self.at - 1); break; } }
                '{' | '}' if self.dialect == Dialect::Pwsh => { end = Some(self.at); self.at += 1; break; }
                '>' | '<' => self.redirect(c, &mut out, &mut heredocs),
                _ => {
                    let first = self.at;
                    let word = self.word(&mut out.inner);
                    if self.at == first { self.at += 1; continue; }
                    // `2>` names the stream, not an argument.
                    if matches!(self.peek(0), Some('>' | '<')) && !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()) { continue; }
                    if out.words.is_empty() && self.assigns(first, &word) { continue; }
                    if out.words.is_empty() && (JOINERS.contains(&word.as_str()) || word.ends_with("()")) { continue; }
                    out.words.push(word);
                }
            }
        }
        if !heredocs.is_empty() && self.at >= self.chars.len() {
            self.bodies(&mut heredocs, &mut out);
        }
        let end = end.unwrap_or(self.at).min(self.chars.len());
        out.written = self.chars[start.min(end)..end].iter().collect::<String>().trim().to_string();
        (out, pipes_on)
    }

    /// `NAME=value` before a command, `$name = value` in PowerShell, `set NAME=value` in cmd.
    fn assigns(&mut self, first: usize, word: &str) -> bool {
        match self.dialect {
            Dialect::Posix => {
                let raw: String = self.chars[first..].iter().take_while(|c| is_name(**c)).collect();
                if raw.is_empty() || raw.starts_with(|c: char| c.is_ascii_digit()) || self.chars.get(first + raw.len()) != Some(&'=') { return false; }
                let value = word.split_once('=').map_or("", |(_, value)| value);
                self.vars.insert(raw, value.to_string());
                true
            }
            Dialect::Pwsh => {
                if self.chars.get(first) != Some(&'$') { return false; }
                let raw: String = self.chars[first + 1..self.at].iter().collect::<String>().to_ascii_lowercase();
                let mut look = self.at;
                while self.chars.get(look).is_some_and(|c| *c == ' ') { look += 1; }
                if self.chars.get(look) != Some(&'=') || self.chars.get(look + 1) == Some(&'=') { return false; }
                self.at = look + 1;
                while self.peek(0).is_some_and(|c| c == ' ') { self.at += 1; }
                let from = self.at;
                let value = self.word(&mut Vec::new());
                // A value that is more than one word is worked out by a command: read that as well.
                let mut rest = self.at;
                while self.chars.get(rest).is_some_and(|c| *c == ' ') { rest += 1; }
                let alone = self.chars.get(rest).is_none_or(|c| matches!(c, '\n' | ';' | '}' | '|'));
                let plain = alone && self.chars.get(from).is_some_and(|c| *c != '(' && *c != '@' && *c != '[');
                self.vars.insert(raw.trim_start_matches("env:").to_string(), if plain { value } else { UNKNOWN.to_string() });
                if !plain { self.at = from; }
                true
            }
            Dialect::Cmd => false,
        }
    }

    fn redirect(&mut self, c: char, out: &mut Simple, heredocs: &mut Vec<(String, bool, bool)>) {
        self.at += 1;
        if c == '<' {
            if self.peek(0) == Some('(') && self.dialect == Dialect::Posix {
                self.at += 1;
                let inner = self.until_closed('(', ')');
                out.inner.push(inner);
                out.words.push(UNKNOWN.to_string());
                return;
            }
            if self.peek(0) == Some('<') && self.dialect == Dialect::Posix {
                self.at += 1;
                if self.peek(0) == Some('<') {
                    self.at += 1;
                    self.blanks();
                    let text = self.word(&mut out.inner);
                    out.input = Some(text);
                    return;
                }
                let tabs = self.peek(0) == Some('-');
                if tabs { self.at += 1; }
                self.blanks();
                let from = self.at;
                let marker = self.word(&mut Vec::new());
                let literal = self.chars[from..self.at].iter().any(|c| matches!(c, '\'' | '"' | '\\'));
                heredocs.push((marker, literal, tabs));
                return;
            }
            self.blanks();
            self.word(&mut out.inner);
            return;
        }
        let append = self.peek(0) == Some('>');
        if append || self.peek(0) == Some('|') { self.at += 1; }
        if self.peek(0) == Some('(') && self.dialect == Dialect::Posix {
            self.at += 1;
            let inner = self.until_closed('(', ')');
            out.inner.push(inner);
            return;
        }
        if self.peek(0) == Some('&') {
            // `2>&1`: another stream, not a file.
            self.at += 1;
            while self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-') { self.at += 1; }
            return;
        }
        self.blanks();
        let file = self.word(&mut out.inner);
        if !file.is_empty() && !append { out.writes.push(file); }
    }

    fn blanks(&mut self) {
        while matches!(self.peek(0), Some(' ' | '\t')) { self.at += 1; }
    }

    /// The here-documents opened on the line that just ended.
    fn bodies(&mut self, heredocs: &mut Vec<(String, bool, bool)>, out: &mut Simple) {
        for (marker, literal, tabs) in heredocs.drain(..) {
            let mut body = String::new();
            while self.at < self.chars.len() {
                let line: String = self.chars[self.at..].iter().take_while(|c| **c != '\n').collect();
                self.at = (self.at + line.chars().count() + 1).min(self.chars.len() + 1);
                let line = if tabs { line.trim_start_matches('\t') } else { &line };
                if line == marker { break; }
                body.push_str(line);
                body.push('\n');
            }
            self.at = self.at.min(self.chars.len());
            if !literal {
                // The shell itself runs what stands in `$(..)` there, whoever reads the text.
                let mut reader = Reader { chars: body.chars().collect(), at: 0, dialect: self.dialect, vars: self.vars };
                while let Some(c) = reader.peek(0) {
                    match c {
                        '\\' => reader.at += 2,
                        // One inside another is found when this one is read.
                        '$' if reader.peek(1) == Some('(') => { reader.at += 2; out.inner.push(reader.until_closed('(', ')')); }
                        '`' => { reader.backticks(&mut out.inner); }
                        _ => reader.at += 1,
                    }
                }
            }
            out.input = Some(body);
        }
    }

    /// The text up to the bracket that closes the one just read, which is taken as well.
    fn until_closed(&mut self, open: char, close: char) -> String {
        let (from, mut depth, mut quote) = (self.at, 1, None);
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some('"') | None, '\\') if self.dialect == Dialect::Posix => self.at += 1,
                (Some(_), _) => {}
                (None, '\'' | '"') => quote = Some(c),
                (None, c) if c == open => depth += 1,
                (None, c) if c == close => {
                    depth -= 1;
                    if depth == 0 { return self.chars[from..self.at - 1].iter().collect(); }
                }
                _ => {}
            }
        }
        self.at = self.chars.len();
        self.chars[from.min(self.at)..].iter().collect()
    }

    fn variable(&self, name: &str) -> String {
        let found = if self.dialect == Dialect::Posix { self.vars.get(name).cloned() } else {
            let name = name.to_ascii_lowercase();
            self.vars.iter().find(|(key, _)| key.eq_ignore_ascii_case(&name)).map(|(_, value)| value.clone())
        };
        found.unwrap_or_else(|| UNKNOWN.to_string())
    }

    /// What a command in `$(..)` prints, where that is plain to see.
    fn printed(&self, command: &str) -> String {
        let command = command.trim();
        if command == "pwd" { return self.variable("PWD"); }
        if command.starts_with("mktemp") { return self.variable("TMPDIR") + "/mktemp"; }
        if let Some(text) = command.strip_prefix("echo ").or_else(|| command.strip_prefix("printf ")) {
            let text = text.trim();
            if !text.contains([';', '|', '&', '$', '`', '\n']) { return text.trim_matches(['\'', '"']).to_string(); }
        }
        UNKNOWN.to_string()
    }

    fn dollar(&mut self, inner: &mut Vec<String>) -> String {
        // At the character after `$`.
        match self.peek(0) {
            Some('(') => {
                self.at += 1;
                if self.peek(0) == Some('(') && self.dialect == Dialect::Posix {
                    self.until_closed('(', ')');
                    return UNKNOWN.to_string();
                }
                let command = self.until_closed('(', ')');
                let printed = self.printed(&command);
                inner.push(command);
                printed
            }
            Some('{') => {
                self.at += 1;
                let body = self.until_closed('{', '}');
                let name: String = body.trim_start_matches("env:").chars().take_while(|c| is_name(*c)).collect();
                let rest = &body.trim_start_matches("env:")[name.len()..];
                let value = self.variable(&name);
                // `${X:-/}`: what it is without a value; `${X:?}` stops the script without one.
                match rest.strip_prefix(":-").or_else(|| rest.strip_prefix('-')).or_else(|| rest.strip_prefix(":=")) {
                    Some(or) if value == UNKNOWN.to_string() => or.trim_matches(['\'', '"']).to_string(),
                    _ if rest.is_empty() => value,
                    _ if (rest.starts_with(":?") || rest.starts_with('?')) && !value.contains(UNKNOWN) => value,
                    _ if rest.starts_with(":?") || rest.starts_with('?') => format!("{UNKNOWN}?"),
                    _ => UNKNOWN.to_string(),
                }
            }
            Some('\'') if self.dialect == Dialect::Posix => {
                self.at += 1;
                self.coded()
            }
            Some(c) if is_name(c) => {
                let mut name = String::new();
                while let Some(c) = self.peek(0).filter(|c| is_name(*c)) { name.push(c); self.at += 1; }
                if self.dialect == Dialect::Pwsh && name.eq_ignore_ascii_case("env") && self.peek(0) == Some(':') {
                    self.at += 1;
                    name.clear();
                    while let Some(c) = self.peek(0).filter(|c| is_name(*c)) { name.push(c); self.at += 1; }
                }
                self.variable(&name)
            }
            Some('@' | '*' | '?' | '!' | '$' | '#') if self.dialect == Dialect::Posix => { self.at += 1; UNKNOWN.to_string() }
            _ => "$".into(),
        }
    }

    /// `$'\x72\155'`: letters written as numbers.
    fn coded(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek(0) {
            self.at += 1;
            match c {
                '\'' => break,
                '\\' => {
                    let Some(kind) = self.peek(0) else { break };
                    let (skip, radix, most) = match kind { 'x' => (1, 16, 2), 'u' => (1, 16, 4), '0'..='7' => (0, 8, 3), _ => (0, 0, 0) };
                    if radix == 0 {
                        self.at += 1;
                        out.push(match kind { 'n' => '\n', 't' => '\t', other => other });
                        continue;
                    }
                    self.at += skip;
                    let mut digits = String::new();
                    while digits.len() < most && self.peek(0).is_some_and(|c| c.is_digit(radix)) { digits.extend(self.peek(0)); self.at += 1; }
                    out.extend(u32::from_str_radix(&digits, radix).ok().and_then(char::from_u32));
                }
                c => out.push(c),
            }
        }
        out
    }

    fn word(&mut self, inner: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut started = false;
        while let Some(c) = self.peek(0) {
            match c {
                ' ' | '\t' | '\r' | '\n' | '|' | '&' | '>' | '<' => break,
                ';' if self.dialect != Dialect::Cmd => break,
                '(' | ')' => {
                    // `name() {` is a function; elsewhere a bracket starts a group of commands.
                    if c == '(' && started && self.peek(1) == Some(')') { self.at += 2; out.push_str("()"); }
                    break;
                }
                '{' | '}' if self.dialect == Dialect::Pwsh => break,
                '\'' if self.dialect != Dialect::Cmd => {
                    self.at += 1;
                    while let Some(c) = self.peek(0) { self.at += 1; if c == '\'' { break; } out.push(c); }
                }
                '"' => { self.at += 1; self.quoted(&mut out, inner); }
                '\\' if self.dialect == Dialect::Posix => {
                    self.at += 1;
                    if let Some(next) = self.peek(0) { self.at += 1; if next != '\n' { out.push(next); } }
                }
                '`' if self.dialect == Dialect::Pwsh => {
                    self.at += 1;
                    if let Some(next) = self.peek(0) { self.at += 1; if next != '\n' { out.push(next); } }
                }
                '^' if self.dialect == Dialect::Cmd => {
                    self.at += 1;
                    if let Some(next) = self.peek(0) { self.at += 1; if next != '\n' { out.push(next); } }
                }
                '`' if self.dialect == Dialect::Posix => out.push_str(&self.backticks(inner)),
                '$' if self.dialect != Dialect::Cmd => { self.at += 1; out.push_str(&self.dollar(inner)); }
                '%' if self.dialect == Dialect::Cmd => {
                    let name: String = self.chars[self.at + 1..].iter().take_while(|c| is_name(**c)).collect();
                    if !name.is_empty() && self.peek(name.len() + 1) == Some('%') {
                        self.at += name.len() + 2;
                        out.push_str(&self.variable(&name));
                    } else {
                        self.at += 1;
                        out.push('%');
                    }
                }
                '*' | '?' => { self.at += 1; out.push(ANY); }
                c => { self.at += 1; out.push(c); }
            }
            started = true;
        }
        out
    }

    fn backticks(&mut self, inner: &mut Vec<String>) -> String {
        self.at += 1;
        let from = self.at;
        while self.peek(0).is_some_and(|c| c != '`') { self.at += if self.peek(0) == Some('\\') { 2 } else { 1 }; }
        let end = self.at.min(self.chars.len());
        self.at = (end + 1).min(self.chars.len());
        let command: String = self.chars[from.min(end)..end].iter().collect();
        let printed = self.printed(&command);
        inner.push(command);
        printed
    }

    fn quoted(&mut self, out: &mut String, inner: &mut Vec<String>) {
        while let Some(c) = self.peek(0) {
            match c {
                '"' => { self.at += 1; return; }
                '\\' if self.dialect == Dialect::Posix => {
                    self.at += 1;
                    match self.peek(0) {
                        Some(next @ ('"' | '\\' | '$' | '`')) => { self.at += 1; out.push(next); }
                        Some('\n') => self.at += 1,
                        _ => out.push('\\'),
                    }
                }
                '`' if self.dialect == Dialect::Pwsh => { self.at += 1; if let Some(next) = self.peek(0) { self.at += 1; out.push(next); } }
                '`' if self.dialect == Dialect::Posix => out.push_str(&self.backticks(inner)),
                '$' if self.dialect != Dialect::Cmd => { self.at += 1; out.push_str(&self.dollar(inner)); }
                '%' if self.dialect == Dialect::Cmd => {
                    let name: String = self.chars[self.at + 1..].iter().take_while(|c| is_name(**c)).collect();
                    if !name.is_empty() && self.peek(name.len() + 1) == Some('%') { self.at += name.len() + 2; out.push_str(&self.variable(&name)); } else { self.at += 1; out.push('%'); }
                }
                c => { self.at += 1; out.push(c); }
            }
        }
    }
}

/// `a{b,c}` as the shell writes it out. At most 64 words; nothing is left out of a shorter list.
pub fn braces(word: &str) -> Vec<String> {
    let mut done = vec![word.to_string()];
    for _ in 0..4 {
        let mut next = Vec::new();
        for word in &done {
            let split = word.find('{').and_then(|open| word[open..].find('}').map(|close| (open, open + close))).filter(|(open, close)| word[*open..*close].contains(','));
            match split {
                Some((open, close)) => next.extend(word[open + 1..close].split(',').map(|part| format!("{}{part}{}", &word[..open], &word[close + 1..]))),
                None => next.push(word.clone()),
            }
            if next.len() > 64 { return next; }
        }
        if next == done { break; }
        done = next;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, dialect: Dialect) -> Vec<Vec<String>> {
        let mut vars = Vars::from([("HOME".to_string(), "/home/user".to_string()), ("USERPROFILE".into(), r"C:\Users\user".into())]);
        Script::new(text, dialect, &mut vars).map(|command| command.words).collect()
    }

    #[test]
    fn quotes_backslashes_and_known_variables_are_taken_away() {
        assert_eq!(read(r#"r"m" -r\f '/a b' "$HOME/x" ${HOME}"#, Dialect::Posix), [["rm", "-rf", "/a b", "/home/user/x", "/home/user"]]);
        assert_eq!(read(r"$'\x72\155' -rf /", Dialect::Posix), [["rm", "-rf", "/"]]);
        assert_eq!(read("D=/; X=$D; rm $X \"$NOBODY\"", Dialect::Posix), [vec!["rm".to_string(), "/".into(), UNKNOWN.to_string()]]);
        assert_eq!(read("rm ${NOBODY:-/etc}", Dialect::Posix), [["rm", "/etc"]]);
        assert_eq!(read(r"$t = 'C:\'; Remove-Item -Rec`urse $t $env:USERPROFILE", Dialect::Pwsh), [["Remove-Item", "-Recurse", r"C:\", r"C:\Users\user"]]);
        assert_eq!(read(r"r^d /s %USERPROFILE%", Dialect::Cmd), [["rd", "/s", r"C:\Users\user"]]);
    }

    #[test]
    fn commands_are_taken_apart_and_what_runs_inside_them_is_kept() {
        let mut vars = Vars::new();
        let all: Vec<Simple> = Script::new("cd a && ls | sh; (rm x)\necho $(rm y) `rm z` > out 2>&1 # rm n", Dialect::Posix, &mut vars).collect();
        let first: Vec<&str> = all.iter().map(|command| command.words[0].as_str()).collect();
        assert_eq!(first, ["cd", "ls", "sh", "rm", "echo"]);
        assert!(all[2].piped && !all[3].piped);
        assert_eq!((all[4].inner.clone(), all[4].writes.clone()), (vec!["rm y".to_string(), "rm z".into()], vec!["out".to_string()]));
        assert_eq!(all[3].written, "(rm x");
    }

    #[test]
    fn a_here_document_goes_to_the_command_that_reads_it() {
        let mut vars = Vars::new();
        let all: Vec<Simple> = Script::new("bash <<'EOF'\nrm a\nEOF\necho after\ncat <<X >f\n$(rm b)\nX", Dialect::Posix, &mut vars).collect();
        assert_eq!(all[0].input.as_deref(), Some("rm a\n"));
        assert_eq!(all[1].words, ["echo", "after"]);
        assert_eq!((all[2].inner.clone(), all[2].writes.clone()), (vec!["rm b".to_string()], vec!["f".to_string()]));
    }

    /// Whatever an AI writes, reading it ends and does not fail.
    #[test]
    fn broken_text_is_read_to_its_end() {
        let pieces = ["$(", "\"", "'", "`", "${", "<<", "<<<", "\\", "(", ")", "{", "}", "|", "&", ">", "<(", "$'", "\\x", "\n", "a", "=", "%", "^", "é", "$"];
        let mut seed = 7_u64;
        for _ in 0..4_000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            for dialect in [Dialect::Posix, Dialect::Pwsh, Dialect::Cmd] {
                let mut vars = Vars::new();
                assert!(Script::new(&text, dialect, &mut vars).take(500).count() < 500, "{text:?}");
            }
        }
    }

    #[test]
    fn lists_in_braces_are_written_out() {
        assert_eq!(braces("/{bin,etc}/x"), ["/bin/x", "/etc/x"]);
        assert_eq!(braces("{}"), ["{}"]);
    }
}
