//! Full screen on Windows (#5039). The window covers the title bar and the taskbar. Touching the
//! top edge with the pointer shows Consilium's window controls, and touching the bottom edge shows
//! the taskbar, as macOS does by itself.
//!
//! The pointer is read from Windows instead of the page, because a web pane is a view of its own
//! and the page gets no pointer events over it. That happens only while the window is full screen.
//! To show the taskbar only Consilium's own window changes: one pixel shorter, it no longer covers
//! the monitor, and Windows puts the taskbar in front again.

/// Shows or leaves full screen, or minimises or closes the window from the full-screen controls.
/// Returns whether the window is full screen. `state` changes nothing.
#[tauri::command]
pub async fn full_screen(window: tauri::Webview, action: String) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Only the main Consilium window has full screen.".into());
    }
    let window = window.window();
    if !cfg!(windows) {
        return if action == "state" { Ok(false) } else { Err("Use this system's own full-screen control.".into()) };
    }
    let on = window.is_fullscreen().map_err(|e| e.to_string())?;
    let result = match action.as_str() {
        "state" => Ok(()),
        "toggle" => window.set_fullscreen(!on),
        "exit" => window.set_fullscreen(false),
        "minimize" => window.minimize(),
        "close" => window.close(),
        _ => return Err("Unknown full-screen action.".into()),
    };
    result.map_err(|e| e.to_string())?;
    follow(&window);
    Ok(match action.as_str() { "toggle" => !on, "exit" => false, _ => on })
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area { left: i32, top: i32, right: i32, bottom: i32 }

#[cfg(any(windows, test))]
impl Area {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// What is shown over the full-screen window.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown { Nothing, Controls, Taskbar }

/// What to show now that the pointer is at `x`, `y`. An edge shows its bar, which then stays until
/// the pointer has left the bar. `work` is the monitor without its taskbar, wherever that is, and
/// `bar` the least height a bar is given, for a taskbar that hides itself and so takes no room.
#[cfg(any(windows, test))]
fn shown_at(now: Shown, x: i32, y: i32, monitor: Area, work: Area, bar: i32) -> Shown {
    if !monitor.contains(x, y) {
        return Shown::Nothing;
    }
    if y >= monitor.bottom - 1 {
        return Shown::Taskbar;
    }
    let stays = match now {
        Shown::Nothing => false,
        Shown::Controls => y < monitor.top + bar,
        Shown::Taskbar => y >= monitor.bottom - bar || !work.contains(x, y),
    };
    if stays {
        now
    } else if y <= monitor.top {
        Shown::Controls
    } else {
        Shown::Nothing
    }
}

#[cfg(windows)]
pub use native::follow;

#[cfg(not(windows))]
pub fn follow(_window: &tauri::Window) {}

#[cfg(windows)]
mod native {
    use super::{shown_at, Area, Shown};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use tauri::{Emitter, Window};
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{ITaskbarList2, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    };

    /// Height of the controls, and of the taskbar, before display scaling, with some room to spare.
    const BAR: f64 = 56.0;
    static FOLLOWING: AtomicBool = AtomicBool::new(false);

    #[derive(Clone, serde::Serialize)]
    struct State { on: bool, controls: bool }

    fn tell(window: &Window, on: bool, shown: Shown) {
        let _ = window.emit_to("main", "full-screen", State { on, controls: on && shown == Shown::Controls });
    }

    /// Follows the pointer for as long as the window is full screen. Does nothing otherwise.
    pub fn follow(window: &Window) {
        if !window.is_fullscreen().unwrap_or(false) || FOLLOWING.swap(true, Ordering::SeqCst) {
            return;
        }
        let window = window.clone();
        std::thread::spawn(move || {
            let mut shown = Shown::Nothing;
            let mut told = false;
            while window.is_fullscreen().unwrap_or(false) {
                let next = look(&window, shown).unwrap_or(shown);
                if (next == Shown::Taskbar) != (shown == Shown::Taskbar) {
                    let target = window.clone();
                    let _ = window.run_on_main_thread(move || show_taskbar(&target, next == Shown::Taskbar));
                }
                if next != shown || !told {
                    tell(&window, true, next);
                }
                shown = next;
                told = true;
                std::thread::sleep(Duration::from_millis(80));
            }
            if told {
                tell(&window, false, Shown::Nothing);
            }
            FOLLOWING.store(false, Ordering::SeqCst);
            // Full screen may have been turned on again just before the flag was cleared.
            follow(&window);
        });
    }

