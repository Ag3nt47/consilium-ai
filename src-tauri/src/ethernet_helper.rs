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
    needs_cleanup: bool,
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
fn system_tool(relative: &str) -> Result<PathBuf, String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut directory = vec![0_u16; 32_768];
    // SAFETY: `directory` is writable for the length passed to the Windows API.
    let length = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
    let length = usize::try_from(length)
        .map_err(|_| "Windows returned an invalid system directory length.".to_owned())?;
    if length == 0 || length >= directory.len() {
        return Err("Windows could not locate its protected system directory.".into());
    }
    Ok(PathBuf::from(OsString::from_wide(&directory[..length])).join(relative))
}

#[cfg(windows)]
fn powershell() -> Result<PathBuf, String> {
    system_tool(r"WindowsPowerShell\v1.0\powershell.exe")
}

#[cfg(windows)]
fn schtasks() -> Result<PathBuf, String> {
    system_tool("schtasks.exe")
}

#[cfg(windows)]
fn program_files() -> Result<PathBuf, String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    // SAFETY: Windows allocates the returned known-folder string. It is copied before the
    // matching COM allocator releases it once.
    unsafe {
        let folder = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).map_err(
            |error| format!("Windows could not locate protected Program Files: {error}"),
        )?;
        let path = PathBuf::from(OsString::from_wide(folder.as_wide()));
        CoTaskMemFree(Some(folder.0.cast()));
        if path.as_os_str().is_empty() {
            Err("Windows returned an empty protected Program Files path.".into())
        } else {
            Ok(path)
        }
    }
}

#[cfg(windows)]
fn helper_path() -> Result<PathBuf, String> {
    Ok(program_files()?.join(HELPER_DIR).join(HELPER_EXE))
}

