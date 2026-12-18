[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$CandidateCommit,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{64}$')][string]$InstallerSha256,
    [Parameter(Mandatory)][string]$EvidenceDirectory
)

# This test uses the real Explorer taskbar. Never run it in a user's Windows session.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or -not $env:RUNNER_TEMP -or
    [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    throw 'A disposable interactive GitHub-hosted Windows runner is required.'
}
if ($PSVersionTable.PSEdition -ne 'Desktop') {
    throw 'Run this UI Automation harness using Windows PowerShell 5.1 (powershell.exe).'
}
$roaming = [Environment]::GetFolderPath('ApplicationData')
$local = [Environment]::GetFolderPath('LocalApplicationData')
if (!$roaming -or !$local -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'A shared Signal configuration exists or the Windows profile is unavailable.'
}
$installerFile = (Resolve-Path -LiteralPath $Installer).Path
$manifest = Join-Path (Split-Path -Parent $installerFile) 'CANDIDATE_COMMIT.txt'
if (-not (Test-Path -LiteralPath $manifest -PathType Leaf) -or
    (Get-Content -LiteralPath $manifest -Raw).Trim() -cne $CandidateCommit) {
    throw 'The installer artifact does not declare the expected exact candidate commit.'
}
if ((Get-FileHash -LiteralPath $installerFile -Algorithm SHA256).Hash.ToLowerInvariant() -cne $InstallerSha256) {
    throw 'Installer SHA-256 does not match the verified candidate artifact.'
}
if (Test-Path -LiteralPath $EvidenceDirectory) {
    throw 'The evidence directory must be newly created.'
}

Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

