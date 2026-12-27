//! Bounded native export for validated generative materials.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine as _};

const MAX_EXPORTED_BYTES: usize = 512 * 1024;
/// The most a file a card made may be once decoded.
const MAX_EXPORTED_BINARY_BYTES: usize = 1024 * 1024 * 1024;
/// What a card saves: a model, a table's numbers, a picture, a sound, a video. None of them runs.
const EXPORTED_BINARY_EXTENSIONS: [&str; 9] = [
    "stl", "obj", "gltf", "glb", "csv", "png", "wav", "webm", "mp4",
];

pub(crate) fn write_export_atomic_with(
    path: &Path,
    content: &[u8],
    replace: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("material");
    let temporary = path.with_file_name(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ));

    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(content)?;
        file.sync_all()?;
        replace(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The folder must exist, and the file must not be a symbolic link to somewhere else.
fn check_destination(path: &Path) -> Result<(), String> {
    if !path.parent().is_some_and(|parent| parent.is_dir()) {
        return Err("The export folder does not exist.".into());
    }
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err("Choose a regular file, not a symbolic link.".into());
    }
    Ok(())
}

fn save_file_with_replace(
    path: &Path,
    content: &str,
    replace: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Choose an absolute export path.".into());
    }
    if !matches!(extension(path).as_str(), "html" | "svg" | "md" | "json" | "txt") {
        return Err("Material exports must end in .html, .svg, .md, .json, or .txt.".into());
    }
    if content.is_empty() || content.len() > MAX_EXPORTED_BYTES || content.contains('\0') {
        return Err("Material export is empty, invalid, or larger than 512 KiB.".into());
    }
    check_destination(path)?;
    // Material exports have no in-place fallback: if the same-directory rename
    // cannot commit atomically, fail and leave the existing destination intact.
    write_export_atomic_with(path, content.as_bytes(), replace)
        .map_err(|error| format!("Couldn't save the material: {error}"))
}

fn save_file(path: &Path, content: &str) -> Result<(), String> {
    save_file_with_replace(path, content, |from, to| fs::rename(from, to))
}

/// Saves a validated native material after the human chooses the destination in the system dialog.
#[tauri::command]
pub(crate) fn save_material(path: String, content: String) -> Result<(), String> {
    save_file(Path::new(&path), &content)
}

/// Joins base64 pieces, each decoded on its own, into at most `limit` bytes.
fn decode_pieces(pieces: &[String], limit: usize) -> Result<Vec<u8>, String> {
    let too_large = || "The file is larger than 1 GiB.".to_string();
    // Four characters hold at most three bytes, so anything past this cannot fit.
    let encoded = pieces
        .iter()
        .fold(0usize, |sum, piece| sum.saturating_add(piece.len()));
    if encoded / 4 > limit / 3 + pieces.len() + 1 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity((encoded / 4 * 3).min(limit));
    for piece in pieces {
        STANDARD
            .decode_vec(piece, &mut bytes)
            .map_err(|_| "The file could not be read: a piece of it is not valid base64.")?;
        if bytes.len() > limit {
            return Err(too_large());
        }
    }
    if bytes.is_empty() {
        return Err("There is nothing to save: the file is empty.".into());
    }
    Ok(bytes)
}

fn save_bytes_with_replace(
    path: &Path,
    pieces: &[String],
    limit: usize,
    replace: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Choose an absolute export path.".into());
    }
    if !EXPORTED_BINARY_EXTENSIONS.contains(&extension(path).as_str()) {
        return Err(
            "A card's export must end in .stl, .obj, .gltf, .glb, .csv, .png, .wav, .webm, or .mp4."
                .into(),
        );
    }
    check_destination(path)?;
    let bytes = decode_pieces(pieces, limit)?;
    // As for a material: the same-directory rename commits the whole file or nothing.
    write_export_atomic_with(path, &bytes, replace)
        .map_err(|error| format!("Couldn't save the file: {error}"))
}

fn save_bytes(path: &Path, pieces: &[String]) -> Result<(), String> {
    save_bytes_with_replace(path, pieces, MAX_EXPORTED_BINARY_BYTES, |from, to| {
        fs::rename(from, to)
    })
}

/// Saves a file a widget made (a model, a table's numbers, a picture, a sound, a video) after the
/// human chooses the destination in the system dialog. `pieces` are base64 in the standard alphabet, decoded in order and joined, so
/// a long video never crosses to the app as one enormous string.
#[tauri::command]
pub(crate) async fn save_material_bytes(path: String, pieces: Vec<String>) -> Result<(), String> {
    // A video can be hundreds of megabytes: decoded and written off the window's thread.
    tauri::async_runtime::spawn_blocking(move || save_bytes(Path::new(&path), &pieces))
        .await
        .map_err(|error| format!("Couldn't save the file: {error}"))?
}

