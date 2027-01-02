//! A picture of the screen, taken with the program the system already has for that, when the
//! person presses the button. It is given to the window, where they cut it down and cover what
//! nobody should see. No AI has it until they add it to a message and send that.

use crate::one_shot;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Serialize)]
pub struct Taken { pub pictures: Vec<String>, pub with: String, pub note: String }

struct Tool { program: PathBuf, args: Vec<String>, name: &'static str }

/// Everything on the desktop, whatever the scale of each screen, in one picture.
const WINDOWS: &str = concat!(include_str!("screen_shot_windows.ps1"), "\nGet-ConsiliumPicture");

/// The ways to take a picture on a system, best first. `there` finds a program by its name.
fn tools(os: &str, wayland: bool, there: impl Fn(&str) -> Option<PathBuf>, out: &Path) -> Vec<Tool> {
    let file = |at: usize| if at == 0 { out.to_string_lossy().into_owned() } else { out.with_file_name(format!("shot-{at}.png")).to_string_lossy().into_owned() };
    let tool = |name: &'static str, args: Vec<String>| there(name).map(|program| Tool { program, args, name });
    let own = |args: &[&str]| args.iter().map(|arg| arg.to_string()).chain([file(0)]).collect::<Vec<_>>();
    match os {
        // One file for each screen; names for screens that are not there are left unused.
        "macos" => vec![Tool { program: "/usr/sbin/screencapture".into(), args: ["-x".to_owned()].into_iter().chain((0..4).map(file)).collect(), name: "screencapture" }],
        "windows" => vec![Tool { program: "powershell.exe".into(), args: ["-NoProfile", "-NonInteractive", "-Command", WINDOWS].map(String::from).to_vec(), name: "Windows" }],
        _ => {
            let desktop = [tool("gnome-screenshot", vec!["-f".into(), file(0)]), tool("spectacle", vec!["-b".into(), "-n".into(), "-f".into(), "-o".into(), file(0)])];
            // These read the older kind of screen, which on Wayland shows only some of the windows.
            let older = [tool("scrot", own(&["-z", "-o"])), tool("maim", own(&[])), tool("import", own(&["-silent", "-window", "root"]))];
            let first = wayland.then(|| tool("grim", own(&[]))).flatten();
            first.into_iter().chain(desktop.into_iter().flatten()).chain(older.into_iter().flatten().filter(|_| !wayland)).collect()
        }
    }
}

fn missing(wayland: bool) -> String {
    format!("No program that can take a picture of the screen was found. Install one of {}, or paste a picture into the message box.", if wayland { "grim, gnome-screenshot or spectacle" } else { "scrot, maim, gnome-screenshot, spectacle or ImageMagick" })
}

fn take(dir: &Path, tools: Vec<Tool>, note: &str, none: String) -> Result<Taken, String> {
    let mut why = none;
    for tool in tools {
        let mut command = std::process::Command::new(&tool.program);
        command.args(&tool.args).env("CONSILIUM_SHOT", dir.join("shot-0.png"));
        let ended = one_shot::run_blocking(command, one_shot::Limits { time: TIME, keep: one_shot::Keep::Ends(4 * 1024), stop: None });
        let pictures: Vec<Vec<u8>> = (0..4).filter_map(|at| std::fs::read(dir.join(format!("shot-{at}.png"))).ok()).filter(|png| png.starts_with(b"\x89PNG")).collect();
        // A failed Windows stream may contain only the start of a PNG.
        if !pictures.is_empty() && (tool.name != "Windows" || ended.as_ref().is_ok_and(one_shot::Finished::success)) {
            use base64::Engine as _;
            let pictures = pictures.iter().map(|png| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))).collect();
            return Ok(Taken { pictures, with: tool.name.into(), note: note.into() });
        }
        let said = match ended { Ok(done) => done.stderr.text().trim().chars().take(300).collect(), Err(e) => e.to_string() };
        why = format!("{} could not take a picture of the screen{}", tool.name, if said.is_empty() { ".".into() } else { format!(": {said}") });
    }
    Err(crate::redact::scrub(&why))
}

/// The folder of one picture, removed with it: a picture of the screen does not stay on the disk.
struct Folder(PathBuf);
impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn now(data: &Path) -> Result<Taken, String> {
    // One picture is taken at a time. What lies there is from a run that ended in the middle of one.
    let _ = std::fs::remove_dir_all(data.join("screen-shot"));
    let folder = Folder(data.join("screen-shot").join(uuid::Uuid::new_v4().to_string()));
    std::fs::create_dir_all(&folder.0).map_err(|e| format!("The picture has nowhere to go: {e}"))?;
    let (os, wayland) = (std::env::consts::OS, std::env::var_os("WAYLAND_DISPLAY").is_some());
    let note = if os == "macos" { "If only your wallpaper shows, allow Consilium under System Settings, Privacy & Security, Screen Recording, and start it again." } else { "" };
    let dirs = crate::searchpath::dirs();
    let there = |name: &str| dirs.iter().map(|dir| dir.join(name)).find(|path| path.is_file());
    take(&folder.0, tools(os, wayland, there, &folder.0.join("shot-0.png")), note, missing(wayland))
}

