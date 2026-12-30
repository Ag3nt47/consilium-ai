//! Speculative decoding for the local models that a llama.cpp launcher starts.
//!
//! The server guesses a few words ahead and lets the model check them in one go. A wrong guess is
//! thrown away, so the answer is the one the model would give anyway; whether it comes sooner
//! depends on the model, the text and the computer, which is why the panel can measure it.
//!
//! There are two ways to guess: from the text so far, which needs nothing more, or with a small
//! second model of the same family, which needs memory. llama.cpp has renamed its options more than
//! once, so what a server offers is read from its own `--help`, and the setting is handed over in
//! the environment variables that text names. The person's launcher is not changed, and what it says
//! itself comes first.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::localpower::Launcher;
use crate::one_shot::{self, Keep, Limits};

pub const SWITCH: &str = "speculation";
/// How far ahead a second model guesses, when the person has not said.
const AHEAD: u32 = 8;
const GUESS_FROM_TEXT: [&str; 3] = ["ngram-simple", "ngram-map-k", "ngram-mod"];

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    #[default]
    Off,
    Text,
    Model,
}

/// What one server program offers, from its own help text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Offers {
    /// The kinds of guessing it lists; empty for a server from before it had them.
    kinds: Vec<String>,
    kind_variable: String,
    model_variable: String,
    ahead_variable: String,
    /// It can spread one model over several computers' memory (its own remote protocol).
    pub remote: bool,
}

impl Offers {
    fn read(help: &str) -> Self {
        let options = options(help);
        let find = |names: &[&str]| options.iter().find(|option| !option.text.contains("argument has been removed") && names.iter().any(|name| option.names.contains(name)));
        let variable = |names: &[&str]| find(names).map(|option| option.variable.clone()).unwrap_or_default();
        let kinds = find(&["--spec-type"]).map(|option| option.value.split([',', '|', '[', ']', '{', '}']).map(str::trim).filter(|kind| !kind.is_empty()).map(str::to_string).collect()).unwrap_or_default();
        Offers {
            kinds, kind_variable: variable(&["--spec-type"]), model_variable: variable(&["--model-draft", "-md", "--spec-draft-model"]),
            ahead_variable: variable(&["--spec-draft-n-max", "--draft-max", "--draft-n"]), remote: find(&["--rpc"]).is_some(),
        }
    }

    fn text(&self) -> Option<&'static str> {
        GUESS_FROM_TEXT.into_iter().find(|kind| !self.kind_variable.is_empty() && self.kinds.iter().any(|own| own == kind))
    }

    fn model(&self) -> bool {
        !self.model_variable.is_empty()
    }

    /// The setting in this server's own variables.
    fn variables(&self, choice: &Choice) -> Vec<(String, String)> {
        let mut out = Vec::new();
        match choice.way {
            Way::Off => {}
            Way::Text => out.extend(self.text().map(|kind| (self.kind_variable.clone(), kind.to_string()))),
            Way::Model if self.model() => {
                if self.kinds.iter().any(|kind| kind == "draft-simple") {
                    out.push((self.kind_variable.clone(), "draft-simple".into()));
                }
                out.push((self.model_variable.clone(), choice.draft.to_string_lossy().into_owned()));
                if !self.ahead_variable.is_empty() {
                    out.push((self.ahead_variable.clone(), choice.ahead.clamp(1, 64).to_string()));
                }
            }
            Way::Model => {}
        }
        out
    }
}

struct Opt<'a> {
    names: Vec<&'a str>,
    value: String,
    variable: String,
    text: String,
}

