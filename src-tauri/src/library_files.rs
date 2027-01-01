//! The files behind "Search project files and notes" (see `library`): which are read, how they are
//! cut into passages, and which passages hold the words of a question.
//!
//! A passage is a few whole lines, so that a result can say exactly where it stands: the file and
//! its first and last line. What is kept in memory of a file is where its passages are and how
//! often each word is in them, never the text itself. The text of a result is read from the file
//! again when it is shown, and left out when it is no longer the text that was found.
//!
//! Files that usually hold secrets are not opened, and what looks like a password or a key in any
//! other file is masked before its words are counted.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A larger file is data or generated, not something to quote from.
const MAX_FILE: u64 = 512 * 1024;
const MAX_FILES: usize = 20_000;
/// All files of one folder together.
const MAX_ALL: u64 = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 24;
/// A passage ends at a heading or an empty line once it is `ENOUGH` long, and anywhere at `MOST`.
const ENOUGH: usize = 500;
const MOST: usize = 1_200;
/// Build output, dependencies and tool caches.
const SKIP: &[&str] = &["node_modules", "target", "dist", "build", "out", "__pycache__", "venv", "vendor", "coverage"];
/// Text that nobody wrote and nobody quotes.
const NOT_WRITTEN: &[&str] = &["lock", "map", "svg", "min.js", "min.css", "log", "csv", "tsv", "ipynb"];

pub type Print = [u8; 8];

/// One passage of a file.
#[derive(Debug, PartialEq)]
pub struct Passage {
    /// Its first and last line, from 1.
    pub start: u32,
    pub end: u32,
    /// The headings above it in a note, or the nearest declaration in code.
    pub heading: String,
    /// Stands for its text whatever the spacing, so that the same passage in two places is known.
    pub print: Print,
    /// How often each word is in it, by the number `Folder::words` gives the word.
    words: Box<[(u32, u16)]>,
    length: u32,
}

/// What a Markdown note says about itself, as Obsidian reads it.
#[derive(Debug, Default, PartialEq, Clone)]
pub struct Note {
    pub tags: Vec<String>,
    /// The notes it links to, as written.
    pub links: Vec<String>,
}

#[derive(Debug)]
pub struct Filed {
    pub size: u64,
    pub modified: u64,
    pub print: Print,
    pub passages: Vec<Passage>,
    pub note: Option<Note>,
}

/// What was not read, so that a search never claims to have seen everything when it has not.
#[derive(Debug, Default, Clone, Copy, PartialEq, serde::Serialize)]
pub struct LeftOut {
    /// Too large, or generated.
    pub large: usize,
    /// Named like something that holds passwords or keys.
    pub private: usize,
    /// More files, or more text, than is kept for one folder.
    pub beyond: usize,
}

/// One folder as it was last read.
pub struct Folder {
    pub root: PathBuf,
    patterns: Vec<String>,
    pub files: BTreeMap<String, Arc<Filed>>,
    words: HashMap<String, u32>,
    pub left_out: LeftOut,
}

/// The first eight bytes of a hash.
pub fn print_of(text: &str) -> Print {
    let mut out = [0; 8];
    out.copy_from_slice(&Sha256::digest(text.as_bytes())[..8]);
    out
}

