//! One-shot, human-approved actions on a selected native window.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::store::Event;

pub const LANG: &str = "computer-control";
pub const AVAILABLE: bool = cfg!(any(target_os = "macos", target_os = "windows"));

#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

#[cfg(any(target_os = "macos", target_os = "windows"))]
static ACTIVE: AtomicBool = AtomicBool::new(false);

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct ActiveRequest;

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl ActiveRequest {
    fn acquire() -> Result<Arc<Self>, String> {
        if ACTIVE.swap(true, Ordering::AcqRel) {
            return Err("Finish the current window approval before opening another.".into());
        }
        Ok(Arc::new(Self))
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Drop for ActiveRequest {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    #[serde(alias = "inspect")]
    Observe {
        reason: String,
    },
    Press {
        control: String,
        reason: String,
    },
    TypeText {
        control: String,
        text: String,
        reason: String,
    },
}

impl Action {
    fn reason(&self) -> &str {
        match self {
            Self::Observe { reason }
            | Self::Press { reason, .. }
            | Self::TypeText { reason, .. } => reason,
        }
    }
}

fn single_line(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= limit && !text.chars().any(|ch| {
        ch.is_control() || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' |
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

fn parse(code: &str) -> Result<Action, String> {
    if code.len() > 16_384 {
        return Err("Computer control request is too large.".into());
    }
    let action: Action = serde_json::from_str(code)
        .map_err(|error| format!("Invalid computer control request: {error}"))?;
    if !single_line(action.reason(), 500) {
        return Err("Computer control requires a short, single-line reason.".into());
    }
    match &action {
        Action::Press { control, .. } | Action::TypeText { control, .. }
            if !single_line(control, 160) =>
        {
            return Err("Choose a control by its accessible name.".into());
        }
        Action::TypeText { text, .. }
            if !single_line(text, 4096) || crate::redact::scrub(text) != *text =>
        {
            return Err("Enter a single line of non-sensitive text, up to 4096 characters.".into());
        }
        _ => {}
    }
    Ok(action)
}

pub fn reference(event_id: &str, index: usize) -> String {
    format!("(computer-control ref {event_id}#{index})")
}

fn handled(events: &[Event], event_id: &str, index: usize) -> bool {
    let reference = reference(event_id, index);
    events.iter().any(|event| {
        event.sender == "human"
            && event.kind == "message"
            && event.text.lines().any(|line| line.trim() == reference)
    })
}

fn receipt_path(dir: &Path, conversation: &str, event_id: &str, index: usize) -> PathBuf {
    let safe = |value: &str| {
        value
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
            .collect::<String>()
    };
    dir.join(format!("{}_{}_{index}", safe(conversation), safe(event_id)))
}

/// Whether this box is a window control action nobody has allowed, denied or started yet.
pub(crate) fn waiting(events: &[Event], event: &Event, index: usize, block: &crate::runcmd::Block, started: &Path, conversation: &str) -> bool {
    block.closed && block.lang == LANG && parse(&block.code).is_ok()
        && !handled(events, &event.id, index)
        && !receipt_path(started, conversation, &event.id, index).exists()
}

pub fn mark_started(
    dir: &Path,
    conversation: &str,
    event_id: &str,
    index: usize,
) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("couldn't record the control action: {error}"))?;
    let path = receipt_path(dir, conversation, event_id, index);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "this computer-control action was already started once, so it won't run again"
                    .to_string()
            } else {
                format!("couldn't record the control action: {error}")
            }
        })?;
    use std::io::Write;
    file.write_all(b"started")
        .and_then(|_| file.sync_all())
        .map_err(|error| format!("couldn't record the control action: {error}"))
}

pub fn take(events: &[Event], event_id: &str, index: usize) -> Result<(Event, Action), String> {
    let event = events
        .iter()
        .find(|event| event.id == event_id)
        .ok_or("that AI message is no longer in this conversation")?;
    if event.sender == "human"
        || event.sender == crate::council::CONSILIUM
        || event.kind != "message"
    {
        return Err("only an AI message can request computer control".into());
    }
    if event.via.is_some() || event.source_event.is_some() {
        return Err(
            "computer control must be approved on the computer where the AI requested it".into(),
        );
    }
    if handled(events, event_id, index) {
        return Err("this computer-control action was already allowed or denied".into());
    }
    let block = crate::runcmd::fenced_blocks(&event.text)
        .into_iter()
        .nth(index)
        .ok_or("that computer-control block isn't in the message")?;
    if !block.closed || block.lang != LANG {
        return Err("that isn't a closed computer-control block".into());
    }
    Ok((event.clone(), parse(&block.code)?))
}

