//! On-demand, read-only memory estimates for loose GGUF files. No runner or Ollama
//! tag is implied. Nothing here is eligible for adoption, archiving or a gold star.
use super::{memory_needed_mb, system_budget_mb, Fit, COMFORTABLE, SMALLEST_MODEL_MB};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_DEPTH: usize = 3;
const MAX_ENTRIES: usize = 4096;
const MAX_FILES: usize = 128;
const MAX_TIME: Duration = Duration::from_secs(3);
const MIB: u64 = 1024 * 1024;
const FOLDER_ERROR: &str = "Choose a readable local model folder on a supported disk, without links.";

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    budget_mb: Option<u64>,
    models: Vec<Model>,
    incomplete_sets: usize,
    skipped: usize,
    limited: bool,
}

#[derive(Debug, Serialize)]
struct Model {
    name: String,
    files: usize,
    size_mb: u64,
    needs_mb: u64,
    fit: Option<Fit>,
}

#[derive(Default)]
struct Parts {
    indices: BTreeSet<usize>,
    count: usize,
    bytes: u64,
    ambiguous: bool,
}

// Keep scans off network volumes and unknown filesystems. Check the chosen root
// before walking it. The existing plain-path checks exclude nested mounts and links.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn local_disk(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    let mut volume = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: path is NUL-terminated and the kernel fills volume on success.
    if unsafe { libc::statfs(path.as_ptr(), volume.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: statfs succeeded above.
    let volume = unsafe { volume.assume_init() };
    #[cfg(target_os = "linux")]
    {
        // ext, XFS, btrfs, ZFS, f2fs, tmpfs, overlayfs, NTFS, exFAT and FAT.
        matches!(
            volume.f_type as u32,
            0xef53
                | 0x58465342
                | 0x9123683e
                | 0x2fc12fc1
                | 0xf2f52010
                | 0x01021994
                | 0x794c7630
                | 0x5346544e
                | 0x2011bab0
                | 0x4d44
        )
    }
    #[cfg(target_os = "macos")]
    {
        volume.f_flags & (libc::MNT_LOCAL as u32) != 0
    }
}

#[cfg(windows)]
fn local_disk(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else { return false };
    let root = [u16::from(letter), 58, 92, 0];
    // SAFETY: root is a NUL-terminated drive root. Only removable or fixed local drives.
    matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn local_disk(_: &Path) -> bool {
    false
}

/// Standard split names count only within a single directory and a single set.
fn part(stem: &str) -> Option<(&str, usize, usize)> {
    let mut fields = stem.rsplitn(4, '-');
    let count = fields.next()?;
    if !fields.next().is_some_and(|word| word.eq_ignore_ascii_case("of")) {
        return Some((stem, 1, 1));
    }
    let index = fields.next()?;
    if !index.bytes().all(|b| b.is_ascii_digit()) && !count.bytes().all(|b| b.is_ascii_digit()) {
        return Some((stem, 1, 1));
    }
    let base = fields.next()?;
    if base.is_empty()
        || index.len() != 5
        || count.len() != 5
        || !index.bytes().chain(count.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (index, count) = (index.parse().ok()?, count.parse().ok()?);
    (index > 0 && index <= count).then_some((base, index, count))
}

fn visible(name: &str) -> bool {
    !name.is_empty() && name.len() <= 180 && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b" _-.()+".contains(&b))
        && !crate::red_team::specialist_model(name)
        // GGUF names often append a quantization to the repository's name.
        && !name.rsplit_once(['-', '.']).is_some_and(|(base, _)| crate::red_team::specialist_model(base))
}

/// A fixed header only. Do not deserialize metadata or load weights.
fn size(path: &Path) -> Option<u64> {
    crate::chat_workspace::plain(path, false).ok()?;
    let mut file = File::open(path).ok()?;
    let bytes = file.metadata().ok()?.len();
    let mut header = [0; 24];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"GGUF" || !matches!(u32::from_le_bytes(header[4..8].try_into().ok()?), 2 | 3) {
        return None;
    }
    let tensors = u64::from_le_bytes(header[8..16].try_into().ok()?);
    let fields = u64::from_le_bytes(header[16..].try_into().ok()?);
    (tensors > 0 && tensors <= bytes / 24 && fields <= bytes / 12).then_some(bytes)
}

pub(crate) fn scan(selected: &Path, total_mb: u64) -> Result<Report, String> {
    let started = Instant::now();
    if !selected.is_absolute() || selected.parent().is_none() {
        return Err(FOLDER_ERROR.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject shares, network drives, junctions and cloud reparse points before resolution.
        if !local_disk(selected) || !selected.symlink_metadata().is_ok_and(|info| info.file_attributes() & 0x400 == 0) {
            return Err(FOLDER_ERROR.into());
        }
    }
    if !selected.symlink_metadata().is_ok_and(|info| info.is_dir() && !info.is_symlink()) {
        return Err(FOLDER_ERROR.into());
    }
    let root = selected.canonicalize().map_err(|_| FOLDER_ERROR)?;
    if !local_disk(&root) || crate::chat_workspace::plain(&root, true).is_err() {
        return Err(FOLDER_ERROR.into());
    }
    let budget_mb = (total_mb > 0).then(|| system_budget_mb(total_mb));
    let mut report = Report { budget_mb, models: vec![], incomplete_sets: 0, skipped: 0, limited: false };
    let mut pending = vec![(root.clone(), 0)];
    let mut sets = BTreeMap::new();
    let (mut entries, mut files) = (0, 0);
    'walk: while let Some((dir, depth)) = pending.pop() {
        if started.elapsed() >= MAX_TIME {
            report.limited = true;
            break;
        }
        if crate::chat_workspace::plain(&dir, true).is_err() {
            report.skipped += 1;
            continue;
        }
        let children = match fs::read_dir(&dir) {
            Ok(found) => found,
            Err(_) if dir == root => return Err(FOLDER_ERROR.into()),
            Err(_) => {
                report.skipped += 1;
                continue;
            }
        };
        for child in children {
            entries += 1;
            if entries > MAX_ENTRIES || started.elapsed() >= MAX_TIME {
                report.limited = true;
                break 'walk;
            }
            let Ok(child) = child else {
                report.skipped += 1;
                continue;
            };
            let Ok(kind) = child.file_type() else {
                report.skipped += 1;
                continue;
            };
            let path = child.path();
            if kind.is_dir() {
                if path.file_name().and_then(|n| n.to_str()).is_some_and(visible) {
                    if depth == MAX_DEPTH {
                        report.limited = true;
                    } else {
                        pending.push((path, depth + 1));
                    }
                } else {
                    report.skipped += 1;
                }
                continue;
            }
            if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("gguf")) {
                continue;
            }
            files += 1;
            if files > MAX_FILES {
                report.limited = true;
                break 'walk;
            }
            report.skipped += 1;
            let Some((name, index, count)) = path.file_stem().and_then(|s| s.to_str()).and_then(part) else { continue };
            if !kind.is_file()
                || !visible(name)
                || super::has_any(
                    &name.to_ascii_lowercase(),
                    &["mmproj", "adapter", "lora-", "embed", "bert", "bge-", "e5-", "-e5", "minilm", "rerank", "tokenizer"],
                )
            {
                continue;
            }
            let Some(bytes) = size(&path) else { continue };
            let set = sets.entry((dir.clone(), name.to_string())).or_insert_with(Parts::default);
            if (!set.indices.is_empty() && count != set.count) || !set.indices.insert(index) {
                set.ambiguous = true;
            }
            set.count = count;
            set.bytes = set.bytes.saturating_add(bytes);
            report.skipped -= 1;
        }
    }
    for ((_, name), set) in sets {
        if set.ambiguous || set.indices.len() != set.count {
            report.incomplete_sets += 1;
            continue;
        }
        if set.bytes < SMALLEST_MODEL_MB * MIB {
            report.skipped += set.count;
            continue;
        }
        let size_mb = set.bytes.div_ceil(MIB);
        let needs_mb = memory_needed_mb(size_mb);
        let fit = budget_mb.map(|budget| {
            if needs_mb > budget {
                Fit::TooBig
            } else if needs_mb as f64 <= budget as f64 * COMFORTABLE {
                Fit::Comfortable
            } else {
                Fit::Tight
            }
        });
        report.models.push(Model { name, files: set.count, size_mb, needs_mb, fit });
    }
    report.models.sort_by(|a, b| a.needs_mb.cmp(&b.needs_mb).then_with(|| a.name.cmp(&b.name)));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("consilium-model-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn write(&self, name: &str, mb: u64) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut file = File::create(path).unwrap();
            file.write_all(b"GGUF").unwrap();
            file.write_all(&3_u32.to_le_bytes()).unwrap();
            file.write_all(&1_u64.to_le_bytes()).unwrap();
            file.write_all(&0_u64.to_le_bytes()).unwrap();
            file.set_len(mb * MIB).unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn one_file_and_complete_shards_share_the_scout_budget_and_disclose_no_parent_path() {
        let root = Fixture::new();
        root.write("Chat.gguf", 64);
        root.write("Personal/Author/Pack/Chat-00002-of-00002.GGUF", 32);
        root.write("Personal/Author/Pack/Chat-00001-of-00002.gguf", 48);
        let report = scan(&root.0, 8192).unwrap();
        assert!(!report.limited);
        assert_eq!(report.models.len(), 2);
        assert_eq!(report.models[0].fit, Some(Fit::Comfortable));
        assert_eq!(report.models[1].files, 2);
        assert_eq!(report.models[1].size_mb, 80);
        assert_eq!(report.models[1].needs_mb, 1116);
        assert_eq!(report.budget_mb, Some(5120));
        let shown = serde_json::to_string(&report).unwrap();
        assert!(!shown.contains("Personal") && !shown.contains("Author") && !shown.contains("consilium-model-test"));
        assert!(!shown.contains("best") && !shown.contains("agent"));
        assert_eq!(scan(&root.0, 4200).unwrap().models[0].fit, Some(Fit::Tight));
        assert_eq!(scan(&root.0, 4096).unwrap().models[0].fit, Some(Fit::TooBig));
        assert_eq!(scan(&root.0, 0).unwrap().models[0].fit, None);
    }

    #[test]
    fn never_combine_folders_or_disagreeing_sets_or_treat_sidecars_as_models() {
        let root = Fixture::new();
        for path in [
            "A/chat-00001-of-00002.gguf",
            "B/chat-00002-of-00002.gguf",
            "chat-00001-of-00002.gguf",
            "chat-00002-of-00003.gguf",
            "bad-00000-of-00003.gguf",
        ] {
            root.write(path, 1);
        }
        root.write("mmproj-vision.gguf", 64);
        root.write("fixture-private-reviewer.gguf", 64);
        root.write("fixture-private-reviewer-Q4_K_M.gguf", 64);
        root.write("embed.gguf", 64);
        root.write("tiny.gguf", 1);
        fs::write(root.0.join("other.gguf"), [0; 24]).unwrap();
        fs::write(root.0.join("broken.gguf"), b"GGUF").unwrap();
        let report = scan(&root.0, 8192).unwrap();
        assert!(report.models.is_empty());
        assert_eq!(report.incomplete_sets, 3);
        assert_eq!(report.skipped, 8);
        assert!(scan(Path::new("."), 8192).is_err());
        assert!(scan(&root.0.join("other.gguf"), 8192).is_err());
    }

    #[test]
    fn split_names_require_unambiguous_numbers_without_rejecting_ordinary_names() {
        assert_eq!(part("Mixture-of-experts"), Some(("Mixture-of-experts", 1, 1)));
        assert_eq!(part("Chat-00001-OF-00002"), Some(("Chat", 1, 2)));
        assert_eq!(part("Chat-00003-of-00002"), None);
        assert_eq!(part("Chat-1-of-2"), None);
    }

    #[test]
    fn reports_limited_scans_instead_of_silent_truncation() {
        let root = Fixture::new();
        root.write("a/b/c/d/hidden.gguf", 64);
        let report = scan(&root.0, 8192).unwrap();
        assert!(report.limited && report.models.is_empty());
        let root = Fixture::new();
        for i in 0..=MAX_FILES {
            fs::write(root.0.join(format!("{i}.gguf")), b"").unwrap();
        }
        let report = scan(&root.0, 8192).unwrap();
        assert!(report.limited);
        assert!(report.skipped <= MAX_FILES);
    }

    #[cfg(unix)]
    #[test]
    fn redirects_and_hard_links_do_not_bring_files_into_the_scan() {
        let root = Fixture::new();
        let other = Fixture::new();
        other.write("other.gguf", 64);
        std::os::unix::fs::symlink(&other.0, root.0.join("redirect")).unwrap();
        std::os::unix::fs::symlink(other.0.join("other.gguf"), root.0.join("linked.gguf")).unwrap();
        fs::hard_link(other.0.join("other.gguf"), root.0.join("alias.gguf")).unwrap();
        assert!(scan(&root.0, 8192).unwrap().models.is_empty());
        assert!(scan(&root.0.join("redirect"), 8192).is_err());
    }
}
