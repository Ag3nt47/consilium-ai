//! Bounded native export for validated generative materials.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const MAX_EXPORTED_BYTES: usize = 512 * 1024;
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

fn check_binary_destination(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Choose an absolute export path.".into());
    }
    if !EXPORTED_BINARY_EXTENSIONS.contains(&extension(path).as_str()) {
        return Err(
            "A card's export must end in .stl, .obj, .gltf, .glb, .csv, .png, .wav, .webm, or .mp4."
                .into(),
        );
    }
    check_destination(path)
}

#[path = "staged_export.rs"]
pub(crate) mod staged_export;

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

        std::fs::remove_file(link).unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}