/// The same for two texts that differ only in their spacing and line ends.
pub fn loose_print(text: &str) -> Print {
    print_of(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Whether a file is named like one that holds passwords, keys or tokens.
pub fn private_name(name: &str) -> bool {
    let name = name.to_lowercase();
    let stem = name.split('.').next().unwrap_or_default();
    name.starts_with('.') || name.contains(".env")
        || [".pem", ".key", ".p12", ".pfx", ".kdbx", ".jks", ".keystore", ".ppk", ".asc", ".gpg", ".ovpn", ".tfstate", ".tfvars"].iter().any(|end| name.ends_with(end))
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", "credentials", "credential", "secrets", "secret", "passwords", "password", "passwd", "token", "tokens", "env"].contains(&stem)
}

fn written(name: &str) -> bool {
    let name = name.to_lowercase();
    !NOT_WRITTEN.iter().any(|end| name.ends_with(&format!(".{end}"))) && !name.starts_with("package-lock.")
}

/// `text` with secrets masked and every line still where it was, so that line numbers hold.
pub fn masked(text: &str) -> String {
    let mut inside = false;
    let lines: Vec<&str> = text.lines().map(|line| {
        let begins = line.contains("-----BEGIN ") && line.contains("PRIVATE KEY");
        let hidden = inside || begins;
        inside = hidden && !(line.contains("-----END ") && line.contains("PRIVATE KEY"));
        if hidden { "[REDACTED private key]" } else { line }
    }).collect();
    let whole = crate::redact::scrub(&lines.join("\n"));
    if whole.lines().count() == lines.len() {
        return whole;
    }
    lines.iter().map(|line| crate::redact::scrub(line)).collect::<Vec<_>>().join("\n")
}

/// The masked text of a file that is still a file of its own and not a link to somewhere else.
pub fn read(root: &Path, relative: &str) -> Option<String> {
    let path = root.join(relative);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    // Git still names the files of a folder that was replaced by a link to somewhere else.
    if !path.parent()?.canonicalize().ok()?.starts_with(root.canonicalize().ok()?) {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.iter().take(8_192).any(|byte| *byte == 0) {
        return None;
    }
    String::from_utf8(bytes).ok().map(|text| masked(text.trim_start_matches('\u{feff}')))
}

fn milliseconds(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as u64)
}

/// Every word of `text` in small letters. `readToChange` and `read_to_change` are found by the
/// whole name and by each of its words; a plural is found by its singular and the other way round.
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for name in text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|name| !name.is_empty()) {
        let mut parts: Vec<String> = Vec::new();
        for piece in name.split('_').filter(|piece| !piece.is_empty()) {
            let mut part = String::new();
            let mut lower_before = false;
            for letter in piece.chars() {
                if letter.is_uppercase() && lower_before {
                    parts.push(std::mem::take(&mut part));
                }
                lower_before = letter.is_lowercase() || letter.is_numeric();
                part.extend(letter.to_lowercase());
            }
            parts.push(part);
        }
        if parts.len() > 1 {
            out.push(parts.concat());
        }
        out.extend(parts.into_iter().map(singular));
    }
    out.retain(|word| word.len() <= 80);
    out
}

fn singular(word: String) -> String {
    if word.len() > 4 && word.ends_with("ies") {
        return format!("{}y", &word[..word.len() - 3]);
    }
    if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") && !word.ends_with("us") && !word.ends_with("is") {
        return word[..word.len() - 1].to_string();
    }
    word
}

/// Words that say nothing about what a question is about.
const COMMON: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "been", "but", "by", "can", "could", "did", "do", "doe", "does", "for", "from", "had", "ha", "have", "how", "i", "if", "in",
    "into", "is", "it", "its", "just", "let", "like", "make", "me", "my", "need", "no", "not", "now", "of", "on", "one", "or", "our", "please", "should", "so",
    "some", "tell", "than", "that", "the", "their", "them", "then", "there", "these", "they", "thi", "this", "to", "u", "us", "wa", "want", "was", "we", "were",
    "what", "when", "where", "which", "who", "why", "will", "with", "would", "you", "your",
];

