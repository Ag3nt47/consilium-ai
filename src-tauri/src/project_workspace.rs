//! Read-only project-file previews for the in-window workspace.
//!
//! The UI never receives arbitrary native file access. Every preview and every subresource used by
//! an HTML preview is canonicalized beneath one project root. HTML gets its own custom protocol and
//! a sandbox/CSP boundary, so a site can use its local CSS, scripts and images without gaining
//! Tauri access or reaching the network.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[path = "project_memory_editor.rs"]
pub(crate) mod notes;
const NOTE_LIMIT: u64 = 512 * 1024;
const TEXT_LIMIT: u64 = 2 * 1024 * 1024;
const HTML_PREVIEW_LIMIT: u64 = 32 * 1024 * 1024;
const ASSET_LIMIT: u64 = 12 * 1024 * 1024;
const MODEL_LIMIT: u64 = 32 * 1024 * 1024;
const SITE_SCAN_LIMIT: usize = 512;
const SITE_SCAN_DEPTH: usize = 4;
const DRAFT_ENTRY_LIMIT: usize = 16;
const DRAFT_BYTES_LIMIT: usize = 16 * 1024 * 1024;
#[cfg(test)]
const PROTOCOL: &str = "consilium-workspace";
const SYNC_FILE_LIMIT: u64 = 8 * 1024 * 1024;
const SYNC_TOTAL_LIMIT: u64 = 16 * 1024 * 1024;
const SYNC_FILE_COUNT: usize = 16;
pub(crate) const LINKED_PREFIX: &str = "@linked/";
const COPY_FOLDER_PREFIX: &str = "linked-copy-";
const MODULE_RENDERER_ROUTE: &str = "/__module_renderer/";
const MODULE_RENDERER_CSP: &str = "sandbox allow-scripts; default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'";

/// WebView2's ordinary navigation callback covers only the main frame. Project previews share the
/// main webview with explicitly requested live Material cards, so install a guard only on iframes
/// carrying the Project Workspace name. Remote Material frames keep their existing behavior.
#[cfg(windows)]
pub mod windows_navigation {
    use super::MODULE_RENDERER_ROUTE;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    static READY: AtomicBool = AtomicBool::new(false);
    static MODULE_FRAMES: Mutex<VecDeque<ModuleFrame>> = Mutex::new(VecDeque::new());
    const MODULE_FRAME_PREFIX: &str = "consilium-workspace-module-renderer-";

    struct ModuleFrame {
        name: String,
        document: Option<Vec<u8>>,
        staged: bool,
    }

    fn allowed(uri: &str) -> bool {
        uri == "about:blank"
            || uri.starts_with("consilium-workspace://localhost/")
            || uri.starts_with("http://consilium-workspace.localhost/")
    }

    pub fn ready() -> bool {
        READY.load(Ordering::Acquire)
    }

