//! "Search by meaning": finds messages about a topic, whatever words they use, with an embedding
//! model on this computer. Off unless the person turns it on, and nothing is sent to anything
//! until they have also chosen a model.
//!
//! With the switch on, a background task reads the conversations kept here and has the chosen
//! model turn each message into vectors, newest first and a few at a time (`meaning_embed`). They
//! are kept in `meaning-index/index.bin` in Consilium's data folder (`meaning_index`), which
//! holds no words. A search turns the question into a vector the same way and looks for the
//! nearest ones; the text shown is then read from the conversation itself, so a message that was
//! deleted or changed is not shown even in the minute before it leaves the index.
//!
//! The task gives way: it stops, in the middle of a request if need be, while a local AI is
//! answering here, waits while memory is short, and rests between batches as long as each took.
//!
//! The index is this computer's own. No linked computer, export or AI is given it, and
//! `tests/meaning-search.test.mjs` holds the code to that.

use crate::config::Config;
use crate::meaning_embed::{self as embed, EmbedError, Embedder};
use crate::meaning_index::{record_size, Fingerprint, Index, Key, Message};
use crate::store::{Event, Store};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

/// The most the index may take on disk, and in memory while the switch is on. With a model that
/// gives 768 numbers this is about 81,000 pieces.
const CAP_BYTES: usize = 64 * 1024 * 1024;
/// A message is indexed in pieces of this many characters: short enough for the models with the
/// smallest limit (512 tokens), long enough to say what it is about.
const PIECE: usize = 1000;
/// A piece ends at a space when there is one in its last `BACK` characters, and the next one
/// starts `OVERLAP` characters before that, so a sentence on the border is whole in one of them.
const BACK: usize = 150;
const OVERLAP: usize = 100;
/// The start of a very long message says what it is about; a pasted log should not fill the index.
const MAX_PIECES: usize = 32;
/// Pieces sent in one request.
const BATCH: usize = 8;
const QUERY_CHARS: usize = 500;
/// Results given to the window, which shows the first few it is not already showing as word matches.
const RESULTS: usize = 20;
const SNIPPET: usize = 180;
/// How often the conversations are looked at again when nothing asked for it sooner.
const LOOK_AGAIN: Duration = Duration::from_secs(60);
/// After a failure the wait starts at `LOOK_AGAIN` and doubles up to this.
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
/// How often a request under way checks that no local AI has started to answer.
const GLANCE: Duration = Duration::from_millis(250);
const LONGEST_REST: Duration = Duration::from_secs(5);
/// Changed when messages are cut or prepared differently, so an older index is made again.
const FORM: &str = "1";

/// Told by the store when a message or a conversation is deleted, so it leaves the index soon
/// instead of at the next look.
static DELETED: Notify = Notify::const_new();

pub fn deleted_something() {
    lessons::invalidate();
    DELETED.notify_one();
}

/// When the indexing gives way.
pub struct Manners {
    /// A local AI is answering, here or for a linked computer. Checked during a request too.
    pub answering: fn() -> bool,
    /// Memory is short. Checked only between requests: loading the model is itself what may use
    /// it, and dropping the request for that would never let one finish.
    pub short_of_memory: fn() -> bool,
}

impl Manners {
    pub fn real() -> Self {
        Manners {
            answering: || crate::auto_power::global().any_busy(crate::agents::is_local_id) || crate::peer_model::hosting(),
            short_of_memory: crate::pressure::short_of_memory,
        }
    }
}

/// What a message needs in the index.
#[derive(Clone, Copy)]
struct Planned {
    message: Key,
    text: Fingerprint,
    ts: u64,
    /// The most pieces it can be cut into, worked out from its length alone.
    most: usize,
}

/// The size and time of a conversation's log and of its list of deleted messages, to read it
/// again only when one of them changed.
type Marks = [Option<(u64, SystemTime)>; 2];

struct Chat {
    marks: Marks,
    messages: Vec<Planned>,
}