/// Where each passage of `text` begins and ends (lines from 1), and the heading it stands under.
pub fn cut(text: &str, markdown: bool) -> Vec<(u32, u32, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<(u32, u32, String)> = Vec::new();
    // Headings in force: level and words.
    let mut above: Vec<(usize, String)> = Vec::new();
    let (mut from, mut size, mut fenced) = (0, 0, false);
    let mut heading = String::new();
    let mut close = |from: usize, to: usize, heading: &str| {
        let first = (from..to).find(|at| !lines[*at].trim().is_empty());
        let last = (from..to).rfind(|at| !lines[*at].trim().is_empty());
        if let (Some(first), Some(last)) = (first, last) {
            out.push((first as u32 + 1, last as u32 + 1, heading.to_string()));
        }
    };
    for (at, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if markdown && (trimmed.starts_with("```") || trimmed.starts_with("~~~")) {
            fenced = !fenced;
        }
        let level = trimmed.bytes().take_while(|byte| *byte == b'#').count();
        let title = (markdown && !fenced && (1..=6).contains(&level) && trimmed[level..].starts_with(' ')).then(|| trimmed[level..].trim().trim_end_matches('#').trim());
        let declares = !markdown && size >= ENOUGH / 2 && declaration(line).is_some();
        if title.is_some() || declares || (size >= ENOUGH && line.trim().is_empty() && !fenced) || size + line.len() > MOST && size > 0 {
            close(from, at, &heading);
            (from, size) = (at, 0);
            if markdown {
                heading = above.iter().map(|(_, words)| words.as_str()).collect::<Vec<_>>().join(" > ");
            }
        }
        if let Some(title) = title {
            above.retain(|(over, _)| *over < level);
            above.push((level, title.chars().take(120).collect()));
            heading = above.iter().map(|(_, words)| words.as_str()).collect::<Vec<_>>().join(" > ");
        } else if !markdown && (size == 0 || heading.is_empty()) {
            if let Some(name) = declaration(line) {
                heading = name;
            }
        }
        size += line.len() + 1;
    }
    close(from, lines.len(), &heading);
    out
}

/// The name a line of code gives to what follows, for the common languages. Only a line that is
/// not indented counts: it is what a reader would look for.
fn declaration(line: &str) -> Option<String> {
    if line.starts_with(char::is_whitespace) || line.is_empty() {
        return None;
    }
    let mut rest = line;
    loop {
        let (word, after) = rest.split_once(' ')?;
        let word = word.split('(').next().unwrap_or(word);
        match word {
            "pub" | "export" | "default" | "async" | "static" | "public" | "private" | "protected" | "final" | "abstract" | "unsafe" => rest = after,
            "fn" | "function" | "class" | "def" | "struct" | "enum" | "trait" | "impl" | "interface" | "type" | "const" | "mod" | "func" | "theorem" | "lemma" | "module" | "namespace" => {
                let name: String = after.trim_start().chars().take_while(|c| !matches!(c, '(' | '{' | '=' | ':' | ';')).take(80).collect();
                return (!name.trim().is_empty()).then(|| format!("{word} {}", name.trim()));
            }
            _ => return None,
        }
    }
}