public static class TaskbarFixtureNative {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindow(string className, string windowName);
    [DllImport("user32.dll")]
    public static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")]
    public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")]
    private static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    public static void OpenSearch() {
        keybd_event(0x5b, 0, 0, UIntPtr.Zero);
        keybd_event(0x53, 0, 0, UIntPtr.Zero);
        keybd_event(0x53, 0, 2, UIntPtr.Zero);
        keybd_event(0x5b, 0, 2, UIntPtr.Zero);
    }
    [DllImport("user32.dll")]
    public static extern bool DestroyIcon(IntPtr icon);
    [DllImport("shell32.dll", CharSet=CharSet.Unicode)]
    private static extern uint ExtractIconEx(string path, int index, out IntPtr large, out IntPtr small, uint count);
    [DllImport("shell32.dll")]
    private static extern int SHGetKnownFolderPath(ref Guid folder, uint flags, IntPtr token, out IntPtr path);
    [DllImport("shell32.dll")]
    private static extern void SHChangeNotify(int eventId, uint flags, IntPtr item, IntPtr other);
    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PropVariant value);
    [DllImport("propsys.dll", CharSet=CharSet.Unicode)]
    private static extern int PropVariantToString(ref PropVariant value, StringBuilder text, uint count);
    [StructLayout(LayoutKind.Sequential, Pack=4)]
    private struct PropertyKey { public Guid format; public uint id; }
    [StructLayout(LayoutKind.Explicit, Size=24)]
    private struct PropVariant {
        [FieldOffset(0)] public ushort type;
        [FieldOffset(8)] public IntPtr value;
    }
    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore {
        void GetCount(out uint count);
        void GetAt(uint index, out PropertyKey key);
        void GetValue(ref PropertyKey key, out PropVariant value);
        void SetValue(ref PropertyKey key, ref PropVariant value);
        void Commit();
    }
    public static string PinnedFolder() {
        Guid folder = new Guid("9e3995ab-1f9c-4f13-b827-48b24b6c7174");
        IntPtr path;
        Marshal.ThrowExceptionForHR(SHGetKnownFolderPath(ref folder, 0, IntPtr.Zero, out path));
        try { return Marshal.PtrToStringUni(path); } finally { Marshal.FreeCoTaskMem(path); }
    }
    public static void SeedOldIcon(string exe) {
        IntPtr path = Marshal.StringToCoTaskMemUni(exe);
        try { SHChangeNotify(0x2000, 0x2005, path, IntPtr.Zero); }
        finally { Marshal.FreeCoTaskMem(path); }
    }
    public static string AppId(string path) {
        object link = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("00021401-0000-0000-C000-000000000046")));
        try {
            ((IPersistFile)link).Load(path, 0);
            var key = new PropertyKey { format = new Guid("9f4c2855-9f79-4b39-a8d0-e1d42de1d5f3"), id = 5 };
            PropVariant value;
            ((IPropertyStore)link).GetValue(ref key, out value);
            try {
                if (value.type == 0) return "";
                var text = new StringBuilder(129);
                Marshal.ThrowExceptionForHR(PropVariantToString(ref value, text, 129));
                return text.ToString();
            } finally { PropVariantClear(ref value); }
        } finally { Marshal.FinalReleaseComObject(link); }
    }
    public static void OldIcon(string path) {
        using (var bitmap = new Bitmap(32, 32, PixelFormat.Format32bppArgb))
        using (var graphics = Graphics.FromImage(bitmap)) {
            graphics.Clear(Color.FromArgb(255, 235, 0, 230));
            graphics.FillRectangle(Brushes.Lime, 0, 0, 16, 16);
            graphics.FillRectangle(Brushes.Lime, 16, 16, 16, 16);
            IntPtr handle = bitmap.GetHicon();
            try {
                using (var icon = (Icon)Icon.FromHandle(handle).Clone())
                using (var file = System.IO.File.Create(path)) { icon.Save(file); }
            } finally { DestroyIcon(handle); }
        }
    }
    public static void SaveExecutableIcon(string exe, string output) {
        IntPtr large, small;
        if (ExtractIconEx(exe, 0, out large, out small, 1) == 0 || large == IntPtr.Zero)
            throw new InvalidOperationException("Executable has no icon index zero.");
        try {
            using (var icon = (Icon)Icon.FromHandle(large).Clone())
            using (var bitmap = icon.ToBitmap()) { bitmap.Save(output, ImageFormat.Png); }
        } finally {
            DestroyIcon(large);
            if (small != IntPtr.Zero) DestroyIcon(small);
        }
    }
    public static int MarkerCount(string path) {
        using (var bitmap = new Bitmap(path)) {
            int count = 0;
            for (int y = 0; y < bitmap.Height; y++)
                for (int x = 0; x < bitmap.Width; x++) {
                    Color c = bitmap.GetPixel(x, y);
                    if ((c.R > 210 && c.G < 60 && c.B > 200) ||
                        (c.G > 210 && c.R < 60 && c.B < 60)) count++;
                }
            return count;
        }
    }
    public static void Capture(int x, int y, int width, int height, string path) {
        using (var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb))
        using (var graphics = Graphics.FromImage(bitmap)) {
            graphics.CopyFromScreen(x, y, 0, 0, bitmap.Size);
            bitmap.Save(path, ImageFormat.Png);
        }
    }
}
'@ -ReferencedAssemblies System.Drawing

$tray = [TaskbarFixtureNative]::FindWindow('Shell_TrayWnd', $null)
[uint32]$shellPid = 0
if ($tray -eq [IntPtr]::Zero -or [TaskbarFixtureNative]::GetShellWindow() -eq [IntPtr]::Zero -or
    -not [TaskbarFixtureNative]::IsWindowVisible($tray) -or
    [TaskbarFixtureNative]::GetWindowThreadProcessId($tray, [ref]$shellPid) -eq 0) {
    throw 'No visible native Explorer taskbar in this hosted session; visual pin acceptance is unavailable.'
}
$shell = Get-Process -Id $shellPid
if ($shell.ProcessName -ne 'explorer' -or $shell.SessionId -ne [Diagnostics.Process]::GetCurrentProcess().SessionId) {
    throw 'The native taskbar belongs to a different shell session.'
}
foreach ($key in @('HKCU:\Software\Policies\Microsoft\Windows\Explorer',
                   'HKLM:\Software\Policies\Microsoft\Windows\Explorer',
                   'HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer')) {
    $policy = Get-ItemProperty -LiteralPath $key -Name NoPinningToTaskbar -ErrorAction SilentlyContinue
    if ($policy -and $policy.NoPinningToTaskbar -eq 1) {
        throw "Native pin acceptance is blocked by the runner's NoPinningToTaskbar policy: $key."
    }
}
Write-Host 'No explicit NoPinningToTaskbar policy was found.'

