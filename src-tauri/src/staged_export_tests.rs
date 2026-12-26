use super::*;

struct Place {
    root: PathBuf,
    exports: Exports,
}

impl Place {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("consilium-export-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let exports = Exports::new(root.join("data").join(FOLDER));
        Self { root, exports }
    }
    fn made(&self, bytes: &[u8]) -> String {
        let id = self.exports.open().unwrap();
        self.exports.write(&id, 0, &STANDARD.encode(bytes)).unwrap();
        id
    }
    fn save(&self, id: &str, path: &Path) -> Result<(), String> {
        self.exports.save_with(id, path, |from, to| fs::rename(from, to))
    }
    fn waiting(&self) -> usize {
        fs::read_dir(&self.exports.folder).map_or(0, Iterator::count)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn pieces_arrive_whole_and_the_header_can_be_filled_in_last() {
    let place = Place::new();
    let bytes: Vec<u8> = (0..=255u8).cycle().take(100_001).collect();
    let id = place.exports.open().unwrap();
    for (index, piece) in bytes.chunks(3000).enumerate() {
        let position = index as u64 * 3000;
        place.exports.write(&id, position, &STANDARD.encode(piece)).unwrap();
    }
    place.exports.write(&id, 4, &STANDARD.encode([9, 9])).unwrap();
    let film = place.root.join("Film.MP4");
    fs::write(&film, "existing").unwrap();
    place.save(&id, &film).unwrap();
    let mut expected = bytes;
    expected[4..6].copy_from_slice(&[9, 9]);
    assert_eq!(fs::read(&film).unwrap(), expected);
    assert_eq!(place.waiting(), 0);
    // Saved once: the name is spent.
    assert!(place.save(&id, &film).unwrap_err().contains("no longer open"));
}

#[test]
fn bad_pieces_change_nothing() {
    let place = Place::new();
    let id = place.made(b"RIFF");
    for bad in ["not base64!", "QUJD\n", "QUJ", "QUJD-_8="] {
        let error = place.exports.write(&id, 4, bad).unwrap_err();
        assert!(error.contains("not valid base64"), "{bad}: {error}");
    }
    let past = place.exports.write(&id, 5, "QUJD").unwrap_err();
    assert!(past.contains("missing"), "{past}");
    let large = "A".repeat(MAX_PIECE_CHARS + 4);
    assert!(place.exports.write(&id, 4, &large).unwrap_err().contains("too large"));
    assert!(place.exports.write("another", 0, "QUJD").is_err());
    let sound = place.root.join("roar.wav");
    place.save(&id, &sound).unwrap();
    assert_eq!(fs::read(&sound).unwrap(), b"RIFF");
}

#[test]
fn a_file_may_not_grow_past_the_limit() {
    let place = Place::new();
    let id = place.made(b"RIFF");
    held(&place.exports.find(&id).unwrap()).size = MAX_FILE_BYTES;
    let error = place.exports.write(&id, MAX_FILE_BYTES, "QUJD").unwrap_err();
    assert!(error.contains("32 GiB"), "{error}");
}

#[test]
fn only_a_real_place_and_a_kind_that_does_not_run_are_taken_and_the_file_is_kept_to_try_again() {
    let place = Place::new();
    let id = place.made(b"whole");
    for name in [
        "active.exe", "page.html", "drawing.svg", "script.js", "run.bat", "roar.wav.exe", "wav",
    ] {
        let error = place.save(&id, &place.root.join(name)).unwrap_err();
        assert!(error.contains(".wav, .webm, or .mp4"), "{name}: {error}");
        assert!(!place.root.join(name).exists());
    }
    assert!(place.save(&id, Path::new("relative.wav")).is_err());
    assert!(place.save(&id, &place.root.join("missing").join("roar.wav")).is_err());
    let empty = place.exports.open().unwrap();
    assert!(place.save(&empty, &place.root.join("empty.wav")).unwrap_err().contains("empty"));
    place.save(&id, &place.root.join("roar.wav")).unwrap();
    assert_eq!(fs::read(place.root.join("roar.wav")).unwrap(), b"whole");
}

#[test]
fn another_disk_gets_a_copy_and_a_failed_save_leaves_both_files_as_they_were() {
    let place = Place::new();
    let film = place.root.join("film.webm");
    fs::write(&film, "existing").unwrap();
    let id = place.made(b"new film");
    let staging = place.exports.folder.clone();
    let refuse_all = |_: &Path, _: &Path| Err(std::io::Error::other("injected failure"));
    let error = place.exports.save_with(&id, &film, refuse_all).unwrap_err();
    assert!(error.contains("injected failure"), "{error}");
    assert_eq!(fs::read_to_string(&film).unwrap(), "existing");
    // The data folder and the film: no temporary copy is left beside it.
    assert_eq!(fs::read_dir(&place.root).unwrap().count(), 2);
    assert_eq!(place.waiting(), 1);
    // A finished file takes no more, and is still there to save.
    assert!(place.exports.write(&id, 0, "QUJD").unwrap_err().contains("finished"));
    let other_disk = |from: &Path, to: &Path| {
        if from.starts_with(&staging) {
            return Err(std::io::Error::other("different disk"));
        }
        fs::rename(from, to)
    };
    place.exports.save_with(&id, &film, other_disk).unwrap();
    assert_eq!(fs::read_to_string(&film).unwrap(), "new film");
    assert_eq!(place.waiting(), 0);
    assert_eq!(fs::read_dir(&place.root).unwrap().count(), 2);
}

#[test]
fn what_is_given_up_or_left_by_an_earlier_run_is_removed() {
    let place = Place::new();
    let id = place.made(b"half");
    place.exports.discard(&id);
    place.exports.discard(&id);
    assert_eq!(place.waiting(), 0);
    let ids: Vec<String> = (0..MAX_OPEN).map(|_| place.exports.open().unwrap()).collect();
    assert!(place.exports.open().unwrap_err().contains("Too many"));
    place.exports.discard(&ids[0]);
    place.exports.open().unwrap();
    fs::write(place.exports.folder.join("keep.txt"), "not ours").unwrap();
    let next_run = Exports::new(place.exports.folder.clone());
    next_run.tidy();
    assert_eq!(place.waiting(), 1);
    Exports::new(place.root.join("nowhere")).tidy();
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_refused_and_its_target_kept() {
    let place = Place::new();
    let target = place.root.join("target.txt");
    let link = place.root.join("export.wav");
    fs::write(&target, "keep").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let id = place.made(b"replace");
    assert!(place.save(&id, &link).unwrap_err().contains("symbolic link"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
}
