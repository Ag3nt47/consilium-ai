//! The file and the arithmetic behind "Search by meaning" (see `meaning`).
//!
//! An embedding model turns a piece of text into a list of numbers, a vector, and texts about the
//! same thing get vectors that point the same way. This file keeps those vectors, one for each
//! piece of a message, and finds the ones nearest to a question's.
//!
//! What is kept is small and holds no words: hashes that say which message a vector belongs to and
//! what its text was, and the vector as one signed byte for each number. The file is a header and
//! then records of one fixed size:
//!
//! | Header | Bytes | Record | Bytes |
//! | --- | --- | --- | --- |
//! | `CSMEAN01` | 8 | conversation | 16 |
//! | numbers in a vector | 4 | message | 16 |
//! | which model made it | 16 | the text's fingerprint | 8 |
//! | the test text's vector | n | piece, of how many | 2 + 2 |
//! | check | 8 | vector | n |
//! | | | check | 8 |
//!
//! Nothing here reads a conversation, talks to a server or uses another crate, so it can be
//! measured on its own.

use std::collections::{HashMap, HashSet};

const MAGIC: &[u8; 8] = b"CSMEAN01";
const HEADER: usize = 8 + 4 + 16 + 8;
/// A record without its vector.
const RECORD: usize = 16 + 16 + 8 + 2 + 2 + 8;
/// Where a record's vector starts.
const VECTOR: usize = 16 + 16 + 8 + 2 + 2;
/// The largest vector accepted. The models people run for this give 384 to 4,096 numbers.
pub const MAX_DIMS: usize = 8192;

/// A hash that stands for a conversation or a message.
pub type Key = [u8; 16];
/// A hash of a message's text, to notice when the text is no longer the one that was indexed.
pub type Fingerprint = [u8; 8];

/// One message whose vectors are to be kept.
pub struct Message {
    pub conversation: Key,
    pub message: Key,
    pub text: Fingerprint,
    /// One vector for each piece of the message, in order. An empty one marks a piece the model
    /// would not take: it is remembered, so it is not asked for again, and never found.
    pub pieces: Vec<Vec<f32>>,
}

/// The best piece of one message for a question.
#[derive(Debug, Clone, PartialEq)]
pub struct Near {
    pub conversation: Key,
    pub message: Key,
    pub text: Fingerprint,
    pub piece: usize,
    /// Cosine similarity: 1 is the same direction. It orders the results and is never shown.
    pub score: f32,
}

#[derive(Clone)]
struct Kept {
    conversation: Key,
    text: Fingerprint,
    first: usize,
    pieces: usize,
    skipped: usize,
}

pub struct Index {
    dims: usize,
    owner: Key,
    probe: Vec<i8>,
    /// The records exactly as they are in the file.
    records: Vec<u8>,
    /// The length of each record's vector, 0 for a piece that was skipped.
    lengths: Vec<f32>,
    messages: HashMap<Key, Kept>,
}

/// A check over `bytes` that a torn write or a damaged disk block does not pass. It is not a
/// signature: someone who can write to the data folder can already read the conversations.
fn check(bytes: &[u8]) -> [u8; 8] {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ bytes.len() as u64;
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        hash = (hash ^ u64::from_le_bytes(*word)).wrapping_mul(0x0000_0100_0000_01b3);
        hash ^= hash >> 32;
    }
    for byte in rest {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash ^ (hash >> 29)).to_le_bytes()
}

/// A vector as one signed byte for each number, scaled so its largest number is 127. Only the
/// direction matters for a cosine, so the scale need not be kept.
fn quantised(vector: &[f32]) -> Vec<i8> {
    let largest = vector.iter().fold(0f32, |most, x| most.max(x.abs()));
    if largest <= 0.0 || !largest.is_finite() {
        return vec![0; vector.len()];
    }
    vector.iter().map(|x| (x / largest * 127.0).round() as i8).collect()
}