$appId = 'io.github.ag3nt47.consilium'
$installDir = Join-Path $local 'Consilium'
$installed = Join-Path $installDir 'consilium.exe'
if ((Test-Path -LiteralPath $installDir) -or (Get-Process -Name consilium -ErrorAction SilentlyContinue)) {
    throw 'Expected a fresh hosted runner without an existing Consilium installation.'
}
$pinned = Join-Path ([TaskbarFixtureNative]::PinnedFolder()) 'TaskBar'
$fixture = Join-Path (Resolve-Path -LiteralPath $env:RUNNER_TEMP).Path ('consilium-taskbar-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture, $EvidenceDirectory | Out-Null
$profile = Join-Path $fixture 'profile'
$webview = Join-Path $fixture 'webview'
New-Item -ItemType Directory -Path $profile | Out-Null
'{"members":[],"local_joined":[],"auto_install_updates":false,"auto_continue":false,"auto_run_commands":false}' |
    Set-Content -LiteralPath (Join-Path $profile 'council.json') -Encoding ascii

function Wait-For($Description, [scriptblock]$Read, [int]$Seconds = 30) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $result = & $Read
        if ($null -ne $result -and $result) { return $result }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out: $Description"
}

function Find-TaskbarButton {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($tray)
    $items = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition)
    $matches = @($items | Where-Object {
        $_.Current.Name -match '^Consilium(?:$|[ ,\-])' -and
        ($_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button -or
         $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::ListItem) -and
        -not $_.Current.IsOffscreen -and $_.Current.BoundingRectangle.Width -gt 10 -and
        $_.Current.BoundingRectangle.Width -le 320 -and
        $_.Current.BoundingRectangle.Height -gt 10 -and $_.Current.BoundingRectangle.Height -le 150
    } | Group-Object { $_.Current.BoundingRectangle.ToString() } | ForEach-Object { $_.Group[0] })
    if ($matches.Count -gt 1) { throw 'More than one visible Consilium taskbar button.' }
    if ($matches.Count -eq 1) { return $matches[0] }
}

function Click-Element($Element, [switch]$Right) {
    $rect = $Element.Current.BoundingRectangle
    if ($Element.Current.IsOffscreen -or $rect.Width -lt 2 -or $rect.Height -lt 2) {
        throw 'Cannot click an off-screen Explorer control.'
    }
    if (-not [TaskbarFixtureNative]::SetCursorPos([int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))) {
        throw 'Cannot position the pointer on the Explorer control.'
    }
    $down = if ($Right) { 0x8 } else { 0x2 }
    $up = if ($Right) { 0x10 } else { 0x4 }
    [TaskbarFixtureNative]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
    [TaskbarFixtureNative]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
}