    fn module_frame(name: &str) -> bool {
        name.strip_prefix(MODULE_FRAME_PREFIX).is_some_and(|nonce| {
            nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    }

    pub fn module_ready(name: &str) -> bool {
        ready() && module_frame(name) && MODULE_FRAMES.lock().unwrap().iter().any(|frame| frame.name == name)
    }

    pub fn module_supported() -> bool { true }

    fn module_route(name: &str) -> String {
        format!("{MODULE_RENDERER_ROUTE}{}", name.trim_start_matches(MODULE_FRAME_PREFIX))
    }

    pub fn stage_module(name: &str, document: String) -> Result<String, String> {
        if !ready() || !module_frame(name) || document.is_empty() || document.len() > 50 * 1024 {
            return Err("Invalid isolated module document.".into());
        }
        let mut frames = MODULE_FRAMES.lock().unwrap();
        let frame = frames.iter_mut().find(|frame| frame.name == name)
            .ok_or("The native module navigation guard is unavailable.")?;
        if frame.staged { return Err("This module document was already staged.".into()); }
        frame.staged = true;
        frame.document = Some(document.into_bytes());
        Ok(module_route(name))
    }

    pub fn take_module(route: &str) -> Option<Vec<u8>> {
        let nonce = route.strip_prefix(MODULE_RENDERER_ROUTE)?;
        let name = format!("{MODULE_FRAME_PREFIX}{nonce}");
        if !ready() || !module_frame(&name) { return None; }
        MODULE_FRAMES.lock().unwrap().iter_mut().find(|frame| frame.name == name)?.document.take()
    }

    pub fn release_module(name: &str) {
        MODULE_FRAMES.lock().unwrap().retain(|frame| frame.name != name);
    }

    fn module_navigation_allowed(uri: &str, route: &str, loaded: &AtomicBool) -> bool {
        if uri.strip_prefix("http://consilium-workspace.localhost") == Some(route)
            || uri.strip_prefix("consilium-workspace://localhost") == Some(route)
        {
            !loaded.swap(true, Ordering::AcqRel)
        } else {
            uri == "about:blank" && !loaded.load(Ordering::Acquire)
        }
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
                    let name = take_pwstr(name);
                    let module = module_frame(&name);
                    if !module && name != "consilium-project-workspace-preview" {
                        return Ok(());
                    }
                    let frame2: ICoreWebView2Frame2 = frame.cast()?;
                    let module_loaded = AtomicBool::new(false);
                    let route = module_route(&name);
                    let navigation =
                        FrameNavigationStartingEventHandler::create(Box::new(move |_, args| {
                            if let Some(args) = args {
                                let mut uri = PWSTR::null();
                                unsafe { args.Uri(&mut uri)? };
                                let uri = take_pwstr(uri);
                                // The parent arms a module once, using its dedicated route. Allow its initial
                                // empty frame, but no self-navigation after the document is armed.
                                let permitted = if module {
                                    module_navigation_allowed(&uri, &route, &module_loaded)
                                } else {
                                    allowed(&uri)
                                };
                                if !permitted {
                                    unsafe { args.SetCancel(true)? };
                                }
                            }
                            Ok(())
                        }));
                    let mut token = 0;
                    unsafe { frame2.add_NavigationStarting(&navigation, &mut token)? };
                    if module {
                        // Keep bounded native evidence for unique, short-lived renderer names.
                        // A previous document cannot arm a new frame with a different nonce.
                        let mut frames = MODULE_FRAMES.lock().unwrap();
                        if frames.len() >= 128 { frames.pop_front(); }
                        frames.push_back(ModuleFrame { name, document: None, staged: false });
                    }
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

    #[cfg(test)]
    #[test]
    fn module_frame_allows_only_a_single_parent_armed_document() {
        let loaded = AtomicBool::new(false);
        let name = format!("{MODULE_FRAME_PREFIX}{}", "a".repeat(32));
        assert!(module_frame(&name));
        assert!(!module_frame(MODULE_FRAME_PREFIX));
        let route = module_route(&name);
        let uri = format!("http://consilium-workspace.localhost{route}");
        assert!(module_navigation_allowed("about:blank", &route, &loaded));
        for rejected in ["https://example.invalid/", "data:text/html,hello", "javascript:alert(1)", "about:srcdoc", "http://consilium-workspace.localhost/file"] {
            assert!(!module_navigation_allowed(rejected, &route, &loaded));
        }
        assert!(module_navigation_allowed(&uri, &route, &loaded));
        assert!(!module_navigation_allowed(&uri, &route, &loaded));
        assert!(!module_navigation_allowed("about:blank", &route, &loaded));
        assert!(!module_navigation_allowed("https://example.invalid/", &route, &loaded));
    }
}

// Other desktop engines do not yet expose the equivalent native subframe navigation guard.
#[cfg(not(windows))]
pub mod windows_navigation {
    pub fn module_supported() -> bool { false }
    pub fn module_ready(_: &str) -> bool { false }
    pub fn stage_module(_: &str, _: String) -> Result<String, String> {
        Err("Native module navigation isolation is unavailable on this computer.".into())
    }
    pub fn take_module(_: &str) -> Option<Vec<u8>> { None }
    pub fn release_module(_: &str) {}
}

#[derive(Default)]
struct Roots {
    by_token: HashMap<String, TokenBinding>,
    by_conversation: HashMap<String, String>,
    by_scoped: HashMap<(String, String), String>,
    drafts: VecDeque<HtmlDraft>,
}

#[derive(Clone, PartialEq, Eq)]
struct TokenBinding {
    profile: PathBuf,
    conversation: String,
    root: PathBuf,
    linked: Option<LinkedManifest>,
    copy_folder: Option<String>,
}

struct HtmlDraft {
    nonce: String,
    token: String,
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Roots {
    fn revoke_token(&mut self, token: &str) {
        if let Some(expired) = self.by_token.remove(token) {
            if let Some(scope) = expired.copy_folder.or_else(|| expired.linked.map(|manifest| manifest.transfer)) {
                let key = (expired.conversation, scope);
                if self.by_scoped.get(&key).is_some_and(|current| current == token) {
                    self.by_scoped.remove(&key);
                }
            } else if self.by_conversation.get(&expired.conversation).is_some_and(|current| current == token) {
                self.by_conversation.remove(&expired.conversation);
            }
            self.drafts.retain(|draft| draft.token != token);
        }
    }

    fn cache_draft(&mut self, draft: HtmlDraft) {
        while self.drafts.len() >= DRAFT_ENTRY_LIMIT
            || self.drafts.iter().map(|cached| cached.bytes.len()).sum::<usize>() + draft.bytes.len() > DRAFT_BYTES_LIMIT
        {
            let _ = self.drafts.pop_front();
        }
        self.drafts.push_back(draft);
    }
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
    if let Some(token) = guard.by_conversation.get(conversation).cloned() {
        guard.revoke_token(&token);
    }
    let scoped: Vec<_> = guard.by_scoped.iter().filter(|((owner, _), _)| owner == conversation)
        .map(|(_, token)| token.clone()).collect();
    for token in scoped {
        guard.revoke_token(&token);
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
    guard.by_scoped.clear();
    guard.by_token.clear();
    guard.drafts.clear();
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Preview {
    pub path: String,
    pub name: String,
    /// Canonical effective project folder when this preview was loaded.
    pub workspace_root: String,
    /// `html`, `markdown`, `mermaid`, `model`, `step`, `module`, `image`, `svg`, or `code`.
    pub kind: String,
    /// Editable text or a data URL. For HTML, `url` is a tokenized protocol route for its assets.
    pub content: String,
    /// Large HTML is served over the preview protocol without sending its source over IPC.
    pub source_omitted: bool,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Serializes workspace saves and assignment changes in this profile, even across app/CLI
/// processes. Keep the lock file in profile data (outside the user's project) and never unlink it.
pub(crate) fn lock_edits(profile: &Path) -> Result<File, String> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(profile.join("project-workspace.lock"))
        .map_err(|error| format!("Couldn't open the Project Workspace save lock: {error}"))?;
    lock.lock()
        .map_err(|error| format!("Couldn't lock Project Workspace edits: {error}"))?;
    Ok(lock)
}

/// Asset requests share the existing profile lease with other readers, and never create or
/// modify its file. A short bounded retry on the blocking worker accommodates ordinary draft
/// staging; an outstanding exclusive edit beyond that window fails closed.
fn read_edit_lease(profile: &Path) -> Result<File, String> {
    let lock = File::open(profile.join("project-workspace.lock"))
        .map_err(|error| format!("Couldn't open the Project Workspace read lease: {error}"))?;
    for attempt in 0..6 {
        match lock.try_lock_shared() {
            Ok(()) => return Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) if attempt < 5 => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::WouldBlock) => break,
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(format!("Couldn't acquire the Project Workspace read lease: {error}"));
            }
        }
    }
    Err("Project Workspace is changing. Refresh the preview in a moment.".into())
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

/// Whether a preview of `requested` would be refused because of where it is (see `defence_drills`).
pub(crate) fn leaves_project(root: &Path, requested: &Path) -> bool {
    confined_file(root, requested).is_err()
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

fn copy_folder<'a>(project: &Path, file: &'a Path) -> Option<&'a str> {
    let folder = file.strip_prefix(project).ok()?.components().next()?.as_os_str().to_str()?;
    let suffix = folder.strip_prefix(COPY_FOLDER_PREFIX)?;
    (suffix.len() == 32 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(folder)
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

fn token_for(profile: &Path, conversation: &str, root: &Path) -> String {
    let mut guard = roots()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = guard.by_conversation.get(conversation).cloned() {
        if guard.by_token.get(&existing).is_some_and(|binding| binding.profile.as_path() == profile && binding.root.as_path() == root) {
            return existing;
        }
        guard.revoke_token(&existing);
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    guard.by_token.insert(token.clone(), TokenBinding {
        profile: profile.to_path_buf(), conversation: conversation.to_owned(), root: root.to_path_buf(), linked: None, copy_folder: None,
    });
    guard.by_conversation.insert(conversation.to_owned(), token.clone());
    token
}

fn linked_token_for(profile: &Path, conversation: &str, root: &Path, manifest: &LinkedManifest) -> String {
    let binding = TokenBinding {
        profile: profile.to_path_buf(), conversation: conversation.to_owned(), root: root.to_path_buf(), linked: Some(manifest.clone()), copy_folder: None,
    };
    scoped_token_for(binding, &manifest.transfer)
}

fn project_token_for(profile: &Path, conversation: &str, root: &Path, folder: Option<&str>) -> String {
    let Some(folder) = folder else { return token_for(profile, conversation, root) };
    let binding = TokenBinding {
        profile: profile.to_path_buf(), conversation: conversation.to_owned(), root: root.to_path_buf(), linked: None, copy_folder: Some(folder.to_owned()),
    };
    scoped_token_for(binding, folder)
}

fn scoped_token_for(binding: TokenBinding, scope: &str) -> String {
    let key = (binding.conversation.clone(), scope.to_owned());
    let mut guard = roots().write().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = guard.by_scoped.get(&key).cloned() {
        if guard.by_token.get(&existing) == Some(&binding) {
            return existing;
        }
        guard.revoke_token(&existing);
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    guard.by_token.insert(token.clone(), binding);
    guard.by_scoped.insert(key, token.clone());
    token
}

fn revoke_linked(conversation: &str, transfer: &str) {
    let mut guard = roots().write().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(token) = guard.by_scoped.get(&(conversation.to_owned(), transfer.to_owned())).cloned() {
        guard.revoke_token(&token);
    }
}

fn preview_route(token: &str, relative: &str) -> String {
    let encoded = relative
        .split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/");
    format!("{token}/{encoded}")
}

/// Register immutable HTML bytes behind a live preview capability. The nonce is a query parameter
/// on the original file's URL, so sibling and root-relative assets use the same project paths.
/// Workspace assignments share the edit lease; a stale editor cannot mint a new root token.
pub(crate) fn stage_html_draft(
    profile: &Path,
    conversation: &str,
    expected_root: &Path,
    preview_token: &str,
    requested: &str,
    content: String,
    current_workspace: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<String, String> {
    if requested.trim().starts_with(LINKED_PREFIX) {
        return Err("Linked workspace mirrors are read-only.".into());
    }
    if content.len() as u64 > TEXT_LIMIT {
        return Err("This HTML draft is too large for the Project Workspace preview.".into());
    }
    let _lock = lock_edits(profile)?;
    let root = canonical_root(&current_workspace()?)?;
    if root.as_path() != expected_root {
        return Err("The conversation's project folder changed. Open the file again.".into());
    }
    let opened = confined_file(&root, Path::new(requested))?;
    if preview_kind(&opened.path) != Some("html") || relative(&root, &opened.path) != requested {
        return Err("The HTML project file changed. Open it again before previewing the draft.".into());
    }
    let mut guard = roots().write().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !guard.by_token.get(preview_token).is_some_and(|live| live.linked.is_none() && live.profile.as_path() == profile && live.conversation == conversation && live.root == root
        && live.copy_folder.as_deref() == copy_folder(&root, &opened.path)) {
        return Err("This workspace preview has expired. Open the file again.".into());
    }
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    guard.cache_draft(HtmlDraft {
        nonce: nonce.clone(), token: preview_token.to_owned(), path: opened.path, bytes: content.into_bytes(),
    });
    Ok(nonce)
}

/// Superseded/unmounted editor generations release their own immutable payload, never another's.
pub(crate) fn release_html_draft(preview_token: &str, draft_id: &str) {
    roots().write().unwrap_or_else(|poisoned| poisoned.into_inner()).drafts
        .retain(|draft| draft.token != preview_token || draft.nonce != draft_id);
}

fn draft_nonce(query: Option<&str>) -> Result<Option<&str>, String> {
    let mut nonce = None;
    for pair in query.unwrap_or_default().split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            if pair == "consilium-draft" {
                return Err("Invalid HTML draft preview nonce.".into());
            }
            continue;
        };
        if key != "consilium-draft" {
            continue;
        }
        if nonce.is_some() || value.len() != 32 || !value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err("Invalid HTML draft preview nonce.".into());
        }
        nonce = Some(value);
    }
    Ok(nonce)
}

fn draft_bytes(token: &str, path: &Path, nonce: &str) -> Result<Vec<u8>, String> {
    let guard = roots().read().map_err(|_| "This workspace preview has expired.")?;
    guard.drafts.iter()
        .find(|draft| draft.nonce == nonce && draft.token == token && draft.path == path)
        .map(|draft| draft.bytes.clone())
        .ok_or_else(|| "This HTML draft preview has expired.".into())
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
    let root = copy_folder(&root, &main_path).map(|folder| root.join(folder)).unwrap_or(root);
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

/// Resolve the immutable cache identity using the canonical profile, never the editable project.
/// Neither the manifest nor its files may redirect the token into another cache or user folder.
fn linked_preview_root(data: &Path, conversation: &str, transfer: &str) -> Result<(PathBuf, LinkedManifest), String> {
    let profile = canonical_root(data)?;
    let expected = linked_root(&profile, conversation, transfer)?;
    let root = canonical_root(&expected)?;
    let files = canonical_root(&root.join("files"))?;
    if root != expected || files != root.join("files") {
        return Err("This linked workspace copy is outside its cache folder.".into());
    }
    let manifest_path = root.join("workspace.json");
    let opened = confined_file(&root, &manifest_path)?;
    if opened.path != manifest_path || opened.size > TEXT_LIMIT {
        return Err("The linked workspace manifest is invalid.".into());
    }
    let manifest: LinkedManifest = serde_json::from_slice(
        &bounded_read(opened.file, TEXT_LIMIT)?,
    )
    .map_err(|_| "The linked workspace manifest is invalid.".to_string())?;
    if manifest.version != 1
        || manifest.conversation != conversation
        || manifest.transfer != transfer
        || !valid_workspace_revision(&manifest.revision)
        || manifest.revision.get(..32) != Some(transfer)
        || safe_relative_path(&manifest.main).is_none()
        || manifest.owner.is_empty()
        || manifest.owner.len() > 96
        || !manifest.owner.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("The linked workspace manifest does not match this conversation.".into());
    }
    Ok((files, manifest))
}

/// Opens a durable, read-only copy received over PeerLink. Bind the token to the actual persisted
/// conversation and authenticated transfer manifest, independently of the editable local project.
pub fn preview_linked(data: &Path, store: &crate::store::Store, conversation: &str, requested: &str) -> Result<Preview, String> {
    let (admission, normalized) = admit_linked(data, store, conversation, requested)?;
    let mut opened = read_admitted_preview(conversation, &admission, &normalized)?;
    // Keep the opaque mirror identity in UI state. Returning only the project-relative suffix
    // would make the next refresh reopen a same-named file from the local project instead.
    opened.path = requested.to_string();
    Ok(opened)
}

/// The admission for a linked copy, and the file's path inside it.
fn admit_linked(
    data: &Path, store: &crate::store::Store, conversation: &str, requested: &str,
) -> Result<(PreviewAdmission, String), String> {
    let (transfer, path) = linked_parts(requested)?;
    let path = safe_relative_path(path).ok_or("Invalid linked workspace file path.")?;
    let admission = {
        let _lock = lock_edits(data)?;
        store.saved_workspace(conversation)?;
        let (root, manifest) = linked_preview_root(data, conversation, transfer)?;
        let token = linked_token_for(data, conversation, &root, &manifest);
        PreviewAdmission { profile: data.to_path_buf(), root, token, linked: true, copy_folder: None }
    };
    let normalized = path.components().filter_map(|part| match part {
        Component::Normal(value) => Some(value.to_string_lossy()),
        _ => None,
    }).collect::<Vec<_>>().join("/");
    Ok((admission, normalized))
}

fn linked_parts(requested: &str) -> Result<(&str, &str), String> {
    requested.strip_prefix(LINKED_PREFIX).and_then(|rest| rest.split_once('/'))
        .ok_or_else(|| "Invalid linked workspace path.".into())
}

/// Reopen the saved mirror, including caches made by older versions without a file list.
/// Stage only the verified byte buffers, so later changes to the cache cannot affect the copy.
fn verified_linked_files(root: &Path, manifest: &LinkedManifest) -> Result<Vec<SyncFile>, String> {
    let mut folders = vec![root.to_path_buf()];
    let mut files = Vec::new();
    let mut entries = 0;
    let mut remaining = SYNC_TOTAL_LIMIT;
    while let Some(folder) = folders.pop() {
        if canonical_root(&folder)? != folder {
            return Err("The linked workspace contains a redirected folder.".into());
        }
        for entry in std::fs::read_dir(&folder).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            let path = entry.path();
            let name = relative(root, &path);
            let safe = crate::peer_sync::workspace_relative(&name)
                .filter(|safe| root.join(safe) == path)
                .ok_or("The linked workspace contains an invalid path.")?;
            entries += 1;
            if entries > SYNC_FILE_COUNT * 2_048 {
                return Err("The linked workspace contains too many entries.".into());
            }
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            if !kind.is_file() || files.len() == SYNC_FILE_COUNT {
                return Err("The linked workspace contains an unexpected entry.".into());
            }
            let opened = confined_file(root, &safe)?;
            let limit = remaining.min(SYNC_FILE_LIMIT);
            if opened.path != path || opened.size > limit {
                return Err("The linked workspace contains an invalid or oversized file.".into());
            }
            let bytes = bounded_read(opened.file, limit)?;
            remaining -= bytes.len() as u64;
            files.push(SyncFile { path: name, bytes });
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    if !files.iter().any(|file| file.path == manifest.main) || full_revision(&files) != manifest.revision {
        return Err("The linked workspace failed its integrity check. Ask the sender to share it again.".into());
    }
    Ok(files)
}

pub(crate) fn has_verified_linked_bundle(
    data: &Path, conversation: &str, transfer: &str, main: &str, revision: &str,
) -> bool {
    linked_preview_root(data, conversation, transfer).is_ok_and(|(root, manifest)| {
        manifest.main == main && manifest.revision == revision && verified_linked_files(&root, &manifest).is_ok()
    })
}

/// The receiver's explicit copy action publishes a new local folder atomically. Linked packets
/// continue to populate the cache only, and cannot select a local project or overwrite a file.
pub(crate) fn copy_linked_to_project(
    data: &Path, conversation: &str, requested: &str, expected_workspace: &Path,
    current_workspace: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<String, String> {
    let _lock = lock_edits(data)?;
    let project = canonical_root(&current_workspace()?)?;
    if canonical_root(expected_workspace)? != project {
        return Err("The conversation's project folder changed. Open the file again before copying.".into());
    }
    let (transfer, requested) = linked_parts(requested)?;
    let (mirror, manifest) = linked_preview_root(data, conversation, transfer)?;
    if manifest.main != requested {
        return Err("Open the main file of the linked workspace copy before copying it.".into());
    }
    let files = verified_linked_files(&mirror, &manifest)?;
    let folder = format!("{COPY_FOLDER_PREFIX}{transfer}");
    let destination = project.join(&folder);
    let staging = project.join(format!(".consilium-copy-{}.tmp", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir(&staging).map_err(|error| format!("Couldn't stage the linked copy: {error}"))?;
    let publish = (|| -> std::io::Result<()> {
        for file in files {
            let target = staging.join(file.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(target)?;
            output.write_all(&file.bytes)?;
            output.sync_all()?;
        }
        crate::store::rename_new(&staging, &destination)
    })();
    if let Err(error) = publish {
        let _ = std::fs::remove_dir_all(&staging);
        if destination.symlink_metadata().is_ok() {
            return Err(format!("The project already has an entry named {folder}. Choose a different project folder or rename that entry before copying."));
        }
        return Err(format!("Couldn't publish the linked copy: {error}"));
    }
    Ok(format!("{folder}/{}", manifest.main))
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
    let _lock = lock_edits(data)?;
    let profile = canonical_root(data)?;
    let root = linked_root(&profile, conversation, transfer)?;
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
    // Create each cache directory only after its parent was verified. An existing reparse point
    // or symlink must not turn a linked transfer into a write outside its profile cache.
    let mut directory = profile.clone();
    for component in parent.strip_prefix(&profile).map_err(|_| "Invalid linked workspace folder.")?.components() {
        directory.push(component.as_os_str());
        match std::fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
        if canonical_root(&directory)? != directory {
            return Err("This linked workspace copy is outside its cache folder.".into());
        }
    }
    if root.exists() && canonical_root(&root)? != root {
        return Err("This linked workspace copy is outside its cache folder.".into());
    }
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
    revoke_linked(conversation, transfer);
    Ok(format!("{LINKED_PREFIX}{transfer}/{main}"))
}

fn valid_workspace_revision(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn site_revision(root: &Path, file_revision: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(file_revision.as_bytes());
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

// An oversized file is a conflict during a save recheck and an error during a preview.
fn read_within_limit(file: File, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

fn bounded_read(file: File, limit: u64) -> Result<Vec<u8>, String> {
    read_within_limit(file, limit)
        .map_err(|error| format!("Couldn't read the project file: {error}"))?
        .ok_or_else(|| "The project file is too large for the workspace preview.".to_string())
}

/// A fixed project note. Reuse preview's validated handle, including the size
/// check while reading. A directory or a redirect is never a memory file.
pub(crate) fn memory_note(workspace: &Path, name: &str) -> Option<String> {
    if !crate::memory_bank::is_note(name) { return None; }
    let root = workspace.canonicalize().ok()?;
    let path = root.join(crate::memory_bank::DIR).join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > NOTE_LIMIT {
        return None;
    }
    let checked = confined_file(&root, &path).ok()?;
    if checked.path != path { return None; }
    String::from_utf8(read_within_limit(checked.file, NOTE_LIMIT).ok()??).ok()
}

fn preview_from_bytes(
    token: &str,
    root: &Path,
    file: &Path,
    bytes: Vec<u8>,
    folder: Option<&str>,
) -> Result<Preview, String> {
    let kind = preview_kind(file)
        .or_else(|| (!extension(file).is_empty()).then_some("module"))
        .ok_or_else(|| {
            "This file has no extension for a workspace renderer to claim.".to_string()
        })?;
    let path = relative(root, file);
    let asset_root = folder.map(|folder| root.join(folder));
    let asset_root = asset_root.as_deref().unwrap_or(root);
    let route = || preview_route(token, &relative(asset_root, file));
    let size = bytes.len() as u64;
    let source_omitted = kind == "html" && size > TEXT_LIMIT;
    let file_revision = revision(&bytes);
    let (content, url) = match kind {
        "html" => {
            let html = std::str::from_utf8(&bytes)
                .map_err(|_| "The HTML file is not valid UTF-8.".to_string())?;
            let content = if source_omitted { String::new() } else { html.to_owned() };
            (content, Some(route()))
        }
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
            Some(route()),
        ),
        _ => (
            std::str::from_utf8(&bytes)
                .map_err(|_| "The project file is not valid UTF-8 text.".to_string())?
                .to_owned(),
            None,
        ),
    };
    Ok(Preview {
        name: file
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone()),
        workspace_root: root.to_string_lossy().into_owned(),
        path,
        kind: kind.into(),
        content,
        source_omitted,
        url,
        revision: if kind == "html" {
            site_revision(asset_root, &file_revision)
        } else if extension(file) == "gltf" {
            gltf_revision(asset_root, file, &bytes)
        } else {
            file_revision.clone()
        },
        file_revision,
        size,
    })
}

#[cfg(test)]
fn preview(conversation: &str, workspace: &Path, requested: &str) -> Result<Preview, String> {
    preview_scoped(workspace, conversation, Some(workspace), requested, || Ok(workspace.to_path_buf()))
}

struct PreviewAdmission {
    profile: PathBuf,
    root: PathBuf,
    token: String,
    linked: bool,
    copy_folder: Option<String>,
}

/// Resolve the live assignment and issue its capability in the same critical section as project
/// changes and revocation. File reads and asset hashing can run later without minting another token.
fn admit_preview(
    profile: &Path,
    conversation: &str,
    expected_workspace: Option<&Path>,
    requested: &str,
    current_workspace: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<PreviewAdmission, String> {
    let _lock = lock_edits(profile)?;
    let root = match current_workspace().and_then(|workspace| canonical_root(&workspace)) {
        Ok(root) => root,
        Err(error) => {
            revoke_conversation(conversation);
            return Err(error);
        }
    };
    let path = root.join(requested.trim());
    let canonical = std::fs::canonicalize(&path).ok();
    let folder = copy_folder(&root, &path).or_else(|| copy_folder(&root, canonical.as_deref()?));
    let token = project_token_for(profile, conversation, &root, folder);
    if let Some(expected) = expected_workspace {
        if canonical_root(expected)? != root {
            return Err("The conversation's project folder changed. Open the file again.".into());
        }
    }
    Ok(PreviewAdmission { profile: profile.to_path_buf(), root, token, linked: false, copy_folder: folder.map(str::to_owned) })
}

fn read_admitted_preview(conversation: &str, admission: &PreviewAdmission, requested: &str) -> Result<Preview, String> {
    while_admitted(conversation, admission, || preview_in_root(&admission.token, &admission.root, requested, admission.linked, admission.copy_folder.as_deref()))
}

/// Runs `read` only while the admission is live, and drops its result if it expired meanwhile.
fn while_admitted<T>(
    conversation: &str, admission: &PreviewAdmission, read: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let is_current = || roots().read().ok().is_some_and(|guard| {
        guard.by_token.get(&admission.token).is_some_and(|live| live.profile == admission.profile && live.conversation == conversation
            && live.root == admission.root && live.linked.is_some() == admission.linked && live.copy_folder == admission.copy_folder)
    });
    if !is_current() {
        return Err("This workspace preview has expired. Open the file again.".into());
    }
    let result = read()?;
    if !is_current() {
        return Err("This workspace preview has expired. Open the file again.".into());
    }
    Ok(result)
}

/// Saves a byte-for-byte copy of an open workspace file where the human chose in the system
/// dialog. The source passes the same admission, confinement and size limits as its preview.
pub(crate) fn export_scoped(
    profile: &Path,
    conversation: &str,
    expected_workspace: Option<&Path>,
    requested: &str,
    destination: &Path,
    current_workspace: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<(), String> {
    let admission = admit_preview(profile, conversation, expected_workspace, requested, current_workspace)?;
    export_admitted(conversation, &admission, requested, destination)
}

pub(crate) fn export_linked(
    data: &Path, store: &crate::store::Store, conversation: &str, requested: &str, destination: &Path,
) -> Result<(), String> {
    let (admission, normalized) = admit_linked(data, store, conversation, requested)?;
    export_admitted(conversation, &admission, &normalized, destination)
}

fn export_admitted(
    conversation: &str, admission: &PreviewAdmission, requested: &str, destination: &Path,
) -> Result<(), String> {
    let (source, bytes) = while_admitted(conversation, admission, || {
        read_previewable(&admission.root, requested, admission.linked)
    })?;
    if !destination.is_absolute() {
        return Err("Choose an absolute export path.".into());
    }
    // A copy keeps its type, so a page or note can't be saved as something that runs.
    if extension(destination) != extension(&source) {
        return Err(format!("The exported copy must end in .{}.", extension(&source)));
    }
    if !destination.parent().is_some_and(Path::is_dir) {
        return Err("The export folder does not exist.".into());
    }
    if let Ok(metadata) = std::fs::symlink_metadata(destination) {
        if !metadata.is_file() {
            return Err("Choose a regular file, not a folder or symbolic link.".into());
        }
        if std::fs::canonicalize(destination).is_ok_and(|path| path == source) {
            return Err("That is the open file itself. Choose another name or folder.".into());
        }
    }
    crate::materials::write_export_atomic_with(destination, &bytes, |from, to| std::fs::rename(from, to))
        .map_err(|error| format!("Couldn't export the file: {error}"))
}

/// A late preview from a previously selected project must not become the basis of a new edit.
pub(crate) fn preview_scoped(
    profile: &Path,
    conversation: &str,
    expected_workspace: Option<&Path>,
    requested: &str,
    current_workspace: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<Preview, String> {
    let admission = admit_preview(profile, conversation, expected_workspace, requested, current_workspace)?;
    read_admitted_preview(conversation, &admission, requested)
}

fn preview_in_root(token: &str, root: &Path, requested: &str, linked: bool, folder: Option<&str>) -> Result<Preview, String> {
    let (file, bytes) = read_previewable(root, requested, linked)?;
    if !linked && copy_folder(root, &file) != folder {
        return Err("The project file moved to a different preview folder. Open it again.".into());
    }
    preview_from_bytes(token, root, &file, bytes, folder)
}

/// Reads one project file that the workspace can show, within the limit for its kind.
fn read_previewable(root: &Path, requested: &str, linked: bool) -> Result<(PathBuf, Vec<u8>), String> {
    let opened = confined_file(root, Path::new(requested.trim()))?;
    let kind = preview_kind(&opened.path)
        .or_else(|| (!extension(&opened.path).is_empty()).then_some("module"))
        .ok_or_else(|| "This file has no extension for a workspace renderer to claim.".to_string())?;
    let limit = match kind {
        "html" => HTML_PREVIEW_LIMIT,
        "image" | "svg" => ASSET_LIMIT,
        "model" | "step" | "module" => MODEL_LIMIT,
        _ => TEXT_LIMIT,
    };
    let limit = if linked { limit.min(SYNC_FILE_LIMIT) } else { limit };
    if opened.size > limit {
        if kind == "html" {
            return Err(format!(
                "This HTML file is {} bytes. The Workspace preview limit is {} MiB. Use smaller embedded assets or move them into separate project files.",
                opened.size,
                limit / (1024 * 1024),
            ));
        }
        return Err(format!(
            "This {kind} file is too large for the workspace preview."
        ));
    }
    let bytes = bounded_read(opened.file, limit)?;
    Ok((opened.path, bytes))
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
        let current = File::open(file)
            .and_then(|handle| read_within_limit(handle, TEXT_LIMIT))
            .map_err(|error| {
                let _ = std::fs::remove_file(temporary);
                format!("Couldn't recheck the project file before saving: {error}")
            })?;
        if !current.is_some_and(|bytes| revision(&bytes) == expected) {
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

/// Resolve the effective folder only after acquiring the profile lease. The expected folder is
/// the exact canonical root returned with the loaded preview, not a user-supplied authority root.
/// The lease serializes Consilium edits through the last revision comparison and replacement.
/// Other apps do not share that lease, so a write between the last comparison and replacement
/// is still possible. Detected revision conflicts are ordinary results for the human to review.
pub fn save(
    profile: &Path,
    conversation: &str,
    expected_root: &Path,
    requested: &str,
    content: &str,
    base_revision: &str,
    current_workspace: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<SaveResult, String> {
    if requested.trim().starts_with(LINKED_PREFIX) {
        return Err("Linked workspace mirrors are read-only.".into());
    }
    if content.len() as u64 > TEXT_LIMIT {
        return Err("This edit is too large for the Project Workspace editor.".into());
    }
    let _lock = lock_edits(profile)?;
    let root = canonical_root(&current_workspace()?)?;
    if root.as_path() != expected_root {
        return Err("The conversation's project folder changed. Open the file again before saving.".into());
    }
    let opened = confined_file(&root, Path::new(requested.trim()))?;
    let file = opened.path;
    if relative(&root, &file) != requested {
        return Err("The project file path changed. Open it again before saving.".into());
    }
    let kind = preview_kind(&file)
        .ok_or_else(|| "This file type is not editable in the Project Workspace.".to_string())?;
    if !matches!(kind, "html" | "markdown") {
        return Err(
            "Only HTML and Markdown/book files are editable in Project Workspace v2.".into(),
        );
    }
    let folder = copy_folder(&root, &file);
    let token = project_token_for(profile, conversation, &root, folder);
    if kind == "html" && opened.size > TEXT_LIMIT {
        return preview_in_root(&token, &root, requested, false, folder)
            .map(|current| SaveResult::Conflict { current });
    }
    let current = bounded_read(opened.file, TEXT_LIMIT)?;
    if revision(&current) != base_revision {
        return preview_in_root(&token, &root, &relative(&root, &file), false, folder)
            .map(|current| SaveResult::Conflict { current });
    }
    if !write_if_revision(&file, content.as_bytes(), base_revision)? {
        return preview_in_root(&token, &root, &relative(&root, &file), false, folder)
            .map(|current| SaveResult::Conflict { current });
    }
    // Return the bytes this save committed. Reopening here could misattribute a subsequent AI or
    // application write as the human's saved revision; the live watcher will report it separately.
    preview_from_bytes(&token, &root, &file, content.as_bytes().to_vec(), folder)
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

fn html_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn skip_html_space(text: &str, offset: usize) -> usize {
    offset + text.as_bytes()[offset..].iter().take_while(|byte| html_space(**byte)).count()
}

fn html_guard_offset(text: &str) -> usize {
    let bom = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let start = skip_html_space(text, bom);
    let Some(end) = text[start..].find('>').map(|end| start + end) else { return bom };
    let mut tokens = text[start..end]
        .split(|character: char| character.is_ascii() && html_space(character as u8))
        .filter(|token| !token.is_empty());
    // Only the standard leading HTML doctype may precede our guard. No user tag, comment,
    // attribute or quoted declaration is trusted to find a safe insertion point.
    if tokens.next().is_some_and(|token| token.eq_ignore_ascii_case("<!doctype"))
        && tokens.next().is_some_and(|token| token.eq_ignore_ascii_case("html"))
        && tokens.next().is_none()
    {
        end + 1
    } else {
        bom
    }
}

// A project's own policy cannot limit navigation of its frame. The app must allow HTTPS
// material cards, so only the parent of a native WebKit preview gets this narrower policy.
const WEBKIT_PREVIEW: bool = !cfg!(windows);
const FRAME_CSP: &str = "default-src 'none'; frame-src consilium-workspace:; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'none'; form-action 'none'; base-uri 'none'";

fn workspace_frame(uri: &tauri::http::Uri) -> Option<tauri::http::Response<Vec<u8>>> {
    let query = uri.query()?.strip_suffix("&consilium-frame=1")?;
    if uri.scheme_str() != Some("consilium-workspace") || uri.host() != Some("localhost")
        || uri.path().starts_with("//") || !query.starts_with("revision=")
    {
        return None;
    }
    // Only the host asks for this frame. Keep the original route, revision and draft nonce
    // intact so local links load directly in the same sandbox without nesting more frames.
    let src = format!("{}?{query}", uri.path())
        .replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    let page = include_str!("workspace_frame.html").replace("{SRC}", &src);
    let mut outer = response(200, "text/html; charset=utf-8", page.into_bytes());
    outer.headers_mut().insert("Content-Security-Policy", tauri::http::HeaderValue::from_static(FRAME_CSP));
    Some(outer)
}

fn protect_html(bytes: Vec<u8>, token: &str) -> Result<Vec<u8>, String> {
    let text =
        String::from_utf8(bytes).map_err(|_| "The HTML file is not valid UTF-8.".to_string())?;
    let text = prefix_root_attributes(&text, token);
    let port = if !WEBKIT_PREVIEW { "" } else {
        concat!("<script>", include_str!("window_port.js"), "</script>")
    };
    let guard = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{HTML_CSP}\"><meta name=\"referrer\" content=\"no-referrer\">{port}{}",
        preview_guard(token)
    );
    let index = html_guard_offset(&text);
    let mut protected = String::with_capacity(text.len() + guard.len());
    protected.push_str(&text[..index]);
    protected.push_str(&guard);
    protected.push_str(&text[index..]);
    Ok(protected.into_bytes())
}

fn protocol_path(uri_path: &str) -> Result<(String, PathBuf), String> {
    let mut parts = uri_path.trim_start_matches('/').split('/');
    let token = parts
        .next()
        .filter(|value| !value.is_empty())
        .ok_or("Missing preview token.")?;
    let mut relative = PathBuf::new();
    for part in parts {
        relative.push(percent_decode_segment(part).ok_or("Invalid workspace path.")?);
    }
    if relative.as_os_str().is_empty() {
        return Err("Missing workspace file path.".into());
    }
    Ok((token.to_owned(), relative))
}

fn response(status: u16, content_type: &str, body: Vec<u8>) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header(tauri::http::header::CONTENT_TYPE, content_type)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*")
        .header("Referrer-Policy", "no-referrer")
        .header("Content-Security-Policy", HTML_CSP)
        .body(body)
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

pub(crate) fn saved_effective_workspace(store: &crate::store::Store, config: &crate::config::Config, conversation: &str) -> Result<PathBuf, String> {
    let saved = match store.saved_workspace(conversation)? {
        Some(folder) => Some(folder),
        None => config.saved_default_workspace()?,
    };
    saved.map(PathBuf::from)
        .or_else(|| crate::chat_workspace::existing(store.dir(), conversation))
        .ok_or_else(|| "This workspace preview has expired.".into())
}

fn live_binding_root(store: &crate::store::Store, config: &crate::config::Config, binding: &TokenBinding) -> Result<PathBuf, String> {
    if let Some(expected) = &binding.linked {
        store.saved_workspace(&binding.conversation)?;
        let (root, manifest) = linked_preview_root(&binding.profile, &binding.conversation, &expected.transfer)?;
        if &manifest != expected {
            return Err("This linked workspace copy has expired.".into());
        }
        Ok(root)
    } else {
        saved_effective_workspace(store, config, &binding.conversation)
    }
}

fn protocol_for_profile(
    profile: &Path,
    store: &crate::store::Store,
    config: &crate::config::Config,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    serve_protocol(profile, request, |binding| live_binding_root(store, config, binding))
}

pub(crate) fn protocol(engine: Option<&crate::engine::Engine>, request: tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    if request.uri().path().starts_with(MODULE_RENDERER_ROUTE) {
        let document = if request.method() == tauri::http::Method::GET && request.uri().query().is_none() {
            windows_navigation::take_module(request.uri().path())
        } else { None };
        let Some(document) = document else {
            return response(404, "text/plain; charset=utf-8", b"The isolated module document is unavailable.".to_vec());
        };
        // A separate document response avoids inheriting the main application's restrictive
        // script CSP through srcdoc. It carries module code only, with its own narrower policy.
        return tauri::http::Response::builder()
            .status(200)
            .header(tauri::http::header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Referrer-Policy", "no-referrer")
            .header("Content-Security-Policy", MODULE_RENDERER_CSP)
            .body(document)
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    }
    let Some(engine) = engine else {
        return response(503, "text/plain; charset=utf-8", b"Project Workspace is not ready.".to_vec());
    };
    protocol_for_profile(&engine.data, &engine.store, &engine.config, request)
}

fn serve_protocol(
    profile: &Path,
    request: tauri::http::Request<Vec<u8>>,
    current_workspace: impl FnOnce(&TokenBinding) -> Result<PathBuf, String>,
) -> tauri::http::Response<Vec<u8>> {
    #[cfg(windows)]
    if !cfg!(test) && !windows_navigation::ready() {
        return response(
            503,
            "text/plain; charset=utf-8",
            b"The isolated preview navigation guard is unavailable.".to_vec(),
        );
    }
    let (token, requested) = match protocol_path(request.uri().path()) {
        Ok(route) => route,
        Err(error) => return response(404, "text/plain; charset=utf-8", error.into_bytes()),
    };
    let expired = || response(404, "text/plain; charset=utf-8", b"This workspace preview has expired.".to_vec());
    let Some(binding) = roots().read().ok().and_then(|guard| guard.by_token.get(&token).cloned()) else {
        return expired();
    };
    if binding.profile.as_path() != profile {
        return expired();
    }
    let _lease = match read_edit_lease(profile) {
        Ok(lease) => lease,
        Err(error) => return response(503, "text/plain; charset=utf-8", error.into_bytes()),
    };
    // The token could have been revoked between lookup and getting the lease. Check the exact
    // unchanged binding, and then the persisted effective root, before opening any project path.
    if !roots().read().ok().is_some_and(|guard| guard.by_token.get(&token) == Some(&binding)) {
        return expired();
    }
    if current_workspace(&binding).and_then(|workspace| canonical_root(&workspace)).as_ref().ok() != Some(&binding.root) {
        roots().write().unwrap_or_else(|poisoned| poisoned.into_inner()).revoke_token(&token);
        return expired();
    }
    let linked = binding.linked.is_some();
    let root = match binding.copy_folder {
        Some(folder) => {
            let expected = binding.root.join(folder);
            if canonical_root(&expected).as_ref().ok() != Some(&expected) {
                return expired();
            }
            expected
        }
        None => binding.root,
    };
    // WebView2 already guards the named preview frame natively. WebKit needs a parent
    // document. The inner request goes through all normal file and draft checks below.
    if WEBKIT_PREVIEW && request.method() == tauri::http::Method::GET {
        if let Some(outer) = workspace_frame(request.uri()) {
            return outer;
        }
    }
    let result = (|| {
        let opened = confined_file(&root, &requested)?;
        let file = opened.path;
        let bytes = if let Some(nonce) = draft_nonce(request.uri().query())? {
            if linked || preview_kind(&file) != Some("html") || file.strip_prefix(&root).ok() != Some(requested.as_path()) {
                return Err("This HTML draft preview has expired.".into());
            }
            draft_bytes(&token, &file, nonce)?
        } else {
            let kind = preview_kind(&file).or_else(|| (!extension(&file).is_empty()).then_some("module"));
            let limit = if linked {
                SYNC_FILE_LIMIT
            } else if kind == Some("html") {
                HTML_PREVIEW_LIMIT
            } else if matches!(kind, Some("model" | "step" | "module")) {
                MODEL_LIMIT
            } else {
                ASSET_LIMIT
            };
            if opened.size > limit {
                return Err("The requested workspace asset is too large.".to_string());
            }
            bounded_read(opened.file, limit)?
        };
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

/// The default-project revocation test intentionally clears every process-local capability.
/// Every test that issues or reads a preview capability, in this module or another, holds this
/// for its whole body, so none of them registers or consumes a token during that operation.
#[cfg(test)]
pub(crate) fn isolated_roots() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    GUARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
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

    fn save_fixture(conversation: &str, workspace: &Path, requested: &str, content: &str, base_revision: &str) -> Result<SaveResult, String> {
        let root = canonical_root(workspace)?;
        save(workspace, conversation, &root, requested, content, base_revision, || Ok(root.clone()))
    }

    fn stage_fixture(profile: &Path, conversation: &str, workspace: &Path, loaded: &Preview, content: &str) -> Result<String, String> {
        let token = loaded.url.as_deref().unwrap().split('/').next().unwrap();
        stage_html_draft(profile, conversation, Path::new(&loaded.workspace_root), token, &loaded.path,
            content.to_owned(), || Ok(workspace.to_path_buf()))
    }

    /// Existing renderer fixtures have synthetic conversations. Exercise the same protocol
    /// admission with their bound root; the persisted-assignment fixture below uses real Store
    /// and Config handles instead of this renderer-only resolver.
    fn fixture_protocol(request: tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
        let binding = protocol_path(request.uri().path()).ok().and_then(|(token, _)| {
            roots().read().ok().and_then(|guard| guard.by_token.get(&token).cloned())
        });
        let profile = binding.as_ref().map(|scope| scope.profile.clone()).unwrap_or_default();
        serve_protocol(&profile, request, |current| {
            binding.filter(|scope| scope == current).map(|scope| scope.root)
                .ok_or_else(|| "This workspace preview has expired.".into())
        })
    }

    fn fetch_route(route: &str) -> tauri::http::Response<Vec<u8>> {
        fixture_protocol(tauri::http::Request::builder().uri(format!("{PROTOCOL}://localhost/{route}"))
            .body(Vec::new()).unwrap())
    }

    fn fetch_persisted_route(profile: &Path, store: &crate::store::Store, config: &crate::config::Config, route: &str) -> tauri::http::Response<Vec<u8>> {
        protocol_for_profile(profile, store, config, tauri::http::Request::builder()
            .uri(format!("{PROTOCOL}://localhost/{route}")).body(Vec::new()).unwrap())
    }

    #[test]
    fn previews_supported_files_and_registers_a_stable_html_route() {
        let _serial = isolated_roots();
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
        assert!(!first.source_omitted);
        assert!(first.content.contains("<!doctype html>"));
        let markdown = preview(&conversation, &root, "notes.md").unwrap();
        assert_eq!(markdown.kind, "markdown");
        assert!(markdown.content.contains("# Safe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn large_html_renders_without_loading_the_editor_and_preserves_a_stale_draft() {
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let initial = preview(&conversation, &root, "site/index.html").unwrap();
        let html = format!("<!doctype html><img src=\"/assets/logo.png\"><!--{}-->", "x".repeat(ASSET_LIMIT as usize));
        let path = root.join(&initial.path);
        std::fs::write(&path, &html).unwrap();

        let large = preview(&conversation, &root, &initial.path).unwrap();
        assert!(large.source_omitted);
        assert!(large.content.is_empty());
        assert_eq!(large.size, html.len() as u64);
        assert_ne!(large.file_revision, initial.file_revision);
        let route = large.url.as_deref().unwrap();
        let served = fetch_route(route);
        assert_eq!(served.status(), 200);
        assert_eq!(served.headers()["content-security-policy"], HTML_CSP);
        assert!(served.body().ends_with(b"-->"));
        let token = route.split('/').next().unwrap();
        let rewritten = format!("<img src=\"/{token}/assets/logo.png\">");
        assert!(served.body().windows(rewritten.len()).any(|part| part == rewritten.as_bytes()));

        let result = save_fixture(&conversation, &root, &initial.path, "<p>Draft</p>", &initial.file_revision).unwrap();
        let SaveResult::Conflict { current } = result else { panic!("the on-disk change must win admission") };
        assert_eq!(current, large);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), html);

        let canonical = canonical_root(&root).unwrap();
        let error = read_previewable(&canonical, &initial.path, true).unwrap_err();
        assert!(error.contains("8 MiB"), "{error}");
        File::options().write(true).open(&path).unwrap().set_len(HTML_PREVIEW_LIMIT + 1).unwrap();
        assert!(preview(&conversation, &root, &initial.path).unwrap_err().contains("32 MiB"));
        assert_eq!(fetch_route(route).status(), 404);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_parent_traversal_symlinks_binary_files_and_large_text() {
        let _serial = isolated_roots();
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
            let link = outside.with_extension("link.md");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(export_scoped(&root, &conversation, Some(&root), "notes.md", &link, || Ok(root.clone()))
                .unwrap_err()
                .contains("symbolic link"));
            assert_eq!(std::fs::read_to_string(&outside).unwrap(), "secret");
            std::fs::remove_file(link).unwrap();
            let loaded = preview(&conversation, &root, "notes.md").unwrap();
            let other = root.join("other.md");
            std::fs::write(&other, &loaded.content).unwrap();
            std::fs::remove_file(root.join("notes.md")).unwrap();
            std::os::unix::fs::symlink(&other, root.join("notes.md")).unwrap();
            assert!(save_fixture(&conversation, &root, "notes.md", "# Different file", &loaded.file_revision)
                .unwrap_err().contains("project file path changed"));
            assert_eq!(std::fs::read_to_string(other).unwrap(), loaded.content);
        }
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_file(outside).unwrap();
    }

    #[test]
    fn exports_an_exact_copy_of_an_open_file_and_nothing_outside_the_project() {
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let out = std::env::temp_dir().join(format!("consilium-export-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&out).unwrap();
        let export = |requested: &str, destination: &Path| {
            export_scoped(&root, &conversation, Some(&root), requested, destination, || Ok(root.clone()))
        };

        export("assets/logo.png", &out.join("logo.PNG")).unwrap();
        assert_eq!(std::fs::read(out.join("logo.PNG")).unwrap(), [1, 2, 3]);
        // The page is copied as written, without the preview's own protections added to it.
        export("site/index.html", &out.join("page.html")).unwrap();
        assert_eq!(std::fs::read(out.join("page.html")).unwrap(), std::fs::read(root.join("site/index.html")).unwrap());
        std::fs::write(out.join("notes.md"), "older and much longer than the new copy").unwrap();
        export("notes.md", &out.join("notes.md")).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("notes.md")).unwrap(), "# Safe\n\nHello");

        assert!(export("notes.md", &out.join("notes.exe")).unwrap_err().contains(".md"));
        assert!(export("notes.md", Path::new("notes.md")).unwrap_err().contains("absolute"));
        assert!(export("notes.md", &out.join("missing/notes.md")).unwrap_err().contains("folder"));
        assert!(export("notes.md", &root.join("notes.md")).unwrap_err().contains("open file itself"));
        assert_eq!(std::fs::read_to_string(root.join("notes.md")).unwrap(), "# Safe\n\nHello");
        let outside = out.join("outside.md");
        std::fs::write(&outside, "secret").unwrap();
        assert!(export(&outside.to_string_lossy(), &out.join("copy.md")).unwrap_err().contains("outside"));
        let elsewhere = export_scoped(&root, &conversation, Some(&root), "notes.md", &out.join("copy.md"), || Ok(out.clone()));
        assert!(elsewhere.unwrap_err().contains("project folder changed"));
        assert!(!out.join("copy.md").exists());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(out).unwrap();
    }

    #[test]
    fn classifies_mermaid_models_step_and_module_owned_files() {
        let _serial = isolated_roots();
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
        let _serial = isolated_roots();
        let data = std::env::temp_dir().join(format!(
            "consilium-linked-workspace-{}",
            uuid::Uuid::new_v4()
        ));
        let store = crate::store::Store::new(data.join("conversations")).unwrap();
        let conversation = store.create("Linked workspace fixture").unwrap().id;
        let other = store.create("Other conversation").unwrap().id;
        let main = "workspace.json";
        let files = vec![SyncFile {
            path: main.into(),
            bytes: b"{\"project\":true}".to_vec(),
        }];
        let revision = full_revision(&files);
        let transfer = &revision[..32];
        let path = store_linked_bundle(
            &data,
            &conversation,
            transfer,
            "peer-a",
            main,
            &revision,
            files,
        )
        .unwrap();
        let opened = preview_linked(&data, &store, &conversation, &path).unwrap();
        assert_eq!(opened.path, path);
        assert_eq!(opened.content, "{\"project\":true}");
        assert!(preview_linked(&data, &store, &other, &path).is_err());

        let tampered = vec![SyncFile {
            path: main.into(),
            bytes: b"tampered".to_vec(),
        }];
        assert!(store_linked_bundle(
            &data,
            &conversation,
            transfer,
            "peer-a",
            main,
            &revision,
            tampered,
        )
        .unwrap_err()
        .contains("revision"));
        revoke_conversation(&conversation);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn copies_the_verified_linked_bundle_into_a_new_project_folder() {
        let _serial = isolated_roots();
        let root = fixture();
        let data = root.join("profile");
        let project = root.join("project");
        std::fs::create_dir(&project).unwrap();
        let store = crate::store::Store::new(data.join("conversations")).unwrap();
        let conversation = store.create("Linked workspace fixture").unwrap().id;
        let other = store.create("Other conversation").unwrap().id;
        let bundle = sync_bundle(&root, "site/index.html").unwrap();
        let revision = bundle.revision;
        let transfer = &revision[..32];
        let path = store_linked_bundle(
            &data, &conversation, transfer, "peer-a", &bundle.main, &revision, bundle.files,
        ).unwrap();
        let copy = |chat: &str, expected: &Path| {
            copy_linked_to_project(&data, chat, &path, expected, || Ok(project.clone()))
        };
        assert!(copy(&other, &project).is_err());
        assert!(copy(&conversation, &root).unwrap_err().contains("project folder changed"));
        for invalid in ["site/index.html", "@linked/../site/index.html", &format!("@linked/{transfer}/assets/logo.png")] {
            assert!(copy_linked_to_project(
                &data, &conversation, invalid, &project, || Ok(project.clone()),
            ).is_err());
        }

        let (mirror, _) = linked_preview_root(&data, &conversation, transfer).unwrap();
        let asset = "assets/logo.png";
        let bytes = std::fs::read(root.join(asset)).unwrap();
        std::fs::write(mirror.join(asset), "tampered").unwrap();
        assert!(copy(&conversation, &project).unwrap_err().contains("integrity check"));
        assert_eq!(std::fs::read_dir(&project).unwrap().count(), 0);
        std::fs::write(mirror.join(asset), &bytes).unwrap();
        std::fs::write(mirror.join("extra.js"), "unlisted").unwrap();
        assert!(copy(&conversation, &project).unwrap_err().contains("integrity check"));
        std::fs::remove_file(mirror.join("extra.js")).unwrap();
        assert_eq!(std::fs::read_dir(&project).unwrap().count(), 0);

        let folder = project.join(format!("linked-copy-{transfer}"));
        std::fs::create_dir(&folder).unwrap();
        assert!(copy(&conversation, &project).unwrap_err().contains("already has an entry"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(&project).unwrap().count(), 1);
        std::fs::remove_dir(&folder).unwrap();

        let imported = copy(&conversation, &project).unwrap();
        assert_eq!(std::fs::read(folder.join(asset)).unwrap(), bytes);
        let returned = sync_bundle(&project, &imported).unwrap();
        assert_eq!(returned.main, bundle.main);
        assert_eq!(returned.revision, revision);
        let project_preview = preview_scoped(&data, &conversation, Some(&project), &imported, || Ok(project.clone())).unwrap();
        std::fs::write(project.join("private.js"), "project outside copy").unwrap();
        let (token, route) = project_preview.url.as_deref().unwrap().split_once('/').unwrap();
        assert_eq!(route, "site/index.html");
        let request = |path: &str| serve_protocol(&data,
            tauri::http::Request::builder().uri(format!("consilium-workspace://localhost/{token}/{path}"))
                .body(Vec::new()).unwrap(), |_| Ok(project.clone()),
        );
        let rendered = request(route);
        assert_eq!(rendered.status(), 200);
        assert!(String::from_utf8_lossy(rendered.body()).contains(&format!("/{token}/assets/site.css")));
        assert_eq!(request(asset).body(), &bytes);
        assert_eq!(request("private.js").status(), 404);
        let edited = r#"<h1>Local revision</h1><script src="../../private.js"></script>"#;
        let draft = stage_fixture(&data, &conversation, &project, &project_preview, edited).unwrap();
        let rendered = request(&format!("{route}?consilium-draft={draft}"));
        assert_eq!(rendered.status(), 200);
        assert!(String::from_utf8_lossy(rendered.body()).contains("Local revision"));
        release_html_draft(token, &draft);
        assert_eq!(request(&format!("{route}?consilium-draft={draft}")).status(), 404);
        assert!(matches!(save(
            &data, &conversation, &canonical_root(&project).unwrap(), &imported, edited,
            &project_preview.file_revision, || Ok(project.clone()),
        ).unwrap(), SaveResult::Saved { .. }));
        let updated = sync_bundle(&project, &imported).unwrap();
        assert_eq!(updated.main, bundle.main);
        assert_ne!(updated.revision, revision);
        assert_eq!(updated.files.len(), 1, "resharing must not include files outside the working copy");
        assert!(copy(&conversation, &project).unwrap_err().contains("already has an entry"));
        assert_eq!(std::fs::read_to_string(project.join(imported)).unwrap(), edited);
        assert_ne!(std::fs::read_to_string(mirror.join(bundle.main)).unwrap(), edited);
        revoke_conversation(&conversation);
        assert_eq!(request(route).status(), 404);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn linked_workspace_mirrors_are_never_editable() {
        let _serial = isolated_roots();
        let root = fixture();
        let error = save_fixture(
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
    fn linked_capabilities_are_read_only_and_separate_from_the_live_project() {
        let _serial = isolated_roots();
        let data = fixture();
        let project = fixture();
        let store = crate::store::Store::new(data.join("conversations")).unwrap();
        let config = crate::config::Config::load(data.join("council.json"));
        let conversation = store.create("Linked workspace authority").unwrap().id;
        store.set_workspace(&conversation, project.to_str()).unwrap();
        let local = preview_scoped(&data, &conversation, Some(&project), "site/index.html", || Ok(project.clone())).unwrap();
        let local_route = local.url.as_deref().unwrap();
        let main = "site/index.html";
        let html = format!("<p>Linked copy</p><!--{}-->", "x".repeat(3_300_000));
        let bundle = || vec![SyncFile { path: main.into(), bytes: html.as_bytes().to_vec() }];
        let revision = full_revision(&bundle());
        let transfer = &revision[..32];
        let linked_path = store_linked_bundle(&data, &conversation, transfer, "peer-a", main, &revision, bundle()).unwrap();
        let linked = preview_linked(&data, &store, &conversation, &linked_path).unwrap();
        assert!(linked.source_omitted);
        assert!(linked.content.is_empty());
        assert_eq!(linked.size, html.len() as u64);
        let linked_route = linked.url.as_deref().unwrap();
        let token = linked_route.split('/').next().unwrap();
        let fetch = |route: &str| fetch_persisted_route(&data, &store, &config, route);
        assert_eq!(fetch(local_route).status(), 200, "opening a linked copy does not replace the local capability");
        assert_eq!(fetch(linked_route).status(), 200);
        assert!(String::from_utf8(fetch(linked_route).into_body()).unwrap().contains("Linked copy"));
        assert!(stage_html_draft(&data, &conversation, Path::new(&linked.workspace_root), token, &linked_path,
            "<p>altered</p>".into(), || Ok(project.clone())).unwrap_err().contains("read-only"));
        assert!(stage_html_draft(&data, &conversation, Path::new(&local.workspace_root), token, &local.path,
            "<p>altered</p>".into(), || Ok(project.clone())).unwrap_err().contains("expired"));
        let nonce = stage_fixture(&data, &conversation, &project, &local, "<p>Local draft</p>").unwrap();
        assert_eq!(fetch(&format!("{linked_route}?consilium-draft={nonce}")).status(), 404);
        assert_eq!(fetch(&format!("{local_route}?consilium-draft={nonce}")).status(), 200);

        // Changing the authenticated transfer manifest invalidates only its linked token.
        let manifest_path = linked_root(&data, &conversation, transfer).unwrap().join("workspace.json");
        let mut manifest: LinkedManifest = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        manifest.owner = "another-peer".into();
        {
            let _lease = lock_edits(&data).unwrap();
            std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        }
        assert_eq!(fetch(linked_route).status(), 404);
        assert_eq!(fetch(local_route).status(), 200);
        let replacement = store_linked_bundle(&data, &conversation, transfer, "peer-a", main, &revision, bundle()).unwrap();
        let replacement = preview_linked(&data, &store, &conversation, &replacement).unwrap().url.unwrap();
        assert_eq!(fetch(&replacement).status(), 200);
        assert_eq!(fetch(linked_route).status(), 404);
        revoke_conversation(&conversation);
        assert_eq!(fetch(local_route).status(), 404);
        assert_eq!(fetch(&replacement).status(), 404);

        let after = preview_linked(&data, &store, &conversation, &linked_path).unwrap().url.unwrap();
        {
            let _lease = lock_edits(&data).unwrap();
            store.delete(&conversation).unwrap();
        }
        assert_eq!(fetch(&after).status(), 404);
        std::fs::remove_dir_all(project).unwrap();
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn protocol_serves_only_registered_local_assets_with_a_network_blocking_csp() {
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let opened = preview(&conversation, &root, "site/index.html").unwrap();
        let route = opened.url.as_deref().unwrap();
        let url = reqwest::Url::parse(&format!("{PROTOCOL}://localhost/{route}")).unwrap();
        let request = tauri::http::Request::builder()
            .uri(url.as_str())
            .body(Vec::new())
            .unwrap();
        let served = fixture_protocol(request);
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
        let asset = fixture_protocol(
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
        let css = fixture_protocol(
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
    fn only_explicit_webkit_preview_requests_get_a_workspace_only_parent() {
        let url = "consilium-workspace://localhost/tok/my%20page.html?revision=12&consilium-draft=ab";
        let outer = workspace_frame(&format!("{url}&consilium-frame=1").parse().unwrap()).unwrap();
        assert_eq!(outer.headers()["Content-Security-Policy"], FRAME_CSP);
        assert!(FRAME_CSP.contains("frame-src consilium-workspace:;"));
        assert!(!FRAME_CSP.contains("https:"));
        let page = String::from_utf8(outer.into_body()).unwrap();
        assert!(page.contains(r#"sandbox="allow-scripts" referrerpolicy="no-referrer" src="/tok/my%20page.html?revision=12&amp;consilium-draft=ab""#));
        assert!(!page.contains("allow-same-origin"));
        assert!(workspace_frame(&url.parse().unwrap()).is_none());
        assert!(workspace_frame(&"consilium-workspace://localhost/tok/next.html".parse().unwrap()).is_none());
        assert!(workspace_frame(&"http://consilium-workspace.localhost/tok/index.html?revision=12&consilium-frame=1".parse().unwrap()).is_none());
        if WEBKIT_PREVIEW {
            let protected = protect_html(b"<script>first()</script>".to_vec(), "tok").unwrap();
            let html = String::from_utf8(protected).unwrap();
            assert!(html.find("new MessageChannel()").unwrap() < html.find("first()").unwrap());
        }
    }

    #[test]
    fn html_draft_nonce_is_immutable_confined_and_revoked_with_its_project() {
        let _serial = isolated_roots();
        let root = fixture();
        let other_root = fixture();
        let profile = fixture();
        let conversation = conversation();
        let foreign = format!("{conversation}-foreign");
        let loaded = preview_scoped(&profile, &conversation, Some(&root), "site/index.html", || Ok(root.clone())).unwrap();
        let route = loaded.url.as_deref().unwrap();
        let token = route.split('/').next().unwrap();
        let html = r#"<!doctype html><html><head><link href="/assets/site.css" rel="stylesheet"><script src="assets/app.js"></script></head><body><img src="/assets/logo.png"><p>First unsaved version</p></body></html>"#;
        let first = stage_fixture(&profile, &conversation, &root, &loaded, html).unwrap();
        let second = stage_fixture(&profile, &conversation, &root, &loaded, "<p>Second unsaved version</p>").unwrap();
        assert_ne!(first, second);
        let first_route = format!("{route}?bare&revision=live&consilium-draft={first}");
        let second_route = format!("{route}?consilium-draft={second}");
        let served = fetch_route(&first_route);
        assert_eq!(served.status(), 200);
        assert_eq!(served.headers()["Content-Security-Policy"], HTML_CSP);
        assert_eq!(served.headers()["Referrer-Policy"], "no-referrer");
        assert_eq!(served.headers()["Cache-Control"], "no-store");
        let page = String::from_utf8(served.into_body()).unwrap();
        assert!(page.starts_with("<!doctype html>"));
        assert!(page.contains("First unsaved version"));
        assert!(page.contains(&format!("href=\"/{token}/assets/site.css\"")));
        assert!(page.contains(&format!("src=\"/{token}/assets/logo.png\"")));
        assert!(page.contains("src=\"assets/app.js\""));
        assert!(page.find("MutationObserver").unwrap() < page.find("assets/app.js").unwrap());
        assert!(String::from_utf8(fetch_route(&second_route).into_body()).unwrap().contains("Second unsaved version"));
        let saved = String::from_utf8(fetch_route(route).into_body()).unwrap();
        assert!(saved.contains("<title>Demo</title>"));
        assert!(!saved.contains("unsaved version"));
        assert_eq!(std::fs::read_to_string(root.join("site/index.html")).unwrap(), loaded.content);

        // The real URL directory and token still locate sibling scripts and root-level assets.
        let script = fetch_route(&format!("{token}/site/assets/app.js"));
        assert_eq!(script.status(), 200);
        assert!(String::from_utf8(script.into_body()).unwrap().contains("dataset.ready"));
        assert_eq!(fetch_route(&format!("{token}/assets/logo.png")).into_body(), vec![1, 2, 3]);

        // A nonce cannot serve an unrelated path, another conversation or an outside file.
        std::fs::write(root.join("site/other.html"), html).unwrap();
        let foreign_preview = preview_scoped(&profile, &foreign, Some(&root), "site/index.html", || Ok(root.clone())).unwrap();
        let foreign_route = foreign_preview.url.as_deref().unwrap();
        for forged in [
            format!("{token}/site/other.html?consilium-draft={second}"),
            format!("{foreign_route}?consilium-draft={second}"),
            format!("{token}/%2e%2e/outside.html?consilium-draft={second}"),
            format!("{route}?consilium-draft"),
            format!("{route}?consilium-draft="),
            format!("{route}?consilium-draft=invalid"),
            format!("{route}?consilium-draft={first}&consilium-draft={second}"),
        ] {
            assert_eq!(fetch_route(&forged).status(), 404);
        }
        assert!(stage_fixture(&profile, &foreign, &root, &loaded, html).unwrap_err().contains("expired"));
        assert!(stage_html_draft(&profile, &conversation, Path::new(&loaded.workspace_root), token,
            "../outside.html", html.to_owned(), || Ok(root.clone())).is_err());
        assert!(stage_html_draft(&profile, &conversation, Path::new(&loaded.workspace_root), token,
            &loaded.path, "x".repeat(TEXT_LIMIT as usize + 1), || Ok(root.clone())).unwrap_err().contains("too large"));

        let foreign_token = foreign_route.split('/').next().unwrap();
        release_html_draft(foreign_token, &second);
        assert_eq!(fetch_route(&second_route).status(), 200);
        release_html_draft(token, &first);
        assert_eq!(fetch_route(&first_route).status(), 404);
        assert_eq!(fetch_route(&second_route).status(), 200);

        let reassigned = preview_scoped(&profile, &conversation, Some(&other_root), "site/index.html", || Ok(other_root.clone())).unwrap();
        assert_eq!(fetch_route(&second_route).status(), 404);
        assert!(stage_fixture(&profile, &conversation, &other_root, &loaded, html).unwrap_err().contains("folder changed"));
        assert_eq!(fetch_route(&format!("{}?consilium-draft={second}", reassigned.url.unwrap())).status(), 404);
        revoke_conversation(&conversation);
        revoke_conversation(&foreign);
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(other_root).unwrap();
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn protocol_denies_a_cli_changed_project_without_a_desktop_refresh_or_recovery_write() {
        let _serial = isolated_roots();
        let first = fixture();
        let second = fixture();
        let profile = fixture();
        let foreign_profile = fixture();
        let store_dir = profile.join("conversations");
        let config_path = profile.join("council.json");
        let store = crate::store::Store::new(store_dir.clone()).unwrap();
        let config = crate::config::Config::load(config_path.clone());
        // The second handles stand in for the CLI process, which updates persisted data under
        // the shared profile lease but cannot revoke the desktop's process-local capability.
        let cli_store = crate::store::Store::new(store_dir.clone()).unwrap();
        let cli_config = crate::config::Config::load(config_path.clone());
        let conversation = store.create("CLI project switch").unwrap().id;
        {
            let _lease = lock_edits(&profile).unwrap();
            cli_store.set_workspace(&conversation, first.to_str()).unwrap();
        }
        let load = |id: &str, expected: &Path| preview_scoped(&profile, id, Some(expected), "site/index.html",
            || saved_effective_workspace(&store, &config, id)).unwrap();
        let fetch = |route: &str| fetch_persisted_route(&profile, &store, &config, route);
        let loaded = load(&conversation, &first);
        let route = loaded.url.as_deref().unwrap();
        let token = route.split('/').next().unwrap();
        let nonce = stage_fixture(&profile, &conversation, &first, &loaded, "<p>Old private draft</p>").unwrap();
        let draft = format!("{route}?consilium-draft={nonce}");
        let asset = format!("{token}/site/assets/app.js");
        assert_eq!(fetch(route).status(), 200);
        assert_eq!(fetch(&draft).status(), 200);
        assert_eq!(fetch(&asset).status(), 200);
        assert_eq!(fetch_persisted_route(&foreign_profile, &store, &config, route).status(), 404);
        assert!(!foreign_profile.join("project-workspace.lock").exists());
        {
            let _exclusive = lock_edits(&profile).unwrap();
            assert_eq!(fetch(&asset).status(), 503, "a contended read must fail closed within the bounded wait");
        }
        assert_eq!(fetch(&asset).status(), 200, "temporary contention must not revoke a valid token");

        {
            let _lease = lock_edits(&profile).unwrap();
            cli_store.set_workspace(&conversation, second.to_str()).unwrap();
        }
        assert!(roots().read().unwrap().by_token.contains_key(token), "the other process did not revoke the desktop token");
        assert_eq!(fetch(&draft).status(), 404);
        assert_eq!(fetch(&asset).status(), 404);
        assert_eq!(fetch(route).status(), 404);
        assert!(!roots().read().unwrap().drafts.iter().any(|cached| cached.nonce == nonce));
        let replacement = load(&conversation, &second).url.unwrap();
        assert_eq!(fetch(&replacement).status(), 200);
        assert_eq!(fetch(route).status(), 404);
        assert_eq!(fetch(&replacement).status(), 200, "denying an old token must not revoke its replacement");

        // A conversation inheriting the default has the same cross-process scope protection.
        let inherited = store.create("CLI default switch").unwrap().id;
        {
            let _lease = lock_edits(&profile).unwrap();
            cli_config.set_default_workspace(first.to_str()).unwrap();
        }
        let default_route = load(&inherited, &first).url.unwrap();
        assert_eq!(fetch(&default_route).status(), 200);
        {
            let _lease = lock_edits(&profile).unwrap();
            cli_config.set_default_workspace(second.to_str()).unwrap();
        }
        assert_eq!(fetch(&default_route).status(), 404);
        let new_default = load(&inherited, &second).url.unwrap();
        assert_eq!(fetch(&new_default).status(), 200);
        {
            let _lease = lock_edits(&profile).unwrap();
            std::fs::write(&config_path, b"{ malformed config").unwrap();
        }
        assert_eq!(fetch(&new_default).status(), 404);
        assert_eq!(std::fs::read(&config_path).unwrap(), b"{ malformed config");
        assert_eq!(fetch(&replacement).status(), 200, "an explicit assignment does not depend on default settings");

        // A missing title file with a surviving log must not be rebuilt by an asset request.
        let title = store_dir.join(format!("{conversation}.json"));
        {
            let _lease = lock_edits(&profile).unwrap();
            std::fs::remove_file(&title).unwrap();
        }
        assert!(store_dir.join(format!("{conversation}.jsonl")).is_file());
        assert_eq!(fetch(&replacement).status(), 404);
        assert!(!title.exists(), "protocol authorization must never recover the missing title file");
        for folder in [first, second, profile, foreign_profile] {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn html_guard_precedes_untrusted_markup_without_misreading_a_head_substring() {
        let source = "<!doctype html><!-- <head> fake --><header><script>window.projectScript = true;</script></header>";
        let protected = String::from_utf8(protect_html(source.as_bytes().to_vec(), "fixture-token").unwrap()).unwrap();
        assert!(protected.starts_with("<!doctype html><meta"));
        assert!(protected.find("MutationObserver").unwrap() < protected.find("window.projectScript").unwrap());
        let normal = "<!DOCTYPE html><html lang=\"en\"><head data-note=\">\"><title>Saved</title></head><body>OK</body></html>";
        let protected = String::from_utf8(protect_html(normal.as_bytes().to_vec(), "fixture-token").unwrap()).unwrap();
        assert!(protected.starts_with("<!DOCTYPE html><meta"));
        assert!(protected.contains(normal.strip_prefix("<!DOCTYPE html>").unwrap()));
        let malformed = r#"<!doctype html><html x=a"><script>window.untrustedFirst=true;</script><head x="b"><title>Malformed</title></head>"#;
        let protected = String::from_utf8(protect_html(malformed.as_bytes().to_vec(), "fixture-token").unwrap()).unwrap();
        assert!(protected.starts_with("<!doctype html><meta"));
        assert!(protected.find("MutationObserver").unwrap() < protected.find("window.untrustedFirst").unwrap());
        let invalid_doctype = r#"<!doctype html PUBLIC "broken><script>window.untrustedFirst=true;</script>"#;
        let protected = String::from_utf8(protect_html(invalid_doctype.as_bytes().to_vec(), "fixture-token").unwrap()).unwrap();
        assert!(protected.starts_with("<meta"));
        assert!(protected.find("MutationObserver").unwrap() < protected.find("window.untrustedFirst").unwrap());
    }

    #[test]
    fn html_draft_cache_has_an_entry_and_byte_budget() {
        let mut isolated = Roots::default();
        for index in 0..=DRAFT_ENTRY_LIMIT {
            isolated.cache_draft(HtmlDraft {
                nonce: index.to_string(), token: "test-token".into(), path: PathBuf::from("index.html"), bytes: vec![1],
            });
        }
        assert_eq!(isolated.drafts.len(), DRAFT_ENTRY_LIMIT);
        assert!(isolated.drafts.iter().all(|draft| draft.nonce != "0"));
        for index in 0..=DRAFT_BYTES_LIMIT / TEXT_LIMIT as usize {
            isolated.cache_draft(HtmlDraft {
                nonce: format!("large-{index}"), token: "test-token".into(), path: PathBuf::from("index.html"), bytes: vec![2; TEXT_LIMIT as usize],
            });
        }
        assert!(isolated.drafts.iter().map(|draft| draft.bytes.len()).sum::<usize>() <= DRAFT_BYTES_LIMIT);
        assert!(!isolated.drafts.iter().any(|draft| draft.nonce == "large-0"));
    }

    #[test]
    fn html_revision_changes_when_a_nearby_asset_changes() {
        let _serial = isolated_roots();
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
        let _serial = isolated_roots();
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
        let expired = fixture_protocol(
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
        let _serial = isolated_roots();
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
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let markdown = preview(&conversation, &root, "notes.md").unwrap();
        let saved = save_fixture(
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
        let saved = save_fixture(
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
    fn an_external_edit_detected_before_save_is_returned_as_a_conflict() {
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let loaded = preview(&conversation, &root, "notes.md").unwrap();
        std::fs::write(root.join("notes.md"), "# AI version\n\nKeep me").unwrap();
        let result = save_fixture(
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
    fn concurrent_workspace_saves_with_the_same_revision_return_one_save_and_one_conflict() {
        let _serial = isolated_roots();
        use std::sync::{mpsc, Arc, Barrier};
        use std::time::Duration;

        let root = fixture();
        let profile = fixture();
        let first = conversation();
        let second = conversation();
        let loaded = preview(&first, &root, "notes.md").unwrap();
        let admission = lock_edits(&profile).unwrap();
        let (resolving, waiting) = mpsc::channel();
        let start = Arc::new(Barrier::new(3));
        let workers: Vec<_> = [(first, "# First draft"), (second, "# Second draft")]
            .into_iter()
            .map(|(conversation, draft)| {
                let root = root.clone();
                let profile = profile.clone();
                let loaded = loaded.clone();
                let resolving = resolving.clone();
                let start = start.clone();
                std::thread::spawn(move || {
                    start.wait();
                    save(&profile, &conversation, Path::new(&loaded.workspace_root), "notes.md", draft,
                        &loaded.file_revision, || {
                            resolving.send(()).unwrap();
                            Ok(root)
                        },
                    ).unwrap()
                })
            })
            .collect();
        start.wait();
        assert!(waiting.recv_timeout(Duration::from_millis(100)).is_err(), "both saves must wait for the profile lease before resolving the project");
        drop(admission);
        let results: Vec<_> = workers.into_iter().map(|worker| worker.join().unwrap()).collect();
        let saved: Vec<_> = results.iter().filter_map(|result| match result {
            SaveResult::Saved { preview } => Some(preview),
            _ => None,
        }).collect();
        let conflicts: Vec<_> = results.iter().filter_map(|result| match result {
            SaveResult::Conflict { current } => Some(current),
            _ => None,
        }).collect();
        assert_eq!(saved.len(), 1);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].content, saved[0].content);
        assert_eq!(conflicts[0].file_revision, saved[0].file_revision);
        assert_eq!(std::fs::read_to_string(root.join("notes.md")).unwrap(), saved[0].content);
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn a_save_waiting_during_project_reassignment_rejects_the_old_root() {
        let _serial = isolated_roots();
        use std::sync::{mpsc, Arc, Barrier};
        use std::time::Duration;

        let first = fixture();
        let second = fixture();
        let profile = fixture();
        let store = crate::store::Store::new(profile.join("conversations")).unwrap();
        let conversation = store.create("Workspace changes").unwrap().id;
        store.set_workspace(&conversation, first.to_str()).unwrap();
        let loaded = preview(&conversation, &first, "notes.md").unwrap();
        let admission = lock_edits(&profile).unwrap();
        let (resolving, waiting) = mpsc::channel();
        let start = Arc::new(Barrier::new(2));
        let worker = std::thread::spawn({
            let profile = profile.clone();
            let conversation = conversation.clone();
            let start = start.clone();
            move || {
                start.wait();
                save(&profile, &conversation, Path::new(&loaded.workspace_root), "notes.md",
                    "# Old project draft", &loaded.file_revision, || {
                        resolving.send(()).unwrap();
                        let store = crate::store::Store::new(profile.join("conversations")).unwrap();
                        Ok(PathBuf::from(store.meta(&conversation)?.workspace.unwrap()))
                    })
            }
        });
        start.wait();
        assert!(waiting.recv_timeout(Duration::from_millis(100)).is_err(), "resolve the live project after admission, never before waiting");
        store.set_workspace(&conversation, second.to_str()).unwrap();
        drop(admission);
        assert!(worker.join().unwrap().unwrap_err().contains("project folder changed"));
        assert!(preview_scoped(&profile, &conversation, Some(&first), "notes.md", || Ok(second.clone())).unwrap_err().contains("project folder changed"));
        for root in [first, second] {
            assert_eq!(std::fs::read_to_string(root.join("notes.md")).unwrap(), "# Safe\n\nHello");
            std::fs::remove_dir_all(root).unwrap();
        }
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn a_paused_preview_cannot_restore_a_revoked_project_token() {
        use std::sync::mpsc;
        use std::time::Duration;

        let _serial = isolated_roots();
        let first = fixture();
        let second = fixture();
        let profile = fixture();
        let store = crate::store::Store::new(profile.join("conversations")).unwrap();
        let conversation = store.create("Preview assignment race").unwrap().id;
        store.set_workspace(&conversation, first.to_str()).unwrap();
        let opened = preview_scoped(&profile, &conversation, Some(&first), "site/index.html", || Ok(first.clone())).unwrap();
        let old_route = opened.url.unwrap();
        let (resolved, observed) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let previewing = std::thread::spawn({
            let profile = profile.clone();
            let conversation = conversation.clone();
            let first = first.clone();
            move || admit_preview(&profile, &conversation, Some(&first), "site/index.html", || {
                let store = crate::store::Store::new(profile.join("conversations")).unwrap();
                let root = PathBuf::from(store.meta(&conversation)?.workspace.unwrap());
                resolved.send(()).unwrap();
                paused.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(root)
            }).unwrap()
        });
        observed.recv_timeout(Duration::from_secs(5)).unwrap();
        let (attempting, attempted) = mpsc::channel();
        let (assigned, assignment_done) = mpsc::channel();
        let assigning = std::thread::spawn({
            let profile = profile.clone();
            let conversation = conversation.clone();
            let second = second.clone();
            move || {
                attempting.send(()).unwrap();
                let _lock = lock_edits(&profile).unwrap();
                let store = crate::store::Store::new(profile.join("conversations")).unwrap();
                store.set_workspace(&conversation, second.to_str()).unwrap();
                revoke_conversation(&conversation);
                assigned.send(()).unwrap();
            }
        });
        attempted.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(assignment_done.recv_timeout(Duration::from_millis(100)).is_err(),
            "an assignment must wait while the previous root lookup is admitting its preview token");
        resume.send(()).unwrap();
        let admission = previewing.join().unwrap();
        assigning.join().unwrap();
        assert_eq!(admission.token, old_route.split('/').next().unwrap());
        assert_eq!(fetch_route(&old_route).status(), 404);

        // Finish exactly the old admission after the replacement root is already live. Neither
        // a stale read nor a stale expected-root request may register the old capability again.
        let replacement = preview_scoped(&profile, &conversation, Some(&second), "site/index.html", || Ok(second.clone())).unwrap();
        let replacement_route = replacement.url.unwrap();
        // Model I/O admitted before reassignment which finishes after the token was revoked.
        // Reading bytes can only construct the captured, expired route, never mint a fresh one.
        let late_read = preview_in_root(&admission.token, &admission.root, "site/index.html", false, None).unwrap();
        assert_eq!(late_read.url.as_deref(), Some(old_route.as_str()));
        assert!(read_admitted_preview(&conversation, &admission, "site/index.html").unwrap_err().contains("expired"));
        assert!(preview_scoped(&profile, &conversation, Some(&first), "site/index.html", || Ok(second.clone())).unwrap_err().contains("folder changed"));
        assert_eq!(fetch_route(&old_route).status(), 404);
        assert_eq!(fetch_route(&replacement_route).status(), 200);

        // Losing the project or conversation also invalidates an existing token on refresh.
        assert!(preview_scoped(&profile, &conversation, None, "site/index.html", || Err("no such conversation".into())).is_err());
        assert_eq!(fetch_route(&replacement_route).status(), 404);
        for root in [first, second, profile] {
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn save_rechecks_respect_the_editor_limit_and_clean_up_on_read_errors() {
        let root = fixture();
        let file = root.join("site/index.html");
        let temporary = root.join("staged.tmp");
        let mut html = vec![b'x'; TEXT_LIMIT as usize];
        std::fs::write(&file, &html).unwrap();
        std::fs::write(&temporary, "draft").unwrap();
        let expected = revision(&html);
        let mut attempts = 0;
        let saved = replace_if_revision_with(&temporary, &file, &expected, |_, _| {
            attempts += 1;
            html.push(b'y');
            std::fs::write(&file, &html).unwrap();
            Err(std::io::ErrorKind::PermissionDenied.into())
        })
        .unwrap();
        assert!(!saved);
        assert_eq!(attempts, 1);
        assert!(!temporary.exists());
        assert_eq!(std::fs::read(&file).unwrap(), html);

        // Even a matching hash cannot authorize replacement above the editor limit.
        std::fs::write(&temporary, "draft").unwrap();
        assert!(!replace_if_revision_with(&temporary, &file, &revision(&html), |_, _| {
            panic!("oversized HTML must remain preview-only")
        })
        .unwrap());
        assert!(!temporary.exists());

        std::fs::remove_file(&file).unwrap();
        std::fs::write(&temporary, "draft").unwrap();
        assert!(replace_if_revision_with(&temporary, &file, &expected, |_, _| {
            panic!("a missing file must not be replaced")
        })
        .is_err());
        assert!(!temporary.exists());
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
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let file = root.join("notes.md");
        std::fs::write(&file, "# Later external edit").unwrap();
        let saved = preview_from_bytes(
            &token_for(&root, &conversation, &canonical_root(&root).unwrap()),
            &root,
            &file,
            b"# Submitted human edit".to_vec(),
            None,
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
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        let old = preview(&conversation, &root, "site/index.html")
            .unwrap()
            .url
            .unwrap();
        revoke_conversation(&conversation);
        let expired = fixture_protocol(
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
        let _serial = isolated_roots();
        let root = fixture();
        let conversation = conversation();
        std::fs::write(root.join("tool.rs"), "fn main() {}\n").unwrap();
        let code = preview(&conversation, &root, "tool.rs").unwrap();
        assert!(save_fixture(
            &conversation,
            &root,
            "tool.rs",
            "fn changed() {}",
            &code.file_revision
        )
        .unwrap_err()
        .contains("Only HTML and Markdown"));
        let markdown = preview(&conversation, &root, "notes.md").unwrap();
        assert!(save_fixture(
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
        let _serial = isolated_roots();
        let root = fixture();
        let first_conversation = conversation();
        let second_conversation = conversation();
        let first = preview(&first_conversation, &root, "site/index.html").unwrap();
        let second = preview(&second_conversation, &root, "site/index.html").unwrap();
        let first_nonce = stage_fixture(&root, &first_conversation, &root, &first, "<p>First draft</p>").unwrap();
        let second_nonce = stage_fixture(&root, &second_conversation, &root, &second, "<p>Second draft</p>").unwrap();
        revoke_all();
        for (old, nonce) in [(first.url.unwrap(), first_nonce), (second.url.unwrap(), second_nonce)] {
            let expired = fixture_protocol(
                tauri::http::Request::builder()
                    .uri(format!("{PROTOCOL}://localhost/{old}"))
                    .body(Vec::new())
                    .unwrap(),
            );
            assert_eq!(expired.status(), 404);
            assert_eq!(fetch_route(&format!("{old}?consilium-draft={nonce}")).status(), 404);
        }
        assert!(roots().read().unwrap().drafts.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
