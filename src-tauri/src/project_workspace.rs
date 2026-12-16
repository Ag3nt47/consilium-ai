//! Read-only project-file previews for the in-window workspace.
//!
//! The UI never receives arbitrary native file access. Every preview and every subresource used by
//! an HTML preview is canonicalized beneath one project root. HTML gets its own custom protocol and
//! a sandbox/CSP boundary, so a site can use its local CSS, scripts and images without gaining
//! Tauri access or reaching the network.

use base64::Engine as _;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const TEXT_LIMIT: u64 = 2 * 1024 * 1024;
const ASSET_LIMIT: u64 = 12 * 1024 * 1024;
const SITE_SCAN_LIMIT: usize = 512;
const SITE_SCAN_DEPTH: usize = 4;
const PROTOCOL: &str = "consilium-workspace";

#[derive(Default)]
struct Roots {
    by_token: HashMap<String, PathBuf>,
    by_root: HashMap<PathBuf, String>,
}

fn roots() -> &'static RwLock<Roots> {
    static ROOTS: OnceLock<RwLock<Roots>> = OnceLock::new();
    ROOTS.get_or_init(|| RwLock::new(Roots::default()))
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Preview {
    pub path: String,
    pub name: String,
    /// `html`, `markdown`, `image`, `svg`, or `code`.
    pub kind: String,
    /// Editable text or a data URL. Saved HTML and its assets are also served through `url`.
    pub content: String,
    pub url: Option<String>,
    /// Hash of this file's bytes. Unlike `revision`, this excludes nearby HTML assets and is
    /// therefore suitable for optimistic concurrency checks while a human is editing.
    pub file_revision: String,
    pub revision: String,
    pub size: u64,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveResult {
    Saved { preview: Preview },
    Conflict { current: Preview },
}

fn canonical_root(workspace: &Path) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(workspace)
        .map_err(|error| format!("Couldn't open the project folder: {error}"))?;
    if !root.is_dir() {
        return Err("The conversation's project folder is not a folder.".into());
    }
    Ok(root)
}

fn confined_file(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        root.join(requested)
    };
    let file = std::fs::canonicalize(&candidate)
        .map_err(|error| format!("Couldn't open {}: {error}", requested.display()))?;
    if !file.starts_with(root) {
        return Err("That file is outside the conversation's project folder.".into());
    }
    if !file.is_file() {
        return Err("Choose a regular project file to preview.".into());
    }
    Ok(file)
}