$shellNames = @('explorer', 'StartMenuExperienceHost', 'ShellExperienceHost', 'SearchHost', 'SearchApp')
function Get-ShellRoots {
    $shellPids = @(Get-Process -Name $shellNames -ErrorAction SilentlyContinue |
        Where-Object SessionId -EQ $shell.SessionId | Select-Object -ExpandProperty Id)
    $desktop = [System.Windows.Automation.AutomationElement]::RootElement
    $desktop.FindAll([System.Windows.Automation.TreeScope]::Children,
        [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {
        $_.Current.ProcessId -in $shellPids
    }
}

function Get-VisibleControls($Roots) {
    foreach ($root in $Roots) {
        try {
            $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {
                -not $_.Current.IsOffscreen -and $_.Current.Name -and
                $_.Current.BoundingRectangle.Width -gt 1 -and $_.Current.BoundingRectangle.Height -gt 1
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            # A native menu may close while its transient UI Automation tree is being read.
        }
    }
}

function Find-ShellAction([string]$Label) {
    Get-VisibleControls @(Get-ShellRoots) | Where-Object {
        ($_.Current.Name.Replace('&', '').Trim() -ieq $Label) -and
        $_.Current.ControlType -in @([System.Windows.Automation.ControlType]::MenuItem,
                                   [System.Windows.Automation.ControlType]::Button,
                                   [System.Windows.Automation.ControlType]::ListItem)
    } | Select-Object -First 1
}

function Describe-ShellActions([string]$Stage) {
    $labels = @(Get-VisibleControls @(Get-ShellRoots) | Where-Object {
        $_.Current.ControlType -in @([System.Windows.Automation.ControlType]::MenuItem,
                                   [System.Windows.Automation.ControlType]::Button,
                                   [System.Windows.Automation.ControlType]::ListItem)
    } | ForEach-Object { $_.Current.Name } | Select-Object -Unique -First 60)
    Write-Host ("Visible native shell controls after {0}: {1}" -f $Stage, ($labels -join ' | '))
}

function Get-ForegroundShellRoot {
    $handle = [TaskbarFixtureNative]::GetForegroundWindow()
    [uint32]$owner = 0
    if ($handle -eq [IntPtr]::Zero -or $handle -eq $tray -or
        [TaskbarFixtureNative]::GetWindowThreadProcessId($handle, [ref]$owner) -eq 0) { return }
    $process = Get-Process -Id $owner -ErrorAction SilentlyContinue
    if ($process -and $process.ProcessName -in $shellNames -and $process.SessionId -eq $shell.SessionId) {
        return [System.Windows.Automation.AutomationElement]::FromHandle($handle)
    }
}

function Try-WaitForShellAction([string]$Label, [int]$Seconds) {
    try { Wait-For "native Explorer menu '$Label'" { Find-ShellAction $Label } $Seconds }
    catch {
        if ($_.Exception.Message -notlike 'Timed out:*') { throw }
    }
}

function Invoke-SearchPin {
    # Microsoft also supports pinning an installed app from the taskbar Search UI.
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
    [TaskbarFixtureNative]::OpenSearch()
    try { Wait-For 'foreground Windows Search' { Get-ForegroundShellRoot } 10 | Out-Null }
    catch {
        Describe-ShellActions 'opening Windows Search'
        throw
    }
    [System.Windows.Forms.SendKeys]::SendWait('Consilium')
    try {
        $result = Wait-For 'installed Consilium in Windows Search' {
            $root = Get-ForegroundShellRoot
            if ($root) {
                Get-VisibleControls @($root) | Where-Object {
                    $_.Current.Name -match '^Consilium(?:$|[ ,]+(?:App|Desktop app|Best match)\b)' -and
                    $_.Current.ControlType -in @([System.Windows.Automation.ControlType]::ListItem,
                                               [System.Windows.Automation.ControlType]::Button,
                                               [System.Windows.Automation.ControlType]::Text)
                } | Select-Object -First 1
            }
        } 15
    } catch {
        Describe-ShellActions 'searching for the installed Consilium'
        throw
    }
    $item = Find-ShellAction 'Pin to taskbar'
    if (!$item) {
        Click-Element $result -Right
        $item = Try-WaitForShellAction 'Pin to taskbar' 7
    }
    if (!$item) {
        $more = Find-ShellAction 'Show more options'
        if (!$more) { $more = Find-ShellAction 'More' }
        if ($more) {
            Click-Element $more
            $item = Try-WaitForShellAction 'Pin to taskbar' 7
        }
    }
    if (!$item) {
        Describe-ShellActions 'Windows Search pin attempt'
        throw 'No native Pin to taskbar action was exposed in the hosted runner taskbar or Windows Search.'
    }
    Click-Element $item
}

function Invoke-TaskbarMenu([string]$Label) {
    $button = Wait-For 'visible Consilium taskbar button' { Find-TaskbarButton }
    Click-Element $button -Right
    $item = Try-WaitForShellAction $Label 10
    if ($item) {
        Click-Element $item
        return
    }
    Describe-ShellActions 'taskbar context menu'
    if ($Label -eq 'Pin to taskbar') {
        Invoke-SearchPin
        return
    }
    throw "No native Explorer '$Label' action was exposed."
}

function Get-Pin {
    if (-not (Test-Path -LiteralPath $pinned -PathType Container)) { return }
    $wsh = New-Object -ComObject WScript.Shell
    try {
        $matches = @(Get-ChildItem -LiteralPath $pinned -File -Filter '*.lnk' | ForEach-Object {
            $shortcut = $wsh.CreateShortcut($_.FullName)
            try {
                if ($shortcut.TargetPath -and [IO.Path]::IsPathRooted($shortcut.TargetPath) -and [string]::Equals(
                    [IO.Path]::GetFullPath($shortcut.TargetPath), $installed, [StringComparison]::OrdinalIgnoreCase) -and
                    [TaskbarFixtureNative]::AppId($_.FullName) -ceq $appId) {
                    [pscustomobject]@{
                        path = $_.FullName; target = $shortcut.TargetPath; app_id = $appId;
                        icon_location = $shortcut.IconLocation;
                        sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
                    }
                }
            } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut) }
        })
        if ($matches.Count -gt 1) { throw 'More than one matching taskbar shortcut.' }
        if ($matches.Count -eq 1) { return $matches[0] }
    } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($wsh) }
}