    fn handle(window: &Window) -> Option<HWND> {
        Some(HWND(window.hwnd().ok()?.0 as _))
    }

    fn areas(hwnd: HWND) -> Option<(Area, Area)> {
        let area = |r: RECT| Area { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: `info` is a valid MONITORINFO with its size set, and outlives the call.
        unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }
            .as_bool()
            .then(|| (area(info.rcMonitor), area(info.rcWork)))
    }

    /// `None` leaves things as they are: another program, or the taskbar itself, is in front.
    fn look(window: &Window, shown: Shown) -> Option<Shown> {
        let hwnd = handle(window)?;
        let mut at = POINT::default();
        // SAFETY: plain queries; `at` is valid for the call.
        unsafe {
            if GetForegroundWindow() != hwnd {
                return None;
            }
            GetCursorPos(&mut at).ok()?;
        }
        let (monitor, work) = areas(hwnd)?;
        let bar = (BAR * window.scale_factor().unwrap_or(1.0)).round() as i32;
        Some(shown_at(shown, at.x, at.y, monitor, work, bar))
    }

    /// Runs on the main thread, which owns the window and has COM set up.
    fn show_taskbar(window: &Window, show: bool) {
        // Full screen may have ended while this waited; the window then has its old size back.
        if !window.is_fullscreen().unwrap_or(false) {
            return;
        }
        let Some(hwnd) = handle(window) else { return };
        let Some((monitor, _)) = areas(hwnd) else { return };
        // SAFETY: `hwnd` is this process's live window, used on the thread that owns it.
        unsafe {
            if let Ok(taskbar) = CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, CLSCTX_ALL) {
                if taskbar.HrInit().is_ok() {
                    let _ = taskbar.MarkFullscreenWindow(hwnd, !show);
                }
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                monitor.left,
                monitor.top,
                monitor.right - monitor.left,
                monitor.bottom - monitor.top - i32::from(show),
                SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Area = Area { left: 1920, top: 0, right: 3840, bottom: 1080 };
    const WORK: Area = Area { left: 1920, top: 0, right: 3840, bottom: 1040 };

    fn at(now: Shown, x: i32, y: i32) -> Shown {
        shown_at(now, x, y, MONITOR, WORK, 56)
    }

    #[test]
    fn each_edge_shows_its_own_bar_until_the_pointer_leaves_it() {
        assert_eq!(at(Shown::Nothing, 2000, 500), Shown::Nothing);
        assert_eq!(at(Shown::Nothing, 2000, 20), Shown::Nothing, "near the edge is not at it");
        assert_eq!(at(Shown::Nothing, 2000, 0), Shown::Controls);
        assert_eq!(at(Shown::Controls, 2000, 40), Shown::Controls);
        assert_eq!(at(Shown::Controls, 2000, 56), Shown::Nothing);
        assert_eq!(at(Shown::Nothing, 2000, 1050), Shown::Nothing);
        assert_eq!(at(Shown::Nothing, 2000, 1079), Shown::Taskbar);
        assert_eq!(at(Shown::Taskbar, 2000, 1050), Shown::Taskbar);
        assert_eq!(at(Shown::Taskbar, 2000, 900), Shown::Nothing);
        assert_eq!(at(Shown::Taskbar, 2000, 0), Shown::Controls);
    }

    #[test]
    fn another_monitor_shows_nothing_here() {
        assert_eq!(at(Shown::Nothing, 100, 0), Shown::Nothing);
        assert_eq!(at(Shown::Taskbar, 100, 1079), Shown::Nothing);
    }

    #[test]
    fn a_taskbar_at_the_side_or_one_that_hides_itself_stays_while_it_is_used() {
        let side = Area { left: 1980, ..MONITOR };
        assert_eq!(shown_at(Shown::Taskbar, 1950, 400, MONITOR, side, 56), Shown::Taskbar);
        assert_eq!(shown_at(Shown::Taskbar, 2100, 400, MONITOR, side, 56), Shown::Nothing);
        assert_eq!(shown_at(Shown::Taskbar, 2100, 1040, MONITOR, MONITOR, 56), Shown::Taskbar);
    }
}
