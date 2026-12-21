use super::{Action, ActiveRequest};
use serde::{Deserialize, Serialize};
use std::ffi::{c_char, c_void, CStr, CString};

unsafe extern "C" {
    fn consilium_windows_control_choose(
        owner: usize, operation: i32, requester: *const c_char, reason: *const c_char,
        control: *const c_char, text: *const c_char, message: *mut *mut c_char,
    ) -> *mut c_void;
    fn consilium_windows_control_prepare(selection: *mut c_void, message: *mut *mut c_char) -> i32;
    fn consilium_windows_control_confirm(owner: usize, selection: *mut c_void, message: *mut *mut c_char) -> i32;
    fn consilium_windows_control_perform(selection: *mut c_void) -> *mut c_char;
    fn consilium_windows_control_free_selection(selection: *mut c_void);
    fn consilium_windows_control_free_reply(message: *mut c_char);
}

/// Owns a native request containing only copied strings, window identity and runtime-ID
/// vectors. No apartment-affine COM object is shared between the picker and UIA workers.
struct Selection(usize);

impl Selection {
    fn pointer(&self) -> *mut c_void {
        self.0 as *mut c_void
    }
}

impl Drop for Selection {
    fn drop(&mut self) {
        // SAFETY: the chooser transferred this unique native allocation.
        unsafe { consilium_windows_control_free_selection(self.pointer()) };
    }
}

fn read_reply(pointer: *mut c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the native adapter returns an owned, NUL-terminated UTF-8 string.
    let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    unsafe { consilium_windows_control_free_reply(pointer) };
    Some(text)
}

async fn on_main<T: Send + 'static>(
    window: &tauri::WebviewWindow,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    window.run_on_main_thread(move || {
        let _ = send.send(run());
    }).map_err(|error| error.to_string())?;
    receive.await.map_err(|_| "The native window approval was interrupted.".into())
}

#[derive(Serialize, Deserialize)]
struct Observation {
    app: String,
    window: String,
    controls: Vec<Control>,
    complete: bool,
}

#[derive(Serialize, Deserialize)]
struct Control {
    name: String,
    press: bool,
    type_text: bool,
}

fn sanitize_result(result: String) -> String {
    let Ok(mut observation) = serde_json::from_str::<Observation>(&result) else {
        return crate::redact::scrub(&result);
    };
    observation.app = crate::redact::scrub(&observation.app);
    observation.window = crate::redact::scrub(&observation.window);
    let before = observation.controls.len();
    // An altered name would no longer identify the originally consented semantic control.
    observation.controls.retain(|control| crate::redact::scrub(&control.name) == control.name);
    observation.complete &= before == observation.controls.len();
    serde_json::to_string(&observation)
        .unwrap_or_else(|_| "The window observation could not be encoded.".into())
}

pub async fn perform(
    window: tauri::WebviewWindow,
    action: Action,
    requester: String,
) -> Result<String, String> {
    let active = ActiveRequest::acquire()?;
    if !super::single_line(&requester, 160) {
        return Err("Invalid window-control requester.".into());
    }
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
    let (operation, control, text) = match &action {
        Action::Observe { .. } => (0, "", ""),
        Action::Press { control, .. } => (1, control.as_str(), ""),
        Action::TypeText { control, text, .. } => (2, control.as_str(), text.as_str()),
    };
    let requester = CString::new(requester).map_err(|_| "Invalid requester.")?;
    let reason = CString::new(action.reason()).map_err(|_| "Invalid reason.")?;
    let control = CString::new(control).map_err(|_| "Invalid control name.")?;
    let text = CString::new(text).map_err(|_| "Invalid input text.")?;

    let keep = active.clone();
    let choice = on_main(&window, move || {
        let _active = keep;
        let mut message = std::ptr::null_mut();
        // SAFETY: the HWND and strings are copied by the native picker before it returns.
        let pointer = unsafe {
            consilium_windows_control_choose(
                owner, operation, requester.as_ptr(), reason.as_ptr(),
                control.as_ptr(), text.as_ptr(), &mut message,
            )
        };
        let message = read_reply(message);
        if pointer.is_null() {
            Err(message.unwrap_or_else(|| "The window picker did not return a selection. No action ran.".into()))
        } else {
            Ok(Selection(pointer as usize))
        }
    }).await?;
    let selection = match choice {
        Ok(selection) => selection,
        Err(message) => return Ok(message),
    };

    // UI Automation operates on a blocking MTA worker, never the GUI thread. Keep the active
    // request and the native selection owned by each running closure even if its await ends.
    let keep = active.clone();
    let (selection, prepared) = tauri::async_runtime::spawn_blocking(move || {
        let _active = keep;
        let mut message = std::ptr::null_mut();
        let ok = unsafe { consilium_windows_control_prepare(selection.pointer(), &mut message) } == 1;
        let message = read_reply(message);
        (selection, if ok { None } else { Some(message.unwrap_or_else(|| "Window control preflight failed. No action ran.".into())) })
    }).await.map_err(|error| error.to_string())?;
    if let Some(message) = prepared {
        return Ok(message);
    }

    let keep = active.clone();
    let (selection, denied) = on_main(&window, move || {
        let _active = keep;
        let mut message = std::ptr::null_mut();
        let ok = unsafe { consilium_windows_control_confirm(owner, selection.pointer(), &mut message) } == 1;
        let message = read_reply(message);
        (selection, if ok { None } else { Some(message.unwrap_or_else(|| "Window control approval failed. No action ran.".into())) })
    }).await?;
    if let Some(message) = denied {
        return Ok(message);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let _active = active;
        let result = unsafe { consilium_windows_control_perform(selection.pointer()) };
        read_reply(result).map(sanitize_result)
            .ok_or_else(|| "The native window controller did not return a result.".to_owned())
    }).await.map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_observation_does_not_return_an_actionable_sensitive_label() {
        let secret = format!("sk-proj-{}", "x".repeat(32));
        let observed = serde_json::json!({
            "app": "Fixture",
            "window": format!("Search {secret}"),
            "controls": [
                {"name": "Search", "press": false, "type_text": true},
                {"name": secret, "press": true, "type_text": false}
            ],
            "complete": true
        });
        let sanitized: Observation = serde_json::from_str(&sanitize_result(observed.to_string())).unwrap();
        assert!(!sanitized.complete);
        assert_eq!(sanitized.controls.len(), 1);
        assert_eq!(sanitized.controls[0].name, "Search");
        assert!(sanitized.window.contains("[REDACTED"));
    }
}
