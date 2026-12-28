//! One-time Windows authorization for enable-only Ethernet recovery.
//!
//! The desktop process stays unelevated. A person may explicitly install one Scheduled Task
//! through the ordinary UAC prompt. That task runs a protected copy of this exact Consilium build
//! with one private worker argument; the worker accepts no paths, commands, adapter names, or
//! other caller-controlled input. Starting it can therefore only enable one physical Ethernet
//! adapter that Windows reports as administratively disabled.

use serde::Serialize;
#[cfg(any(windows, test))]
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;

pub(crate) const WORKER_ARG: &str = "--ethernet-recovery-worker";

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Status {
    supported: bool,
    installed: bool,
    detail: String,
}

#[cfg(windows)]
const TASK: &str = r"\Consilium Ethernet Recovery";
#[cfg(any(windows, test))]
const HELPER_DIR: &str = "Consilium Network Recovery";
#[cfg(any(windows, test))]
const HELPER_EXE: &str = "ConsiliumNetworkHelper.exe";

#[cfg(windows)]
fn hidden(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(windows)]
fn powershell() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

#[cfg(windows)]
fn schtasks() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"System32\schtasks.exe")
}

#[cfg(windows)]
fn helper_path() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join(HELPER_DIR)
        .join(HELPER_EXE)
}

#[cfg(windows)]
fn task_exists() -> bool {
    let mut command = std::process::Command::new(schtasks());
    command.args(["/Query", "/TN", TASK]);
    hidden(&mut command);
    command.status().is_ok_and(|status| status.success())
}