/// The options of a help text. An option starts at the edge of the line; what is said about it is
/// set in, and may end in `(env: NAME)`.
fn options(help: &str) -> Vec<Opt<'_>> {
    let mut found: Vec<Opt> = Vec::new();
    for line in help.lines() {
        if line.starts_with('-') && !line.starts_with("-----") {
            let mut names = Vec::new();
            let mut rest = line;
            while let Some(name) = rest.split([' ', ',']).next().filter(|name| name.starts_with('-') && name.len() > 1) {
                names.push(name);
                rest = rest[name.len()..].trim_start_matches([',', ' ']);
            }
            // The value stands one space after the last name, the description after a wide gap.
            let last = names.last().copied().unwrap_or_default();
            let after = line.rfind(last).map(|at| &line[at + last.len()..]).unwrap_or_default();
            let value = if after.starts_with("  ") { String::new() } else { after.trim_start().split("  ").next().unwrap_or_default().trim().to_string() };
            found.push(Opt { names, value, variable: String::new(), text: rest.into() });
        } else if let Some(option) = found.last_mut().filter(|_| line.starts_with(' ')) {
            option.text.push(' ');
            option.text.push_str(line.trim());
        }
        if let Some(option) = found.last_mut() {
            if let Some(name) = line.split_once("(env: ").and_then(|(_, rest)| rest.split_once(')')).map(|(name, _)| name) {
                option.variable = name.trim().into();
            }
        }
    }
    found
}

/// What a launcher script starts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Script {
    server: PathBuf,
    model: PathBuf,
    /// It already sets speculative decoding, and what a script says wins over a variable.
    own: bool,
}

/// Reads a short launcher script. Names it sets itself (`MODEL=…`) and the home folder are filled in.
fn read_script(text: &str, home: &str) -> Option<Script> {
    let mut names: HashMap<&str, String> = HashMap::from([("HOME", home.to_string()), ("USERPROFILE", home.to_string())]);
    let fill = |word: &str, names: &HashMap<&str, String>| names.iter().fold(word.trim_matches(['"', '\'']).replace("~/", &format!("{home}/")), |word, (name, value)| {
        word.replace(&format!("${{{name}}}"), value).replace(&format!("${name}"), value).replace(&format!("%{name}%"), value)
    });
    let mut words: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with('#') && !line.to_ascii_lowercase().starts_with("rem ")) {
        let line = line.strip_prefix("export ").or_else(|| line.strip_prefix("set ")).unwrap_or(line);
        if let Some((name, value)) = line.split_once('=').filter(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            let value = fill(value, &names);
            names.insert(name, value);
            continue;
        }
        let mut quote = None;
        let mut word = String::new();
        for c in line.chars().chain([' ']) {
            match quote {
                Some(open) if c == open => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                None if c.is_whitespace() => {
                    if !word.is_empty() && word != "\\" { words.push(fill(&word, &names)); }
                    word.clear();
                }
                _ => word.push(c),
            }
        }
    }
    let server = words.iter().position(|word| Path::new(&word.replace('\\', "/")).file_stem().is_some_and(|name| name.to_string_lossy().starts_with("llama-server")))?;
    let after = &words[server..];
    let model = after.iter().position(|word| word == "-m" || word == "--model").and_then(|at| after.get(at + 1)).map(PathBuf::from).unwrap_or_default();
    let own = after.iter().any(|word| word.starts_with("--spec-") || word.starts_with("--draft") || matches!(word.as_str(), "-md" | "--model-draft"));
    Some(Script { server: words[server].clone().into(), model, own })
}

fn script_of(launcher: &Path) -> Option<Script> {
    if std::fs::metadata(launcher).ok()?.len() > 16 * 1024 {
        return None;
    }
    let home = dirs::home_dir().unwrap_or_default().to_string_lossy().into_owned();
    let mut script = read_script(&std::fs::read_to_string(launcher).ok()?, &home)?;
    if script.server.components().count() == 1 {
        let name = script.server.file_stem()?.to_string_lossy().into_owned();
        script.server = crate::local_health::installed(&name)?;
    }
    script.server.is_file().then_some(script)
}

/// A program or model file as it is now, to notice another one in its place.
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let about = std::fs::metadata(path).ok()?;
    Some((about.len(), about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64))
}

type Asked = HashMap<PathBuf, ((u64, u64), Offers)>;
static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

