//! A detached Windows guardian for abnormal GUI exits, independent of Signal setup.
use crate::update::{ps_quote, start_windows_helper};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) fn start(data: &Path, profile_mutex: &str) -> Result<(), String> {
    let target = std::env::current_exe().map_err(|e| format!("couldn't locate Consilium: {e}"))?;
    let target =
        fs::canonicalize(target).map_err(|e| format!("couldn't resolve Consilium: {e}"))?;
    let target_text = target.to_string_lossy();
    let launch_path = if let Some(unc) = target_text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        target_text
            .strip_prefix(r"\\?\")
            .unwrap_or(&target_text)
            .to_owned()
    };
    let target = Path::new(&launch_path);
    let pid = std::process::id();
    let ticks = crate::restart::windows::started_ticks(pid)?;
    let dir = data.join("watchdog");
    fs::create_dir_all(&dir).map_err(|e| format!("couldn't prepare crash recovery: {e}"))?;
    let generation = uuid::Uuid::new_v4();
    let helper = dir.join(format!("crash-{generation}.ps1"));
    let launcher = dir.join(format!("crash-{generation}-launch.ps1"));
    let ready = dir.join(format!("crash-{generation}.ready"));
    let arm = dir.join(format!("crash-{generation}.arm"));
    let script = format!(
        "\u{feff}$oldPid = {pid}\n$oldStartedTicks = [int64]{ticks}\n\
         $target = {}\n$data = {}\n$profileMutex = {}\n\
         $readyPath = {}\n$armPath = {}\n{}",
        ps_quote(target),
        ps_quote(data),
        ps_quote(Path::new(profile_mutex)),
        ps_quote(&ready),
        ps_quote(&arm),
        include_str!("crash_guardian.ps1"),
    );
    fs::write(&helper, script).map_err(|e| format!("couldn't save crash recovery helper: {e}"))?;
    let launched = start_windows_helper(&helper, &launcher);
    let _ = fs::remove_file(launcher);
    let helper_pid = launched?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if fs::read_to_string(&ready)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            == Some(helper_pid)
        {
            return fs::write(&arm, b"armed\n")
                .map_err(|e| format!("couldn't arm crash recovery: {e}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("Windows crash recovery did not confirm readiness; see watchdog/crash.log".into())
}