/// Takes the picture. `hide` puts Consilium's own window away while it does.
#[tauri::command]
pub async fn screen_shot_take(window: tauri::WebviewWindow, state: tauri::State<'_, crate::AppState>, hide: bool) -> Result<Taken, String> {
    if window.label() != "main" { return Err("A picture is taken from Consilium's own window.".into()) }
    let data = state.engine.data.clone();
    if hide {
        window.hide().map_err(|e| e.to_string())?;
        // Until the system has drawn what was behind it.
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
    let taken = crate::ui_request::blocking(move || now(&data)).await;
    if hide {
        let _ = window.show();
        let _ = window.set_focus();
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(os: &str, wayland: bool, have: &[&str]) -> Vec<&'static str> {
        tools(os, wayland, |name| have.contains(&name).then(|| Path::new("/bin").join(name)), Path::new("/t/shot-0.png")).into_iter().map(|tool| tool.name).collect()
    }

    #[test]
    fn each_system_uses_what_it_has() {
        assert_eq!(names("linux", true, &["grim", "scrot", "import", "spectacle"]), ["grim", "spectacle"], "the older ones would show half a Wayland screen");
        assert_eq!(names("linux", false, &["grim", "scrot", "import"]), ["scrot", "import"]);
        assert!(names("linux", false, &[]).is_empty());
        assert_eq!((names("macos", false, &[]), names("windows", false, &[])), (vec!["screencapture"], vec!["Windows"]));
        // Windows runs this test too, and joins folders its own way.
        let args: Vec<String> = tools("macos", false, |_| None, Path::new("/t/shot-0.png"))[0].args.iter().map(|arg| arg.replace('\\', "/")).collect();
        assert_eq!(args, ["-x", "/t/shot-0.png", "/t/shot-1.png", "/t/shot-2.png", "/t/shot-3.png"]);
    }

    #[test]
    fn the_next_tool_is_tried_and_a_picture_that_is_not_one_is_not_shown() {
        let dir = crate::test_support::temp("screen-shot");
        assert!(take(&dir.0, vec![], "", missing(false)).unwrap_err().contains("scrot"));
        let absent = |name| Tool { program: dir.0.join("not-there"), args: vec![], name };
        std::fs::write(dir.0.join("shot-0.png"), "not a picture").unwrap();
        assert!(take(&dir.0, vec![absent("one"), absent("two")], "", String::new()).unwrap_err().starts_with("two could not"));
        std::fs::write(dir.0.join("shot-1.png"), b"\x89PNG....").unwrap();
        assert!(take(&dir.0, vec![absent("Windows")], "", String::new()).is_err());
        let taken = take(&dir.0, vec![absent("one")], "", String::new()).unwrap();
        assert_eq!(taken.pictures, ["data:image/png;base64,iVBORy4uLi4="]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_saves_a_synthetic_picture_through_the_real_launcher() {
        let dir = crate::test_support::temp("screen-shot");
        let profile = dir.0.canonicalize().unwrap();
        let mut commands = tools("windows", false, |_| None, &profile.join("shot-0.png"));
        // Keep the actual PowerShell arguments and process runner. Never read the desktop.
        let script = commands[0].args.last_mut().unwrap();
        let setup = script.strip_suffix("\nGet-ConsiliumPicture").unwrap();
        *script = format!("{setup}\n$picture = [Drawing.Bitmap]::new(5, 3)\n\
            try {{ Save-ConsiliumPicture $picture }} finally {{ $picture.Dispose() }}");
        let taken = take(&profile, commands, "", String::new()).unwrap();
        assert_eq!(taken.pictures.len(), 1);
        assert!(taken.pictures[0].starts_with("data:image/png;base64,iVBORw0KGgo"));
    }

    /// `xvfb-run -a cargo test --lib -- --ignored a_real_screen`, or on a desktop.
    #[test]
    #[ignore = "takes a picture of the real screen"]
    fn a_real_screen_is_taken_and_not_left_on_the_disk() {
        let dir = crate::test_support::temp("real-screen");
        let taken = now(&dir.0).unwrap();
        assert!(taken.pictures[0].starts_with("data:image/png;base64,") && taken.pictures[0].len() > 200, "{}", taken.with);
        assert_eq!(std::fs::read_dir(dir.0.join("screen-shot")).unwrap().count(), 0);
    }
}