/// What `server` offers, from its help text. It is asked once for each version of the program.
fn offers(server: &Path) -> Result<Offers, String> {
    let now = stamp(server).ok_or("the server program is not there")?;
    let known = |asked: &Asked| asked.get(server).filter(|(then, _)| *then == now).map(|(_, offers)| offers.clone());
    if let Some(offers) = ASKED.lock().unwrap_or_else(|error| error.into_inner()).as_ref().and_then(known) {
        return Ok(offers);
    }
    let mut cmd = std::process::Command::new(server);
    cmd.arg("--help");
    let done = one_shot::run_blocking(cmd, Limits { time: Duration::from_secs(20), keep: Keep::Whole(4 * 1024 * 1024), stop: None }).map_err(|error| format!("{} could not be started: {error}", server.display()))?;
    let help = format!("{}\n{}", done.stdout.text(), done.stderr.text());
    if !help.contains("--model") {
        return Err(format!("{} did not say what it can do", server.display()));
    }
    let offers = Offers::read(&help);
    ASKED.lock().unwrap_or_else(|error| error.into_inner()).get_or_insert_with(HashMap::new).insert(server.into(), (now, offers.clone()));
    Ok(offers)
}

/// The parts of a model file's head that decide whether it can guess for another one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Head {
    pub name: String,
    pub family: String,
    /// Which words it knows, as a print of all of them in their order.
    #[serde(skip)]
    words: Vec<u64>,
    #[serde(skip)]
    tokenizer: String,
    /// The first and the last mark of a text, and whether the model file has them added to one.
    #[serde(skip)]
    marks: [(Option<bool>, Option<u64>); 2],
}

/// Reads the head of a GGUF file. Every length in it is checked: the file may be anything.
fn read_head(path: &Path) -> Result<Head, String> {
    use sha2::Digest;
    const TEXT: u64 = 1024 * 1024;
    struct Reader(BufReader<std::fs::File>, bool);
    impl Reader {
        fn bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
            let mut bytes = [0; N];
            self.0.read_exact(&mut bytes).map_err(|_| "the model file ends too early")?;
            Ok(bytes)
        }
        fn small(&mut self) -> Result<u32, String> { self.bytes().map(u32::from_le_bytes) }
        fn count(&mut self) -> Result<u64, String> { if self.1 { self.bytes().map(u64::from_le_bytes) } else { self.small().map(u64::from) } }
        fn text(&mut self) -> Result<Vec<u8>, String> {
            let length = self.count()?;
            if length > TEXT { return Err("the model file is not in order".into()); }
            let mut bytes = vec![0; length as usize];
            self.0.read_exact(&mut bytes).map_err(|_| "the model file ends too early")?;
            Ok(bytes)
        }
        fn skip(&mut self, kind: u32, many: u64) -> Result<(), String> {
            let size = match kind { 0 | 1 | 7 => 1, 2 | 3 => 2, 4..=6 => 4, 10..=12 => 8, _ => return Err("the model file has a part this version does not know".into()) };
            let far = many.checked_mul(size).and_then(|far| i64::try_from(far).ok()).ok_or("the model file is not in order")?;
            self.0.seek_relative(far).map_err(|_| "the model file ends too early".to_string())
        }
    }
    let file = std::fs::File::open(path).map_err(|error| format!("{} could not be read: {error}", path.display()))?;
    let mut from = Reader(BufReader::with_capacity(256 * 1024, file), true);
    if &from.bytes::<4>()? != b"GGUF" { return Err("this is not a GGUF model file".into()); }
    from.1 = from.small()? > 1;
    from.count()?;
    let many = from.count()?;
    if many > 10_000 { return Err("the model file is not in order".into()); }
    let mut head = Head::default();
    for _ in 0..many {
        let key = String::from_utf8_lossy(&from.text()?).into_owned();
        let kind = from.small()?;
        match kind {
            8 => {
                let text = from.text()?;
                let text = || String::from_utf8_lossy(&text).into_owned();
                match key.as_str() {
                    "general.name" => head.name = text(),
                    "general.architecture" => head.family = text(),
                    "tokenizer.ggml.model" | "tokenizer.ggml.pre" => head.tokenizer.push_str(&format!("{key}={}\n", text())),
                    _ => {}
                }
            }
            9 => {
                let (of, many) = (from.small()?, from.count()?);
                if of == 8 {
                    if many > 4_000_000 { return Err("the model file is not in order".into()); }
                    let ours = key == "tokenizer.ggml.tokens";
                    for _ in 0..many {
                        let word = from.text()?;
                        if ours { head.words.push(u64::from_le_bytes(sha2::Sha256::digest(&word)[..8].try_into().unwrap())); }
                    }
                } else {
                    from.skip(of, many)?;
                }
            }
            4 if key.ends_with("_token_id") => {
                let id = Some(u64::from(from.small()?));
                match key.as_str() { "tokenizer.ggml.bos_token_id" => head.marks[0].1 = id, "tokenizer.ggml.eos_token_id" => head.marks[1].1 = id, _ => {} }
            }
            7 => {
                let yes = Some(from.bytes::<1>()?[0] != 0);
                match key.as_str() { "tokenizer.ggml.add_bos_token" => head.marks[0].0 = yes, "tokenizer.ggml.add_eos_token" => head.marks[1].0 = yes, _ => {} }
            }
            _ => from.skip(kind, 1)?,
        }
    }
    if head.words.is_empty() { return Err("the model file names no words, so it cannot be compared".into()); }
    Ok(head)
}