/// The sum of the products of two vectors. Widened to 32 bits, which 8,192 products of two bytes
/// cannot overflow. Written as a plain loop the compiler turns into vector instructions.
fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(x, y)| i32::from(i16::from(*x) * i16::from(*y))).sum()
}

fn length(vector: &[i8]) -> f32 {
    (dot(vector, vector) as f32).sqrt()
}

fn cosine(a: &[i8], b: &[i8]) -> f32 {
    let lengths = length(a) * length(b);
    if a.len() != b.len() || lengths <= 0.0 { 0.0 } else { dot(a, b) as f32 / lengths }
}

fn as_bytes(vector: &[i8]) -> impl Iterator<Item = u8> + '_ {
    vector.iter().map(|x| x.cast_unsigned())
}

fn as_vector(bytes: &[u8]) -> Vec<i8> {
    bytes.iter().map(|x| x.cast_signed()).collect()
}

/// The first `N` bytes of `bytes`, which the caller has checked is long enough.
fn take<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(&bytes[..N]);
    out
}

/// The bytes one record takes in the file and in memory.
pub fn record_size(dims: usize) -> usize {
    RECORD + dims
}

impl Index {
    /// An empty index for the model `owner` stands for, whose vectors are as long as `probe`: the
    /// vector it gives for one fixed text, kept to notice later that the model has changed.
    pub fn new(owner: Key, probe: &[f32]) -> Self {
        Index { dims: probe.len(), owner, probe: quantised(probe), records: Vec::new(), lengths: Vec::new(), messages: HashMap::new() }
    }

    pub fn dims(&self) -> usize {
        self.dims
    }

    pub fn owner(&self) -> &Key {
        &self.owner
    }

    /// Whether `probe` is the vector this index's model gives for the fixed text. The same model
    /// gives nearly the same numbers every time; another one put under its name does not, and its
    /// vectors cannot be compared with the ones kept here.
    pub fn same_model(&self, probe: &[f32]) -> bool {
        probe.len() == self.dims && cosine(&self.probe, &quantised(probe)) > 0.98
    }

    /// Messages kept, and how many of them have a piece the model would not take.
    pub fn counts(&self) -> (usize, usize) {
        (self.messages.len(), self.messages.values().filter(|kept| kept.skipped > 0).count())
    }

    pub fn pieces(&self) -> usize {
        self.lengths.len()
    }

    /// Whether this message is kept with this text.
    pub fn has(&self, message: &Key, text: &Fingerprint) -> bool {
        self.messages.get(message).is_some_and(|kept| kept.text == *text)
    }

    /// The vector of the first piece kept for `message`, or None when there is none.
    pub fn vector_of(&self, message: &Key) -> Option<Vec<f32>> {
        let row = self.messages.get(message)?.first;
        let from = row * record_size(self.dims) + VECTOR;
        (self.lengths[row] > 0.0).then(|| self.records[from..from + self.dims].iter().map(|x| f32::from(x.cast_signed())).collect())
    }

    /// Adds messages, replacing any kept under the same key, and returns the bytes to append to
    /// the file. None when one was replaced, which the caller answers by writing the whole file.
    pub fn add(&mut self, messages: &[Message]) -> Option<Vec<u8>> {
        let replaced: HashSet<Key> = messages.iter().map(|m| m.message).filter(|key| self.messages.contains_key(key)).collect();
        if !replaced.is_empty() {
            self.retain(|key, _| !replaced.contains(key));
        }
        let from = self.records.len();
        for message in messages {
            // A vector of another length would shift every record after it.
            if message.pieces.is_empty() || message.pieces.iter().any(|piece| !piece.is_empty() && piece.len() != self.dims) {
                continue;
            }
            let of = message.pieces.len().min(usize::from(u16::MAX));
            let mut kept = Kept { conversation: message.conversation, text: message.text, first: self.lengths.len(), pieces: of, skipped: 0 };
            for (piece, vector) in message.pieces.iter().take(of).enumerate() {
                let vector = if vector.is_empty() { vec![0; self.dims] } else { quantised(vector) };
                let at = self.records.len();
                self.records.extend_from_slice(&message.conversation);
                self.records.extend_from_slice(&message.message);
                self.records.extend_from_slice(&message.text);
                self.records.extend_from_slice(&(piece as u16).to_le_bytes());
                self.records.extend_from_slice(&(of as u16).to_le_bytes());
                self.records.extend(as_bytes(&vector));
                let sum = check(&self.records[at..]);
                self.records.extend_from_slice(&sum);
                let length = length(&vector);
                kept.skipped += usize::from(length <= 0.0);
                self.lengths.push(length);
            }
            self.messages.insert(message.message, kept);
        }
        replaced.is_empty().then(|| self.records[from..].to_vec())
    }

