//! One-time Windows authorization for enable-only Ethernet recovery.
//!
//! The desktop process stays unelevated. A person may explicitly install one Scheduled Task
//! through the ordinary UAC prompt. That task runs a protected copy of this exact Consilium build
//! with one private worker argument; the worker accepts no paths, commands, adapter names, or
//! other caller-controlled input. The same authorization stores the selected physical Ethernet
//! adapter's GUID in the protected folder.

use serde::Serialize;
#[cfg(any(windows, test))]
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(any(windows, test))]
use uuid::Uuid;

pub(crate) const WORKER_ARG: &str = "--ethernet-recovery-worker";

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Status {
    supported: bool,
    installed: bool,
    needs_cleanup: bool,
    detail: String,
    adapters: Vec<Adapter>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Adapter {
    pub id: String,
    pub label: String,
}

#[cfg(windows)]
const TASK: &str = r"\Consilium Ethernet Recovery";
#[cfg(any(windows, test))]
const HELPER_DIR: &str = "Consilium Network Recovery";
#[cfg(any(windows, test))]
const HELPER_EXE: &str = "ConsiliumNetworkHelper.exe";
#[cfg(any(windows, test))]
const ADAPTER_FILE: &str = "ethernet-adapter.txt";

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
fn helper_dir() -> Result<PathBuf, String> {
    Ok(program_files()?.join(HELPER_DIR))
}

#[cfg(any(windows, test))]
fn adapter_id(value: &str) -> Option<Uuid> {
    Uuid::try_parse(value).ok().filter(|id| !id.is_nil())
}

#[cfg(windows)]
pub(crate) fn enrolled_adapter() -> Result<Option<Uuid>, String> {
    match std::fs::read_to_string(helper_dir()?.join(ADAPTER_FILE)) {
        Ok(value) => adapter_id(&value).map(Some).ok_or_else(|| {
            "The enrolled Ethernet adapter is invalid. Clean up the helper and enroll again.".into()
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Read the enrolled Ethernet adapter: {error}")),
    }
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

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Installation {
    Absent,
    Installed,
    Partial,
}

#[cfg(any(windows, test))]
fn classify_installation(
    task_exists: bool,
    helper_dir_exists: bool,
    helper_file_exists: bool,
    task_is_secure: bool,
) -> Installation {
    match (
        task_exists,
        helper_dir_exists,
        helper_file_exists,
        task_is_secure,
    ) {
        (false, false, false, _) => Installation::Absent,
        (true, true, true, true) => Installation::Installed,
        _ => Installation::Partial,
    }
}

#[cfg(any(windows, test))]
fn task_sddl(sid: &str) -> String {
    // SYSTEM owns the task. SYSTEM and an elevated administrator may maintain it; the signed-in
    // account may only inspect and run it. A split-token, medium-integrity process therefore
    // cannot rewrite the highest-privilege action through the account's creator permissions.
    // Store FILE_GENERIC_READ | FILE_GENERIC_EXECUTE as an explicit access mask.
    format!("O:SYG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x1200a9;;;{sid})")
}

#[cfg(windows)]
fn task_verification_script(helper: &Path, sid: &str) -> String {
    let helper = crate::update::ps_quote(helper);
    task_verification_script_with_helper(&helper, sid)
}

#[cfg(any(windows, test))]
fn task_verification_script_with_helper(helper: &str, sid: &str) -> String {
    let verify_permissions = task_permissions_script(sid);
    let sid = sid.replace('\'', "''");
    format!(
        "$definition = $registered.Definition\n\
         if ($definition.Actions.Count -ne 1) {{ throw 'The Ethernet recovery task action count changed.' }}\n\
         $registeredAction = $definition.Actions.Item(1)\n\
         if ($registeredAction.Type -ne 0 -or -not [IO.Path]::GetFullPath($registeredAction.Path).Equals([IO.Path]::GetFullPath({helper}), [StringComparison]::OrdinalIgnoreCase) -or $registeredAction.Arguments -cne '{WORKER_ARG}' -or -not [string]::IsNullOrEmpty($registeredAction.WorkingDirectory)) {{ throw 'The Ethernet recovery task action changed.' }}\n\
         $registeredSid = $definition.Principal.UserId\n\
         try {{ $registeredSid = ([Security.Principal.NTAccount]$registeredSid).Translate([Security.Principal.SecurityIdentifier]).Value }} catch {{ }}\n\
         if ($registeredSid -ne '{sid}' -or $definition.Principal.LogonType -ne 3 -or $definition.Principal.RunLevel -ne 1) {{ throw 'The Ethernet recovery task principal changed.' }}\n\
         $actualDescriptor = [Security.AccessControl.RawSecurityDescriptor]::new($registered.GetSecurityDescriptor(7))\n\
         {verify_permissions}"
    )
}

#[cfg(any(windows, test))]
fn task_permissions_script(sid: &str) -> String {
    // Task Scheduler may normalize the descriptor. Compare each ACE's binary meaning and
    // require the exact set, regardless of order or SDDL spelling.
    let sddl = task_sddl(sid).replace('\'', "''");
    format!(
        "$expectedDescriptor = [Security.AccessControl.RawSecurityDescriptor]::new('{sddl}')\n\
         $protected = [Security.AccessControl.ControlFlags]::DiscretionaryAclProtected\n\
         $permissionError = 'The Ethernet recovery task permissions changed.'\n\
         if ($actualDescriptor.Owner -ne $expectedDescriptor.Owner -or $actualDescriptor.Group -ne $expectedDescriptor.Group -or -not ($actualDescriptor.ControlFlags -band $protected) -or $null -eq $actualDescriptor.DiscretionaryAcl -or $actualDescriptor.DiscretionaryAcl.Count -ne $expectedDescriptor.DiscretionaryAcl.Count) {{ throw $permissionError }}\n\
         $expectedEntries = [Collections.Generic.List[Security.AccessControl.GenericAce]]::new()\n\
         foreach ($entry in $expectedDescriptor.DiscretionaryAcl) {{ $expectedEntries.Add($entry) }}\n\
         foreach ($entry in $actualDescriptor.DiscretionaryAcl) {{\n\
           if (-not $expectedEntries.Remove($entry)) {{ throw $permissionError }}\n\
         }}"
    )
}

#[cfg(windows)]
fn task_is_secure(helper: &Path, sid: &str) -> bool {
    let verify = task_verification_script(helper, sid);
    let script = format!(
        "$ErrorActionPreference = 'Stop'\n\
         $service = New-Object -ComObject 'Schedule.Service'\n\
         $service.Connect()\n\
         $registered = $service.GetFolder('\\').GetTask('Consilium Ethernet Recovery')\n\
         {verify}\n\
         [Console]::Out.Write('secure')"
    );
    let mut command = match powershell() {
        Ok(shell) => std::process::Command::new(shell),
        Err(_) => return false,
    };
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    hidden(&mut command);
    command.output().is_ok_and(|output| {
        output.status.success() && String::from_utf8_lossy(&output.stdout) == "secure"
    })
}

#[cfg(windows)]
fn installation() -> Result<Installation, String> {
    let task_exists = task_exists()?;
    let helper_dir = helper_dir()?;
    let helper = helper_dir.join(HELPER_EXE);
    let task_is_secure = task_exists && task_is_secure(&helper, &current_user_sid()?);
    Ok(classify_installation(
        task_exists,
        helper_dir.exists(),
        helper.is_file() && matches!(enrolled_adapter(), Ok(Some(_))),
        task_is_secure,
    ))
}

#[cfg(windows)]
pub(crate) fn status() -> Status {
    let (installed, needs_cleanup, detail, adapters) = match installation() {
        Ok(Installation::Installed) => {
            let enrolled = enrolled_adapter().ok().flatten().map(|id| id.to_string());
            let label = crate::wifi::windows_ethernet_adapters()
                .unwrap_or_default()
                .into_iter()
                .find(|adapter| Some(&adapter.id) == enrolled.as_ref())
                .map(|adapter| adapter.label);
            let detail = label.map_or_else(
                || "The enrolled Ethernet adapter is unavailable.".into(),
                |label| format!("Automatic Ethernet recovery is allowed for {label}."),
            );
            (true, false, detail, Vec::new())
        }
        Ok(Installation::Partial) => (
            false,
            true,
            "Clean up the incomplete or older Ethernet recovery setup before enrolling an adapter."
                .into(),
            Vec::new(),
        ),
        Ok(Installation::Absent) => match crate::wifi::windows_ethernet_adapters() {
            Ok(adapters) => {
                let detail = if adapters.is_empty() {
                    "Windows did not find a physical Ethernet adapter to enroll."
                } else {
                    "Choose the Ethernet adapter Consilium may enable while a saved computer is offline."
                };
                (false, false, detail.into(), adapters)
            }
            Err(error) => (false, false, error, Vec::new()),
        },
        Err(error) => (false, false, error, Vec::new()),
    };
    Status {
        supported: true,
        installed,
        needs_cleanup,
        detail,
        adapters,
    }
}

#[cfg(not(windows))]
pub(crate) fn status() -> Status {
    Status {
        supported: false,
        installed: false,
        needs_cleanup: false,
        detail: "The one-time Ethernet recovery helper is available on Windows.".into(),
        adapters: Vec::new(),
    }
}

#[cfg(windows)]
pub(crate) fn request(
    id: Uuid,
    authorized: &tokio_util::sync::CancellationToken,
) -> Result<(), String> {
    if installation()? != Installation::Installed || enrolled_adapter()? != Some(id) {
        return Err("Automatic Ethernet recovery needs a verified adapter enrollment in System Status > Ethernet.".into());
    }
    if authorized.is_cancelled() {
        return Err("Automatic Ethernet recovery was cancelled before starting the helper.".into());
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
fn setup_script(source: &Path, digest: &str, sid: &str, enrollment: Option<Uuid>) -> String {
    let source = crate::update::ps_quote(source);
    let digest = digest.replace('\'', "''");
    let sid = sid.replace('\'', "''");
    let operation = if let Some(id) = enrollment {
        let task_sddl = task_sddl(&sid).replace('\'', "''");
        let verify_task = task_verification_script_with_helper("$helper", &sid);
        format!(
            "$source = {source}\n\
             if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {{ throw 'The approved Consilium build is no longer present.' }}\n\
             if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne '{digest}') {{ throw 'The Consilium build changed before authorization; nothing was installed.' }}\n\
             if ((Get-ScheduledTask -TaskPath '\\' -TaskName 'Consilium Ethernet Recovery' -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath $helperDir)) {{ throw 'An existing or incomplete Ethernet helper must be removed before installation.' }}\n\
             try {{\n\
               New-Item -ItemType Directory -Path $helperDir -Force | Out-Null\n\
               $staged = Join-Path $helperDir ('helper-' + [Guid]::NewGuid().ToString('N') + '.tmp')\n\
               Copy-Item -LiteralPath $source -Destination $staged -Force\n\
               if ((Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ne '{digest}') {{ throw 'The protected Ethernet helper copy did not verify.' }}\n\
               [IO.File]::WriteAllText((Join-Path $helperDir '{ADAPTER_FILE}'), '{id}')\n\
               Move-Item -LiteralPath $staged -Destination $helper -Force\n\
               $service = New-Object -ComObject 'Schedule.Service'\n\
               $service.Connect()\n\
               $root = $service.GetFolder('\\')\n\
               $definition = $service.NewTask(0)\n\
               $definition.RegistrationInfo.Description = 'Allows this signed-in account to run the fixed, enable-only Consilium Ethernet recovery worker.'\n\
               $definition.Principal.UserId = $identity.Name\n\
               $definition.Principal.LogonType = 3\n\
               $definition.Principal.RunLevel = 1\n\
               $definition.Settings.AllowDemandStart = $true\n\
               $definition.Settings.DisallowStartIfOnBatteries = $false\n\
               $definition.Settings.StopIfGoingOnBatteries = $false\n\
               $definition.Settings.ExecutionTimeLimit = 'PT1M'\n\
               $action = $definition.Actions.Create(0)\n\
               $action.Path = $helper\n\
               $action.Arguments = '{WORKER_ARG}'\n\
               $taskSddl = '{task_sddl}'\n\
               $registered = $root.RegisterTaskDefinition('Consilium Ethernet Recovery', $definition, 18, $identity.Name, $null, 3, $taskSddl)\n\
               {verify_task}\n\
             }} catch {{\n\
               $installError = $_.Exception.Message\n\
               $rollbackErrors = @()\n\
               try {{\n\
                 $partialTask = Get-ScheduledTask -TaskPath '\\' -TaskName 'Consilium Ethernet Recovery' -ErrorAction SilentlyContinue\n\
                 if ($partialTask) {{ Unregister-ScheduledTask -InputObject $partialTask -Confirm:$false }}\n\
               }} catch {{ $rollbackErrors += $_.Exception.Message }}\n\
               try {{\n\
                 if (Test-Path -LiteralPath $helperDir) {{ Remove-Item -LiteralPath $helperDir -Recurse -Force }}\n\
               }} catch {{ $rollbackErrors += $_.Exception.Message }}\n\
               if ($rollbackErrors.Count -gt 0) {{ throw ('Ethernet helper installation failed: ' + $installError + '; rollback is incomplete: ' + ($rollbackErrors -join '; ')) }}\n\
               throw ('Ethernet helper installation failed and was rolled back: ' + $installError)\n\
             }}"
        )
    } else {
        "$task = Get-ScheduledTask -TaskPath '\\' -TaskName 'Consilium Ethernet Recovery' -ErrorAction SilentlyContinue\n\
         if ($task) {\n\
           Stop-ScheduledTask -InputObject $task -ErrorAction SilentlyContinue\n\
           $wait = [Diagnostics.Stopwatch]::StartNew()\n\
           while ((Get-ScheduledTask -TaskPath '\\' -TaskName 'Consilium Ethernet Recovery').State -eq 'Running') {\n\
             if ($wait.Elapsed.TotalSeconds -ge 10) { throw 'The Ethernet helper did not stop; nothing was removed.' }\n\
             Start-Sleep -Milliseconds 100\n\
           }\n\
           Unregister-ScheduledTask -InputObject $task -Confirm:$false\n\
         }\n\
         if (Test-Path -LiteralPath $helperDir) { Remove-Item -LiteralPath $helperDir -Recurse -Force }"
            .to_owned()
    };
    format!(
        "$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')\n\
         $ErrorActionPreference = 'Stop'\n\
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

#[cfg(any(windows, test))]
fn elevation_script(shell: &Path, encoded: &str) -> String {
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
fn authorize(enrollment: Option<Uuid>) -> Result<Status, String> {
    use base64::Engine;

    let source = std::fs::canonicalize(std::env::current_exe().map_err(|error| error.to_string())?)
        .map_err(|error| format!("couldn't locate this Consilium build: {error}"))?;
    let source = crate::profile_instance::windows_path(&source);
    let digest = fingerprint(&source)?;
    let sid = current_user_sid()?;
    let script = setup_script(&source, &digest, &sid, enrollment);
    let utf16 = script
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let shell = powershell()?;
    let elevated = elevation_script(&shell, &encoded);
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
    match (enrollment, state) {
        (Some(id), Installation::Installed) if enrolled_adapter()? == Some(id) => Ok(result),
        (None, Installation::Absent) => Ok(result),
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
pub(crate) fn install(selected: &str) -> Result<Status, String> {
    let id = adapter_id(selected).ok_or("Choose a valid physical Ethernet adapter.")?;
    if !crate::wifi::windows_ethernet_adapters()?
        .iter()
        .any(|adapter| adapter.id == id.to_string())
    {
        return Err("The selected physical Ethernet adapter is no longer available.".into());
    }
    authorize(Some(id))
}

#[cfg(not(windows))]
pub(crate) fn install(_selected: &str) -> Result<Status, String> {
    Err("The one-time Ethernet recovery helper is available on Windows.".into())
}

#[cfg(windows)]
pub(crate) fn remove() -> Result<Status, String> {
    authorize(None)
}

#[cfg(not(windows))]
pub(crate) fn remove() -> Result<Status, String> {
    Err("The one-time Ethernet recovery helper is available on Windows.".into())
}

#[cfg(any(windows, test))]
fn enable_adapter_script(id: Uuid) -> String {
    format!(
        "$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')\n\
         $ErrorActionPreference = 'Stop'\n\
         $id = [Guid]'{id}'\n\
         $adapters = @(Get-NetAdapter -Name '*' -Physical -IncludeHidden | Where-Object {{\n\
           $_.InterfaceGuid -and ([Guid]$_.InterfaceGuid -eq $id) -and\n\
           $_.HardwareInterface -and (-not $_.Virtual) -and (-not $_.EndPointInterface) -and (-not $_.IMFilter) -and\n\
           $_.ConnectorPresent -and $_.InterfaceType -eq 6 -and $_.NdisPhysicalMedium -in @(0, 14)\n\
         }})\n\
         if ($adapters.Count -eq 1 -and ($adapters[0].InterfaceAdminStatus -eq 2 -or $adapters[0].ConfigManagerErrorCode -eq 22)) {{\n\
           Enable-NetAdapter -InputObject $adapters[0] -Confirm:$false\n\
         }}"
    )
}

#[cfg(windows)]
fn enable_adapter(id: Uuid) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut command = Command::new(powershell()?);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "& ([ScriptBlock]::Create([Console]::In.ReadToEnd()))",
        ])
        .stdin(Stdio::piped());
    hidden(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    // Do not supply the script until ending the task will also close the child job.
    let _job = crate::windows_job::Job::assign(&child).map_err(|error| {
        let _ = child.kill();
        let _ = child.wait();
        error.to_string()
    })?;
    let mut input = child
        .stdin
        .take()
        .ok_or("The Ethernet helper script input is unavailable.")?;
    input
        .write_all(enable_adapter_script(id).as_bytes())
        .map_err(|error| error.to_string())?;
    drop(input);
    let result = child.wait().map_err(|error| error.to_string())?;
    if result.success() {
        Ok(())
    } else {
        Err(format!(
            "Windows refused to enable the selected Ethernet adapter ({result})."
        ))
    }
}

pub(crate) fn worker() -> i32 {
    #[cfg(windows)]
    {
        match enrolled_adapter().and_then(|id| {
            let id = id.ok_or("No Ethernet adapter was enrolled for automatic recovery.")?;
            enable_adapter(id)
        }) {
            Ok(_) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }
    }
    #[cfg(not(windows))]
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_ADAPTER: Uuid = Uuid::from_u128(0x01900000000040008000000000000001);

    #[test]
    fn enable_worker_uses_only_the_enrolled_cim_instance() {
        let script = enable_adapter_script(TEST_ADAPTER);
        assert!(script.contains(&format!("$id = [Guid]'{TEST_ADAPTER}'")));
        assert!(script.contains("[Guid]$_.InterfaceGuid -eq $id"));
        assert!(script.contains("$adapters.Count -eq 1"));
        assert!(script.contains("Enable-NetAdapter -InputObject $adapters[0]"));
        assert!(!script.contains("Enable-NetAdapter -Name"));
    }

    #[test]
    fn adapter_enrollment_only_accepts_nonzero_guids() {
        assert_eq!(adapter_id(&TEST_ADAPTER.to_string()), Some(TEST_ADAPTER));
        assert_eq!(adapter_id("00000000-0000-0000-0000-000000000000"), None);
        assert_eq!(adapter_id("Ethernet*"), None);
    }

    #[test]
    fn authorization_script_binds_one_verified_build_to_one_fixed_worker() {
        let script = setup_script(
            Path::new(r"C:\ProgramData\Consilium\consilium.exe"),
            &"a".repeat(64),
            "S-1-5-21-1234",
            Some(TEST_ADAPTER),
        );
        assert!(script.contains("Get-FileHash") && script.contains(&"a".repeat(64)));
        assert!(script.contains("$action.Arguments = '--ethernet-recovery-worker'"));
        assert!(script.contains("RegisterTaskDefinition"));
        assert!(script.contains(&format!(
            "(Join-Path $helperDir '{ADAPTER_FILE}'), '{TEST_ADAPTER}'"
        )));
        assert!(script.contains("$definition.Principal.LogonType = 3"));
        assert!(script.contains("$definition.Principal.RunLevel = 1"));
        assert!(script.contains(", 18,"));
        assert!(script.contains("O:SYG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x1200a9;;;S-1-5-21-1234)"));
        assert!(script.contains("GetSecurityDescriptor(7)"));
        assert!(script.starts_with("$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')\n"));
        assert!(script.contains("$identity.User.Value -ne $expectedSid"));
        assert!(script.contains("[Environment+SpecialFolder]::ProgramFiles"));
        assert!(!script.contains("$env:ProgramFiles"));
        assert!(script.contains("rollback is incomplete"));
        assert!(script.contains("Unregister-ScheduledTask -InputObject $partialTask"));
        assert!(!script.contains("Register-ScheduledTask"));
        assert!(!script.contains("Enable-NetAdapter"));
    }

    #[test]
    fn any_leftover_helper_directory_is_a_visible_partial_installation() {
        assert_eq!(
            classify_installation(false, true, false, false),
            Installation::Partial
        );
        assert_eq!(
            classify_installation(false, true, true, false),
            Installation::Partial
        );
        assert_eq!(
            classify_installation(false, false, false, false),
            Installation::Absent
        );
    }

    #[test]
    fn installed_state_requires_the_exact_task_contract() {
        assert_eq!(
            classify_installation(true, true, true, true),
            Installation::Installed
        );
        assert_eq!(
            classify_installation(true, true, true, false),
            Installation::Partial
        );
    }

    #[test]
    fn removal_script_deletes_only_the_fixed_task_and_helper_folder() {
        let script = setup_script(Path::new("unused"), "unused", "S-1-5-21-1234", None);
        assert!(script.starts_with("$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')\n"));
        assert!(script
            .contains("Get-ScheduledTask -TaskPath '\\' -TaskName 'Consilium Ethernet Recovery'"));
        assert!(script.contains("Unregister-ScheduledTask -InputObject $task"));
        assert!(script.contains("Remove-Item -LiteralPath $helperDir"));
        assert!(!script.contains("Remove-Item -LiteralPath $env:ProgramFiles"));
    }

    #[test]
    fn elevation_reports_native_cancellation_separately_from_helper_failure() {
        let shell = Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
        let script = elevation_script(shell, "YWJj");
        assert!(script.contains("$start.Verb = 'runas'"));
        assert!(script.contains("-NoProfile -NonInteractive -EncodedCommand YWJj"));
        assert!(script.contains("$cause = $cause.InnerException"));
        assert!(script.contains("$cause.NativeErrorCode -eq 1223) { exit 1223 }"));
        assert!(script.contains("exit $process.ExitCode"));
    }

    #[cfg(windows)]
    fn run_powershell_test(source: &str, command: &str) -> std::process::Output {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let shell = powershell().expect("resolve the system PowerShell for non-mutating tests");
        let mut child = Command::new(shell)
            .args(["-NoProfile", "-NonInteractive", "-Command", command])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn authorization_scripts_parse_in_windows_powershell() {
        let source = Path::new(r"C:\ProgramData\Consilium\consilium.exe");
        let digest = "a".repeat(64);
        let sid = "S-1-5-21-1234";
        let shell = powershell().unwrap();
        for script in [
            setup_script(source, &digest, sid, Some(TEST_ADAPTER)),
            setup_script(source, &digest, sid, None),
            enable_adapter_script(TEST_ADAPTER),
            elevation_script(&shell, "YWJj"),
        ] {
            let output = run_powershell_test(
                &script,
                "$source = [Console]::In.ReadToEnd(); [void][ScriptBlock]::Create($source)",
            );
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn task_permissions_allow_equivalent_descriptors_and_reject_changed_access() {
        let sid = "S-1-5-21-1234";
        let verify = task_permissions_script(sid);
        for (descriptor, expected) in [
            (task_sddl(sid), true),
            (
                format!("O:SYG:SYD:P(A;;FRFX;;;{sid})(A;;FA;;;BA)(A;;FA;;;SY)"),
                true,
            ),
            (
                format!("O:{sid}G:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;{sid})"),
                false,
            ),
            (
                format!("O:SYG:SYD:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;{sid})"),
                false,
            ),
            (
                format!("O:SYG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{sid})"),
                false,
            ),
            (
                format!("O:SYG:SYD:P(A;;FA;;;SY)(A;;FA;;;SY)(A;;FRFX;;;{sid})"),
                false,
            ),
        ] {
            let script = format!(
                "$ErrorActionPreference = 'Stop'\n\
                 $actualDescriptor = [Security.AccessControl.RawSecurityDescriptor]::new('{descriptor}')\n\
                 {verify}"
            );
            let output = run_powershell_test(
                &script,
                "& ([ScriptBlock]::Create([Console]::In.ReadToEnd()))",
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !expected {
                assert!(
                    stderr.contains("The Ethernet recovery task permissions changed."),
                    "{descriptor}: {stderr}"
                );
            }
            assert_eq!(output.status.success(), expected, "{descriptor}: {stderr}");
        }
    }
}