/// Why `draft` cannot guess for `model`. These are the rules llama.cpp itself has: the same words in
/// the same places, but for a few at the end, and the same marks where a mark is added to a text.
fn misfit(model: &Head, draft: &Head) -> Option<String> {
    if model.tokenizer != draft.tokenizer { return Some("It cuts text into words in another way.".into()); }
    if model.words.len().abs_diff(draft.words.len()) > 128 { return Some("It knows another set of words.".into()); }
    // The first few are special marks, which llama.cpp does not compare either.
    if model.words.iter().zip(&draft.words).skip(5).any(|(one, other)| one != other) { return Some("It knows another set of words.".into()); }
    // A file that does not say has the first mark added by the older word list only.
    for (at, usual) in [(0, model.tokenizer.contains("tokenizer.ggml.model=llama\n")), (1, false)] {
        let ((adds, mark), (draft_adds, draft_mark)) = (model.marks[at], draft.marks[at]);
        let known = adds.is_some() && draft_adds.is_some();
        if known && adds != draft_adds || adds.unwrap_or(usual) && draft_adds.unwrap_or(usual) && mark != draft_mark {
            return Some("It marks the start or the end of a text in another way.".into());
        }
    }
    None
}

/// What the person chose for one launcher.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    #[serde(default)]
    way: Way,
    #[serde(default)]
    draft: PathBuf,
    #[serde(default)]
    ahead: u32,
}

/// One measurement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    /// Tokens a second for a new text, and for one that repeats what stands in the question.
    fresh: f64,
    repeated: f64,
    /// Words that were guessed, and those of them that were right.
    guessed: u64,
    right: u64,
    at_ms: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    choices: BTreeMap<PathBuf, Choice>,
    #[serde(default)]
    speeds: BTreeMap<PathBuf, BTreeMap<Way, Speed>>,
}

static WRITING: Mutex<()> = Mutex::new(());
/// How each launcher was last started by this app: a changed setting counts from the next start.
static STARTED: Mutex<BTreeMap<PathBuf, Choice>> = Mutex::new(BTreeMap::new());

fn file(data: &Path) -> PathBuf {
    data.join("speculation.json")
}

fn change(data: &Path, work: impl FnOnce(&mut Saved)) -> Result<(), String> {
    let _one = WRITING.lock().unwrap_or_else(|error| error.into_inner());
    let mut saved: Saved = crate::saved::read_to_change(&file(data))?;
    work(&mut saved);
    crate::store::write_atomic(&file(data), &serde_json::to_vec(&saved).map_err(|error| error.to_string())?).map_err(|error| format!("the setting could not be saved: {error}"))
}