/// The tags and links of a note: those of its front matter and those in its text, outside code.
pub fn note(text: &str) -> Note {
    let mut found = Note::default();
    let mut lines = text.lines().peekable();
    if lines.next_if(|line| line.trim_end() == "---").is_some() {
        let mut list = false;
        for line in lines.by_ref() {
            if line.trim_end() == "---" {
                break;
            }
            let (key, value) = line.split_once(':').map_or(("", line), |(key, value)| (key.trim(), value));
            if let Some(item) = line.trim_start().strip_prefix("- ").filter(|_| list) {
                found.tag(item);
            } else {
                list = matches!(key, "tags" | "tag");
                if list {
                    value.trim().trim_matches(['[', ']']).split([',', ' ']).for_each(|tag| found.tag(tag));
                }
            }
        }
    }
    let mut fenced = false;
    for line in lines {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some((_, after)) = rest.split_once("[[") {
            let Some((link, after)) = after.split_once("]]") else { break };
            let target = link.split(['|', '#', '^']).next().unwrap_or_default().trim();
            if !target.is_empty() && !found.links.iter().any(|one| one == target) {
                found.links.push(target.to_string());
            }
            rest = after;
        }
        let mut before = ' ';
        for (at, letter) in line.char_indices() {
            if letter == '#' && before.is_whitespace() {
                let tag: String = line[at + 1..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/')).collect();
                if tag.chars().any(|c| !c.is_numeric()) {
                    found.tag(&tag);
                }
            }
            before = letter;
        }
    }
    found
}

impl Note {
    fn tag(&mut self, raw: &str) {
        let tag = raw.trim().trim_matches(['"', '\'', '#', ' ']).to_lowercase();
        if !tag.is_empty() && !self.tags.contains(&tag) && self.tags.len() < 64 {
            self.tags.push(tag);
        }
    }

    /// Whether it has this tag or one below it: `project` is also `project/consilium`.
    pub fn has(&self, tag: &str) -> bool {
        self.tags.iter().any(|own| own == tag || own.strip_prefix(tag).is_some_and(|rest| rest.starts_with('/')))
    }
}

/// The name a link uses for a note: the last part of its path, without the ending, in small letters.
pub fn note_name(path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    last.strip_suffix(".md").unwrap_or(&last).to_string()
}

/// The files of a folder in a steady order, as paths from it with `/` between the parts.
fn list(root: &Path, left_out: &mut LeftOut) -> Vec<String> {
    let mut out = Vec::new();
    let mut folders = vec![(PathBuf::new(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let here = root.join(&folder);
        // In a Git project, what the project itself ignores is left out too.
        if here.join(".git").exists() {
            // A failed Git listing must not turn into a walk of ignored files.
            if let Ok(listed) = crate::restore::index_paths(&here) {
                let before = slashed(&folder);
                out.extend(listed.split(|byte| *byte == 0).filter_map(|bytes| std::str::from_utf8(bytes).ok())
                    .filter(|name| !name.is_empty() && !name.split('/').any(skipped)).map(|name| format!("{before}{name}")));
            } else {
                left_out.beyond += 1;
            }
            continue;
        }
        let Ok(read) = std::fs::read_dir(&here) else { continue };
        for entry in read.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && !skipped(&name) && depth < MAX_DEPTH {
                folders.push((folder.join(&name), depth + 1));
            } else if kind.is_file() {
                out.push(format!("{}{name}", slashed(&folder)));
            }
        }
        if out.len() > MAX_FILES * 4 {
            left_out.beyond += 1;
            break;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn slashed(folder: &Path) -> String {
    folder.iter().map(|part| format!("{}/", part.to_string_lossy())).collect()
}

fn skipped(name: &str) -> bool {
    SKIP.contains(&name) || (name.starts_with('.') && name != ".github")
}

impl Folder {
    /// A local edit to the exclusion list invalidates even a warm chat cache.
    pub fn rules_current(&self) -> bool {
        self.patterns == crate::project_ignore::patterns(&self.root)
    }


    /// Reads `root`, taking over from `before` every file that has not changed since. None when
    /// nothing has, or when the folder is not there.
    pub fn read(root: &Path, before: Option<&Folder>) -> Option<Folder> {
        if !root.is_dir() {
            return None;
        }
        let mut left_out = LeftOut::default();
        let patterns = crate::project_ignore::patterns(root);
        let before = before.filter(|old| old.patterns == patterns);
        let mut folder = Folder {
            patterns, root: root.to_path_buf(), files: BTreeMap::new(), words: before.map(|old| old.words.clone()).unwrap_or_default(), left_out,
        };
        // Compile once per scan. Never keep an older, more permissive index if
        // a large set of patterns exceeds the regular expression compiler limit.
        let Ok(excluded) = crate::project_ignore::index_filter(&folder.patterns) else {
            folder.left_out.beyond = 1;
            return Some(folder);
        };
        let (mut all, mut changed) = (0, before.is_none());
        for path in list(root, &mut left_out) {
            let name = path.rsplit('/').next().unwrap_or(&path);
            if private_name(name) {
                left_out.private += 1;
                continue;
            }
            if excluded.is_match(&path) {
                left_out.large += 1;
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(root.join(&path)) else { continue };
            if !meta.is_file() {
                continue;
            }
            if meta.len() > MAX_FILE || !written(name) {
                left_out.large += 1;
                continue;
            }
            if folder.files.len() >= MAX_FILES || all + meta.len() > MAX_ALL {
                left_out.beyond += 1;
                continue;
            }
            let (size, modified) = (meta.len(), milliseconds(&meta));
            let kept = before.and_then(|old| old.files.get(&path)).filter(|file| file.size == size && file.modified == modified).cloned();
            let filed = match kept {
                Some(file) => file,
                None => {
                    // A picture or a program is no text, and is no loss to a search of texts.
                    let Some(text) = self::read(root, &path) else { continue };
                    changed = true;
                    Arc::new(folder.file(&path, &text, size, modified))
                }
            };
            all += size;
            folder.files.insert(path, filed);
        }
        folder.left_out = left_out;
        (changed || before.is_some_and(|old| old.files.len() != folder.files.len() || old.left_out != left_out)).then_some(folder)
    }

    fn file(&mut self, path: &str, text: &str, size: u64, modified: u64) -> Filed {
        let markdown = [".md", ".markdown", ".mdx"].iter().any(|end| path.to_lowercase().ends_with(end));
        let lines: Vec<&str> = text.lines().collect();
        let named = words(path);
        let passages = cut(text, markdown).into_iter().map(|(start, end, heading)| {
            let own = lines[start as usize - 1..end as usize].join("\n");
            let mut counts: HashMap<u32, u16> = HashMap::new();
            // What a file and a section are called says what their passages are about.
            let all = words(&own);
            let length = all.len() as u32;
            for word in all.into_iter().chain(named.iter().cloned()).chain(words(&heading)) {
                let next = self.words.len() as u32;
                let count = counts.entry(*self.words.entry(word).or_insert(next)).or_default();
                *count = count.saturating_add(1);
            }
            let mut counts: Vec<(u32, u16)> = counts.into_iter().collect();
            counts.sort_unstable();
            Passage { start, end, heading, print: loose_print(&own), words: counts.into(), length }
        }).collect();
        Filed { size, modified, print: loose_print(text), passages, note: markdown.then(|| note(text)) }
    }

    pub fn passages(&self) -> usize {
        self.files.values().map(|file| file.passages.len()).sum()
    }

    /// The notes that link to the note at `path`.
    pub fn linked_from(&self, path: &str) -> Vec<&str> {
        let (name, whole) = (note_name(path), path.to_lowercase());
        let whole = whole.strip_suffix(".md").unwrap_or(&whole);
        self.files.iter().filter(|(other, file)| *other != path && file.note.as_ref().is_some_and(|note| note.links.iter().any(|link| {
            let link = link.to_lowercase();
            let link = link.strip_suffix(".md").unwrap_or(&link);
            link == name || link == whole
        }))).map(|(other, _)| other.as_str()).collect()
    }

    /// The passages that hold the words of `question`, best first (BM25). `share` is how much of
    /// what the question is about they hold: 1 is every word, and rare words count for more.
    pub fn find(&self, question: &Question, most: usize) -> Vec<Found> {
        let asked: Vec<Option<u32>> = question.words.iter().map(|word| self.words.get(word).copied()).collect();
        let fits: Vec<(&String, &Filed)> = self.files.iter().filter(|(path, file)| question.fits(path, file)).map(|(path, file)| (path, file.as_ref())).collect();
        let (mut count, mut length) = (0f32, 0f32);
        let mut holding = vec![0f32; asked.len()];
        let mut rows: Vec<(&String, usize, u32, Vec<u16>)> = Vec::new();
        for (path, file) in &fits {
            for (at, passage) in file.passages.iter().enumerate() {
                count += 1.0;
                length += passage.length as f32;
                let times: Vec<u16> = asked.iter().map(|word| word.and_then(|word| passage.words.binary_search_by_key(&word, |(id, _)| *id).ok()).map_or(0, |at| passage.words[at].1)).collect();
                for (held, times) in holding.iter_mut().zip(&times) {
                    *held += f32::from(*times > 0);
                }
                if asked.is_empty() || times.iter().any(|times| *times > 0) {
                    rows.push((path, at, passage.length, times));
                }
            }
        }
        let weight: Vec<f32> = holding.iter().map(|held| (1.0 + (count - held + 0.5) / (held + 0.5)).ln()).collect();
        let (whole, usual) = (weight.iter().sum::<f32>().max(f32::MIN_POSITIVE), (length / count.max(1.0)).max(1.0));
        let mut out: Vec<Found> = rows.into_iter().map(|(path, passage, length, times)| {
            let (mut score, mut share, mut held) = (0.0, 0.0, 0);
            for (times, weight) in times.iter().zip(&weight).filter(|(times, _)| **times > 0) {
                let times = f32::from(*times);
                score += weight * times * 2.2 / (times + 1.2 * (0.25 + 0.75 * length as f32 / usual));
                share += weight / whole;
                held += 1;
            }
            Found { path: path.clone(), passage, score, share, held }
        }).collect();
        out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.path.cmp(&b.path)).then(a.passage.cmp(&b.passage)));
        out.truncate(most);
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub path: String,
    pub passage: usize,
    pub score: f32,
    pub share: f32,
    /// How many of the question's words it holds.
    pub held: usize,
}

/// What is asked: words, and what narrows the search down (`tag:`, `path:`, "exact words").
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Question {
    pub words: Vec<String>,
    pub exact: Vec<String>,
    pub tags: Vec<String>,
    pub paths: Vec<String>,
    /// What a model is asked by meaning: the question without its narrowing words.
    pub plain: String,
}

impl Question {
    pub fn of(raw: &str) -> Self {
        let mut found = Question::default();
        let mut plain = Vec::new();
        for (at, part) in raw.split('"').enumerate() {
            // Between a first and a second mark, unless there is no second.
            if at % 2 == 1 && raw.matches('"').count() > at {
                if !part.trim().is_empty() {
                    found.exact.push(part.trim().to_lowercase());
                    plain.push(part.trim());
                }
                continue;
            }
            for word in part.split_whitespace() {
                let after = |name: &str| word.get(..name.len()).filter(|start| start.eq_ignore_ascii_case(name)).map(|_| word[name.len()..].to_lowercase()).filter(|rest| !rest.is_empty());
                if let Some(tag) = after("tag:").map(|tag| tag.trim_start_matches('#').to_string()).filter(|tag| !tag.is_empty()) {
                    found.tags.push(tag);
                } else if let Some(path) = after("path:") {
                    found.paths.push(path.replace('\\', "/"));
                } else {
                    plain.push(word);
                }
            }
        }
        found.plain = plain.join(" ");
        let all: HashSet<String> = words(&found.plain).into_iter().collect();
        let (told, common): (Vec<String>, Vec<String>) = all.into_iter().partition(|word| !COMMON.contains(&word.as_str()));
        found.words = if told.is_empty() { common } else { told };
        found.words.sort_unstable();
        found.words.truncate(40);
        found
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.tags.is_empty() && self.paths.is_empty()
    }

    fn fits(&self, path: &str, file: &Filed) -> bool {
        let lower = path.to_lowercase();
        self.paths.iter().all(|part| lower.contains(part))
            && self.tags.iter().all(|tag| file.note.as_ref().is_some_and(|note| note.has(tag)))
    }

    /// Whether `text` holds each exact phrase, whatever its spacing.
    pub fn holds(&self, text: &str) -> bool {
        if self.exact.is_empty() {
            return true;
        }
        let text = text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        self.exact.iter().all(|phrase| text.contains(&phrase.split_whitespace().collect::<Vec<_>>().join(" ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn best(folder: &Folder, question: &str) -> Vec<(String, u32)> {
        folder.find(&Question::of(question), 9).into_iter().map(|found| (found.path.clone(), folder.files[&found.path].passages[found.passage].start)).collect()
    }

    #[test]
    fn a_passage_is_whole_lines_under_its_headings() {
        let text = "# Garden\nintro\n\n## Watering\nEvery second day.\n```\n# not a heading\n```\n\n## Soil\nClay.\n";
        assert_eq!(cut(text, true), [(1, 2, "Garden".into()), (4, 8, "Garden > Watering".into()), (10, 11, "Garden > Soil".into())]);
        let long: String = (0..100).map(|n| format!("line {n} of a long file with some words in it\n")).collect();
        let parts = cut(&long, false);
        assert!(parts.len() > 3);
        assert_eq!((parts[0].0, parts.last().unwrap().1), (1, 100));
        assert!(parts.windows(2).all(|pair| pair[1].0 == pair[0].1 + 1), "no line is lost: {parts:?}");
        assert!(cut("\n \n", false).is_empty());
        let code = "use x;\n\npub async fn read_to_change(path: &Path) -> bool {\n    true\n}\n";
        assert_eq!(cut(code, false)[0].2, "fn read_to_change");
    }

    #[test]
    fn a_name_is_found_whole_and_by_its_parts() {
        assert_eq!(words("readToChange(files) HTTPServer x_y"), ["readtochange", "read", "to", "change", "file", "httpserver", "xy", "x", "y"]);
        assert_eq!(words("Stories pass this"), ["story", "pass", "this"]);
    }

    #[test]
    fn the_file_that_holds_the_rare_words_comes_first_and_the_line_is_right() {
        let data = temp("library-find");
        write(&data.0, "src/saved.rs", "fn other() {}\n\n/// Reads a damaged ledger and keeps it aside.\nfn keep_aside() {}\n");
        write(&data.0, "notes/plan.md", "# Plan\nWe read the file and the file again.\n");
        write(&data.0, "a/b.txt", "nothing of the kind\n");
        let folder = Folder::read(&data.0, None).unwrap();
        assert_eq!(best(&folder, "where is the damaged ledger kept?")[0], ("src/saved.rs".into(), 1));
        assert_eq!(best(&folder, "keepAside")[0].0, "src/saved.rs");
        assert_eq!(best(&folder, "plan")[0].0, "notes/plan.md");
        assert!(best(&folder, "zebra").is_empty());
        assert_eq!(best(&folder, "file path:notes").len(), 1);
        let full = &folder.find(&Question::of("damaged ledger"), 1)[0];
        assert!(full.share > 0.99 && full.held == 2);
        let half = &folder.find(&Question::of("damaged zebra"), 1)[0];
        assert!(half.share < 0.6 && half.held == 1);
    }

    #[test]
    fn secrets_are_neither_read_nor_found() {
        let data = temp("library-private");
        let key = format!("ghp_{}", "A1b2".repeat(10));
        for name in [".env", "prod.env", "id_rsa", "server.pem", "credentials.json", "secrets.yaml", ".npmrc"] {
            write(&data.0, name, "swordfish");
        }
        write(&data.0, "node_modules/x/index.js", "swordfish");
        let block = format!("-----BEGIN {0}-----\nswordfish\n-----END {0}-----", "RSA PRIVATE KEY");
        write(&data.0, "deploy.md", &format!("one\n{block}\ntoken {key} here\nafter"));
        let folder = Folder::read(&data.0, None).unwrap();
        assert_eq!(folder.files.keys().collect::<Vec<_>>(), ["deploy.md"]);
        assert_eq!(folder.left_out.private, 7);
        assert!(best(&folder, "swordfish").is_empty() && best(&folder, &key).is_empty());
        let shown = read(&data.0, "deploy.md").unwrap();
        assert!(!shown.contains(&key) && !shown.contains("swordfish"));
        assert_eq!(shown.lines().nth(5), Some("after"), "the lines are still where they were");
    }

    #[test]
    fn only_what_changed_is_read_again() {
        let data = temp("library-again");
        write(&data.0, "a.md", "apples");
        write(&data.0, "b.md", "pears");
        let first = Folder::read(&data.0, None).unwrap();
        assert!(Folder::read(&data.0, Some(&first)).is_none(), "nothing changed");
        write(&data.0, "b.md", "pears and plums");
        std::fs::remove_file(data.0.join("a.md")).unwrap();
        write(&data.0, "c.md", "cherries");
        let second = Folder::read(&data.0, Some(&first)).unwrap();
        assert_eq!(best(&second, "plum").len(), 1);
        assert!(best(&second, "apple").is_empty() && best(&second, "cherry").len() == 1);
        let third = Folder::read(&data.0, Some(&second));
        assert!(third.is_none());
        assert!(Folder::read(&data.0.join("gone"), None).is_none());
    }

    #[test]
    fn git_projects_leave_out_what_they_ignore() {
        let data = temp("library-git");
        write(&data.0, "app/.gitignore", "private-notes/\n");
        write(&data.0, "app/private-notes/x.md", "tulip");
        write(&data.0, "app/néw file.md", "tulip");
        crate::restore::git(&data.0.join("app"), &["init", "-q"]).unwrap();
        let folder = Folder::read(&data.0, None).unwrap();
        assert_eq!(best(&folder, "tulip"), [("app/néw file.md".to_string(), 1)]);
    }

    #[test]
    fn project_rules_apply_before_indexing_with_and_without_git() {
        for git in [false, true] {
            let data = temp(if git { "library-rules-git" } else { "library-rules" });
            if git {
                crate::restore::git(&data.0, &["init", "-q"]).unwrap();
                write(&data.0, ".gitattributes", "made.md linguist-generated\n");
                write(&data.0, "made.md", "exclude");
                crate::restore::git(&data.0, &["add", "made.md"]).unwrap();
            }
            write(&data.0, ".consilium/ignore", "/data/\n*.dump\nsrc/**/skip?.rs\ncache/\n");
            for path in ["data/one.md", "notes/two.dump", "src/skip1.rs", "src/lib/skip2.rs", "a/cache/out.md", "go.sum"] {
                write(&data.0, path, "exclude");
            }
            for path in ["a/data/one.md", "src/skip11.rs", "cache.md"] {
                write(&data.0, path, "cobalt");
            }
            let first = Folder::read(&data.0, None).unwrap();
            assert!(best(&first, "exclude").is_empty(), "{:?}", first.files.keys());
            assert_eq!(best(&first, "cobalt").len(), 3);
            assert!(first.rules_current());
            write(&data.0, ".consilium/ignore", "*.md\n*.rs\n*.dump\n!go.sum\n");
            assert!(!first.rules_current());
            let next = Folder::read(&data.0, Some(&first)).unwrap();
            assert!(best(&next, "cobalt").is_empty());
            assert_eq!(next.files.keys().collect::<Vec<_>>(), ["go.sum"]);
        }
    }

    #[test]
    fn a_note_is_read_as_obsidian_reads_it() {
        let text = "---\ntags: [Garden, \"home/yard\"]\nother: x\n---\nSee [[Soil#Clay|the soil]] and [[Tools/Spade]]. #Spring 2 #2 not#this\n```\n#code [[No]]\n```\n";
        let found = note(text);
        assert_eq!(found, Note { tags: vec!["garden".into(), "home/yard".into(), "spring".into()], links: vec!["Soil".into(), "Tools/Spade".into()] });
        assert!(found.has("home") && found.has("home/yard") && !found.has("hom"));
        assert_eq!(note("---\ntags:\n  - one\n  - two\nx: y\n---\n").tags, ["one", "two"]);

        let data = temp("library-vault");
        write(&data.0, "Garden.md", text);
        write(&data.0, "Soil.md", "Clay soil holds water. #ground");
        write(&data.0, "Tools/Spade.md", "A spade for the soil.");
        let folder = Folder::read(&data.0, None).unwrap();
        assert_eq!(folder.linked_from("Soil.md"), ["Garden.md"]);
        assert_eq!(folder.linked_from("Tools/Spade.md"), ["Garden.md"]);
        assert!(folder.linked_from("Garden.md").is_empty());
        assert_eq!(best(&folder, "soil tag:ground"), [("Soil.md".to_string(), 1)]);
        assert_eq!(best(&folder, "tag:garden"), [("Garden.md".to_string(), 1)], "a tag alone lists its notes");
    }

    #[test]
    fn a_question_is_taken_apart() {
        let asked = Question::of("What does the \"exact words\" test do? tag:#Home path:Notes\\2026");
        assert_eq!((asked.exact.clone(), asked.tags.clone(), asked.paths.clone()), (vec!["exact words".into()], vec!["home".into()], vec!["notes/2026".into()]));
        assert_eq!(asked.words, ["exact", "test", "word"]);
        assert!(asked.holds("The EXACT\n  words stand") && !asked.holds("exact other words"));
        assert_eq!(Question::of("what is it").words, ["is", "it", "what"], "only common words are better than none");
        assert!(Question::of("  ").is_empty());
        assert_eq!(Question::of("an odd\" mark").exact, Vec::<String>::new());
        assert_eq!(loose_print("a  b\r\nc"), loose_print("a b c"));
    }
}
