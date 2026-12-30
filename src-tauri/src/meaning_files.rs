//! The model of "Search by meaning", lent to the search of files (`library`).
//!
//! The library asks through its own small interface, `library::ByMeaning`, and is given names of
//! passages back. It never sees a vector, the model's server or the index of the conversations:
//! that index has its own file, and nothing here opens it. The vectors of files are kept in
//! `library-index/vectors.bin`, in the same form, which holds no words.
//!
//! It works only while Search by meaning is on and a model was chosen there, gives way to a local
//! AI in the same manner, and sends text to that model on this computer and nowhere else.

use super::{embed, hash, lock, record_size, Config, EmbedError, Embedder, Index, Key, Manners, Message, FORM};
use crate::library::{Asked, ByMeaning, ModelState, Take};
use crate::library_files::Print;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// The most the vectors of files may take on disk and in memory.
const CAP: usize = 64 * 1024 * 1024;
const BATCH: usize = 8;
const GLANCE: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Kept {
    index: Option<Index>,
    /// Whether the file was read already, so that a missing one is not looked for on every search.
    looked: bool,
    problem: String,
}

pub struct Files {
    folder: PathBuf,
    config: Arc<Config>,
    manners: Manners,
    kept: Mutex<Kept>,
    /// One at a time: two would ask the model for the same passages.
    taking: tokio::sync::Mutex<()>,
    cap: usize,
}

impl Files {
    pub fn new(data: &Path, config: Arc<Config>, manners: Manners) -> Self {
        Files { folder: data.join("library-index"), config, manners, kept: Mutex::default(), taking: tokio::sync::Mutex::default(), cap: CAP }
    }

    fn file(&self) -> PathBuf {
        self.folder.join("vectors.bin")
    }

    /// The chosen model and the mark its vectors are kept under. None while it is not to be used.
    fn model(&self) -> Option<(String, String, Key)> {
        let settings = self.config.get();
        let owner = hash(&[FORM, "files", &settings.meaning_model, embed::openings(&settings.meaning_model).0]);
        (settings.meaning_search && !settings.meaning_model.is_empty()).then_some((settings.meaning_server, settings.meaning_model, owner))
    }

    /// Looks into the index of this model, reading it from its file the first time.
    fn with<T>(&self, owner: &Key, look: impl FnOnce(&mut Index) -> T) -> Option<T> {
        let mut kept = lock(&self.kept);
        if kept.index.as_ref().is_some_and(|index| index.owner() != owner) {
            kept.index = None;
        }
        if kept.index.is_none() && !kept.looked {
            kept.looked = true;
            let bytes = std::fs::read(self.file()).unwrap_or_default();
            kept.index = (bytes.len() <= self.cap * 2).then(|| Index::from_bytes(&bytes)).flatten().map(|(index, _)| index);
        }
        kept.index.as_mut().filter(|index| index.owner() == owner).map(look)
    }

    fn full(&self, index: &Index) -> bool {
        index.size() + BATCH * record_size(index.dims()) > self.cap
    }

    fn write(&self, index: &Index) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder).and_then(|()| crate::store::write_atomic(&self.file(), &index.to_bytes()))
            .map_err(|error| format!("The vectors of the files could not be saved: {error}"))
    }

    /// Waits until nothing more important needs the computer. False when `stop` came first.
    async fn polite(&self, stop: &CancellationToken) -> bool {
        while (self.manners.answering)() || (self.manners.short_of_memory)() {
            tokio::select! {
                () = stop.cancelled() => return false,
                () = tokio::time::sleep(GLANCE * 2) => {}
            }
        }
        !stop.is_cancelled()
    }

    /// One request, dropped when a local AI begins to answer or `stop` comes. None then.
    async fn embed(&self, embedder: &Embedder, texts: &[String], stop: &CancellationToken) -> Option<Result<Vec<Vec<f32>>, EmbedError>> {
        let interrupted = async {
            while !(self.manners.answering)() {
                tokio::time::sleep(GLANCE).await;
            }
        };
        tokio::select! {
            biased;
            () = stop.cancelled() => None,
            out = embedder.embed(texts) => Some(out),
            () = interrupted => None,
        }
    }

    async fn add(&self, folder: Key, wanted: Vec<Take>, stop: &CancellationToken) -> Result<usize, String> {
        let Some((server, model, owner)) = self.model() else { return Ok(0) };
        let missing: Vec<Take> = wanted.into_iter()
            .filter(|take| !self.with(&owner, |index| index.has(&take.key, &take.print)).unwrap_or(false)).collect();
        if missing.is_empty() || !self.polite(stop).await {
            return Ok(0);
        }
        let embedder = Embedder::new(&server, &model)?;
        let probe = embedder.probe().await.map_err(|error| error.to_string())?;
        // Another model may go by this name now: its vectors cannot be compared with the old ones.
        if !self.with(&owner, |index| index.same_model(&probe)).unwrap_or(false) {
            lock(&self.kept).index = Some(Index::new(owner, &probe));
        }
        let opening = embed::openings(&model).0;
        let mut added = 0;
        for batch in missing.chunks(BATCH) {
            let started = Instant::now();
            if self.with(&owner, |index| self.full(index)).unwrap_or(true) || !self.polite(stop).await {
                break;
            }
            let texts: Vec<String> = batch.iter().map(|take| format!("{opening}{}", take.text)).collect();
            let vectors = match self.embed(&embedder, &texts, stop).await {
                None => break,
                Some(Ok(vectors)) => vectors,
                // One text too long for the model refuses all of them: each alone, then its half.
                Some(Err(EmbedError::Refused(_))) => {
                    let mut each = Vec::new();
                    for text in &texts {
                        let half: String = text.chars().take(text.chars().count() / 2).collect();
                        let mut found = Vec::new();
                        for part in [text.clone(), half] {
                            match self.embed(&embedder, &[part], stop).await {
                                None => return self.finish(&owner, added),
                                Some(Ok(mut vectors)) => { found = vectors.remove(0); break }
                                Some(Err(EmbedError::Refused(_))) => {}
                                Some(Err(error)) => return Err(error.to_string()),
                            }
                        }
                        each.push(found);
                    }
                    if each.iter().all(Vec::is_empty) {
                        return Err(format!("{model} would not take any of these passages."));
                    }
                    each
                }
                Some(Err(error)) => return Err(error.to_string()),
            };
            let messages: Vec<Message> = batch.iter().zip(vectors).map(|(take, vector)| Message { conversation: folder, message: take.key, text: take.print, pieces: vec![vector] }).collect();
            added += messages.len();
            self.with(&owner, |index| { index.add(&messages); });
            // Half the time at most goes to this, so the computer stays usable.
            tokio::select! { () = stop.cancelled() => break, () = tokio::time::sleep(started.elapsed().min(GLANCE * 8)) => {} }
        }
        self.finish(&owner, added)
    }

    fn finish(&self, owner: &Key, added: usize) -> Result<usize, String> {
        if added > 0 {
            self.with(owner, |index| self.write(index)).unwrap_or(Ok(()))?;
        }
        Ok(added)
    }
}