/// The choice that counts for a launcher now: only while the switch is on, and only what its server
/// can do and what is still there.
fn in_force(data: &Path, launcher: &Path) -> Option<(Choice, Vec<(String, String)>)> {
    if !crate::features::is_on(data, SWITCH) {
        return None;
    }
    let choice = crate::saved::read_to_show::<Saved>(&file(data)).choices.remove(launcher).filter(|choice| choice.way != Way::Off)?;
    if choice.way == Way::Model && !choice.draft.is_file() {
        return None;
    }
    let script = script_of(launcher).filter(|script| !script.own)?;
    let variables = offers(&script.server).ok()?.variables(&choice);
    (!variables.is_empty()).then_some((choice, variables))
}

/// What a launcher is started with (`localpower::spawn`). Anything in doubt starts it as before.
pub fn variables(launcher: &Launcher) -> Vec<(String, String)> {
    let Launcher::Program(launcher) = launcher else { return vec![] };
    let found = crate::data_dir().and_then(|data| in_force(&data, launcher));
    let (choice, variables) = found.unwrap_or_default();
    STARTED.lock().unwrap_or_else(|error| error.into_inner()).insert(launcher.clone(), choice);
    variables
}

/// The memory a second model takes beside the first, in MB (`localpower::need_mb`).
pub fn extra_mb(launcher: &Path) -> u64 {
    let draft = crate::data_dir().filter(|data| crate::features::is_on(data, SWITCH)).and_then(|data| crate::saved::read_to_show::<Saved>(&file(&data)).choices.remove(launcher)).filter(|choice| choice.way == Way::Model);
    draft.and_then(|choice| std::fs::metadata(choice.draft).ok()).map_or(0, |about| about.len() / 1024 / 1024)
}

/// A model file that could guess for the chosen one.
#[derive(Clone, Debug, Serialize)]
pub struct Draft {
    path: PathBuf,
    name: String,
    bytes: u64,
    /// Why it does not fit. None when it does.
    misfit: Option<String>,
}

/// Smaller model files near a model: its own folder, and the folders beside that one.
fn drafts(model: &Path) -> Vec<Draft> {
    let (Some(own), Ok(about), Ok(head)) = (model.parent(), std::fs::metadata(model), read_head(model)) else { return vec![] };
    let mut folders = vec![own.to_path_buf()];
    folders.extend(own.parent().and_then(|above| std::fs::read_dir(above).ok()).into_iter().flatten().flatten().take(200).map(|entry| entry.path()).filter(|dir| dir.is_dir() && dir != own));
    let mut found: Vec<Draft> = folders.iter().filter_map(|dir| std::fs::read_dir(dir).ok()).flat_map(|read| read.flatten().take(500)).map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("gguf")) && path != model)
        .filter_map(|path| { let bytes = std::fs::metadata(&path).ok()?.len(); (bytes < about.len() / 2).then_some((path, bytes)) }).take(40)
        .map(|(path, bytes)| match read_head(&path) {
            Ok(draft) => Draft { name: if draft.name.is_empty() { name_of(&path) } else { draft.name.clone() }, misfit: misfit(&head, &draft), path, bytes },
            Err(why) => Draft { name: name_of(&path), misfit: Some(why), path, bytes },
        }).collect();
    found.sort_by_key(|draft| (draft.misfit.is_some(), draft.bytes));
    found
}