function Get-TaskbandFingerprint {
    $key = Get-Item -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband' -ErrorAction SilentlyContinue
    if (!$key) { return }
    $hash = [Security.Cryptography.SHA256]::Create()
    try {
        $values = @($key.GetValueNames() | Sort-Object | ForEach-Object {
            $value = $key.GetValue($_)
            if ($value -is [byte[]]) { "${_}:$([BitConverter]::ToString($hash.ComputeHash($value)))" }
        })
        if ($values.Count -gt 0) {
            return [BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes(($values -join '\n'))))
        }
    } finally { $hash.Dispose(); $key.Dispose() }
}

function Capture-Taskbar([string]$Name) {
    # Move away from the taskbar so the screenshot does not capture a jump list or hover overlay.
    [void][TaskbarFixtureNative]::SetCursorPos(1, 1)
    Start-Sleep -Milliseconds 750
    $button = Wait-For 'visible pinned Consilium taskbar button' { Find-TaskbarButton }
    $rect = $button.Current.BoundingRectangle
    $file = Join-Path $EvidenceDirectory "$Name.png"
    [TaskbarFixtureNative]::Capture([int]$rect.X, [int]$rect.Y, [int]$rect.Width, [int]$rect.Height, $file)
    return [TaskbarFixtureNative]::MarkerCount($file)
}

function Install-ExactCandidate {
    $setup = Start-Process -FilePath $installerFile -ArgumentList '/S', '/UPDATE' -Wait -PassThru
    if ($setup.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $installed -PathType Leaf)) {
        throw "Candidate installer failed: $($setup.ExitCode)"
    }
    if ((Get-Item -LiteralPath $installed).VersionInfo.ProductName -ne 'Consilium') {
        throw 'The installer did not produce the Consilium application.'
    }
    if (Get-Process -Name consilium -ErrorAction SilentlyContinue) {
        throw 'The candidate installer unexpectedly launched the app.'
    }
}