#[cfg(windows)]
fn task_exists() -> Result<bool, String> {
    let mut command = std::process::Command::new(schtasks()?);
    command.args(["/Query", "/TN", TASK]);
    hidden(&mut command);
    command
        .status()
        .map(|status| status.success())
        .map_err(|error| format!("Windows could not inspect the Ethernet recovery task: {error}"))
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Installation {
    Absent,
    Installed,
    Partial,
}

#[cfg(windows)]
fn installation() -> Result<Installation, String> {
    match (task_exists()?, helper_path()?.is_file()) {
        (false, false) => Ok(Installation::Absent),
        (true, true) => Ok(Installation::Installed),
        _ => Ok(Installation::Partial),
    }
}

#[cfg(windows)]
pub(crate) fn status() -> Status {
    match installation() {
        Ok(Installation::Installed) => Status {
            supported: true,
            installed: true,
            needs_cleanup: false,
            detail: "Automatic Ethernet recovery is allowed for this Windows account.".into(),
        },
        Ok(Installation::Partial) => Status {
            supported: true,
            installed: false,
            needs_cleanup: true,
            detail: "An incomplete Ethernet recovery setup was preserved. Clean it up before allowing recovery again.".into(),
        },
        Ok(Installation::Absent) => Status {
            supported: true,
            installed: false,
            needs_cleanup: false,
            detail: "Allow once so Consilium can turn on a disabled physical Ethernet adapter when a saved computer is offline.".into(),
        },
        Err(error) => Status {
            supported: true,
            installed: false,
            needs_cleanup: false,
            detail: error,
        },
    }
}

#[cfg(not(windows))]
pub(crate) fn status() -> Status {
    Status {
        supported: false,
        installed: false,
        needs_cleanup: false,
        detail: "The one-time Ethernet recovery helper is available on Windows.".into(),
    }
}

#[cfg(windows)]
pub(crate) fn request() -> Result<(), String> {
    match installation()? {
        Installation::Installed => {}
        Installation::Partial => {
            return Err("Automatic Ethernet recovery has an incomplete setup. Clean it up in System Status > Ethernet before trying again.".into());
        }
        Installation::Absent => return Err(
            "Automatic Ethernet recovery needs one-time permission in System Status > Ethernet."
                .into(),
        ),
    }
    let mut command = std::process::Command::new(schtasks()?);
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
    let guidance = if task_exists().unwrap_or(false) {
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
    let mut command = std::process::Command::new(schtasks()?);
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
    let mut command = std::process::Command::new(powershell()?);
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
             if ((Get-ScheduledTask -TaskName 'Consilium Ethernet Recovery' -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath $helperDir)) {{ throw 'An existing or incomplete Ethernet helper must be removed before installation.' }}\n\
             try {{\n\
               New-Item -ItemType Directory -Path $helperDir -Force | Out-Null\n\
               $staged = Join-Path $helperDir ('helper-' + [Guid]::NewGuid().ToString('N') + '.tmp')\n\
               Copy-Item -LiteralPath $source -Destination $staged -Force\n\
               if ((Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ne '{digest}') {{ throw 'The protected Ethernet helper copy did not verify.' }}\n\
               Move-Item -LiteralPath $staged -Destination $helper -Force\n\
               $action = New-ScheduledTaskAction -Execute $helper -Argument '{WORKER_ARG}'\n\
               $principal = New-ScheduledTaskPrincipal -UserId $identity.Name -LogonType Interactive -RunLevel Highest\n\
               $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 1)\n\
               Register-ScheduledTask -TaskName 'Consilium Ethernet Recovery' -Action $action -Principal $principal -Settings $settings | Out-Null\n\
             }} catch {{\n\
               $installError = $_.Exception.Message\n\
               $rollbackErrors = @()\n\
               try {{\n\
                 $partialTask = Get-ScheduledTask -TaskName 'Consilium Ethernet Recovery' -ErrorAction SilentlyContinue\n\
                 if ($partialTask) {{ Unregister-ScheduledTask -InputObject $partialTask -Confirm:$false }}\n\
               }} catch {{ $rollbackErrors += $_.Exception.Message }}\n\
               try {{\n\
                 if (Test-Path -LiteralPath $helperDir) {{ Remove-Item -LiteralPath $helperDir -Recurse -Force }}\n\
               }} catch {{ $rollbackErrors += $_.Exception.Message }}\n\
               if ($rollbackErrors.Count -gt 0) {{ throw ('Ethernet helper installation failed: ' + $installError + '; rollback is incomplete: ' + ($rollbackErrors -join '; ')) }}\n\
               throw ('Ethernet helper installation failed and was rolled back: ' + $installError)\n\
             }}"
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

    let shell = powershell()?;
    let elevated = format!(
        "try {{ $p = Start-Process -FilePath {} -Verb RunAs -ArgumentList @('-NoProfile','-NonInteractive','-EncodedCommand',{}) -Wait -PassThru -ErrorAction Stop; exit $p.ExitCode }} catch {{ if ($_.Exception.NativeErrorCode -eq 1223) {{ exit 1223 }}; throw }}",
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
    let state = installation()?;
    let result = status();
    match (remove, state) {
        (false, Installation::Installed) | (true, Installation::Absent) => Ok(result),
        (_, Installation::Partial) => Err(format!(
            "Windows finished authorization but preserved an incomplete Ethernet helper state. {}",
            result.detail
        )),
        _ => Err(
            "Windows finished authorization but the Ethernet helper state did not verify.".into(),
        ),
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
        assert!(script.contains("rollback is incomplete"));
        assert!(script.contains("Unregister-ScheduledTask -InputObject $partialTask"));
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

        let shell = powershell().expect("resolve the system PowerShell for script parsing");
        for remove in [false, true] {
            let script = setup_script(
                Path::new(r"C:\ProgramData\Consilium\consilium.exe"),
                &"a".repeat(64),
                "S-1-5-21-1234",
                remove,
            );
            let mut child = Command::new(&shell)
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