#[derive(Default)]
struct State {
    index: Option<Index>,
    /// Only a completed inventory may supply reviewed lessons with matches.
    lesson_run: Option<(Run, usize)>,
    chats: HashMap<String, Chat>,
    /// With the switch off: the conversations and deletions the kept index was last held to.
    held_to: Option<Vec<(String, Marks)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Off,
    NoModel,
    /// Finding out what there is to index.
    Reading,
    Indexing,
    /// Giving way to something else; `note` says to what.
    Waiting,
    Paused,
    Ready,
    /// It could not go on, and tries again by itself; `note` says why.
    Problem,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Status {
    pub on: bool,
    pub server: String,
    pub model: String,
    pub phase: Phase,
    pub note: String,
    /// Messages in the index, and messages there are to index.
    pub indexed: usize,
    pub total: usize,
    /// Older messages left out because the index is as large as it may get.
    pub left_out: usize,
    /// Messages with a part the model would not take.
    pub skipped: usize,
    /// The size of the index, also of one that was kept when the switch was turned off.
    pub bytes: u64,
    pub cap_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub conversation: String,
    pub title: String,
    pub event: String,
    pub sender: String,
    pub ts: u64,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Found {
    /// Nearest first. The likeness itself is not given: it is not a chance of being right.
    pub hits: Vec<Hit>,
    pub status: Status,
    /// Why the question could not be asked, when it could not.
    pub problem: Option<String>,
}

/// Why a round ended before its work was done.
enum Halt {
    /// The switch, the model, Pause or Delete changed what is wanted.
    Stopped,
    Failed(String),
}

impl From<EmbedError> for Halt {
    fn from(error: EmbedError) -> Self {
        Halt::Failed(error.to_string())
    }
}

/// The settings a round works under, and the token that ends it when they change.
#[derive(Clone)]
struct Run {
    on: bool,
    server: String,
    model: String,
    owner: Key,
    stop: CancellationToken,
}

pub struct Meaning {
    folder: PathBuf,
    store: Arc<Store>,
    config: Arc<Config>,
    manners: Manners,
    state: Mutex<State>,
    status: Mutex<Status>,
    stop: Mutex<CancellationToken>,
    wake: Notify,
    /// Until Consilium restarts; the switch is what turns indexing off for good.
    paused: AtomicBool,
    cap: usize,
}

fn hash<const N: usize>(parts: &[&str]) -> [u8; N] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let mut out = [0; N];
    out.copy_from_slice(&hasher.finalize()[..N]);
    out
}

fn message_key(conversation: &str, event: &str) -> Key {
    hash(&[conversation, event])
}

/// The same messages the word search reads: what people and AIs wrote, not Consilium's notes.
fn worth_indexing(event: &Event) -> bool {
    event.kind == "message" && !event.text.trim().is_empty()
}

fn most_pieces(chars: usize) -> usize {
    (1 + chars.saturating_sub(PIECE).div_ceil(PIECE - BACK - OVERLAP)).min(MAX_PIECES)
}

/// A message cut into the pieces that are indexed. Secrets are masked first, as everywhere text
/// leaves the conversation's own file, so none is cut in half where its pattern no longer shows.
fn pieces(text: &str) -> Vec<String> {
    let text = crate::redact::scrub(text);
    let chars: Vec<char> = text.trim().chars().collect();
    let (mut out, mut start) = (Vec::new(), 0);
    loop {
        let mut end = (start + PIECE).min(chars.len());
        if end < chars.len() {
            if let Some(space) = chars[end - BACK..end].iter().rposition(|c| c.is_whitespace()) {
                end = end - BACK + space + 1;
            }
        }
        out.push(chars[start..end].iter().collect::<String>().trim().to_string());
        if end == chars.len() || out.len() == MAX_PIECES {
            return out;
        }
        start = end - OVERLAP;
    }
}

/// The start of a piece on one line.
fn one_line(piece: &str) -> String {
    let words = piece.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    if words.chars().count() <= SNIPPET { words } else { words.chars().take(SNIPPET).collect::<String>() + "…" }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|error| format!("Search by meaning stopped: {error}"))
}