/// Validates the one external action a generated material may request. Preview documents stay
/// offline; the returned HTTPS URL is opened only after a human click in the host UI.
pub(crate) fn external_url(raw: &str) -> Result<String, String> {
    if raw.len() > 2048 {
        return Err("That web address is too long.".into());
    }
    let parsed = reqwest::Url::parse(raw.trim()).map_err(|_| "That isn't a valid web address.")?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(
            "Generated website links must use HTTPS and cannot contain embedded credentials."
                .into(),
        );
    }
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        // reqwest preserves brackets around IPv6 literals in `host_str()`, so
        // parsing that string as `IpAddr` alone does not recognize them.
        // A colon cannot occur in a DNS host name; reject it before accepting
        // the URL as a public host name.
        || host.contains(':')
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return Err("Generated website links must use a public host name.".into());
    }
    Ok(parsed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_are_atomic_bounded_and_extension_limited() {
        let directory =
            std::env::temp_dir().join(format!("consilium-material-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let document = directory.join("overview.html");
        save_file(&document, "<!doctype html><p>Safe</p>").unwrap();
        assert_eq!(
            std::fs::read_to_string(&document).unwrap(),
            "<!doctype html><p>Safe</p>"
        );
        assert!(save_file(&directory.join("active.exe"), "no").is_err());
        assert!(save_file(Path::new("relative.html"), "no").is_err());
        assert!(save_file(&directory.join("empty.txt"), "").is_err());
        assert!(save_file(
            &directory.join("large.svg"),
            &"x".repeat(MAX_EXPORTED_BYTES + 1)
        )
        .is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn generated_links_are_https_only_and_have_no_embedded_credentials() {
        assert_eq!(
            external_url("https://example.com/map?q=1").unwrap(),
            "https://example.com/map?q=1"
        );
        for url in [
            "http://example.com",
            "javascript:alert(1)",
            "https://user:pass@example.com/",
            "https://localhost/admin",
            "https://127.0.0.1/admin",
            "https://[::1]/admin",
            "https://[fd00::1]/admin",
            "https://[fe80::1]/admin",
            "https://[2606:4700:4700::1111]/admin",
            "https://router.local/admin",
            "not a url",
        ] {
            assert!(external_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn failed_atomic_replace_preserves_the_existing_export() {
        let directory =
            std::env::temp_dir().join(format!("consilium-material-fail-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let document = directory.join("overview.html");
        std::fs::write(&document, "existing").unwrap();

        let error = save_file_with_replace(&document, "replacement", |temporary, destination| {
            assert_eq!(destination, document);
            assert_eq!(std::fs::read_to_string(temporary).unwrap(), "replacement");
            Err(std::io::Error::other("injected replacement failure"))
        })
        .unwrap_err();

        assert!(error.contains("injected replacement failure"));
        assert_eq!(std::fs::read_to_string(&document).unwrap(), "existing");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn export_directory(label: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("consilium-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn bytes_round_trip_across_pieces_whatever_they_are() {
        let directory = export_directory("bytes");
        // Every byte value, so most of it is not UTF-8, cut where a piece ends in padding.
        let bytes: Vec<u8> = (0..=255u8).chain([0xff, 0xfe, 0x00, 0x80]).collect();
        let pieces: Vec<String> = [&bytes[..100], &bytes[100..101], &bytes[101..]]
            .iter()
            .map(|piece| STANDARD.encode(piece))
            .collect();
        assert!(pieces[0].ends_with('=') && pieces[1].ends_with("=="));
        let sound = directory.join("roar.wav");
        save_bytes(&sound, &pieces).unwrap();
        assert_eq!(std::fs::read(&sound).unwrap(), bytes);

        // Saving again replaces the whole file, and leaves no temporary file beside it.
        let video = directory.join("Walk.WEBM");
        save_bytes(&video, &[STANDARD.encode([0x1a, 0x45, 0xdf, 0xa3])]).unwrap();
        save_bytes(&sound, &[STANDARD.encode([7u8, 0, 255])]).unwrap();
        assert_eq!(std::fs::read(&sound).unwrap(), [7u8, 0, 255]);
        assert_eq!(std::fs::read(&video).unwrap(), [0x1a, 0x45, 0xdf, 0xa3]);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn bytes_that_are_not_base64_are_refused_and_nothing_is_written() {
        let directory = export_directory("bytes-bad");
        let sound = directory.join("roar.wav");
        std::fs::write(&sound, "existing").unwrap();
        let good = STANDARD.encode(b"RIFF");
        for bad in ["not base64!", "QUJD\n", "QUJ", "QUJD-_8="] {
            let error = save_bytes(&sound, &[good.clone(), bad.to_string()]).unwrap_err();
            assert!(error.contains("not valid base64"), "{bad}: {error}");
        }
        // Padding ends a piece: two pieces glued into one string are not one piece.
        assert!(save_bytes(&sound, &[format!("{}{good}", STANDARD.encode(b"R"))]).is_err());
        assert!(save_bytes(&sound, &[]).unwrap_err().contains("empty"));
        assert!(save_bytes(&sound, &[String::new()]).unwrap_err().contains("empty"));
        assert_eq!(std::fs::read_to_string(&sound).unwrap(), "existing");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn bytes_are_bounded_and_extension_limited() {
        let directory = export_directory("bytes-bound");
        let piece = STANDARD.encode([1u8; 6]);
        let replace = |from: &Path, to: &Path| fs::rename(from, to);
        let sound = directory.join("roar.wav");
        // Twelve bytes fit a limit of twelve; one piece more does not.
        save_bytes_with_replace(&sound, &[piece.clone(), piece.clone()], 12, replace).unwrap();
        assert_eq!(std::fs::read(&sound).unwrap(), [1u8; 12]);
        for count in [3, 40] {
            let error = save_bytes_with_replace(&sound, &vec![piece.clone(); count], 12, replace)
                .unwrap_err();
            assert!(error.contains("larger than 1 GiB"), "{count}: {error}");
        }
        assert_eq!(std::fs::read(&sound).unwrap(), [1u8; 12]);

        // What a material is saved as stays with `save_material`; nothing that runs is taken.
        for name in [
            "active.exe", "page.html", "drawing.svg", "notes.md", "data.json", "notes.txt",
            "script.js", "run.bat", "roar.wav.exe", "wav", "noextension",
        ] {
            let error = save_bytes(&directory.join(name), &[piece.clone()]).unwrap_err();
            assert!(error.contains(".wav, .webm, or .mp4"), "{name}: {error}");
            assert!(!directory.join(name).exists(), "{name}");
        }
        assert!(save_bytes(Path::new("relative.wav"), &[piece.clone()]).is_err());
        assert!(save_bytes(&directory.join("missing").join("roar.wav"), &[piece.clone()]).is_err());
        let saved = [
            "rex.stl", "rex.obj", "rex.gltf", "rex.glb", "table.csv", "chart.png", "clip.webm",
            "clip.mp4", "Tail.GLTF",
        ];
        for name in saved {
            save_bytes(&directory.join(name), &[piece.clone()]).unwrap();
            assert_eq!(std::fs::read(directory.join(name)).unwrap(), [1u8; 6], "{name}");
        }
        // Those, and the sound saved first: one of each kind a card may save, and no other file.
        assert_eq!(EXPORTED_BINARY_EXTENSIONS.len(), 9);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), saved.len() + 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn failed_atomic_replace_preserves_the_existing_bytes() {
        let directory = export_directory("bytes-fail");
        let video = directory.join("walk.webm");
        std::fs::write(&video, "existing").unwrap();
        let pieces = [STANDARD.encode([0u8, 159, 146, 150])];
        let error = save_bytes_with_replace(&video, &pieces, 1024, |temporary, destination| {
            assert_eq!(destination, video);
            assert_eq!(std::fs::read(temporary).unwrap(), [0u8, 159, 146, 150]);
            Err(std::io::Error::other("injected replacement failure"))
        })
        .unwrap_err();
        assert!(error.contains("injected replacement failure"));
        assert_eq!(std::fs::read_to_string(&video).unwrap(), "existing");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn exports_reject_a_real_symbolic_link_without_changing_its_target() {
        verify_symbolic_link_rejection(|target, link| std::os::unix::fs::symlink(target, link));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires permission to create a Windows file symbolic link"]
    fn windows_exports_reject_a_real_symbolic_link_without_changing_its_target() {
        verify_symbolic_link_rejection(|target, link| std::os::windows::fs::symlink_file(target, link));
    }

    #[cfg(any(unix, windows))]
    fn verify_symbolic_link_rejection(
        symlink: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    ) {
        let directory =
            std::env::temp_dir().join(format!("consilium-material-link-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let target = directory.join("target.txt");
        let link = directory.join("export.txt");
        std::fs::write(&target, "keep").unwrap();
        symlink(&target, &link).unwrap();

        let error = save_file(&link, "replace").unwrap_err();
        assert!(error.contains("symbolic link"));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());

        // The same holds for a sound or a video.
        let sound = directory.join("export.wav");
        std::fs::rename(&link, &sound).unwrap();
        let link = sound;
        let error = save_bytes(&link, &[STANDARD.encode(b"replace")]).unwrap_err();
        assert!(error.contains("symbolic link"));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());

        std::fs::remove_file(link).unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}
