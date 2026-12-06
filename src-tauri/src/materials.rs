//! Bounded native export for validated generative materials.

use std::path::Path;

const MAX_EXPORTED_BYTES: usize = 512 * 1024;

fn save_file(path: &Path, content: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Choose an absolute export path.".into());
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "html" | "svg" | "md" | "json" | "txt") {
        return Err("Material exports must end in .html, .svg, .md, .json, or .txt.".into());
    }
    if content.is_empty() || content.len() > MAX_EXPORTED_BYTES || content.contains('\0') {
        return Err("Material export is empty, invalid, or larger than 512 KiB.".into());
    }
    if !path.parent().is_some_and(|parent| parent.is_dir()) {
        return Err("The export folder does not exist.".into());
    }
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err("Choose a regular file, not a symbolic link.".into());
    }
    crate::store::write_atomic(path, content.as_bytes())
        .map_err(|error| format!("Couldn't save the material: {error}"))
}

/// Saves a validated native material after the human chooses the destination in the system dialog.
#[tauri::command]
pub(crate) fn save_material(path: String, content: String) -> Result<(), String> {
    save_file(Path::new(&path), &content)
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

    #[cfg(unix)]
    #[test]
    fn exports_reject_a_real_symbolic_link_without_changing_its_target() {
        use std::os::unix::fs::symlink;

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