    /// Keeps only the messages `keep` says to, and returns how many were dropped.
    pub fn retain(&mut self, keep: impl Fn(&Key, &Fingerprint) -> bool) -> usize {
        self.retain_kept(|message, kept| keep(message, &kept.text))
    }

    /// `retain`, judged by the conversation and the message.
    pub fn retain_of(&mut self, keep: impl Fn(&Key, &Key) -> bool) -> usize {
        self.retain_kept(|message, kept| keep(&kept.conversation, message))
    }

    fn retain_kept(&mut self, keep: impl Fn(&Key, &Kept) -> bool) -> usize {
        let before = self.messages.len();
        let size = record_size(self.dims);
        let mut staying: Vec<(Key, Kept)> =
            self.messages.iter().filter(|(key, kept)| keep(key, kept)).map(|(key, kept)| (*key, kept.clone())).collect();
        if staying.len() == before {
            return 0;
        }
        staying.sort_unstable_by_key(|(_, kept)| kept.first);
        let mut records = Vec::with_capacity(staying.iter().map(|(_, kept)| kept.pieces).sum::<usize>() * size);
        let mut lengths = Vec::with_capacity(records.capacity() / size);
        for (_, kept) in &mut staying {
            let (from, to) = (kept.first, kept.first + kept.pieces);
            kept.first = lengths.len();
            records.extend_from_slice(&self.records[from * size..to * size]);
            lengths.extend_from_slice(&self.lengths[from..to]);
        }
        self.records = records;
        self.lengths = lengths;
        self.messages = staying.into_iter().collect();
        before - self.messages.len()
    }