fn name_of(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// One local model and what can be set for it.
#[derive(Serialize)]
pub struct Model {
    id: String,
    name: String,
    /// Why there is nothing to set. The rest is empty then.
    why_not: Option<String>,
    server: String,
    model: String,
    text: bool,
    second: bool,
    remote: bool,
    choice: Choice,
    /// How it runs now, when this app started it.
    running: Option<Choice>,
    drafts: Vec<Draft>,
    speeds: BTreeMap<Way, Speed>,
    on: bool,
}

fn model(data: &Path, id: &str, name: String) -> Model {
    let mut out = Model {
        id: id.into(), name, why_not: None, server: String::new(), model: String::new(), text: false, second: false, remote: false, choice: Choice::default(), running: None,
        drafts: vec![], speeds: BTreeMap::new(), on: crate::localpower::state(id) == Some("on"),
    };
    let launcher = match crate::localpower::launcher_for(id) {
        Some(Launcher::Program(path)) => path,
        Some(Launcher::Ollama) => { out.why_not = Some("Ollama starts this model by itself, and Consilium has no setting there that it could use for this.".into()); return out }
        None => { out.why_not = Some("Consilium does not start this model's server. Set it in the program that does, for example in LM Studio's own model settings.".into()); return out }
    };
    let Some(script) = script_of(&launcher) else { out.why_not = Some(format!("No llama-server was found in {}.", launcher.display())); return out };
    let offers = match offers(&script.server) { Ok(offers) => offers, Err(why) => { out.why_not = Some(format!("{why}.")); return out } };
    out.server = script.server.display().to_string();
    out.model = script.model.display().to_string();
    out.remote = offers.remote;
    if script.own {
        out.why_not = Some(format!("{} sets this itself, and what stands there counts.", launcher.display()));
        return out;
    }
    out.text = offers.text().is_some();
    out.second = offers.model();
    if !out.text && !out.second {
        out.why_not = Some("This version of llama-server has no such option. A newer one does.".into());
        return out;
    }
    let mut saved: Saved = crate::saved::read_to_show(&file(data));
    out.choice = saved.choices.remove(&launcher).unwrap_or_default();
    out.speeds = saved.speeds.remove(&launcher).unwrap_or_default();
    out.running = STARTED.lock().unwrap_or_else(|error| error.into_inner()).get(&launcher).filter(|_| out.on).cloned();
    out.drafts = if out.second { drafts(&script.model) } else { vec![] };
    out
}

fn choose(data: &Path, launcher: &Path, mut choice: Choice) -> Result<(), String> {
    if !crate::features::is_on(data, SWITCH) {
        return Err("Speculative decoding is switched off.".into());
    }
    let script = script_of(launcher).ok_or("No llama-server was found in the launcher.")?;
    let offers = offers(&script.server)?;
    match choice.way {
        Way::Text if offers.text().is_none() => return Err("This version of llama-server cannot guess from the text.".into()),
        Way::Model if !offers.model() => return Err("This version of llama-server cannot use a second model.".into()),
        Way::Model => if let Some(why) = misfit(&read_head(&script.model)?, &read_head(&choice.draft)?) { return Err(format!("That model cannot guess for this one. {why}")); },
        _ => {}
    }
    if choice.way != Way::Model { choice.draft = PathBuf::new(); }
    choice.ahead = if choice.ahead == 0 { AHEAD } else { choice.ahead.clamp(1, 64) };
    change(data, |saved| { saved.choices.insert(launcher.into(), choice); })
}

/// What a finished answer of llama-server says about its speed.
fn read_timings(answer: &serde_json::Value) -> Option<(f64, u64, u64)> {
    let timings = &answer["timings"];
    let count = |name: &str| timings[name].as_u64().unwrap_or(0);
    let speed = timings["predicted_per_second"].as_f64().filter(|speed| speed.is_finite() && count("predicted_n") > 8)?;
    Some((speed, count("draft_n"), count("draft_n_accepted")))
}

const FRESH: &str = "Write a short story about a lighthouse keeper who finds a letter in a bottle.\n\nStory:\n";
const REPEATED: &str = "Here is a file:\n\nexport function price(item) {\n  if (!item) return 0;\n  const base = item.cost * item.count;\n  const tax = base * 0.2;\n  return base + tax;\n}\n\nexport function label(item) {\n  if (!item) return \"none\";\n  return `${item.name}: ${price(item)}`;\n}\n\nHere is the same file again, with every line unchanged:\n\n";

/// Asks a running server for two short texts and reads its own clock.
async fn measure(base: &str) -> Result<Speed, String> {
    let url = reqwest::Url::parse(base).map_err(|_| "the model's address cannot be read")?;
    if !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
        return Err("Only a server on this computer is measured.".into());
    }
    let to = url.join("/completion").map_err(|_| "the model's address cannot be read")?;
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(180)).build().map_err(|error| error.to_string())?;
    let mut out = Speed { fresh: 0.0, repeated: 0.0, guessed: 0, right: 0, at_ms: crate::store::now_ms() };
    for (at, prompt) in [FRESH, REPEATED].into_iter().enumerate() {
        let body = serde_json::json!({ "prompt": prompt, "n_predict": 160, "temperature": 0, "cache_prompt": false, "ignore_eos": true });
        let answer = client.post(to.clone()).json(&body).send().await.map_err(|error| format!("the server did not answer: {}", error.without_url()))?;
        if !answer.status().is_success() {
            return Err(format!("the server refused the question ({})", answer.status()));
        }
        let answer: serde_json::Value = answer.json().await.map_err(|_| "the server's answer could not be read")?;
        let (speed, guessed, right) = read_timings(&answer).ok_or("the server did not say how fast it was")?;
        if at == 0 { out.fresh = speed } else { out.repeated = speed }
        out.guessed += guessed;
        out.right += right;
    }
    Ok(out)
}