/// Runs `work` unless `stop` ends it first.
async fn unless<T>(stop: &CancellationToken, work: impl Future<Output = T>) -> Result<T, Halt> {
    tokio::select! {
        biased;
        () = stop.cancelled() => Err(Halt::Stopped),
        out = work => Ok(out),
    }
}

impl Meaning {
    pub fn new(data: &std::path::Path, store: Arc<Store>, config: Arc<Config>, manners: Manners) -> Self {
        Meaning {
            folder: data.join("meaning-index"),
            store,
            config,
            manners,
            state: Mutex::default(),
            status: Mutex::default(),
            stop: Mutex::default(),
            wake: Notify::new(),
            paused: AtomicBool::new(false),
            cap: CAP_BYTES,
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.join("index.bin")
    }

    fn settings(&self) -> Run {
        // The token first: a change after this line cancels it, so old settings cannot be used
        // for longer than it takes to notice.
        let stop = lock(&self.stop).clone();
        let settings = self.config.get();
        let owner = hash(&[FORM, &settings.meaning_model, embed::openings(&settings.meaning_model).0]);
        Run { on: settings.meaning_search, server: settings.meaning_server, model: settings.meaning_model, owner, stop }
    }

    /// Ends what is being done under the old settings and starts again under the new ones.
    fn begin_again(&self) {
        std::mem::take(&mut *lock(&self.stop)).cancel();
        self.wake.notify_one();
    }

    pub fn status(&self) -> Status {
        let settings = self.settings();
        let mut status = lock(&self.status).clone();
        // The settings themselves are read now, so the window never shows the ones before a change.
        let phase = match (settings.on, settings.model.is_empty(), self.paused.load(Ordering::Relaxed), status.phase) {
            (false, ..) => Phase::Off,
            (_, true, ..) => Phase::NoModel,
            (_, _, true, _) => Phase::Paused,
            (_, _, _, Phase::Off | Phase::NoModel | Phase::Paused) => Phase::Reading,
            (.., phase) => phase,
        };
        if status.bytes == 0 {
            status.bytes = std::fs::metadata(self.file()).map_or(0, |meta| meta.len());
        }
        if !matches!(phase, Phase::Waiting | Phase::Problem) {
            status.note.clear();
        }
        Status { on: settings.on, server: settings.server, model: settings.model, phase, cap_bytes: self.cap as u64, ..status }
    }

    fn tell(&self, change: impl FnOnce(&mut Status)) {
        change(&mut lock(&self.status));
    }

    fn phase(&self, phase: Phase, note: &str) {
        self.tell(|status| (status.phase, status.note) = (phase, note.to_string()));
    }

    pub fn set_on(&self, on: bool) -> Result<(), String> {
        self.config.set_meaning_search(on)?;
        self.begin_again();
        Ok(())
    }

    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        self.begin_again();
    }

    /// The models on this computer that could do this. Asked only with the switch on, so that
    /// with it off no server is contacted at all.
    pub async fn find_models(&self) -> Result<Vec<embed::Found>, String> {
        if !self.settings().on {
            return Err("Turn on Search by meaning first.".into());
        }
        let own: Vec<String> = crate::customai::local_power_entries().into_iter()
            .filter(|ai| ai.host.as_deref().is_none_or(|host| host == "local")).map(|ai| ai.base_url).collect();
        embed::find(&own).await
    }

    /// Uses this model from now on, once it has given a vector for a short test text.
    pub async fn choose(&self, server: &str, model: &str) -> Result<Status, String> {
        if !self.settings().on {
            return Err("Turn on Search by meaning first.".into());
        }
        let (server, model) = (embed::check_server(server)?, embed::check_model(model)?);
        Embedder::new(&server, &model)?.probe().await.map_err(|error| error.to_string())?;
        self.config.set_meaning_model(&server, &model)?;
        self.paused.store(false, Ordering::Relaxed);
        self.begin_again();
        Ok(self.status())
    }

