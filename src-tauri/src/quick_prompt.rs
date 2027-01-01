//! The optional global shortcut opens one local, always-on-top editor. It has no
//! event-listening, file or opener capability. Only the main page owns the draft.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, Url, Webview, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::oneshot;

const PROMPT: &str = "quick-prompt";
const MAIN: &str = "main";
const SUMMON: &str = "consilium://quick-summon";

#[derive(Default)]
pub struct QuickPrompt {
    floating: AtomicBool,
    opening: AtomicBool,
    receipt: Mutex<Option<(String, oneshot::Sender<()>)>>,
}

#[tauri::command]
pub fn set_floating_prompt(
    window: Webview,
    state: State<'_, QuickPrompt>,
    enabled: bool,
) -> Result<(), String> {
    if window.label() != MAIN {
        return Err("Only the main window can change the shortcut.".into());
    }
    state.floating.store(enabled, Ordering::Release);
    Ok(())
}

fn focus_main(app: &AppHandle) {
    crate::activate_main_window(app);
    let _ = app.emit_to(MAIN, SUMMON, ());
}

pub fn summon(app: &AppHandle) {
    let state = app.state::<QuickPrompt>();
    if !state.floating.load(Ordering::Acquire) {
        focus_main(app);
        return;
    }
    if state.opening.swap(true, Ordering::AcqRel) {
        return;
    }
    // Creating a WebView2 window synchronously in the shortcut callback can deadlock.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = show(&app);
        app.state::<QuickPrompt>()
            .opening
            .store(false, Ordering::Release);
        if result.is_err() {
            focus_main(&app);
        }
    });
}

fn local_page(url: &Url) -> bool {
    let origin = (url.scheme(), url.host_str(), url.port());
    let built_in = matches!(
        origin,
        ("tauri", Some("localhost"), None) | ("http", Some("tauri.localhost"), None)
    );
    let dev = cfg!(debug_assertions) && origin == ("http", Some("127.0.0.1"), Some(1420));
    (built_in || dev)
        && matches!(url.path(), "/" | "/index.html")
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
}

fn show(app: &AppHandle) -> tauri::Result<()> {
    if app.get_window(MAIN).is_none() {
        return Ok(());
    }
    let editor = match app.get_webview_window(PROMPT) {
        Some(editor) => editor,
        None => WebviewWindowBuilder::new(app, PROMPT, WebviewUrl::App("index.html".into()))
            .title("Consilium · Quick prompt")
            .inner_size(520.0, 285.0)
            .min_inner_size(340.0, 230.0)
            .always_on_top(true)
            .center()
            .on_navigation(local_page)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .build()?,
    };
    // Do not leave a new window keeping the process alive if main closed during build.
    if app.get_window(MAIN).is_none() {
        return editor.close();
    }
    editor.show()?;
    editor.unminimize()?;
    editor.set_focus()
}

pub fn close(app: &AppHandle) {
    if let Some(editor) = app.get_webview_window(PROMPT) {
        let _ = editor.close();
    }
}

#[derive(Clone, serde::Serialize)]
struct Note {
    id: String,
    text: String,
}

fn valid_offer_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == id)
}

#[tauri::command]
pub async fn finish_quick_prompt(
    window: Webview,
    state: State<'_, QuickPrompt>,
    text: Option<String>,
    id: Option<String>,
) -> Result<(), String> {
    if window.label() != PROMPT || !window.url().is_ok_and(|url| local_page(&url)) {
        return Err("Only the floating prompt can offer a draft.".into());
    }
    if let Some(text) = text {
        if text.trim().is_empty() {
            return Err("Type a message first.".into());
        }
        // The editor reuses this identifier after an uncertain delivery, but creates
        // a fresh one for a different note. Never deduplicate by the note's text.
        let id = id.filter(|id| valid_offer_id(id))
            .ok_or("The prompt is missing a valid offer identifier. Try opening it again.")?;
        let rx = state.reserve(&id)?;
        let sent = window
            .emit_to(
                MAIN,
                SUMMON,
                Note {
                    id: id.clone(),
                    text,
                },
            )
            .is_ok();
        if !sent
            || !matches!(
                tokio::time::timeout(Duration::from_secs(5), rx).await,
                Ok(Ok(()))
            )
        {
            state.take(&id);
            return Err("No confirmation. Check the main draft before trying again.".into());
        }
        crate::activate_main_window(window.app_handle());
    }
    window.window().close().map_err(|error| error.to_string())
}

impl QuickPrompt {
    fn reserve(&self, id: &str) -> Result<oneshot::Receiver<()>, String> {
        let mut receipt = self.receipt.lock().unwrap();
        if receipt.is_some() {
            return Err("Another draft is awaiting confirmation. Try again shortly.".into());
        }
        let (tx, rx) = oneshot::channel();
        *receipt = Some((id.into(), tx));
        Ok(rx)
    }

    fn take(&self, id: &str) -> Option<oneshot::Sender<()>> {
        self.receipt
            .lock()
            .unwrap()
            .take_if(|(wanted, _)| wanted == id)
            .map(|(_, tx)| tx)
    }
}

#[tauri::command]
pub fn quick_prompt_received(
    window: Webview,
    state: State<'_, QuickPrompt>,
    id: String,
) -> Result<(), String> {
    if window.label() != MAIN {
        return Err("Only the main window can confirm a draft.".into());
    }
    if let Some(tx) = state.take(&id) {
        let _ = tx.send(());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bundled_page_can_host_the_editor() {
        for url in ["tauri://localhost/", "http://tauri.localhost/index.html"] {
            assert!(local_page(&Url::parse(url).unwrap()));
        }
        for url in [
            "https://example.com/",
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost:7070/",
            "tauri://localhost/?demo=anime",
            "tauri://localhost/other.html",
            "file:///index.html",
        ] {
            assert!(!local_page(&Url::parse(url).unwrap()));
        }
    }

    #[test]
    fn an_offer_uses_one_canonical_uuid() {
        let id = "12a45678-1234-4123-8123-123456789abc";
        assert!(valid_offer_id(id));
        assert!(!valid_offer_id(&id.to_uppercase()));
        assert!(!valid_offer_id(&id.replace('-', "")));
        assert!(!valid_offer_id("not-an-id"));
    }

    #[test]
    fn a_stale_receipt_cannot_close_a_new_prompt() {
        let state = QuickPrompt::default();
        assert!(!state.floating.load(Ordering::Relaxed));
        let mut rx = state.reserve("current").unwrap();
        assert!(state.reserve("second").is_err());
        assert!(state.take("previous").is_none());
        state.take("current").unwrap().send(()).unwrap();
        assert_eq!(rx.try_recv(), Ok(()));
        assert!(state.take("current").is_none());
        assert!(state.reserve("second").is_ok());
    }
}
