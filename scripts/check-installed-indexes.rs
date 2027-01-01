//! Read-only companion to docs/INSTALLED_MODEL_TRIAL.md. Run after the
//! synthetic chat and file searches and before sending the first model turn.
#[allow(dead_code)]
#[path = "../src-tauri/src/meaning_index.rs"]
mod index;

use std::path::Path;

fn verify(path: &Path, marker: &[u8]) -> index::Key {
    let bytes = std::fs::read(path).expect("expected a completed local index");
    let (parsed, damaged) = index::Index::from_bytes(&bytes).expect("index header must be valid");
    assert!(!damaged, "index contains incomplete or damaged records");
    assert_eq!(parsed.dims(), 384);
    assert_eq!(parsed.counts(), (4, 0), "expected four records and no skipped embeddings");
    assert_eq!(parsed.pieces(), 4);
    assert!(parsed.to_bytes() == bytes, "index must round-trip without any change");
    assert!(!bytes.windows(marker.len()).any(|part| part == marker), "fixture text in vector index");
    *parsed.owner()
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let profile = args.next().expect("supply the disposable trial profile");
    assert!(args.next().is_none(), "expected only the trial profile");
    let root = Path::new(&profile);
    let chat = verify(&root.join("meaning-index/index.bin"), b"same charge twice");
    let project = verify(&root.join("library-index/vectors.bin"), b"CEDAR-417");
    assert_ne!(chat, project, "conversation and project indexes must be distinct");
    println!("Both indexes contain four intact 384-dimensional vectors with distinct owners.");
}
