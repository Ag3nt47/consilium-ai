//! The running engine, for a hook that has something to ask the person. A hook gets the parts of a
//! turn and not the engine, and a question (`feature_approval::ask`) needs it. Only the window has
//! one here: in the terminal command nobody could approve in the way that counts.

use crate::engine::Engine;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

static OPEN: Mutex<BTreeMap<PathBuf, Weak<Engine>>> = Mutex::new(BTreeMap::new());

/// Called once, as the window opens.
pub fn set(engine: &Arc<Engine>) {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.retain(|_, engine| engine.strong_count() > 0);
    open.insert(engine.data.clone(), Arc::downgrade(engine));
}

pub fn get(data: &Path) -> Option<Arc<Engine>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).get(data).and_then(Weak::upgrade)
}

/// The system's own dialog, page by page, on Consilium's main window. Nothing in the window can
/// click it. False when there is no window to show it over.
pub async fn confirm(title: &str, button: &str, pages: Vec<String>) -> bool {
    #[cfg(test)]
    if let Some(answer) = test_dialog::answer(&pages) {
        return answer;
    }
    use tauri::Manager;
    let Some(window) = crate::process_actions::app().and_then(|app| app.get_webview("main")) else { return false };
    crate::confirm_pages(&window, title, button, pages).await
}

/// The tests have no screen. One that expects a dialog names words that are in it, and its answer.
#[cfg(test)]
pub(crate) mod test_dialog {
    use std::sync::Mutex;

    static EXPECTED: Mutex<Vec<(String, bool, Option<String>)>> = Mutex::new(Vec::new());

    pub fn expect(words: &str, answer: bool) {
        EXPECTED.lock().unwrap().push((words.into(), answer, None));
    }
    /// What the dialog with these words said, once it was shown.
    pub fn shown(words: &str) -> Option<String> {
        EXPECTED.lock().unwrap().iter().find(|(expected, ..)| expected == words).and_then(|(_, _, shown)| shown.clone())
    }
    pub(super) fn answer(pages: &[String]) -> Option<bool> {
        let all = pages.join("\n");
        EXPECTED.lock().unwrap().iter_mut().find(|(words, ..)| all.contains(words.as_str())).map(|(_, answer, shown)| {
            *shown = Some(all.clone());
            *answer
        })
    }
}
