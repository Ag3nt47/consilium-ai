//! Launch fixed, application-owned PowerShell scripts through the Windows UAC dialog.

use std::path::Path;
#[cfg(windows)]
use std::{path::PathBuf, process::ExitStatus};

#[cfg(windows)]
pub(crate) fn hidden(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(windows)]
pub(crate) fn system_tool(relative: &str) -> Result<PathBuf, String> {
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
pub(crate) fn powershell() -> Result<PathBuf, String> {
    system_tool(r"WindowsPowerShell\v1.0\powershell.exe")
}

#[cfg(any(windows, test))]
pub(crate) fn elevation_script(shell: &Path, encoded: &str) -> String {
    // The shell reports the native cancellation on a Win32Exception, which PowerShell can wrap
    // when invoking the .NET method. Keep that code distinct from a failed setup script.
    let shell = crate::update::ps_quote(shell);
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $start = [Diagnostics.ProcessStartInfo]::new({shell}, '-NoProfile -NonInteractive -EncodedCommand {encoded}')\n\
         $start.UseShellExecute = $true\n\
         $start.Verb = 'runas'\n\
         $start.WorkingDirectory = $PSHOME\n\
         $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden\n\
         try {{ $process = [Diagnostics.Process]::Start($start) }} catch {{\n\
           $cause = $_.Exception\n\
           while ($null -ne $cause) {{\n\
             if ($cause -is [ComponentModel.Win32Exception] -and $cause.NativeErrorCode -eq 1223) {{ exit 1223 }}\n\
             $cause = $cause.InnerException\n\
           }}\n\
           throw\n\
         }}\n\
         try {{ $process.WaitForExit(); exit $process.ExitCode }} finally {{ $process.Dispose() }}"
    )
}

#[cfg(windows)]
pub(crate) fn encode_command(script: &str) -> String {
    use base64::Engine;

    let utf16 = script
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    base64::engine::general_purpose::STANDARD.encode(utf16)
}

#[cfg(windows)]
pub(crate) fn run_elevated(script: &str) -> Result<ExitStatus, String> {
    let encoded = encode_command(script);
    let shell = powershell()?;
    let launcher = elevation_script(&shell, &encoded);
    let mut command = std::process::Command::new(&shell);
    command.args(["-NoProfile", "-NonInteractive", "-Command", &launcher]);
    hidden(&mut command);
    command
        .status()
        .map_err(|error| format!("Couldn't open Windows authorization: {error}"))
}