#[cfg(windows)]
pub(crate) fn status() -> Status {
    if task_exists() && helper_path().is_file() {
        Status {
            supported: true,
            installed: true,
            detail: "Automatic Ethernet recovery is allowed for this Windows account.".into(),
        }
    } else {
        Status {
            supported: true,
            installed: false,
            detail: "Allow once so Consilium can turn on a disabled physical Ethernet adapter when a saved computer is offline.".into(),
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn status() -> Status {
    Status {
        supported: false,
        installed: false,
        detail: "The one-time Ethernet recovery helper is available on Windows.".into(),
    }
}

#[cfg(windows)]
pub(crate) fn request() -> Result<(), String> {
    if !status().installed {
        return Err(
            "Automatic Ethernet recovery needs one-time permission in System Status > Ethernet."
                .into(),
        );
    }
    let mut command = std::process::Command::new(schtasks());
    command.args(["/Run", "/TN", TASK]);
    hidden(&mut command);
    let output = command
        .output()
        .map_err(|error| format!("couldn't start the Ethernet recovery helper: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let detail = if detail.is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    } else {
        detail
    };
    let guidance = if task_exists() {
        "Windows refused the installed Ethernet recovery helper"
    } else {
        "Automatic Ethernet recovery needs one-time permission in System Status > Ethernet"
    };
    Err(if detail.is_empty() {
        format!("{guidance}.")
    } else {
        format!("{guidance}: {detail}")
    })
}

#[cfg(windows)]
pub(crate) fn cancel() -> Result<(), String> {
    let mut command = std::process::Command::new(schtasks());
    command.args(["/End", "/TN", TASK]);
    hidden(&mut command);
    let output = command
        .output()
        .map_err(|error| format!("couldn't stop the Ethernet recovery helper: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err("Windows did not stop the Ethernet recovery helper.".into())
    }
}

#[cfg(windows)]
fn current_user_sid() -> Result<String, String> {
    let script = "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value";
    let mut command = std::process::Command::new(powershell());
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    hidden(&mut command);
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(
            "Windows could not identify the account that requested Ethernet recovery.".into(),
        );
    }
    let sid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if sid.starts_with("S-1-") && sid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        Ok(sid)
    } else {
        Err("Windows returned an invalid account identity for Ethernet recovery.".into())
    }
}

#[cfg(any(windows, test))]
fn setup_script(source: &Path, digest: &str, sid: &str, remove: bool) -> String {
    let source = crate::update::ps_quote(source);
    let digest = digest.replace('\'', "''");
    let sid = sid.replace('\'', "''");
    let operation = if remove {
        "$task = Get-ScheduledTask -TaskName 'Consilium Ethernet Recovery' -ErrorAction SilentlyContinue\n\
         if ($task) {\n\
           Stop-ScheduledTask -InputObject $task -ErrorAction SilentlyContinue\n\
           $wait = [Diagnostics.Stopwatch]::StartNew()\n\
           while ((Get-ScheduledTask -TaskName 'Consilium Ethernet Recovery').State -eq 'Running') {\n\
             if ($wait.Elapsed.TotalSeconds -ge 10) { throw 'The Ethernet helper did not stop; nothing was removed.' }\n\
             Start-Sleep -Milliseconds 100\n\
           }\n\
           Unregister-ScheduledTask -TaskName 'Consilium Ethernet Recovery' -Confirm:$false\n\
         }\n\
         if (Test-Path -LiteralPath $helperDir) { Remove-Item -LiteralPath $helperDir -Recurse -Force }"
            .to_owned()
    } else {
        format!(
            "$source = {source}\n\
             if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {{ throw 'The approved Consilium build is no longer present.' }}\n\
             if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne '{digest}') {{ throw 'The Consilium build changed before authorization; nothing was installed.' }}\n\
             New-Item -ItemType Directory -Path $helperDir -Force | Out-Null\n\
             $staged = Join-Path $helperDir ('helper-' + [Guid]::NewGuid().ToString('N') + '.tmp')\n\
             Copy-Item -LiteralPath $source -Destination $staged -Force\n\
             if ((Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ne '{digest}') {{ throw 'The protected Ethernet helper copy did not verify.' }}\n\
             Move-Item -LiteralPath $staged -Destination $helper -Force\n\
             $action = New-ScheduledTaskAction -Execute $helper -Argument '{WORKER_ARG}'\n\
             $principal = New-ScheduledTaskPrincipal -UserId $identity.Name -LogonType Interactive -RunLevel Highest\n\
             $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 1)\n\
             Register-ScheduledTask -TaskName 'Consilium Ethernet Recovery' -Action $action -Principal $principal -Settings $settings -Force | Out-Null"
        )
    };
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $expectedSid = '{sid}'\n\
         $identity = [Security.Principal.WindowsIdentity]::GetCurrent()\n\
         $principalNow = [Security.Principal.WindowsPrincipal]::new($identity)\n\
         if ($identity.User.Value -ne $expectedSid) {{ throw 'Use the same Windows administrator account that opened Consilium.' }}\n\
         if (-not $principalNow.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {{ throw 'Administrator authorization was not granted.' }}\n\
         $programFiles = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFiles)\n\
         if ([string]::IsNullOrWhiteSpace($programFiles)) {{ throw 'Windows did not report its protected Program Files folder.' }}\n\
         $helperDir = Join-Path $programFiles '{HELPER_DIR}'\n\
         $helper = Join-Path $helperDir '{HELPER_EXE}'\n\
         {operation}\n"
    )
}

#[cfg(windows)]
fn fingerprint(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(crate::watchdog::hex_encode(&hash.finalize()))
}

#[cfg(windows)]
fn authorize(remove: bool) -> Result<Status, String> {
    use base64::Engine;

    let source = std::fs::canonicalize(std::env::current_exe().map_err(|error| error.to_string())?)
        .map_err(|error| format!("couldn't locate this Consilium build: {error}"))?;
    let source = crate::profile_instance::windows_path(&source);
    let digest = fingerprint(&source)?;
    let sid = current_user_sid()?;
    let script = setup_script(&source, &digest, &sid, remove);
    let utf16 = script
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let encoded = format!("'{encoded}'");

    let shell = powershell();
    let elevated = format!(
        "$p = Start-Process -FilePath {} -Verb RunAs -ArgumentList @('-NoProfile','-NonInteractive','-EncodedCommand',{}) -Wait -PassThru; exit $p.ExitCode",
        crate::update::ps_quote(&shell),
        encoded,
    );
    let mut command = std::process::Command::new(&shell);
    command.args(["-NoProfile", "-NonInteractive", "-Command", &elevated]);
    hidden(&mut command);
    let exit = command
        .status()
        .map_err(|error| format!("couldn't open Windows authorization: {error}"))?;
    if !exit.success() {
        return Err(if exit.code() == Some(1223) {
            "Windows administrator authorization was cancelled.".into()
        } else {
            format!("Windows did not complete Ethernet helper authorization ({exit}).")
        });
    }
    let result = status();
    if result.installed == !remove {
        Ok(result)
    } else {
        Err("Windows finished authorization but the Ethernet helper state did not verify.".into())
    }
}

#[cfg(windows)]
pub(crate) fn install() -> Result<Status, String> {
    authorize(false)
}

#[cfg(not(windows))]
pub(crate) fn install() -> Result<Status, String> {
    Err("The one-time Ethernet recovery helper is available on Windows.".into())
}

#[cfg(windows)]
pub(crate) fn remove() -> Result<Status, String> {
    authorize(true)
}

#[cfg(not(windows))]
pub(crate) fn remove() -> Result<Status, String> {
    Err("The one-time Ethernet recovery helper is available on Windows.".into())
}

pub(crate) fn worker() -> i32 {
    #[cfg(windows)]
    {
        let token = tokio_util::sync::CancellationToken::new();
        return match crate::wifi::recover_ethernet_privileged(token) {
            Ok(_) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        };
    }
    #[cfg(not(windows))]
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_script_binds_one_verified_build_to_one_fixed_worker() {
        let script = setup_script(
            Path::new(r"C:\ProgramData\Consilium\consilium.exe"),
            &"a".repeat(64),
            "S-1-5-21-1234",
            false,
        );
        assert!(script.contains("Get-FileHash") && script.contains(&"a".repeat(64)));
        assert!(script.contains("-Argument '--ethernet-recovery-worker'"));
        assert!(script.contains("-LogonType Interactive -RunLevel Highest"));
        assert!(script.contains("$identity.User.Value -ne $expectedSid"));
        assert!(script.contains("[Environment+SpecialFolder]::ProgramFiles"));
        assert!(!script.contains("$env:ProgramFiles"));
        assert!(!script.contains("Enable-NetAdapter"));
    }

    #[test]
    fn removal_script_deletes_only_the_fixed_task_and_helper_folder() {
        let script = setup_script(Path::new("unused"), "unused", "S-1-5-21-1234", true);
        assert!(script.contains("Unregister-ScheduledTask -TaskName 'Consilium Ethernet Recovery'"));
        assert!(script.contains("Remove-Item -LiteralPath $helperDir"));
        assert!(!script.contains("Remove-Item -LiteralPath $env:ProgramFiles"));
    }

    #[cfg(windows)]
    #[test]
    fn authorization_scripts_parse_in_windows_powershell() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        for remove in [false, true] {
            let script = setup_script(
                Path::new(r"C:\ProgramData\Consilium\consilium.exe"),
                &"a".repeat(64),
                "S-1-5-21-1234",
                remove,
            );
            let mut child = Command::new(powershell())
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "$source = [Console]::In.ReadToEnd(); [void][ScriptBlock]::Create($source)",
                ])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(script.as_bytes())
                .unwrap();
            assert!(child.wait().unwrap().success());
        }
    }
}