function Close-OwnedApplication($Process) {
    if (!$Process -or $Process.HasExited) { return }
    $Process.Refresh()
    if (-not $Process.CloseMainWindow() -or -not $Process.WaitForExit(15000)) {
        throw 'The isolated Consilium window did not close normally.'
    }
    if ($Process.ExitCode -ne 0) { throw 'The isolated GUI exited unsuccessfully.' }
}

$owned = $null
$createdPin = $false
$receipt = $null
$oldData = $env:CONSILIUM_DATA
$oldWebview = $env:WEBVIEW2_USER_DATA_FOLDER
try {
    if ((Get-Pin) -or (Find-TaskbarButton)) { throw 'Unexpected existing Consilium taskbar pin.' }
    $originalTaskband = Get-TaskbandFingerprint
    Install-ExactCandidate
    $verifiedExeHash = (Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash.ToLowerInvariant()
    [TaskbarFixtureNative]::SaveExecutableIcon($installed, (Join-Path $EvidenceDirectory 'candidate-reference.png'))

    # Seed a distinguishable stale executable icon at the real installed pathname. The tiny
    # fixture shows an ordinary WinForms window with the exact app identity and does no I/O.
    $fixtureIcon = Join-Path $fixture 'old.ico'
    $fixtureSource = Join-Path $fixture 'old.cs'
    $fixtureExe = Join-Path $fixture 'old.exe'
    [TaskbarFixtureNative]::OldIcon($fixtureIcon)
    @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;
internal static class OldConsilium {
    [DllImport("shell32.dll", CharSet=CharSet.Unicode)]
    private static extern int SetCurrentProcessExplicitAppUserModelID(string id);
    [STAThread]
    public static void Main() {
        Marshal.ThrowExceptionForHR(SetCurrentProcessExplicitAppUserModelID("io.github.ag3nt47.consilium"));
        using (var form = new Form()) {
            form.Text = "Consilium Taskbar Fixture";
            form.Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            form.Size = new Size(320, 180);
            Application.Run(form);
        }
    }
}
'@ | Set-Content -LiteralPath $fixtureSource -Encoding ascii
    $compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    & $compiler /nologo /target:winexe "/win32icon:$fixtureIcon" "/out:$fixtureExe" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll $fixtureSource
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the synthetic old icon fixture.' }
    Copy-Item -LiteralPath $fixtureExe -Destination $installed -Force
    [TaskbarFixtureNative]::SaveExecutableIcon($installed, (Join-Path $EvidenceDirectory 'old-reference.png'))
    [TaskbarFixtureNative]::SeedOldIcon($installed)
    $owned = Start-Process -FilePath $installed -WorkingDirectory $fixture -PassThru
    Wait-For 'old fixture window' { $owned.Refresh(); if (!$owned.HasExited -and $owned.MainWindowHandle -ne 0) { $true } } | Out-Null
    Invoke-TaskbarMenu 'Pin to taskbar'
    $createdPin = $true
    $pinBefore = Wait-For 'Explorer-created matching pinned shortcut' { Get-Pin }
    $pinnedTaskband = Wait-For 'native Taskband pin state' {
        $fingerprint = Get-TaskbandFingerprint
        if ($fingerprint -and $fingerprint -ne $originalTaskband) { $fingerprint }
    }
    Close-OwnedApplication $owned
    $owned = $null
    $oldPixels = Capture-Taskbar 'before-update'
    if ($oldPixels -lt 20) {
        throw 'The genuine closed pin does not visibly display the old icon marker; no visual baseline.'
    }

    # Normal update, with the Explorer pin retained, restores the immutable installed executable.
    Install-ExactCandidate
    if ((Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash.ToLowerInvariant() -cne $verifiedExeHash) {
        throw 'The updated executable does not match the exact initially installed candidate bytes.'
    }
    $pinAfterInstall = Wait-For 'same pin after installed update' { Get-Pin }
    if ($pinAfterInstall.path -ine $pinBefore.path -or $pinAfterInstall.icon_location -ine $pinBefore.icon_location) {
        throw 'The existing pin shortcut path or icon location changed during update.'
    }
    $installedPixels = Capture-Taskbar 'after-install-before-launch'
    $env:CONSILIUM_DATA = $profile
    $env:WEBVIEW2_USER_DATA_FOLDER = $webview
    $owned = Start-Process -FilePath $installed -WorkingDirectory $fixture -PassThru
    Wait-For 'updated candidate main window' { $owned.Refresh(); if (!$owned.HasExited -and $owned.MainWindowHandle -ne 0) { $true } } 60 | Out-Null
    # The native icon refresh is scheduled by the frontend startup acknowledgement.
    Wait-For 'actual loaded candidate UI' {
        $owned.Refresh()
        if ($owned.HasExited) { throw 'Candidate exited before frontend loaded.' }
        $window = [System.Windows.Automation.AutomationElement]::FromHandle($owned.MainWindowHandle)
        $condition = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Add an AI or device')
        $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    } 90 | Out-Null
    Start-Sleep -Seconds 3
    $runningPixels = Capture-Taskbar 'after-frontend'
    Close-OwnedApplication $owned
    $owned = $null
    $finalPin = Wait-For 'same pinned shortcut after candidate closes' { Get-Pin }
    if ($finalPin.path -ine $pinBefore.path -or $finalPin.icon_location -ine $pinBefore.icon_location -or
        -not (Get-TaskbandFingerprint)) {
        throw 'Explorer did not retain the pinned application.'
    }
    $finalPixels = Capture-Taskbar 'after-update-closed'
    if ($runningPixels -ge ($oldPixels / 4) -or $finalPixels -ge ($oldPixels / 4)) {
        throw 'The stale old marker is still displayed by the updated taskbar pin.'
    }
    $receipt = [ordered]@{
        status = 'visual-evidence-captured'; candidate_commit = $CandidateCommit;
        installer_sha256 = $InstallerSha256; installed_executable_sha256 = $verifiedExeHash;
        fixture = 'synthetic old executable icon; exact candidate standard reinstall';
        pin_before = $pinBefore; pin_after_install = $pinAfterInstall; pin_after_close = $finalPin;
        taskband_before = $originalTaskband; taskband_pinned = $pinnedTaskband;
        taskband_after = Get-TaskbandFingerprint;
        old_marker_pixels = $oldPixels; after_install_marker_pixels = $installedPixels;
        after_frontend_marker_pixels = $runningPixels; after_close_marker_pixels = $finalPixels;
        visual_review = 'Compare before-update and after-update-closed with the two extracted executable-icon references.'
    }
} finally {
    $env:CONSILIUM_DATA = $oldData
    $env:WEBVIEW2_USER_DATA_FOLDER = $oldWebview
    if ($owned -and -not $owned.HasExited) {
        try { Close-OwnedApplication $owned } catch { Write-Warning $_ }
    }
    if ($createdPin -and (!$owned -or $owned.HasExited)) {
        try {
            Invoke-TaskbarMenu 'Unpin from taskbar'
            Wait-For 'fixture pin removed' { -not (Get-Pin) -and -not (Find-TaskbarButton) } 15 | Out-Null
            if ($receipt) { $receipt['cleanup_unpinned'] = $true }
        } catch {
            Write-Warning "The disposable runner retains its fixture pin: $_"
            if ($receipt) { $receipt['cleanup_unpinned'] = $false }
        }
    }
    # The runner is disposable. Keep its private fixture directory on failure for local hosted
    # diagnostics; only the cropped visual evidence and receipt should be uploaded by the wrapper.
}
if ($receipt) {
    $receipt | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'receipt.json') -Encoding utf8
}