fn relative(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .components()
        .filter_map(|part| match part {
            Component::Normal(value) => Some(value.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn mime(path: &Path) -> &'static str {
    match extension(path).as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

fn preview_kind(path: &Path) -> Option<&'static str> {
    match extension(path).as_str() {
        "html" | "htm" => Some("html"),
        "md" | "markdown" | "mdx" => Some("markdown"),
        "svg" => Some("svg"),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "ico" => Some("image"),
        "txt" | "json" | "jsonl" | "yaml" | "yml" | "toml" | "xml" | "csv" | "tsv" | "css"
        | "scss" | "less" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "rs" | "py" | "rb"
        | "go" | "java" | "kt" | "kts" | "swift" | "c" | "h" | "cc" | "cpp" | "hpp" | "cs"
        | "sh" | "bash" | "zsh" | "fish" | "ps1" | "cmd" | "bat" | "sql" | "graphql" | "vue"
        | "svelte" | "ini" | "conf" | "log" | "diff" | "patch" => Some("code"),
        _ => None,
    }
}

fn percent_encode_segment(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(*byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode_segment(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            decoded.push(u8::from_str_radix(pair, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    let decoded = String::from_utf8(decoded).ok()?;
    (!decoded.is_empty()
        && decoded != "."
        && decoded != ".."
        && !decoded.contains(['/', '\\'])
        && !decoded.contains('\0'))
    .then_some(decoded)
}

fn token_for(root: &Path) -> String {
    if let Some(token) = roots()
        .read()
        .ok()
        .and_then(|guard| guard.by_root.get(root).cloned())
    {
        return token;
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    if let Ok(mut guard) = roots().write() {
        if let Some(existing) = guard.by_root.get(root).cloned() {
            return existing;
        }
        guard.by_root.insert(root.to_path_buf(), token.clone());
        guard.by_token.insert(token.clone(), root.to_path_buf());
    }
    token
}

fn preview_url(root: &Path, relative: &str) -> String {
    let encoded = relative
        .split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/");
    format!("{PROTOCOL}://localhost/{}/{encoded}", token_for(root))
}

fn revision(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn site_revision(file: &Path, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let Some(parent) = file.parent() else {
        return revision(bytes);
    };
    let mut entries = vec![(parent.to_path_buf(), 0usize)];
    let mut found = Vec::new();
    while let Some((directory, depth)) = entries.pop() {
        let Ok(read) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in read.flatten() {
            if found.len() >= SITE_SCAN_LIMIT {
                break;
            }
            if entry
                .file_type()
                .map(|kind| kind.is_symlink())
                .unwrap_or(true)
            {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || matches!(
                    name.as_ref(),
                    "node_modules" | "target" | "dist" | "build" | "out"
                )
            {
                continue;
            }
            let path = entry.path();
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() && depth < SITE_SCAN_DEPTH {
                entries.push((path, depth + 1));
            } else if metadata.is_file()
                && matches!(
                    extension(&path).as_str(),
                    "html"
                        | "htm"
                        | "css"
                        | "js"
                        | "mjs"
                        | "json"
                        | "svg"
                        | "png"
                        | "jpg"
                        | "jpeg"
                        | "gif"
                        | "webp"
                        | "avif"
                        | "ico"
                        | "woff"
                        | "woff2"
                        | "ttf"
                        | "otf"
                )
            {
                let modified = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|duration| duration.as_nanos())
                    .unwrap_or_default();
                found.push((path, metadata.len(), modified));
            }
        }
        if found.len() >= SITE_SCAN_LIMIT {
            break;
        }
    }
    found.sort_by(|left, right| left.0.cmp(&right.0));
    for (path, size, modified) in found {
        hasher.update(path.to_string_lossy().as_bytes());
        hasher.update(size.to_le_bytes());
        hasher.update(modified.to_le_bytes());
    }
    let digest = hasher.finalize();
    digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn preview(workspace: &Path, requested: &str) -> Result<Preview, String> {
    let root = canonical_root(workspace)?;
    let file = confined_file(&root, Path::new(requested.trim()))?;
    let metadata = std::fs::metadata(&file).map_err(|error| error.to_string())?;
    let kind = preview_kind(&file).ok_or_else(|| {
        "This file type has no read-only workspace renderer yet. Open HTML, Markdown, an image/SVG, or a text/code file.".to_string()
    })?;
    let limit = if matches!(kind, "image" | "svg") {
        ASSET_LIMIT
    } else {
        TEXT_LIMIT
    };
    if metadata.len() > limit {
        return Err(format!(
            "This {kind} file is too large for the workspace preview."
        ));
    }
    let bytes =
        std::fs::read(&file).map_err(|error| format!("Couldn't read the project file: {error}"))?;
    let relative = relative(&root, &file);
    let (content, url) = match kind {
        "html" => (
            String::from_utf8(bytes.clone())
                .map_err(|_| "The HTML file is not valid UTF-8.".to_string())?,
            Some(preview_url(&root, &relative)),
        ),
        "image" | "svg" => (
            format!(
                "data:{};base64,{}",
                mime(&file),
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ),
            None,
        ),
        _ => (
            String::from_utf8(bytes.clone())
                .map_err(|_| "The project file is not valid UTF-8 text.".to_string())?,
            None,
        ),
    };
    let file_revision = revision(&bytes);
    Ok(Preview {
        name: file
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| relative.clone()),
        path: relative,
        kind: kind.into(),
        content,
        url,
        revision: if kind == "html" {
            site_revision(&file, &bytes)
        } else {
            file_revision.clone()
        },
        file_revision,
        size: metadata.len(),
    })
}

fn write_if_revision(file: &Path, bytes: &[u8], expected: &str) -> Result<bool, String> {
    let metadata = std::fs::metadata(file)
        .map_err(|error| format!("Couldn't inspect the project file: {error}"))?;
    let name = file.file_name().and_then(|value| value.to_str()).unwrap_or("file");
    let temporary = file.with_file_name(format!(
        ".{name}.consilium-{}-{}.tmp",
        std::process::id(),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ));
    let staged = (|| -> Result<(), String> {
        let mut output = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|error| format!("Couldn't stage the project edit: {error}"))?;
        output
            .write_all(bytes)
            .and_then(|_| output.sync_all())
            .map_err(|error| format!("Couldn't stage the project edit: {error}"))?;
        std::fs::set_permissions(&temporary, metadata.permissions())
            .map_err(|error| format!("Couldn't preserve the project's file permissions: {error}"))?;
        Ok(())
    })();
    if let Err(error) = staged {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }

    // Recheck after the replacement is fully staged. This makes the normal AI/human race a
    // conflict rather than replacing newer bytes. No portable filesystem API offers a true
    // compare-and-swap rename, so this check is intentionally adjacent to the atomic replace.
    let still_current = std::fs::read(file)
        .map(|current| revision(&current) == expected)
        .map_err(|error| format!("Couldn't recheck the project file before saving: {error}"))?;
    if !still_current {
        let _ = std::fs::remove_file(&temporary);
        return Ok(false);
    }
    if let Err(error) = crate::store::replace_file(&temporary, file) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Couldn't save the project file: {error}"));
    }
    Ok(true)
}

/// Saves an editable workspace file only when it still has the exact bytes the human loaded.
/// Conflicts are ordinary results so the editor can present both versions without losing either.
pub fn save(
    workspace: &Path,
    requested: &str,
    content: &str,
    base_revision: &str,
) -> Result<SaveResult, String> {
    if content.len() as u64 > TEXT_LIMIT {
        return Err("This edit is too large for the Project Workspace editor.".into());
    }
    let root = canonical_root(workspace)?;
    let file = confined_file(&root, Path::new(requested.trim()))?;
    let kind = preview_kind(&file)
        .ok_or_else(|| "This file type is not editable in the Project Workspace.".to_string())?;
    if !matches!(kind, "html" | "markdown") {
        return Err("Only HTML and Markdown/book files are editable in Project Workspace v2.".into());
    }
    let current = std::fs::read(&file)
        .map_err(|error| format!("Couldn't read the project file before saving: {error}"))?;
    if revision(&current) != base_revision {
        return preview(&root, &relative(&root, &file))
            .map(|current| SaveResult::Conflict { current });
    }
    if !write_if_revision(&file, content.as_bytes(), base_revision)? {
        return preview(&root, &relative(&root, &file))
            .map(|current| SaveResult::Conflict { current });
    }
    preview(&root, &relative(&root, &file)).map(|preview| SaveResult::Saved { preview })
}

const HTML_CSP: &str = "default-src 'none'; img-src consilium-workspace: http://consilium-workspace.localhost data: blob:; style-src consilium-workspace: http://consilium-workspace.localhost 'unsafe-inline'; script-src consilium-workspace: http://consilium-workspace.localhost 'unsafe-inline'; font-src consilium-workspace: http://consilium-workspace.localhost data:; media-src consilium-workspace: http://consilium-workspace.localhost data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'";

fn protect_html(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let text =
        String::from_utf8(bytes).map_err(|_| "The HTML file is not valid UTF-8.".to_string())?;
    let guard = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{HTML_CSP}\"><meta name=\"referrer\" content=\"no-referrer\">"
    );
    let lower = text.to_ascii_lowercase();
    if let Some(index) = lower
        .find("<head")
        .and_then(|head| lower[head..].find('>').map(|end| head + end + 1))
    {
        let mut protected = String::with_capacity(text.len() + guard.len());
        protected.push_str(&text[..index]);
        protected.push_str(&guard);
        protected.push_str(&text[index..]);
        Ok(protected.into_bytes())
    } else {
        Ok(format!("{guard}{text}").into_bytes())
    }
}

fn protocol_path(uri_path: &str) -> Result<(PathBuf, PathBuf), String> {
    let mut parts = uri_path.trim_start_matches('/').split('/');
    let token = parts
        .next()
        .filter(|value| !value.is_empty())
        .ok_or("Missing preview token.")?;
    let root = roots()
        .read()
        .ok()
        .and_then(|guard| guard.by_token.get(token).cloned())
        .ok_or("This workspace preview has expired.")?;
    let mut relative = PathBuf::new();
    for part in parts {
        relative.push(percent_decode_segment(part).ok_or("Invalid workspace path.")?);
    }
    if relative.as_os_str().is_empty() {
        return Err("Missing workspace file path.".into());
    }
    let requested = root.join(relative);
    let requested = if requested.is_dir() {
        requested.join("index.html")
    } else {
        requested
    };
    let file = confined_file(&root, &requested)?;
    Ok((root, file))
}

fn response(status: u16, content_type: &str, body: Vec<u8>) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header(tauri::http::header::CONTENT_TYPE, content_type)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*")
        .header("Content-Security-Policy", HTML_CSP)
        .body(body)
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

pub fn protocol(request: tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let result = (|| {
        let (_, file) = protocol_path(request.uri().path())?;
        let metadata = std::fs::metadata(&file).map_err(|error| error.to_string())?;
        if metadata.len() > ASSET_LIMIT {
            return Err("The requested workspace asset is too large.".to_string());
        }
        let bytes = std::fs::read(&file).map_err(|error| error.to_string())?;
        let bytes = if matches!(extension(&file).as_str(), "html" | "htm") {
            protect_html(bytes)?
        } else {
            bytes
        };
        Ok((mime(&file), bytes))
    })();
    match result {
        Ok((content_type, body)) => response(200, content_type, body),
        Err(error) => response(404, "text/plain; charset=utf-8", error.into_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("consilium-workspace-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("site/assets")).unwrap();
        std::fs::write(
            root.join("site/index.html"),
            "<!doctype html><html><head><title>Demo</title></head><body><script src=\"assets/app.js\"></script></body></html>",
        )
        .unwrap();
        std::fs::write(
            root.join("site/assets/app.js"),
            "document.body.dataset.ready = 'yes';",
        )
        .unwrap();
        std::fs::write(root.join("notes.md"), "# Safe\n\nHello").unwrap();
        root
    }

    #[test]
    fn previews_supported_files_and_registers_a_stable_html_route() {
        let root = fixture();
        let first = preview(&root, "site/index.html").unwrap();
        let second = preview(&root, &root.join("site/index.html").to_string_lossy()).unwrap();
        assert_eq!(first.kind, "html");
        assert_eq!(first.url, second.url);
        assert_eq!(first.path, "site/index.html");
        assert!(first.content.contains("<!doctype html>"));
        let markdown = preview(&root, "notes.md").unwrap();
        assert_eq!(markdown.kind, "markdown");
        assert!(markdown.content.contains("# Safe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_parent_traversal_symlinks_binary_files_and_large_text() {
        let root = fixture();
        let outside = root.with_extension("outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        assert!(preview(&root, &outside.to_string_lossy())
            .unwrap_err()
            .contains("outside"));
        std::fs::write(root.join("unknown.bin"), [0, 1, 2]).unwrap();
        assert!(preview(&root, "unknown.bin").is_err());
        std::fs::write(root.join("huge.txt"), vec![b'x'; TEXT_LIMIT as usize + 1]).unwrap();
        assert!(preview(&root, "huge.txt")
            .unwrap_err()
            .contains("too large"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("escape.md")).unwrap();
            assert!(preview(&root, "escape.md").unwrap_err().contains("outside"));
        }
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_file(outside).unwrap();
    }

    #[test]
    fn protocol_serves_only_registered_local_assets_with_a_network_blocking_csp() {
        let root = fixture();
        let opened = preview(&root, "site/index.html").unwrap();
        let url = reqwest::Url::parse(opened.url.as_deref().unwrap()).unwrap();
        let request = tauri::http::Request::builder()
            .uri(url.as_str())
            .body(Vec::new())
            .unwrap();
        let served = protocol(request);
        assert_eq!(served.status(), 200);
        let body = String::from_utf8(served.body().clone()).unwrap();
        assert!(body.contains("Content-Security-Policy"));
        assert!(body.contains("connect-src 'none'"));
        assert!(body.contains("navigate-to 'none'"));
        assert!(!body.contains("allow-same-origin"));

        let asset_url = opened.url.unwrap().replace("index.html", "assets/app.js");
        let asset = protocol(
            tauri::http::Request::builder()
                .uri(asset_url)
                .body(Vec::new())
                .unwrap(),
        );
        assert_eq!(asset.status(), 200);
        assert_eq!(
            asset.headers()[tauri::http::header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn html_revision_changes_when_a_nearby_asset_changes() {
        let root = fixture();
        let before = preview(&root, "site/index.html").unwrap().revision;
        std::fs::write(
            root.join("site/assets/app.js"),
            "document.body.dataset.ready = 'updated';",
        )
        .unwrap();
        let after = preview(&root, "site/index.html").unwrap().revision;
        assert_ne!(before, after);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn edits_markdown_and_html_only_when_the_loaded_file_is_still_current() {
        let root = fixture();
        let markdown = preview(&root, "notes.md").unwrap();
        let saved = save(&root, "notes.md", "# Revised\n\nHuman edit", &markdown.file_revision).unwrap();
        let SaveResult::Saved { preview: saved } = saved else { panic!("expected save") };
        assert_eq!(saved.content, "# Revised\n\nHuman edit");

        let html = preview(&root, "site/index.html").unwrap();
        let saved = save(
            &root,
            "site/index.html",
            "<!doctype html><p>Edited</p>",
            &html.file_revision,
        )
        .unwrap();
        assert!(matches!(saved, SaveResult::Saved { .. }));
        assert!(std::fs::read_to_string(root.join("site/index.html")).unwrap().contains("Edited"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_newer_external_edit_is_returned_as_a_conflict_and_never_overwritten() {
        let root = fixture();
        let loaded = preview(&root, "notes.md").unwrap();
        std::fs::write(root.join("notes.md"), "# AI version\n\nKeep me").unwrap();
        let result = save(&root, "notes.md", "# Human draft", &loaded.file_revision).unwrap();
        let SaveResult::Conflict { current } = result else { panic!("expected conflict") };
        assert!(current.content.contains("AI version"));
        assert_eq!(std::fs::read_to_string(root.join("notes.md")).unwrap(), "# AI version\n\nKeep me");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn code_files_and_oversized_edits_stay_read_only() {
        let root = fixture();
        std::fs::write(root.join("tool.rs"), "fn main() {}\n").unwrap();
        let code = preview(&root, "tool.rs").unwrap();
        assert!(save(&root, "tool.rs", "fn changed() {}", &code.file_revision)
            .unwrap_err()
            .contains("Only HTML and Markdown"));
        let markdown = preview(&root, "notes.md").unwrap();
        assert!(save(
            &root,
            "notes.md",
            &"x".repeat(TEXT_LIMIT as usize + 1),
            &markdown.file_revision,
        )
        .unwrap_err()
        .contains("too large"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