    /// Deletes the index, after the person confirmed it, and turns the switch off: left on, the
    /// same index would be made again at once.
    pub async fn delete(self: &Arc<Self>) -> Result<(), String> {
        self.set_on(false)?;
        let this = self.clone();
        blocking(move || {
            let mut state = lock(&this.state);
            this.forget(&mut state)?;
            *state = State::default();
            this.tell(|status| *status = Status::default());
            Ok(())
        }).await?
    }

    fn forget(&self, state: &mut State) -> Result<(), String> {
        state.index = None;
        match std::fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("The index could not be deleted: {error}")),
            _ => Ok(()),
        }
    }

    /// The background task. `after` lets the app finish starting first.
    pub async fn run(self: Arc<Self>, after: Duration) {
        lessons::register(&self);
        let mut wait = after;
        loop {
            tokio::select! {
                () = self.wake.notified() => wait = LOOK_AGAIN,
                () = DELETED.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
            wait = match self.round().await {
                Ok(()) | Err(Halt::Stopped) => LOOK_AGAIN,
                Err(Halt::Failed(why)) => {
                    self.phase(Phase::Problem, &why);
                    (wait * 2).clamp(LOOK_AGAIN, LONGEST_WAIT)
                }
            };
        }
    }

    /// Brings the index in step with the conversations, as far as the settings allow.
    async fn round(self: &Arc<Self>) -> Result<(), Halt> {
        let run = self.settings();
        if !run.on || run.model.is_empty() {
            let this = self.clone();
            return blocking(move || this.keep_only_what_is_left()).await.map_err(Halt::Failed)?.map_err(Halt::Failed);
        }
        if self.status().total == 0 {
            self.phase(Phase::Reading, "");
        }
        let mut missing = self.look(&run).await?;
        if self.paused.load(Ordering::Relaxed) {
            self.phase(Phase::Paused, "");
            return Ok(());
        }
        // With nothing to add, the model's server is not contacted at all.
        if missing.is_empty() {
            self.phase(Phase::Ready, "");
            return Ok(());
        }
        let embedder = Embedder::new(&run.server, &run.model).map_err(Halt::Failed)?;
        let probe = self.politely(&run, || embedder.probe()).await??;
        let this = self.clone();
        let (probe_kept, owner, stop) = (probe.clone(), run.owner, run.stop.clone());
        let started_over = blocking(move || {
            let mut state = lock(&this.state);
            if stop.is_cancelled() || state.index.as_ref().is_some_and(|index| index.same_model(&probe_kept)) {
                return Ok(false);
            }
            // None yet, or another model now goes by this name: its vectors cannot be compared.
            let index = Index::new(owner, &probe_kept);
            this.write(&index)?;
            state.index = Some(index);
            Ok(true)
        }).await.map_err(Halt::Failed)?.map_err(Halt::Failed)?;
        if started_over {
            missing = self.look(&run).await?;
        }
        self.phase(Phase::Indexing, "");
        for (conversation, planned) in missing {
            self.index(&run, &embedder, probe.len(), conversation, planned).await?;
        }
        self.phase(Phase::Ready, "");
        Ok(())
    }

    /// Runs one request when nothing else needs the computer, dropping it and starting it again
    /// later when a local AI begins to answer while it is under way.
    async fn politely<T, F: Future<Output = T>>(&self, run: &Run, request: impl Fn() -> F) -> Result<T, Halt> {
        loop {
            loop {
                let why = if (self.manners.answering)() {
                    "a local AI to finish answering"
                } else if (self.manners.short_of_memory)() {
                    "this computer to have more free memory"
                } else {
                    break;
                };
                self.phase(Phase::Waiting, why);
                unless(&run.stop, tokio::time::sleep(GLANCE * 2)).await?;
            }
            self.phase(Phase::Indexing, "");
            let interrupted = async {
                while !(self.manners.answering)() {
                    tokio::time::sleep(GLANCE).await;
                }
            };
            tokio::select! {
                biased;
                () = run.stop.cancelled() => return Err(Halt::Stopped),
                out = request() => return Ok(out),
                () = interrupted => {}
            }
        }
    }

    /// Indexes messages of one conversation, a few pieces to a request.
    async fn index(self: &Arc<Self>, run: &Run, embedder: &Embedder, dims: usize, conversation: String, planned: Vec<Planned>) -> Result<(), Halt> {
        let (store, id) = (self.store.clone(), conversation.clone());
        let opening = embed::openings(&run.model).0;
        // The text is read now, not kept from the look: it may have been deleted since.
        let cut: Vec<(Planned, Vec<String>)> = blocking(move || {
            let texts: HashMap<Key, String> = store.load(&id).unwrap_or_default().into_iter()
                .filter(worth_indexing).map(|event| (message_key(&id, &event.id), event.text)).collect();
            planned.into_iter().filter_map(|plan| {
                let text = texts.get(&plan.message).filter(|text| hash(&[text.as_str()]) == plan.text)?;
                Some((plan, pieces(text).into_iter().map(|piece| format!("{opening}{piece}")).collect()))
            }).collect()
        }).await.map_err(Halt::Failed)?;
        let owner = hash(&[&conversation]);
        let mut rest = cut.into_iter().peekable();
        while rest.peek().is_some() {
            let mut batch: Vec<(Planned, Vec<String>)> = Vec::new();
            while let Some(next) = rest.next_if(|(_, texts)| batch.is_empty() || batch.iter().map(|(_, t)| t.len()).sum::<usize>() + texts.len() <= BATCH) {
                batch.push(next);
            }
            let started = Instant::now();
            let texts: Vec<String> = batch.iter().flat_map(|(_, texts)| texts.clone()).collect();
            let mut vectors = Vec::with_capacity(texts.len());
            for part in texts.chunks(BATCH) {
                vectors.extend(self.vectors(run, embedder, dims, part).await?);
            }
            let mut vectors = vectors.into_iter();
            let messages: Vec<Message> = batch.into_iter().map(|(plan, texts)| Message {
                conversation: owner, message: plan.message, text: plan.text, pieces: vectors.by_ref().take(texts.len()).collect(),
            }).collect();
            let (this, stop) = (self.clone(), run.stop.clone());
            if !blocking(move || this.add(messages, &stop)).await.map_err(Halt::Failed)?.map_err(Halt::Failed)? {
                return Err(Halt::Stopped);
            }
            // Half the time at most goes to this, so the computer stays usable where the model
            // runs on its processor.
            unless(&run.stop, tokio::time::sleep(started.elapsed().min(LONGEST_REST))).await?;
        }
        Ok(())
    }

    /// Vectors for a few pieces; an empty one for a piece the model will not take in any length.
    async fn vectors(&self, run: &Run, embedder: &Embedder, dims: usize, texts: &[String]) -> Result<Vec<Vec<f32>>, Halt> {
        let of_size = |vectors: Vec<Vec<f32>>| if vectors.iter().all(|vector| vector.len() == dims) {
            Ok(vectors)
        } else {
            Err(Halt::Failed(format!("{} gave vectors of another size than before, so they were not used.", run.model)))
        };
        match self.politely(run, || embedder.embed(texts)).await? {
            Ok(vectors) => return of_size(vectors),
            Err(EmbedError::Refused(_)) => {}
            Err(error) => return Err(error.into()),
        }
        // One text too long for the model refuses the whole request. Each is asked for alone, and
        // a refused one with its first half and then its first quarter.
        let mut out = Vec::with_capacity(texts.len());
        for text in texts {
            let mut vector = Vec::new();
            for part in [1, 2, 4] {
                let shorter = [text.chars().take(text.chars().count().div_ceil(part)).collect::<String>()];
                match self.politely(run, || embedder.embed(&shorter)).await? {
                    Ok(vectors) => {
                        vector = of_size(vectors)?.remove(0);
                        break;
                    }
                    Err(EmbedError::Refused(_)) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if vector.is_empty() {
                // Is it this text, or everything? Only a server that still works for others may
                // have a message left out for good.
                let test = [embed::PROBE.to_string()];
                self.politely(run, || embedder.embed(&test)).await??;
            }
            out.push(vector);
        }
        Ok(out)
    }

    /// Puts messages into the index and its file. False when the settings changed meanwhile, so
    /// nothing is written after Delete or for a model that is no longer the chosen one.
    fn add(&self, messages: Vec<Message>, stop: &CancellationToken) -> Result<bool, String> {
        let mut state = lock(&self.state);
        if stop.is_cancelled() {
            return Ok(false);
        }
        let Some(index) = state.index.as_mut() else { return Ok(false) };
        let coming: usize = messages.iter().map(|message| message.pieces.len()).sum::<usize>() * record_size(index.dims());
        if index.size() + coming > self.cap {
            return Err("The index is as large as it may get.".into());
        }
        let on_disk = index.size() as u64;
        let more = index.add(&messages);
        let path = self.file();
        // Appended only to the file this index was read from or written to.
        let appended = more.is_some_and(|bytes| std::fs::metadata(&path).is_ok_and(|meta| meta.len() == on_disk)
            && std::fs::OpenOptions::new().append(true).open(&path).and_then(|mut file| std::io::Write::write_all(&mut file, &bytes)).is_ok());
        if !appended {
            self.write(index)?;
        }
        self.count(index);
        Ok(true)
    }

    fn write(&self, index: &Index) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder).and_then(|()| crate::store::write_atomic(&self.file(), &index.to_bytes()))
            .map_err(|error| format!("The index could not be saved: {error}"))
    }

    fn count(&self, index: &Index) {
        let ((indexed, skipped), bytes) = (index.counts(), index.size() as u64);
        self.tell(|status| (status.indexed, status.skipped, status.bytes) = (indexed, skipped, bytes));
    }

    /// The index in its file, if there is one that can be read. What is damaged is left out and
    /// the file written again without it; those messages are then simply missing.
    fn read(&self) -> Option<Index> {
        let bytes = std::fs::read(self.file()).ok()?;
        // Nothing this app wrote is much larger, so it is not worth making sense of.
        let read = (bytes.len() <= self.cap * 2).then(|| Index::from_bytes(&bytes)).flatten();
        match read {
            Some((index, damaged)) => {
                if damaged {
                    let _ = self.write(&index);
                }
                Some(index)
            }
            None => {
                let _ = std::fs::remove_file(self.file());
                None
            }
        }
    }

    fn marks(&self, id: &str) -> Marks {
        [self.store.log_file(id), Some(self.store.retracted_path(id))]
            .map(|path| std::fs::metadata(path?).ok().and_then(|meta| Some((meta.len(), meta.modified().ok()?))))
    }

    /// Reads what changed, drops from the index what is gone, and lists what is not in it yet:
    /// the conversation with the newest message first, and in each the newest message first.
    async fn look(self: &Arc<Self>, run: &Run) -> Result<Vec<(String, Vec<Planned>)>, Halt> {
        let (this, run) = (self.clone(), run.clone());
        blocking(move || this.look_now(&run)).await.map_err(Halt::Failed)?
    }

    fn look_now(&self, run: &Run) -> Result<Vec<(String, Vec<Planned>)>, Halt> {
        // The conversations are read without holding the lock a search needs.
        let revision = lessons::revision();
        let mut complete = true;
        let mut chats = std::mem::take(&mut lock(&self.state).chats);
        let ids: Vec<String> = self.store.list().into_iter().map(|meta| meta.id).collect();
        let here: HashSet<&String> = ids.iter().collect();
        chats.retain(|id, _| here.contains(id));
        for id in &ids {
            if run.stop.is_cancelled() {
                // What was read stays useful: Pause and a change of model do not alter it.
                lock(&self.state).chats = chats;
                return Err(Halt::Stopped);
            }
            // Before the read, so a message that arrives during it is noticed next time.
            let marks = self.marks(id);
            if chats.get(id).is_some_and(|chat| chat.marks == marks) {
                continue;
            }
            // One that cannot be read now is left as it was and tried again at the next look.
            let Ok(events) = self.store.load(id) else { complete = false; continue };
            let messages = events.iter().filter(|event| worth_indexing(event)).map(|event| Planned {
                message: message_key(id, &event.id), text: hash(&[&event.text]), ts: event.ts, most: most_pieces(event.text.trim().chars().count()),
            }).collect();
            chats.insert(id.clone(), Chat { marks, messages });
        }

        let mut state = lock(&self.state);
        if run.stop.is_cancelled() {
            return Err(Halt::Stopped);
        }
        state.held_to = None;
        if state.index.is_none() {
            state.index = self.read();
        }
        if state.index.as_ref().is_some_and(|index| *index.owner() != run.owner) {
            self.forget(&mut state).map_err(Halt::Failed)?;
        }
        let mut newest: Vec<(&String, Planned)> = chats.iter().flat_map(|(id, chat)| chat.messages.iter().map(move |plan| (id, *plan))).collect();
        newest.sort_unstable_by(|a, b| b.1.ts.cmp(&a.1.ts).then_with(|| a.1.message.cmp(&b.1.message)));
        let total = newest.len();
        let mut wanted = total;
        if let Some(index) = state.index.as_mut() {
            // How many of the newest messages surely fit, with a twentieth left free.
            let room = (self.cap / 20 * 19).saturating_sub(index.size() - index.pieces() * record_size(index.dims())) / record_size(index.dims());
            let mut used = 0;
            wanted = newest.iter().take_while(|(_, plan)| { used += plan.most; used <= room }).count();
            let coming: usize = newest[..wanted].iter().filter(|(_, plan)| !index.has(&plan.message, &plan.text)).map(|(_, plan)| plan.most).sum();
            // Old messages make way only when the new ones would not fit, and then a good many at
            // once: each time the whole file is written again.
            let stay = if index.size() + coming * record_size(index.dims()) > self.cap { wanted } else { total };
            let current: HashMap<Key, Fingerprint> = newest[..stay].iter().map(|(_, plan)| (plan.message, plan.text)).collect();
            if index.retain(|message, text| current.get(message) == Some(text)) > 0 {
                self.write(index).map_err(Halt::Failed)?;
            }
            self.count(index);
        } else {
            self.tell(|status| (status.indexed, status.skipped, status.bytes) = (0, 0, 0));
        }
        let mut missing: Vec<(String, Vec<Planned>)> = Vec::new();
        let mut place: HashMap<&String, usize> = HashMap::new();
        for (id, plan) in &newest[..wanted] {
            if state.index.as_ref().is_some_and(|index| index.has(&plan.message, &plan.text)) {
                continue;
            }
            let at = *place.entry(id).or_insert_with(|| { missing.push(((*id).clone(), Vec::new())); missing.len() - 1 });
            missing[at].1.push(*plan);
        }
        let indexed = state.index.as_ref().map_or(0, |index| index.counts().0);
        let to_come: usize = missing.iter().map(|(_, plans)| plans.len()).sum();
        self.tell(|status| (status.total, status.left_out) = (total, total.saturating_sub(indexed + to_come)));
        state.chats = chats;
        state.lesson_run = complete.then(|| (run.clone(), revision));
        Ok(missing)
    }

    /// With the switch off an index that was kept still loses what is deleted, without any
    /// conversation being read or anything sent. Nothing is held in memory meanwhile.
    fn keep_only_what_is_left(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        state.index = None;
        state.chats.clear();
        self.tell(|status| *status = Status::default());
        if !self.file().exists() {
            return Ok(());
        }
        let mut now: Vec<(String, Marks)> = self.store.list().into_iter().map(|meta| {
            let deleted = self.marks(&meta.id)[1];
            (meta.id, [None, deleted])
        }).collect();
        now.sort_unstable();
        if state.held_to.as_ref() == Some(&now) {
            return Ok(());
        }
        let Some(mut index) = self.read() else { return Ok(()) };
        let here: HashSet<Key> = now.iter().map(|(id, _)| hash(&[id.as_str()])).collect();
        let deleted: HashSet<Key> = now.iter().filter(|(_, marks)| marks[1].is_some())
            .flat_map(|(id, _)| self.store.retracted(id).into_iter().map(|event| message_key(id, &event)).collect::<Vec<_>>()).collect();
        if index.retain_of(|conversation, message| here.contains(conversation) && !deleted.contains(message)) > 0 {
            self.write(&index)?;
        }
        state.held_to = Some(now);
        Ok(())
    }

    /// Messages about what `query` is about, nearest first. The question goes to the chosen model
    /// on this computer and nowhere else, and only when there is an index to look in.
    pub async fn search(self: &Arc<Self>, query: &str) -> Result<Found, String> {
        let run = self.settings();
        let none = |problem: Option<String>| Found { hits: vec![], status: self.status(), problem };
        let query: String = query.trim().chars().take(QUERY_CHARS).collect();
        if !run.on || run.model.is_empty() || query.chars().count() < crate::search::MIN_QUERY {
            return Ok(none(None));
        }
        let (this, owner) = (self.clone(), run.owner);
        let ready = blocking(move || {
            let mut state = lock(&this.state);
            if state.index.is_none() {
                state.index = this.read().filter(|index| *index.owner() == owner);
                if let Some(index) = &state.index { this.count(index); }
            }
            state.index.as_ref().is_some_and(|index| *index.owner() == owner && index.pieces() > 0)
        }).await?;
        if !ready {
            return Ok(none(None));
        }
        let embedder = Embedder::new(&run.server, &run.model)?;
        let question = format!("{}{}", embed::openings(&run.model).1, crate::redact::scrub(&query));
        let question = match unless(&run.stop, embedder.embed(&[question])).await {
            Ok(Ok(mut vectors)) => vectors.remove(0),
            Ok(Err(error)) => return Ok(none(Some(error.to_string()))),
            Err(_) => return Ok(none(None)),
        };
        let this = self.clone();
        let hits = blocking(move || {
            let near = lock(&this.state).index.as_ref().filter(|index| *index.owner() == owner).map(|index| {
                (index.dims() == question.len()).then(|| index.nearest(&question, RESULTS))
            });
            match near {
                None => Ok(vec![]),
                Some(None) => Err("The model now gives vectors of another size, so the index has to be made again. Delete it and turn the switch back on.".to_string()),
                Some(Some(near)) => Ok(this.shown(&near)),
            }
        }).await?;
        Ok(match hits {
            Ok(hits) => Found { hits, status: self.status(), problem: None },
            Err(problem) => none(Some(problem)),
        })
    }

    /// The messages behind the vectors, read from the conversations as they are now. One that is
    /// gone, deleted or changed since is left out.
    fn shown(&self, near: &[crate::meaning_index::Near]) -> Vec<Hit> {
        let chats: HashMap<Key, crate::store::ConversationMeta> = self.store.list().into_iter().map(|meta| (hash(&[&meta.id]), meta)).collect();
        let mut read: HashMap<Key, HashMap<Key, Event>> = HashMap::new();
        near.iter().filter_map(|near| {
            let meta = chats.get(&near.conversation)?;
            let events = read.entry(near.conversation).or_insert_with(|| self.store.load(&meta.id).unwrap_or_default().into_iter()
                .filter(worth_indexing).map(|event| (message_key(&meta.id, &event.id), event)).collect());
            let event = events.get(&near.message).filter(|event| hash(&[&event.text]) == near.text)?;
            let snippet = pieces(&event.text).get(near.piece).map(|piece| one_line(piece))?;
            Some(Hit {
                conversation: meta.id.clone(), title: meta.title.clone(), event: event.id.clone(),
                sender: event.sender.clone(), ts: event.ts, snippet: if near.piece > 0 { format!("…{snippet}") } else { snippet },
            })
        }).collect()
    }
}

#[path = "meaning_lessons.rs"]
pub(crate) mod lessons;

/// The same model, lent to the search of files.
#[path = "meaning_files.rs"]
pub mod files;

#[cfg(test)]
#[path = "meaning_tests.rs"]
mod tests;