type State<'a> = tauri::State<'a, crate::AppState>;

fn program(id: &str) -> Result<PathBuf, String> {
    match crate::localpower::launcher_for(id) { Some(Launcher::Program(path)) => Ok(path), _ => Err("Consilium does not start this model's server.".into()) }
}

/// The local models of this computer with what can be set for each.
#[tauri::command]
pub async fn speculation_view(state: State<'_>) -> Result<Vec<Model>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        if !crate::features::is_on(&engine.data, SWITCH) {
            return Ok(vec![]);
        }
        Ok(crate::customai::local_power_entries().into_iter().filter(|entry| entry.host.as_deref().is_none_or(|host| host == "local"))
            .map(|entry| model(&engine.data, &entry.id, entry.name)).collect())
    }).await
}

#[tauri::command]
pub async fn speculation_choose(state: State<'_>, id: String, way: Way, draft: String, ahead: u32) -> Result<(), String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        let done = choose(&engine.data, &program(&id)?, Choice { way, draft: draft.into(), ahead });
        engine.ui.signal("speculation/changed", &serde_json::json!({}));
        done
    }).await
}

/// Measures the model as it runs now, and keeps the result under the way it was started with.
#[tauri::command]
pub async fn speculation_measure(state: State<'_>, id: String) -> Result<Speed, String> {
    let engine = state.engine.clone();
    if !crate::features::is_on(&engine.data, SWITCH) {
        return Err("Speculative decoding is switched off.".into());
    }
    let entry = crate::customai::entry(&id).ok_or("there is no such model")?;
    let launcher = program(&id)?;
    if crate::localpower::state(&id) != Some("on") {
        return Err("Turn the model on first.".into());
    }
    let started = || STARTED.lock().unwrap_or_else(|error| error.into_inner()).get(&launcher).cloned();
    let way = started().ok_or("This server was not started by Consilium since it opened, so how it runs is not known. Turn the model off and on.")?.way;
    // It counts as at work, so it is not switched off for being idle meanwhile.
    let _busy = crate::auto_power::global().busy(&id);
    let speed = measure(&entry.base_url).await?;
    if started().map(|choice| choice.way) != Some(way) {
        return Err("The model was started again meanwhile. Measure once more.".into());
    }
    change(&engine.data, |saved| { saved.speeds.entry(launcher.clone()).or_default().insert(way, speed.clone()); })?;
    engine.ui.signal("speculation/changed", &serde_json::json!({}));
    Ok(speed)
}

#[cfg(test)]
#[path = "speculation_tests.rs"]
mod tests;