impl ByMeaning for Files {
    fn state(&self) -> ModelState {
        let Some((_, model, owner)) = self.model() else { return ModelState::default() };
        let (kept, bytes) = self.with(&owner, |index| (index.counts().0, index.size() as u64)).unwrap_or_default();
        ModelState { model, kept, bytes, problem: lock(&self.kept).problem.clone() }
    }

    fn take_in<'a>(&'a self, folder: Key, wanted: Vec<Take>, stop: &'a CancellationToken) -> Asked<'a, Result<usize, String>> {
        Box::pin(async move {
            let _one = self.taking.lock().await;
            let done = self.add(folder, wanted, stop).await;
            lock(&self.kept).problem = done.as_ref().err().cloned().unwrap_or_default();
            done
        })
    }

    fn unknown(&self, passages: &[(Key, Print)]) -> HashSet<Key> {
        let Some((_, _, owner)) = self.model() else { return HashSet::new() };
        self.with(&owner, |index| {
            if self.full(index) {
                return HashSet::new();
            }
            passages.iter().filter(|(key, print)| !index.has(key, print)).map(|(key, _)| *key).collect()
        }).unwrap_or_else(|| passages.iter().map(|(key, _)| *key).collect())
    }

    fn keep_only(&self, folder: Key, passages: &HashSet<Key>) {
        let Some((_, _, owner)) = self.model() else { return };
        self.with(&owner, |index| {
            if index.retain_of(|whose, passage| *whose != folder || passages.contains(passage)) > 0 {
                let _ = self.write(index);
            }
        });
    }

    fn keep_folders(&self, folders: &HashSet<Key>) {
        let Some((_, _, owner)) = self.model() else { return };
        self.with(&owner, |index| {
            if index.retain_of(|whose, _| folders.contains(whose)) > 0 {
                let _ = self.write(index);
            }
        });
    }

    fn nearest<'a>(&'a self, folder: Key, question: &'a str, most: usize) -> Asked<'a, Result<Vec<Key>, String>> {
        Box::pin(async move {
            let Some((server, model, owner)) = self.model() else { return Ok(vec![]) };
            if self.with(&owner, |index| index.pieces()).unwrap_or(0) == 0 {
                return Ok(vec![]);
            }
            let asked = format!("{}{}", embed::openings(&model).1, crate::redact::scrub(question));
            let vector = Embedder::new(&server, &model)?.embed(&[asked]).await.map_err(|error| error.to_string())?.remove(0);
            Ok(self.with(&owner, |index| near(index, folder, &vector, most)).unwrap_or_default())
        })
    }

    fn like(&self, folder: Key, passages: &[Key], most: usize) -> Vec<Key> {
        let Some((_, _, owner)) = self.model() else { return vec![] };
        self.with(&owner, |index| {
            let mut sum = vec![0f32; index.dims()];
            for vector in passages.iter().filter_map(|key| index.vector_of(key)) {
                let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt().max(1.0);
                sum.iter_mut().zip(&vector).for_each(|(sum, x)| *sum += x / length);
            }
            let mut found = near(index, folder, &sum, most + passages.len());
            found.retain(|key| !passages.contains(key));
            found.truncate(most);
            found
        }).unwrap_or_default()
    }

    fn forget(&self) -> Result<(), String> {
        *lock(&self.kept) = Kept::default();
        match std::fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("The vectors of the files could not be deleted: {error}")),
            _ => Ok(()),
        }
    }
}

/// The passages of one folder nearest to `vector`.
fn near(index: &Index, folder: Key, vector: &[f32], most: usize) -> Vec<Key> {
    index.nearest(vector, usize::MAX).into_iter().filter(|near| near.conversation == folder).take(most).map(|near| near.message).collect()
}

#[cfg(test)]
#[path = "meaning_files_tests.rs"]
mod tests;
