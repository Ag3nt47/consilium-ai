//! Read-only project-file previews for the in-window workspace.
//!
//! The UI never receives arbitrary native file access. Every preview and every subresource used by
//! an HTML preview is canonicalized beneath one project root. HTML gets its own custom protocol and
//! a sandbox/CSP boundary, so a site can use its local CSS, scripts and images without gaining
//! Tauri access or reaching the network.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const TEXT_LIMIT: u64 = 2 * 1024 * 1024;
const ASSET_LIMIT: u64 = 12 * 1024 * 1024;
const MODEL_LIMIT: u64 = 32 * 1024 * 1024;
const SITE_SCAN_LIMIT: usize = 512;
const SITE_SCAN_DEPTH: usize = 4;
#[cfg(test)]
const PROTOCOL: &str = "consilium-workspace";
const SYNC_FILE_LIMIT: u64 = 8 * 1024 * 1024;
const SYNC_TOTAL_LIMIT: u64 = 16 * 1024 * 1024;
const SYNC_FILE_COUNT: usize = 16;
pub(crate) const LINKED_PREFIX: &str = "@linked/";

/// WebView2's ordinary navigation callback covers only the main frame. Project previews share the
/// main webview with explicitly requested live Material cards, so install a guard only on iframes
/// carrying the Project Workspace name. Remote Material frames keep their existing behavior.
#[cfg(windows)]
pub mod windows_navigation {
    use std::sync::atomic::{AtomicBool, Ordering};

    static READY: AtomicBool = AtomicBool::new(false);

    fn allowed(uri: &str) -> bool {
        uri == "about:blank"
            || uri.starts_with("consilium-workspace://localhost/")
            || uri.starts_with("http://consilium-workspace.localhost/")
    }

    pub fn ready() -> bool {
        READY.load(Ordering::Acquire)
    }

    pub fn install(window: &tauri::WebviewWindow) -> tauri::Result<()> {
        window.with_webview(|platform| {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                ICoreWebView2Frame2, ICoreWebView2_4,
            };
            use webview2_com::{
                take_pwstr, FrameCreatedEventHandler, FrameNavigationStartingEventHandler,
            };
            use windows_core::{Interface, PWSTR};

            let result = (|| -> windows_core::Result<()> {
                let controller = platform.controller();
                let webview = unsafe { controller.CoreWebView2()? };
                let webview4: ICoreWebView2_4 = webview.cast()?;
                let created = FrameCreatedEventHandler::create(Box::new(|_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let frame = unsafe { args.Frame()? };
                    let mut name = PWSTR::null();
                    unsafe { frame.Name(&mut name)? };
                    if take_pwstr(name) != "consilium-project-workspace-preview" {
                        return Ok(());
                    }
                    let frame2: ICoreWebView2Frame2 = frame.cast()?;
                    let navigation =
                        FrameNavigationStartingEventHandler::create(Box::new(|_, args| {
                            if let Some(args) = args {
                                let mut uri = PWSTR::null();
                                unsafe { args.Uri(&mut uri)? };
                                if !allowed(&take_pwstr(uri)) {
                                    unsafe { args.SetCancel(true)? };
                                }
                            }
                            Ok(())
                        }));
                    let mut token = 0;
                    unsafe { frame2.add_NavigationStarting(&navigation, &mut token)? };
                    Ok(())
                }));
                let mut token = 0;
                unsafe { webview4.add_FrameCreated(&created, &mut token)? };
                Ok(())
            })();
            match result {
                Ok(()) => READY.store(true, Ordering::Release),
                Err(error) => eprintln!("Project Workspace navigation guard: {error}"),
            }
        })
    }
}

#[derive(Default)]
struct Roots {
    by_token: HashMap<String, PathBuf>,
    by_conversation: HashMap<String, ConversationRoot>,
}

#[derive(Clone)]
struct ConversationRoot {
    root: PathBuf,
    token: String,
}

fn roots() -> &'static RwLock<Roots> {
    static ROOTS: OnceLock<RwLock<Roots>> = OnceLock::new();
    ROOTS.get_or_init(|| RwLock::new(Roots::default()))
}

/// Expires every custom-protocol URL issued for one conversation. Assignment commands call this
/// after changing or clearing the effective project so an iframe cannot keep reading its previous
/// project while the UI is waiting to refresh.
pub fn revoke_conversation(conversation: &str) {
    let mut guard = roots()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(expired) = guard.by_conversation.remove(conversation) {
        guard.by_token.remove(&expired.token);
    }
}