    /// The `most` messages nearest to `question`, nearest first. A message counts once, by its
    /// best piece. Empty when the question's vector is not this index's size.
    pub fn nearest(&self, question: &[f32], most: usize) -> Vec<Near> {
        let size = record_size(self.dims);
        let question = quantised(question);
        let asked = length(&question);
        if question.len() != self.dims || asked <= 0.0 {
            return vec![];
        }
        // Records are read where they lie; the bytes are the vector's own, only typed differently.
        let score = |row: usize| {
            let bytes = &self.records[row * size + VECTOR..row * size + VECTOR + self.dims];
            let sum: i32 = question.iter().zip(bytes).map(|(x, y)| i32::from(i16::from(*x) * i16::from(y.cast_signed()))).sum();
            sum as f32 / (asked * self.lengths[row])
        };
        let mut found: Vec<Near> = self
            .messages
            .iter()
            .filter_map(|(key, kept)| {
                (kept.first..kept.first + kept.pieces)
                    .filter(|row| self.lengths[*row] > 0.0)
                    .map(|row| (score(row), row - kept.first))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .filter(|(score, _)| *score > 0.0)
                    .map(|(score, piece)| Near { conversation: kept.conversation, message: *key, text: kept.text, piece, score })
            })
            .collect();
        // Ties are broken by the key, so the same question gives the same order every time.
        found.sort_unstable_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.message.cmp(&b.message)));
        found.truncate(most);
        found
    }

    fn header(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + self.dims);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.dims as u32).to_le_bytes());
        out.extend_from_slice(&self.owner);
        out.extend(as_bytes(&self.probe));
        let sum = check(&out);
        out.extend_from_slice(&sum);
        out
    }

    /// The whole file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.header();
        out.extend_from_slice(&self.records);
        out
    }

    /// How long the file is.
    pub fn size(&self) -> usize {
        HEADER + self.dims + self.records.len()
    }

    /// Reads a file back. None when the start of it is not an index this build wrote whole. Every
    /// record is checked: from the first one that is cut short or damaged, nothing is used, nor
    /// is a message with a piece missing. The second value says whether anything was left out, so
    /// the caller writes the file again; what is missing from it is then indexed again.
    pub fn from_bytes(bytes: &[u8]) -> Option<(Self, bool)> {
        if bytes.len() < HEADER || &bytes[..8] != MAGIC {
            return None;
        }
        let dims = u32::from_le_bytes(take(&bytes[8..])) as usize;
        if dims == 0 || dims > MAX_DIMS || bytes.len() < HEADER + dims {
            return None;
        }
        let end = HEADER + dims;
        if check(&bytes[..end - 8]) != take::<8>(&bytes[end - 8..]) {
            return None;
        }
        let mut index = Index {
            dims,
            owner: take(&bytes[12..]),
            probe: as_vector(&bytes[28..28 + dims]),
            records: Vec::new(),
            lengths: Vec::new(),
            messages: HashMap::new(),
        };
        let size = record_size(dims);
        let body = &bytes[end..];
        let whole = body.chunks_exact(size).take_while(|record| check(&record[..size - 8]) == take::<8>(&record[size - 8..])).count();
        let mut damaged = whole * size != body.len();
        index.records = body[..whole * size].to_vec();
        index.lengths = index.records.chunks_exact(size).map(|record| length(&as_vector(&record[VECTOR..VECTOR + dims]))).collect();
        // The pieces of one message lie side by side, first to last. Anything else is dropped.
        let mut lost = false;
        let mut row = 0;
        while row < whole {
            let record = &index.records[row * size..(row + 1) * size];
            let (piece, of) = (u16::from_le_bytes(take(&record[40..])), usize::from(u16::from_le_bytes(take(&record[42..]))));
            let same = |other: usize, piece: usize| {
                let next = &index.records[other * size..(other + 1) * size];
                next[..40] == record[..40] && next[42..44] == record[42..44] && usize::from(u16::from_le_bytes(take(&next[40..]))) == piece
            };
            if piece != 0 || of == 0 || row + of > whole || !(1..of).all(|n| same(row + n, n)) {
                lost = true;
                break;
            }
            let kept = Kept {
                conversation: take(record),
                text: take(&record[32..]),
                first: row,
                pieces: of,
                skipped: (row..row + of).filter(|row| index.lengths[*row] <= 0.0).count(),
            };
            index.messages.insert(take(&record[16..]), kept);
            row += of;
        }
        if lost {
            damaged = true;
            index.records.truncate(row * size);
            index.lengths.truncate(row);
        }
        Some((index, damaged))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random and are the same on every run and every computer.
    struct Random(u64);
    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// Roughly a normal distribution, as the numbers in an embedding are.
        fn normal(&mut self) -> f32 {
            (0..6).map(|_| (self.next() >> 40) as f32 / (1u64 << 24) as f32 - 0.5).sum()
        }
        fn vector(&mut self, dims: usize) -> Vec<f32> {
            (0..dims).map(|_| self.normal()).collect()
        }
    }

    fn key(n: u64) -> Key {
        let mut key = [7; 16];
        key[..8].copy_from_slice(&n.to_le_bytes());
        key
    }

    fn message(n: u64, pieces: Vec<Vec<f32>>) -> Message {
        Message { conversation: key(n / 10), message: key(n), text: n.to_le_bytes(), pieces }
    }

    #[test]
    fn the_nearest_messages_are_found_by_their_best_piece() {
        let mut index = Index::new(key(0), &[1.0, 0.0, 0.0]);
        assert!(index.add(&[
            message(1, vec![vec![1.0, 0.1, 0.0]]),
            message(2, vec![vec![0.0, 0.0, 1.0], vec![0.9, 0.0, 0.0]]),
            message(3, vec![vec![0.0, 1.0, 0.0]]),
            message(4, vec![vec![]]),
        ]).is_some());
        let near = index.nearest(&[5.0, 0.0, 0.0], 10);
        assert_eq!(near.iter().map(|n| (n.message, n.piece)).collect::<Vec<_>>(), [(key(2), 1), (key(1), 0)]);
        assert!(near[0].score > 0.999);
        assert_eq!(index.nearest(&[5.0, 0.0, 0.0], 1).len(), 1);
        assert!(index.nearest(&[1.0, 0.0], 10).is_empty(), "a question of another size finds nothing");
        assert!(index.nearest(&[0.0, 0.0, 0.0], 10).is_empty());
        assert_eq!(index.counts(), (4, 1));
        assert!(index.same_model(&[2.0, 0.0, 0.0]) && !index.same_model(&[0.0, 1.0, 0.0]) && !index.same_model(&[1.0, 0.0]));
    }

    #[test]
    fn a_vector_of_another_size_is_never_kept() {
        let mut index = Index::new(key(0), &[1.0, 0.0, 0.0]);
        index.add(&[message(1, vec![vec![1.0, 0.0]]), message(2, vec![vec![1.0, 0.0, 0.0], vec![1.0]]), message(3, vec![])]);
        assert_eq!((index.counts().0, index.pieces()), (0, 0));
    }

    #[test]
    fn the_file_reads_back_as_it_was_and_grows_by_appending() {
        let mut random = Random(9);
        let mut index = Index::new(key(1), &random.vector(40));
        let mut file = index.to_bytes();
        for n in 0..5 {
            let pieces = (0..=n % 3).map(|_| random.vector(40)).collect();
            file.extend(index.add(&[message(n, pieces)]).expect("a new message is appended"));
        }
        assert_eq!((file.len(), &file), (index.size(), &index.to_bytes()));
        let (read, damaged) = Index::from_bytes(&file).unwrap();
        assert!(!damaged);
        let question = random.vector(40);
        assert_eq!(read.nearest(&question, 9), index.nearest(&question, 9));
        assert_eq!((read.counts(), read.owner(), read.dims()), (index.counts(), &key(1), 40));

        // A replaced message is not appended: its old record has to go from the file.
        assert!(index.add(&[message(2, vec![random.vector(40)])]).is_none());
        assert_eq!((index.counts().0, index.pieces()), (5, 1 + 2 + 1 + 1 + 2));
        assert_eq!(index.retain(|key, _| *key != self::key(1)), 1);
        assert_eq!(index.retain(|_, _| true), 0);
        let (read, damaged) = Index::from_bytes(&index.to_bytes()).unwrap();
        assert!(!damaged && !read.has(&key(1), &1u64.to_le_bytes()) && read.has(&key(4), &4u64.to_le_bytes()));
        assert_eq!(read.nearest(&question, 9), index.nearest(&question, 9));
    }

    /// Cut anywhere, or with any byte changed, a file never gives back a vector that was not
    /// written, and never panics.
    #[test]
    fn a_torn_or_damaged_file_is_never_trusted() {
        let mut random = Random(4);
        let mut index = Index::new(key(1), &random.vector(12));
        index.add(&[message(1, vec![random.vector(12)]), message(2, vec![random.vector(12), random.vector(12)]), message(3, vec![random.vector(12)])]);
        let file = index.to_bytes();
        let question = random.vector(12);
        let all = index.nearest(&question, 9);
        for cut in 0..file.len() {
            if let Some((read, damaged)) = Index::from_bytes(&file[..cut]) {
                assert!(read.counts().0 < 3);
                assert_eq!(damaged, !(cut - HEADER - 12).is_multiple_of(record_size(12)) || (cut - HEADER - 12) / record_size(12) == 2, "{cut}");
                assert!(read.nearest(&question, 9).iter().all(|near| all.contains(near)), "{cut}");
            }
        }
        for at in 0..file.len() {
            let mut bad = file.clone();
            bad[at] ^= 0x40;
            if let Some((read, damaged)) = Index::from_bytes(&bad) {
                assert!(damaged, "{at}");
                assert!(read.nearest(&question, 9).iter().all(|near| all.contains(near)), "{at}");
            }
        }
        assert!(Index::from_bytes(b"").is_none() && Index::from_bytes(&vec![0; 5000]).is_none() && Index::from_bytes(&vec![0xff; 5000]).is_none());
        // Whole and correct records in an order nobody writes: a middle piece with no first one.
        let size = record_size(12);
        let mut swapped = file[..HEADER + 12].to_vec();
        swapped.extend_from_slice(&file[HEADER + 12 + 2 * size..]);
        let (read, damaged) = Index::from_bytes(&swapped).unwrap();
        assert!(damaged && read.counts().0 == 0);
    }

    /// Speed, size and what one byte for each number costs in accuracy, on invented vectors: 96
    /// topics, and messages scattered around them. `MEANING_PIECES` and `MEANING_DIMS` change the
    /// sample. `docs/SEARCH_BY_MEANING.md` says how to run it on an optimised build.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn the_cost_on_a_large_sample() {
        let set = |name: &str, usual: usize| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(usual);
        let (pieces, dims) = (set("MEANING_PIECES", 80_000), set("MEANING_DIMS", 768));
        let mut random = Random(42);
        let topics: Vec<Vec<f32>> = (0..96).map(|_| random.vector(dims)).collect();
        let near_topic = |random: &mut Random| {
            let topic = &topics[(random.next() % 96) as usize];
            topic.iter().map(|x| x + 1.2 * random.normal()).collect::<Vec<f32>>()
        };
        let exact: Vec<Vec<f32>> = (0..pieces).map(|_| near_topic(&mut random)).collect();
        let mut index = Index::new(key(0), &topics[0]);
        let started = std::time::Instant::now();
        for (n, vector) in exact.iter().enumerate() {
            index.add(&[message(n as u64, vec![vector.clone()])]);
        }
        println!("{pieces} pieces of {dims} numbers: added in {:?}, file {:.1} MB", started.elapsed(), index.size() as f64 / 1e6);
        let started = std::time::Instant::now();
        let file = index.to_bytes();
        println!("written to memory in {:?}", started.elapsed());
        let started = std::time::Instant::now();
        let (read, damaged) = Index::from_bytes(&file).unwrap();
        println!("read back and checked in {:?} (damaged: {damaged})", started.elapsed());
        let (mut times, mut shared, asked) = (Vec::new(), 0, 20);
        for _ in 0..asked {
            let question = near_topic(&mut random);
            let started = std::time::Instant::now();
            let found = read.nearest(&question, 20);
            times.push(started.elapsed());
            let size = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
            let mut truth: Vec<(f32, u64)> = exact.iter().enumerate()
                .map(|(n, v)| (v.iter().zip(&question).map(|(a, b)| a * b).sum::<f32>() / (size(v) * size(&question)), n as u64)).collect();
            truth.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            shared += truth[..20].iter().filter(|(_, n)| found.iter().any(|near| near.message == key(*n))).count();
        }
        times.sort();
        println!("a search: {:?} typical, {:?} slowest of {asked}", times[asked / 2], times[asked - 1]);
        println!("of the exact 20 nearest, {:.1}% are found", shared as f64 * 100.0 / (20 * asked) as f64);
        let started = std::time::Instant::now();
        let mut read = read;
        let dropped = read.retain(|key, _| !key[0].is_multiple_of(10));
        println!("dropping {dropped} messages: {:?}", started.elapsed());
    }
}