#[cfg(target_os = "macos")]
pub async fn perform(
    window: tauri::WebviewWindow,
    action: Action,
    requester: String,
) -> Result<String, String> {
    use std::ffi::{CStr, CString};

    unsafe extern "C" {
        fn consilium_control_window(
            operation: i32,
            requester: *const std::ffi::c_char,
            reason: *const std::ffi::c_char,
            control: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_char;
    }

    let guard = ActiveRequest::acquire()?;
    let (send, receive) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _active = guard;
            let result = (|| {
                let (operation, control, text) = match &action {
                    Action::Observe { .. } => (0, "", ""),
                    Action::Press { control, .. } => (1, control.as_str(), ""),
                    Action::TypeText { control, text, .. } => (2, control.as_str(), text.as_str()),
                };
                let requester = CString::new(requester).map_err(|_| "Invalid requester.")?;
                let reason = CString::new(action.reason()).map_err(|_| "Invalid reason.")?;
                let control = CString::new(control).map_err(|_| "Invalid control name.")?;
                let text = CString::new(text).map_err(|_| "Invalid input text.")?;
                // The AppKit adapter runs on the main thread. It returns a malloc-owned UTF-8 string.
                let pointer = unsafe {
                    consilium_control_window(
                        operation,
                        requester.as_ptr(),
                        reason.as_ptr(),
                        control.as_ptr(),
                        text.as_ptr(),
                    )
                };
                if pointer.is_null() {
                    return Err("The window controller did not return a result.");
                }
                let result = unsafe { CStr::from_ptr(pointer) }
                    .to_string_lossy()
                    .into_owned();
                unsafe { libc::free(pointer.cast()) };
                Ok(result)
            })();
            let _ = send.send(result);
        })
        .map_err(|error| error.to_string())?;
    receive
        .await
        .map_err(|_| "Window approval was interrupted.")?
        .map_err(str::to_owned)
}

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::perform;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub async fn perform(
    _window: tauri::WebviewWindow,
    _action: Action,
    _requester: String,
) -> Result<String, String> {
    Err("Window control is available on Windows and macOS.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn rejects_unscoped_desktop_actions_and_invalid_values() {
        for request in [
            r#"{"action":"screenshot","reason":"Inspect"}"#,
            r#"{"action":"click","x":1,"y":2,"reason":"Click"}"#,
            r#"{"action":"press","control":"","reason":"Open"}"#,
            r#"{"action":"type_text","control":"Search","text":"line\nline","reason":"Type"}"#,
            r#"{"action":"type_text","control":"Search","text":"safe\u202ehidden","reason":"Type"}"#,
            r#"{"action":"observe","reason":"Inspect","window":5}"#,
        ] {
            assert!(parse(request).is_err(), "{request}");
        }
        assert!(parse(r#"{"action":"press","control":"Search","reason":"Open"}"#).is_ok());
        assert!(parse(
            r#"{"action":"type_text","control":"Search","text":"café ☕","reason":"Type"}"#
        )
        .is_ok());
    }

    #[test]
    fn accepts_the_inspect_request_produced_by_qwen() {
        assert!(matches!(
            parse(r#"{"action":"inspect","reason":"List the controls in the test window"}"#),
            Ok(Action::Observe { .. })
        ));
    }

    #[test]
    fn a_local_agent_request_cannot_run_after_denial_or_be_relayed() {
        let root = std::env::temp_dir().join(format!("computer-control-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("data")).unwrap();
        let chat = store.create("Control").unwrap();
        let request = store.append(
            &chat.id,
            "local-model",
            "message",
            vec![],
            "```computer-control\n{\"action\":\"observe\",\"reason\":\"Inspect the dialog\"}\n```",
        ).unwrap();
        let events = store.load(&chat.id).unwrap();
        assert!(matches!(
            take(&events, &request.id, 0).unwrap().1,
            Action::Observe { .. }
        ));
        let mut relayed = request.clone();
        relayed.source_event = Some("peer-event".into());
        assert!(take(&[relayed], &request.id, 0).is_err());
        store
            .append(
                &chat.id,
                "human",
                "message",
                vec![],
                &format!("Denied.\n{}", reference(&request.id, 0)),
            )
            .unwrap();
        assert!(take(&store.load(&chat.id).unwrap(), &request.id, 0).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_started_action_cannot_be_started_twice() {
        let root =
            std::env::temp_dir().join(format!("computer-control-receipt-{}", uuid::Uuid::new_v4()));
        mark_started(&root, "chat", "event", 2).unwrap();
        assert!(mark_started(&root, "chat", "event", 2).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