/// The council default can be inherited by any conversation, so changing it expires all preview
/// capabilities. Explicitly assigned conversations simply obtain an equivalent fresh token on
/// their next refresh.
pub fn revoke_all() {
    let mut guard = roots()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.by_conversation.clear();
    guard.by_token.clear();
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Preview {
    pub path: String,
    pub name: String,
    /// `html`, `markdown`, `mermaid`, `model`, `step`, `image`, `svg`, or `code`.
    pub kind: String,
    /// Editable text or a data URL. For HTML, `url` is a tokenized protocol route for its assets.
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

#[derive(Debug)]
pub(crate) struct SyncFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct SyncBundle {
    pub main: String,
    pub revision: String,
    pub files: Vec<SyncFile>,
    pub omitted: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct LinkedManifest {
    version: u32,
    conversation: String,
    transfer: String,
    owner: String,
    main: String,
    revision: String,
}

fn canonical_root(workspace: &Path) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(workspace)
        .map_err(|error| format!("Couldn't open the project folder: {error}"))?;
    if !root.is_dir() {
        return Err("The conversation's project folder is not a folder.".into());
    }
    Ok(root)
}

struct ConfinedFile {
    file: File,
    path: PathBuf,
    size: u64,
}

fn same_file(left: &File, right: &File) -> Result<bool, String> {
    let left = same_file::Handle::from_file(left.try_clone().map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    let right = same_file::Handle::from_file(right.try_clone().map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    Ok(left == right)
}

fn confined_file(root: &Path, requested: &Path) -> Result<ConfinedFile, String> {
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        root.join(requested)
    };
    let candidate = if candidate.is_dir() {
        candidate.join("index.html")
    } else {
        candidate
    };
    // Open first, then validate the final pathname and compare the opened object with a second
    // handle to that final path. A symlink or rename between validation and reading therefore
    // either keeps us on the already-open project file or fails closed; it can never redirect the
    // later read outside the project.
    let file = File::open(&candidate)
        .map_err(|error| format!("Couldn't open {}: {error}", requested.display()))?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("Choose a regular project file to preview.".into());
    }
    let final_path = std::fs::canonicalize(&candidate)
        .map_err(|error| format!("Couldn't open {}: {error}", requested.display()))?;
    if !final_path.starts_with(root) {
        return Err("That file is outside the conversation's project folder.".into());
    }
    let final_handle = File::open(&final_path)
        .map_err(|error| format!("Couldn't verify the project file: {error}"))?;
    if !same_file(&file, &final_handle)? {
        return Err("The project file changed while it was being opened. Try again.".into());
    }
    Ok(ConfinedFile {
        file,
        path: final_path,
        size: metadata.len(),
    })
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

fn safe_relative_path(value: &str) -> Option<PathBuf> {
    let path = Path::new(value);
    if value.is_empty() || path.is_absolute() || value.contains(['\0', '\\']) {
        return None;
    }
    let mut safe = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(value) => safe.push(value),
            _ => return None,
        }
    }
    let normalized = safe
        .components()
        .filter_map(|part| match part {
            Component::Normal(value) => Some(value.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    (!safe.as_os_str().is_empty() && normalized == value).then_some(safe)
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
        "stl" => "model/stl",
        "gltf" => "model/gltf+json",
        "glb" => "model/gltf-binary",
        "step" | "stp" => "model/step",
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
        "mmd" | "mermaid" => Some("mermaid"),
        "stl" | "gltf" | "glb" => Some("model"),
        "step" | "stp" => Some("step"),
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

fn token_for(conversation: &str, root: &Path) -> String {
    let mut guard = roots()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = guard.by_conversation.get(conversation) {
        if existing.root == root {
            return existing.token.clone();
        }
    }
    if let Some(expired) = guard.by_conversation.remove(conversation) {
        guard.by_token.remove(&expired.token);
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    guard.by_token.insert(token.clone(), root.to_path_buf());
    guard.by_conversation.insert(
        conversation.to_string(),
        ConversationRoot {
            root: root.to_path_buf(),
            token: token.clone(),
        },
    );
    token
}

fn preview_route(conversation: &str, root: &Path, relative: &str) -> String {
    let encoded = relative
        .split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/");
    format!("{}/{encoded}", token_for(conversation, root))
}

fn revision(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn full_revision(files: &[SyncFile]) -> String {
    let mut hasher = Sha256::new();
    for file in files {
        hasher.update((file.path.len() as u64).to_le_bytes());
        hasher.update(file.path.as_bytes());
        hasher.update((file.bytes.len() as u64).to_le_bytes());
        hasher.update(&file.bytes);
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parenthesized_values(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'(' {
            let start = index + 1;
            index = start;
            while index < bytes.len() && bytes[index] != b')' && bytes[index] != b'\n' {
                index += 1;
            }
            if index < bytes.len() && bytes[index] == b')' {
                values.push(
                    text[start..index]
                        .trim_matches(['\'', '\"'])
                        .trim()
                        .to_string(),
                );
            }
        }
        index += 1;
    }
    values
}

fn html_attribute_values(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut values = Vec::new();
    for attribute in ["src", "href", "poster"] {
        let needle = format!("{attribute}=");
        let mut offset = 0;
        while let Some(found) = lower[offset..].find(&needle) {
            let mut start = offset + found + needle.len();
            while text
                .as_bytes()
                .get(start)
                .is_some_and(u8::is_ascii_whitespace)
            {
                start += 1;
            }
            let Some(&quote) = text.as_bytes().get(start) else {
                break;
            };
            let (value_start, terminator) = if matches!(quote, b'\'' | b'\"') {
                (start + 1, Some(quote))
            } else {
                (start, None)
            };
            let mut end = value_start;
            while let Some(&byte) = text.as_bytes().get(end) {
                if terminator.is_some_and(|value| value == byte)
                    || (terminator.is_none() && (byte.is_ascii_whitespace() || byte == b'>'))
                {
                    break;
                }
                end += 1;
            }
            if end > value_start {
                values.push(text[value_start..end].to_string());
            }
            offset = end.saturating_add(1);
        }
    }
    values.extend(parenthesized_values(text));
    values
}

fn gltf_uris(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(uri) = map.get("uri").and_then(serde_json::Value::as_str) {
                out.push(uri.to_string());
            }
            for value in map.values() {
                gltf_uris(value, out);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                gltf_uris(value, out);
            }
        }
        _ => {}
    }
}

fn referenced_values(text: &str, extension: &str) -> Vec<String> {
    match extension {
        "html" | "htm" => html_attribute_values(text),
        "css" | "md" | "markdown" | "mdx" => parenthesized_values(text),
        "gltf" => {
            let mut out = Vec::new();
            if let Ok(value) = serde_json::from_str(text) {
                gltf_uris(&value, &mut out);
            }
            out
        }
        _ => Vec::new(),
    }
}

fn local_reference(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.is_empty()
        || value.starts_with(['#', '\\'])
        || value.starts_with("//")
        || value.contains("://")
        || value.starts_with("data:")
        || value.starts_with("blob:")
        || value.starts_with("javascript:")
    {
        return None;
    }
    let end = value.find(['?', '#']).unwrap_or(value.len());
    let value = &value[..end];
    (!value.is_empty()).then_some(value)
}

/// Collects only the selected file and bounded project-local assets it names. This deliberately
/// does not walk the project tree: linked workspaces must never pull node_modules or build output.
pub(crate) fn sync_bundle(workspace: &Path, requested: &str) -> Result<SyncBundle, String> {
    let root = canonical_root(workspace)?;
    let main = confined_file(&root, Path::new(requested.trim()))?;
    let main_path = main.path;
    let main_relative = relative(&root, &main_path);
    let mut pending = vec![main_path.clone()];
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    let mut omitted = 0usize;
    let mut total = 0u64;

    while let Some(requested) = pending.pop() {
        let opened = confined_file(&root, &requested)?;
        let file = opened.path;
        if !seen.insert(file.clone()) {
            continue;
        }
        if opened.size > SYNC_FILE_LIMIT
            || total.saturating_add(opened.size) > SYNC_TOTAL_LIMIT
            || files.len() >= SYNC_FILE_COUNT
        {
            if file == main_path {
                return Err("The open workspace file is too large to copy to linked computers (8 MB maximum).".into());
            }
            omitted += 1;
            continue;
        }
        let bytes = bounded_read(opened.file, SYNC_FILE_LIMIT)?;
        total += bytes.len() as u64;
        let path = relative(&root, &file);
        let file_extension = extension(&file);
        let references = if matches!(
            file_extension.as_str(),
            "html" | "htm" | "css" | "md" | "markdown" | "mdx" | "gltf"
        ) {
            std::str::from_utf8(&bytes)
                .ok()
                .map(|text| referenced_values(text, &file_extension))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        files.push(SyncFile { path, bytes });
        if let Some(parent) = file.parent() {
            for candidate in references {
                let Some(candidate) = local_reference(&candidate) else {
                    continue;
                };
                let joined = if candidate.starts_with('/') {
                    root.join(candidate.trim_start_matches('/'))
                } else {
                    parent.join(candidate)
                };
                if let Ok(asset) = std::fs::canonicalize(joined) {
                    if asset.starts_with(&root) && asset.is_file() && !seen.contains(&asset) {
                        pending.push(asset);
                    }
                }
            }
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let revision = full_revision(&files);
    Ok(SyncBundle {
        main: main_relative,
        revision,
        files,
        omitted,
    })
}

fn linked_root(data: &Path, conversation: &str, transfer: &str) -> Result<PathBuf, String> {
    if !crate::store::valid_id(conversation)
        || transfer.len() != 32
        || !transfer.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Invalid linked workspace identity.".into());
    }
    Ok(data
        .join("link")
        .join("workspaces")
        .join("mirrors")
        .join(conversation)
        .join(transfer))
}

/// Opens a durable attachment-like copy received over PeerLink. The manifest binds the opaque
/// transfer id to this conversation, and every requested file is canonicalized beneath it.
pub fn preview_linked(data: &Path, conversation: &str, requested: &str) -> Result<Preview, String> {
    let rest = requested
        .strip_prefix(LINKED_PREFIX)
        .ok_or("Invalid linked workspace path.")?;
    let (transfer, path) = rest
        .split_once('/')
        .ok_or("Invalid linked workspace path.")?;
    let root = linked_root(data, conversation, transfer)?;
    let manifest: LinkedManifest = serde_json::from_slice(
        &std::fs::read(root.join("workspace.json"))
            .map_err(|_| "This linked workspace copy is no longer available.".to_string())?,
    )
    .map_err(|_| "The linked workspace manifest is invalid.".to_string())?;
    if manifest.version != 1
        || manifest.conversation != conversation
        || manifest.transfer != transfer
    {
        return Err("The linked workspace manifest does not match this conversation.".into());
    }
    let path = safe_relative_path(path).ok_or("Invalid linked workspace file path.")?;
    let linked_scope = format!("{conversation}:linked:{transfer}");
    let mut opened = preview(
        &linked_scope,
        &root.join("files"),
        path.to_string_lossy().as_ref(),
    )?;
    // Keep the opaque mirror identity in UI state. Returning only the project-relative suffix
    // would make the next refresh reopen a same-named file from the local project instead.
    opened.path = requested.to_string();
    Ok(opened)
}

pub(crate) fn store_linked_bundle(
    data: &Path,
    conversation: &str,
    transfer: &str,
    owner: &str,
    main: &str,
    revision: &str,
    mut files: Vec<SyncFile>,
) -> Result<String, String> {
    let root = linked_root(data, conversation, transfer)?;
    let total = files.iter().try_fold(0u64, |total, file| {
        (file.bytes.len() as u64 <= SYNC_FILE_LIMIT)
            .then(|| total.checked_add(file.bytes.len() as u64))
            .flatten()
    });
    if !valid_workspace_revision(revision)
        || revision.get(..32) != Some(transfer)
        || safe_relative_path(main).is_none()
        || files.is_empty()
        || files.len() > SYNC_FILE_COUNT
        || total.is_none_or(|total| total > SYNC_TOTAL_LIMIT)
        || files
            .iter()
            .any(|file| safe_relative_path(&file.path).is_none())
    {
        return Err("Linked workspace manifest is invalid.".into());
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    if files.windows(2).any(|pair| pair[0].path == pair[1].path)
        || full_revision(&files) != revision
    {
        return Err("Linked workspace files do not match their manifest revision.".into());
    }
    let parent = root.parent().ok_or("Invalid linked workspace folder.")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = parent.join(format!(".{transfer}-{}.tmp", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir(&temporary).map_err(|error| error.to_string())?;
    let result = (|| -> Result<(), String> {
        let mut has_main = false;
        for file in files {
            let path = safe_relative_path(&file.path)
                .ok_or("Linked workspace contains an invalid path.")?;
            has_main |= file.path == main;
            let destination = temporary.join("files").join(path);
            if let Some(folder) = destination.parent() {
                std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            }
            crate::store::write_atomic(&destination, &file.bytes)
                .map_err(|error| format!("Couldn't store a linked workspace file: {error}"))?;
        }
        if !has_main {
            return Err("Linked workspace is missing its open file.".into());
        }
        let manifest = LinkedManifest {
            version: 1,
            conversation: conversation.to_string(),
            transfer: transfer.to_string(),
            owner: owner.to_string(),
            main: main.to_string(),
            revision: revision.to_string(),
        };
        crate::store::write_atomic(
            &temporary.join("workspace.json"),
            &serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&temporary);
        return Err(error);
    }
    if root.exists() {
        let stale = parent.join(format!(
            ".{transfer}-{}.stale",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::rename(&root, &stale).map_err(|error| {
            format!("Couldn't replace an invalid linked workspace copy: {error}")
        })?;
        if let Err(error) = std::fs::rename(&temporary, &root) {
            let _ = std::fs::rename(&stale, &root);
            let _ = std::fs::remove_dir_all(&temporary);
            return Err(format!(
                "Couldn't publish the linked workspace copy: {error}"
            ));
        }
        let _ = std::fs::remove_dir_all(stale);
    } else if let Err(error) = std::fs::rename(&temporary, &root) {
        let _ = std::fs::remove_dir_all(&temporary);
        return Err(format!(
            "Couldn't publish the linked workspace copy: {error}"
        ));
    }
    Ok(format!("{LINKED_PREFIX}{transfer}/{main}"))
}

fn valid_workspace_revision(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn site_revision(root: &Path, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let mut entries = vec![(root.to_path_buf(), 0usize)];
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

fn gltf_revision(root: &Path, file: &Path, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let Some(parent) = file.parent() else {
        return revision(bytes);
    };
    let mut assets = std::str::from_utf8(bytes)
        .ok()
        .map(|text| referenced_values(text, "gltf"))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| local_reference(&value).map(str::to_owned))
        .filter_map(|value| {
            let candidate = if value.starts_with('/') {
                root.join(value.trim_start_matches('/'))
            } else {
                parent.join(value)
            };
            std::fs::canonicalize(candidate).ok()
        })
        .filter(|asset| asset.starts_with(root) && asset.is_file())
        .collect::<Vec<_>>();
    assets.sort();
    assets.dedup();
    for asset in assets {
        let Ok(metadata) = std::fs::metadata(&asset) else {
            continue;
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        hasher.update(relative(root, &asset).as_bytes());
        hasher.update(metadata.len().to_le_bytes());
        hasher.update(modified.to_le_bytes());
    }
    let digest = hasher.finalize();
    digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn bounded_read(mut file: File, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::io::Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Couldn't read the project file: {error}"))?;
    if bytes.len() as u64 > limit {
        return Err("The project file is too large for the workspace preview.".into());
    }
    Ok(bytes)
}

fn preview_from_bytes(
    conversation: &str,
    root: &Path,
    file: &Path,
    bytes: Vec<u8>,
) -> Result<Preview, String> {
    let kind = preview_kind(file)
        .or_else(|| (!extension(file).is_empty()).then_some("module"))
        .ok_or_else(|| {
            "This file has no extension for a workspace renderer to claim.".to_string()
        })?;
    let relative = relative(root, file);
    let (content, url) = match kind {
        "html" => (
            String::from_utf8(bytes.clone())
                .map_err(|_| "The HTML file is not valid UTF-8.".to_string())?,
            Some(preview_route(conversation, root, &relative)),
        ),
        "image" | "svg" => (
            format!(
                "data:{};base64,{}",
                mime(file),
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ),
            None,
        ),
        "model" | "step" | "module" => (
            String::new(),
            Some(preview_route(conversation, root, &relative)),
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
            site_revision(root, &bytes)
        } else if extension(file) == "gltf" {
            gltf_revision(root, file, &bytes)
        } else {
            file_revision.clone()
        },
        file_revision,
        size: bytes.len() as u64,
    })
}

pub fn preview(conversation: &str, workspace: &Path, requested: &str) -> Result<Preview, String> {
    let root = canonical_root(workspace)?;
    // Register the conversation's effective root before opening the requested file. Even a failed
    // refresh after project reassignment must expire the old iframe URL.
    let _ = token_for(conversation, &root);
    let opened = confined_file(&root, Path::new(requested.trim()))?;
    let kind = preview_kind(&opened.path)
        .or_else(|| (!extension(&opened.path).is_empty()).then_some("module"))
        .ok_or_else(|| {
            "This file has no extension for a workspace renderer to claim.".to_string()
        })?;
    let limit = match kind {
        "image" | "svg" => ASSET_LIMIT,
        "model" | "step" | "module" => MODEL_LIMIT,
        _ => TEXT_LIMIT,
    };
    if opened.size > limit {
        return Err(format!(
            "This {kind} file is too large for the workspace preview."
        ));
    }
    let file = opened.path;
    let bytes = bounded_read(opened.file, limit)?;
    preview_from_bytes(conversation, &root, &file, bytes)
}

#[cfg(windows)]
fn replace_project_file(replaced: &Path, replacement: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_WRITE_THROUGH};

    let replaced: Vec<u16> = replaced.as_os_str().encode_wide().chain(Some(0)).collect();
    let replacement: Vec<u16> = replacement
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // ReplaceFileW atomically carries forward the destination's ACLs, encryption, compression,
    // named streams and other file identity metadata. Do not ignore ACL merge failures.
    let result = unsafe {
        ReplaceFileW(
            replaced.as_ptr(),
            replacement.as_ptr(),
            std::ptr::null(),
            REPLACEFILE_WRITE_THROUGH,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_project_file(replaced: &Path, replacement: &Path) -> std::io::Result<()> {
    std::fs::rename(replacement, replaced)
}

fn replace_if_revision_with(
    temporary: &Path,
    file: &Path,
    expected: &str,
    mut replace: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<bool, String> {
    let mut last = None;
    for attempt in 0..5u64 {
        // A Windows sharing violation can make replacement retryable. Recheck immediately before
        // every attempt so an edit made during that wait becomes a conflict instead of being lost.
        let still_current = std::fs::read(file)
            .map(|current| revision(&current) == expected)
            .map_err(|error| format!("Couldn't recheck the project file before saving: {error}"))?;
        if !still_current {
            let _ = std::fs::remove_file(temporary);
            return Ok(false);
        }
        match replace(file, temporary) {
            Ok(()) => return Ok(true),
            Err(error) => last = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
    }
    let _ = std::fs::remove_file(temporary);
    Err(format!(
        "Couldn't atomically save the project file; the original was left unchanged: {}",
        last.unwrap_or_else(|| std::io::Error::other("replacement failed"))
    ))
}

fn write_if_revision(file: &Path, bytes: &[u8], expected: &str) -> Result<bool, String> {
    let metadata = std::fs::metadata(file)
        .map_err(|error| format!("Couldn't inspect the project file: {error}"))?;
    let name = file
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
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
        std::fs::set_permissions(&temporary, metadata.permissions()).map_err(|error| {
            format!("Couldn't preserve the project's file permissions: {error}")
        })?;
        Ok(())
    })();
    if let Err(error) = staged {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }

    // Project files never use the store's in-place fallback: if an atomic replacement is not
    // available, leave the live file untouched rather than truncating it before a short write.
    replace_if_revision_with(&temporary, file, expected, replace_project_file)
}

/// Saves an editable workspace file only when it still has the exact bytes the human loaded.
/// Conflicts are ordinary results so the editor can present both versions without losing either.
pub fn save(
    conversation: &str,
    workspace: &Path,
    requested: &str,
    content: &str,
    base_revision: &str,
) -> Result<SaveResult, String> {
    if requested.trim().starts_with(LINKED_PREFIX) {
        return Err("Linked workspace mirrors are read-only.".into());
    }
    if content.len() as u64 > TEXT_LIMIT {
        return Err("This edit is too large for the Project Workspace editor.".into());
    }
    let root = canonical_root(workspace)?;
    let opened = confined_file(&root, Path::new(requested.trim()))?;
    let file = opened.path;
    let kind = preview_kind(&file)
        .ok_or_else(|| "This file type is not editable in the Project Workspace.".to_string())?;
    if !matches!(kind, "html" | "markdown") {
        return Err(
            "Only HTML and Markdown/book files are editable in Project Workspace v2.".into(),
        );
    }
    let current = bounded_read(opened.file, TEXT_LIMIT)?;
    if revision(&current) != base_revision {
        return preview(conversation, &root, &relative(&root, &file))
            .map(|current| SaveResult::Conflict { current });
    }
    if !write_if_revision(&file, content.as_bytes(), base_revision)? {
        return preview(conversation, &root, &relative(&root, &file))
            .map(|current| SaveResult::Conflict { current });
    }
    // Return the bytes this save committed. Reopening here could misattribute a subsequent AI or
    // application write as the human's saved revision; the live watcher will report it separately.
    preview_from_bytes(conversation, &root, &file, content.as_bytes().to_vec())
        .map(|preview| SaveResult::Saved { preview })
}

const HTML_CSP: &str = "default-src 'none'; img-src consilium-workspace: http://consilium-workspace.localhost data: blob:; style-src consilium-workspace: http://consilium-workspace.localhost 'unsafe-inline'; script-src consilium-workspace: http://consilium-workspace.localhost 'unsafe-inline'; font-src consilium-workspace: http://consilium-workspace.localhost data:; media-src consilium-workspace: http://consilium-workspace.localhost data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'";

fn prefix_root_css(text: &str, token: &str) -> String {
    static ROOT_CSS_URL: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = ROOT_CSS_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)(url\(\s*[\"']?)/([^/])"#).expect("workspace root CSS URL regex")
    });
    let replacement = format!("${{1}}/{token}/${{2}}");
    pattern.replace_all(text, replacement.as_str()).into_owned()
}

fn prefix_root_attributes(text: &str, token: &str) -> String {
    static ROOT_ATTRIBUTE: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = ROOT_ATTRIBUTE.get_or_init(|| {
        regex::Regex::new(r#"(?i)(\b(?:src|href|poster|action|formaction)\s*=\s*[\"']?)/([^/])"#)
            .expect("workspace root-attribute regex")
    });
    let replacement = format!("${{1}}/{token}/${{2}}");
    let lower = text.to_ascii_lowercase();
    let mut output = String::with_capacity(text.len() + 64);
    let mut cursor = 0;
    while let Some(start) = text[cursor..].find('<').map(|index| cursor + index) {
        output.push_str(&text[cursor..start]);
        if lower[start..].starts_with("<!--") {
            if let Some(end) = lower[start + 4..]
                .find("-->")
                .map(|index| start + 4 + index + 3)
            {
                output.push_str(&text[start..end]);
                cursor = end;
                continue;
            }
        }
        let mut quote = None;
        let mut end = None;
        for (offset, character) in text[start..].char_indices() {
            match (quote, character) {
                (Some(open), value) if value == open => quote = None,
                (None, '\'' | '"') => quote = Some(character),
                (None, '>') => {
                    end = Some(start + offset + character.len_utf8());
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            output.push_str(&text[start..]);
            return output;
        };
        let tag = pattern.replace_all(&text[start..end], replacement.as_str());
        output.push_str(&prefix_root_css(&tag, token));
        cursor = end;
        if lower[start..end].starts_with("<script") {
            if let Some(close) = lower[cursor..].find("</script").map(|index| cursor + index) {
                output.push_str(&text[cursor..close]);
                cursor = close;
            }
        } else if lower[start..end].starts_with("<style") {
            if let Some(close) = lower[cursor..].find("</style").map(|index| cursor + index) {
                output.push_str(&prefix_root_css(&text[cursor..close], token));
                cursor = close;
            }
        }
    }
    output.push_str(&text[cursor..]);
    output
}

fn preview_guard(token: &str) -> String {
    let prefix = serde_json::to_string(&format!("/{token}"))
        .unwrap_or_else(|_| "\"/expired-workspace\"".into());
    format!(
        r#"<script>(()=>{{"use strict";const prefix={prefix};const scoped=value=>typeof value==="string"&&value.startsWith("/")&&!value.startsWith("//")&&!value.startsWith(prefix+"/")?prefix+value:value;const attrs=["src","href","poster","action","formaction"];const patch=node=>{{if(!(node instanceof Element))return;for(const attr of attrs){{const value=node.getAttribute(attr);if(value!==null)node.setAttribute(attr,scoped(value));}}}};new MutationObserver(records=>{{for(const record of records)for(const node of record.addedNodes){{patch(node);if(node instanceof Element)node.querySelectorAll("[src],[href],[poster],[action],[formaction]").forEach(patch);}}}}).observe(document,{{childList:true,subtree:true}});document.addEventListener("DOMContentLoaded",()=>document.querySelectorAll("[src],[href],[poster],[action],[formaction]").forEach(patch));const inside=value=>{{try{{const url=new URL(value,location.href);return url.origin===location.origin&&(url.pathname===prefix||url.pathname.startsWith(prefix+"/"));}}catch{{return false;}}}};document.addEventListener("click",event=>{{const link=event.target instanceof Element?event.target.closest("a[href]"):null;if(link&&!inside(link.href))event.preventDefault();}},true);document.addEventListener("submit",event=>event.preventDefault(),true);try{{window.open=()=>null;}}catch{{}}const nativeFetch=window.fetch?.bind(window);if(nativeFetch)window.fetch=(input,init)=>nativeFetch(typeof input==="string"?scoped(input):input,init);const nativeOpen=XMLHttpRequest.prototype.open;XMLHttpRequest.prototype.open=function(method,url,...rest){{return nativeOpen.call(this,method,scoped(url),...rest);}};}})();</script>"#
    )
}

fn protect_html(bytes: Vec<u8>, token: &str) -> Result<Vec<u8>, String> {
    let text =
        String::from_utf8(bytes).map_err(|_| "The HTML file is not valid UTF-8.".to_string())?;
    let text = prefix_root_attributes(&text, token);
    let guard = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{HTML_CSP}\"><meta name=\"referrer\" content=\"no-referrer\">{}",
        preview_guard(token)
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

fn protocol_path(uri_path: &str) -> Result<(String, PathBuf, ConfinedFile), String> {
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
    let file = confined_file(&root, &requested)?;
    Ok((token.to_string(), root, file))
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
    #[cfg(windows)]
    if !cfg!(test) && !windows_navigation::ready() {
        return response(
            503,
            "text/plain; charset=utf-8",
            b"The isolated preview navigation guard is unavailable.".to_vec(),
        );
    }
    let result = (|| {
        let (token, _, opened) = protocol_path(request.uri().path())?;
        if opened.size > MODEL_LIMIT {
            return Err("The requested workspace asset is too large.".to_string());
        }
        let file = opened.path;
        let bytes = bounded_read(opened.file, MODEL_LIMIT)?;
        let bytes = match extension(&file).as_str() {
            "html" | "htm" => protect_html(bytes, &token)?,
            "css" => prefix_root_css(
                std::str::from_utf8(&bytes)
                    .map_err(|_| "The CSS file is not valid UTF-8.".to_string())?,
                &token,
            )
            .into_bytes(),
            _ => bytes,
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
            "<!doctype html><html><head><title>Demo</title><link rel=\"stylesheet\" href=\"/assets/site.css\"></head><body><img src=\"/assets/logo.png\"><script src=\"assets/app.js\"></script></body></html>",
        )
        .unwrap();
        std::fs::write(
            root.join("site/assets/app.js"),
            "document.body.dataset.ready = 'yes';",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/logo.png"), [1, 2, 3]).unwrap();
        std::fs::write(
            root.join("assets/site.css"),
            "body { background: url('/assets/logo.png') }",
        )
        .unwrap();
        std::fs::write(root.join("notes.md"), "# Safe\n\nHello").unwrap();
        root
    }

    fn conversation() -> String {
        format!("workspace-test-{}", uuid::Uuid::new_v4())
    }

    #[test]
    fn previews_supported_files_and_registers_a_stable_html_route() {
        let root = fixture();
        let conversation = conversation();
        let first = preview(&conversation, &root, "site/index.html").unwrap();
        let second = preview(
            &conversation,
            &root,
            &root.join("site/index.html").to_string_lossy(),
        )
        .unwrap();
        assert_eq!(first.kind, "html");
        assert_eq!(first.url, second.url);
        assert_eq!(first.path, "site/index.html");
        assert!(first.content.contains("<!doctype html>"));
        let markdown = preview(&conversation, &root, "notes.md").unwrap();
        assert_eq!(markdown.kind, "markdown");
        assert!(markdown.content.contains("# Safe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_parent_traversal_symlinks_binary_files_and_large_text() {
        let root = fixture();
        let conversation = conversation();
        let outside = root.with_extension("outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        assert!(preview(&conversation, &root, &outside.to_string_lossy())
            .unwrap_err()
            .contains("outside"));
        std::fs::write(root.join("unknown"), [0, 1, 2]).unwrap();
        assert!(preview(&conversation, &root, "unknown").is_err());
        std::fs::write(root.join("huge.txt"), vec![b'x'; TEXT_LIMIT as usize + 1]).unwrap();
        assert!(preview(&conversation, &root, "huge.txt")
            .unwrap_err()
            .contains("too large"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("escape.md")).unwrap();
            assert!(preview(&conversation, &root, "escape.md")
                .unwrap_err()
                .contains("outside"));
        }
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_file(outside).unwrap();
    }

    #[test]
    fn classifies_mermaid_models_step_and_module_owned_files() {
        let root = fixture();
        let conversation = conversation();
        for (name, bytes, kind) in [
            ("flow.mmd", b"graph TD; A-->B".as_slice(), "mermaid"),
            ("part.stl", b"solid part\nendsolid part".as_slice(), "model"),
            ("scene.glb", b"glTF".as_slice(), "model"),
            ("part.step", b"ISO-10303-21;".as_slice(), "step"),
            ("drawing.cadbin", b"module data".as_slice(), "module"),
        ] {
            std::fs::write(root.join(name), bytes).unwrap();
            let opened = preview(&conversation, &root, name).unwrap();
            assert_eq!(opened.kind, kind);
            if matches!(kind, "model" | "step" | "module") {
                assert!(opened.content.is_empty());
                assert!(opened.url.is_some());
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sync_bundle_includes_only_the_open_file_and_bounded_local_references() {
        let root = fixture();
        std::fs::write(root.join("site/unused.js"), "never copied").unwrap();
        let bundle = sync_bundle(&root, "site/index.html").unwrap();
        assert_eq!(bundle.main, "site/index.html");
        assert_eq!(
            bundle
                .files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            [
                "assets/logo.png",
                "assets/site.css",
                "site/assets/app.js",
                "site/index.html"
            ]
        );
        assert_eq!(bundle.revision, full_revision(&bundle.files));
        assert_eq!(bundle.omitted, 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn linked_copy_is_hash_bound_confined_and_keeps_manifest_out_of_file_namespace() {
        let data = std::env::temp_dir().join(format!(
            "consilium-linked-workspace-{}",
            uuid::Uuid::new_v4()
        ));
        let conversation = "00000000-0000-4000-8000-000000000001";
        let main = "workspace.json";
        let files = vec![SyncFile {
            path: main.into(),
            bytes: b"{\"project\":true}".to_vec(),
        }];
        let revision = full_revision(&files);
        let transfer = &revision[..32];
        let path = store_linked_bundle(
            &data,
            conversation,
            transfer,
            "peer-a",
            main,
            &revision,
            files,
        )
        .unwrap();
        let opened = preview_linked(&data, conversation, &path).unwrap();
        assert_eq!(opened.path, path);
        assert_eq!(opened.content, "{\"project\":true}");
        assert!(preview_linked(&data, "other-conversation", &path).is_err());

        let tampered = vec![SyncFile {
            path: main.into(),
            bytes: b"tampered".to_vec(),
        }];
        assert!(store_linked_bundle(
            &data,
            conversation,
            transfer,
            "peer-a",
            main,
            &revision,
            tampered,
        )
        .unwrap_err()
        .contains("revision"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn linked_workspace_mirrors_are_never_editable() {
        let root = fixture();
        let error = save(
            &conversation(),
            &root,
            "@linked/0123456789abcdef0123456789abcdef/notes.md",
            "# changed",
            "unused-revision",
        )
        .unwrap_err();
        assert!(error.contains("read-only"));
        assert_eq!(std::fs::read_to_string(root.join("notes.md")).unwrap(), "# Safe\n\nHello");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn protocol_serves_only_registered_local_assets_with_a_network_blocking_csp() {
        let root = fixture();
        let conversation = conversation();
        let opened = preview(&conversation, &root, "site/index.html").unwrap();
        let route = opened.url.as_deref().unwrap();
        let url = reqwest::Url::parse(&format!("{PROTOCOL}://localhost/{route}")).unwrap();
        let request = tauri::http::Request::builder()
            .uri(url.as_str())
            .body(Vec::new())
            .unwrap();
        let served = protocol(request);
        assert_eq!(served.status(), 200);
        let body = String::from_utf8(served.body().clone()).unwrap();
        assert!(body.contains("Content-Security-Policy"));
        assert!(body.contains("connect-src 'none'"));
        assert!(body.contains("MutationObserver"));
        let token = route.split('/').next().unwrap();
        assert!(body.contains(&format!("src=\"/{token}/assets/logo.png\"")));
        assert!(!body.contains("allow-same-origin"));

        let asset_url = format!(
            "{PROTOCOL}://localhost/{}",
            route.replace("index.html", "assets/app.js")
        );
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
        let css = protocol(
            tauri::http::Request::builder()
                .uri(format!("{PROTOCOL}://localhost/{token}/assets/site.css"))
                .body(Vec::new())
                .unwrap(),
        );
        assert_eq!(css.status(), 200);
        assert!(String::from_utf8(css.body().clone())
            .unwrap()
            .contains(&format!("url('/{token}/assets/logo.png')")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn html_revision_changes_when_a_nearby_asset_changes() {
        let root = fixture();
        let conversation = conversation();
        let before = preview(&conversation, &root, "site/index.html")
            .unwrap()
            .revision;
        std::fs::write(
            root.join("site/assets/app.js"),
            "document.body.dataset.ready = 'updated';",
        )
        .unwrap();
        let after = preview(&conversation, &root, "site/index.html")
            .unwrap()
            .revision;
        assert_ne!(before, after);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn changing_a_conversations_project_expires_its_old_preview_token() {
        let first_root = fixture();
        let second_root = fixture();
        let conversation = conversation();
        let old = preview(&conversation, &first_root, "site/index.html")
            .unwrap()
            .url
            .unwrap();
        let new = preview(&conversation, &second_root, "site/index.html")
            .unwrap()
            .url
            .unwrap();
        assert_ne!(old.split('/').next(), new.split('/').next());
        let expired = protocol(
            tauri::http::Request::builder()
                .uri(format!("{PROTOCOL}://localhost/{old}"))
                .body(Vec::new())
                .unwrap(),
        );
        assert_eq!(expired.status(), 404);
        std::fs::remove_dir_all(first_root).unwrap();
        std::fs::remove_dir_all(second_root).unwrap();
    }

    #[test]
    fn gltf_revision_changes_when_a_named_buffer_changes() {
        let root = fixture();
        let conversation = conversation();
        std::fs::write(
            root.join("site/model.gltf"),
            r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"assets/mesh.bin","byteLength":3}]}"#,
        )
        .unwrap();
        std::fs::write(root.join("site/assets/mesh.bin"), [1, 2, 3]).unwrap();
        let before = preview(&conversation, &root, "site/model.gltf")
            .unwrap()
            .revision;
        std::fs::write(root.join("site/assets/mesh.bin"), [1, 2, 3, 4]).unwrap();
        let after = preview(&conversation, &root, "site/model.gltf")
            .unwrap()
            .revision;
        assert_ne!(before, after);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn edits_markdown_and_html_only_when_the_loaded_file_is_still_current() {
        let root = fixture();
        let conversation = conversation();
        let markdown = preview(&conversation, &root, "notes.md").unwrap();
        let saved = save(
            &conversation,
            &root,
            "notes.md",
            "# Revised\n\nHuman edit",
            &markdown.file_revision,
        )
        .unwrap();
        let SaveResult::Saved { preview: saved } = saved else {
            panic!("expected save")
        };
        assert_eq!(saved.content, "# Revised\n\nHuman edit");

        let html = preview(&conversation, &root, "site/index.html").unwrap();
        let saved = save(
            &conversation,
            &root,
            "site/index.html",
            "<!doctype html><p>Edited</p>",
            &html.file_revision,
        )
        .unwrap();
        assert!(matches!(saved, SaveResult::Saved { .. }));
        assert!(std::fs::read_to_string(root.join("site/index.html"))
            .unwrap()
            .contains("Edited"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_newer_external_edit_is_returned_as_a_conflict_and_never_overwritten() {
        let root = fixture();
        let conversation = conversation();
        let loaded = preview(&conversation, &root, "notes.md").unwrap();
        std::fs::write(root.join("notes.md"), "# AI version\n\nKeep me").unwrap();
        let result = save(
            &conversation,
            &root,
            "notes.md",
            "# Human draft",
            &loaded.file_revision,
        )
        .unwrap();
        let SaveResult::Conflict { current } = result else {
            panic!("expected conflict")
        };
        assert!(current.content.contains("AI version"));
        assert_eq!(
            std::fs::read_to_string(root.join("notes.md")).unwrap(),
            "# AI version\n\nKeep me"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_newer_edit_during_a_replacement_retry_is_never_overwritten() {
        let root = fixture();
        let file = root.join("notes.md");
        let expected = revision(&std::fs::read(&file).unwrap());
        let temporary = root.join("staged.tmp");
        std::fs::write(&temporary, "# Human draft").unwrap();
        let mut attempts = 0;
        let saved = replace_if_revision_with(&temporary, &file, &expected, |_, _| {
            attempts += 1;
            std::fs::write(&file, "# Newer AI edit").unwrap();
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "synthetic sharing violation",
            ))
        })
        .unwrap();
        assert!(!saved);
        assert_eq!(attempts, 1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Newer AI edit");
        assert!(!temporary.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_saved_response_describes_submitted_bytes_not_a_later_disk_edit() {
        let root = fixture();
        let conversation = conversation();
        let file = root.join("notes.md");
        std::fs::write(&file, "# Later external edit").unwrap();
        let saved = preview_from_bytes(
            &conversation,
            &root,
            &file,
            b"# Submitted human edit".to_vec(),
        )
        .unwrap();
        assert_eq!(saved.content, "# Submitted human edit");
        assert_eq!(saved.file_revision, revision(b"# Submitted human edit"));
        assert_ne!(
            saved.file_revision,
            revision(&std::fs::read(&file).unwrap())
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clearing_a_conversation_project_expires_its_preview_token_immediately() {
        let root = fixture();
        let conversation = conversation();
        let old = preview(&conversation, &root, "site/index.html")
            .unwrap()
            .url
            .unwrap();
        revoke_conversation(&conversation);
        let expired = protocol(
            tauri::http::Request::builder()
                .uri(format!("{PROTOCOL}://localhost/{old}"))
                .body(Vec::new())
                .unwrap(),
        );
        assert_eq!(expired.status(), 404);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn code_files_and_oversized_edits_stay_read_only() {
        let root = fixture();
        let conversation = conversation();
        std::fs::write(root.join("tool.rs"), "fn main() {}\n").unwrap();
        let code = preview(&conversation, &root, "tool.rs").unwrap();
        assert!(save(
            &conversation,
            &root,
            "tool.rs",
            "fn changed() {}",
            &code.file_revision
        )
        .unwrap_err()
        .contains("Only HTML and Markdown"));
        let markdown = preview(&conversation, &root, "notes.md").unwrap();
        assert!(save(
            &conversation,
            &root,
            "notes.md",
            &"x".repeat(TEXT_LIMIT as usize + 1),
            &markdown.file_revision,
        )
        .unwrap_err()
        .contains("too large"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn changing_the_default_project_expires_every_preview_token() {
        let root = fixture();
        let first = preview(&conversation(), &root, "site/index.html")
            .unwrap()
            .url
            .unwrap();
        let second = preview(&conversation(), &root, "site/index.html")
            .unwrap()
            .url
            .unwrap();
        revoke_all();
        for old in [first, second] {
            let expired = protocol(
                tauri::http::Request::builder()
                    .uri(format!("{PROTOCOL}://localhost/{old}"))
                    .body(Vec::new())
                    .unwrap(),
            );
            assert_eq!(expired.status(), 404);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
