//! Persistent Windows Firewall permission for this Consilium installation's PeerLink sockets.

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RuleState {
    Absent,
    Incomplete,
    Saved,
}

#[cfg(windows)]
pub(crate) fn configure(allow: Option<bool>) -> Result<RuleState, String> {
    use crate::windows_powershell::{encode_command, hidden, powershell, run_elevated};
    use base64::{engine::general_purpose::STANDARD, Engine};
    use sha2::{Digest, Sha256};
    use std::{os::windows::ffi::OsStrExt, process::Command, sync::Mutex};

    static REQUEST: Mutex<()> = Mutex::new(());
    let _request = REQUEST
        .try_lock()
        .map_err(|_| "A firewall request is already open.")?;

    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|error| format!("Couldn't locate this Consilium installation: {error}"))?;
    let exe = crate::profile_instance::windows_path(&exe);
    let path_bytes: Vec<u8> = exe
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect();
    let path_data = STANDARD.encode(path_bytes);
    let digest = Sha256::digest(exe.to_string_lossy().to_lowercase());
    let id = crate::watchdog::hex_encode(&digest);
    let script = |action| {
        format!(
        "$action = '{action}'\n\
         $program = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('{path_data}'))\n\
         $rulePrefix = 'Consilium-PeerLink-{id}'\n\
         $linkPort = {}\n{}",
        crate::link::PORT,
        include_str!("link_firewall.ps1"),
    )
    };

    let status = || {
        let mut command = Command::new(powershell()?);
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encode_command(&script("status")),
        ]);
        hidden(&mut command);
        let output = command
            .output()
            .map_err(|error| format!("Couldn't read firewall rules: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "Couldn't read Consilium firewall rules. {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        match String::from_utf8_lossy(&output.stdout).trim() {
            "absent" => Ok(RuleState::Absent),
            "incomplete" => Ok(RuleState::Incomplete),
            "saved" => Ok(RuleState::Saved),
            _ => Err("Windows returned an unexpected firewall status.".into()),
        }
    };

    let (action, expected) = match allow {
        Some(true) => ("allow", RuleState::Saved),
        Some(false) => ("remove", RuleState::Absent),
        None => return status(),
    };
    if status().is_ok_and(|state| state == expected) {
        return Ok(expected);
    }
    let exit = run_elevated(&script(action))?;
    if exit.code() == Some(1223) {
        return Err("Windows administrator authorization was cancelled.".into());
    }
    if !exit.success() {
        return Err(format!("Windows didn't complete the firewall change ({exit}). Check Windows Defender Firewall or ask your administrator."));
    }
    // The elevated script already verified its changes. Some managed systems restrict
    // reading firewall rules from a standard user process.
    Ok(expected)
}

#[cfg(not(windows))]
pub(crate) fn configure(_allow: Option<bool>) -> Result<RuleState, String> {
    Err("The Windows Firewall control is available on Windows.".into())
}
