# Use only the synthetic profile on a disposable GitHub desktop.
param([switch]$TestOnly)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or !$env:RUNNER_TEMP -or $env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai') {
    throw 'Disposable hosted Windows runner required.'
}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class OutlineWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll")] public static extern int CountClipboardFormats();
    [DllImport("user32.dll")] static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    // WinForms Clear can publish an empty OLE object with formats remaining.
    // Hold the clipboard lock while checking and clearing this fixture only.
    public static void ClearFixtureClipboard(uint expected) {
        for (int attempt = 0; !OpenClipboard(IntPtr.Zero); attempt++) {
            if (attempt >= 20) throw new InvalidOperationException("Could not lock the clipboard.");
            System.Threading.Thread.Sleep(50);
        }
        try {
            if (expected == 0 || GetClipboardSequenceNumber() != expected)
                throw new InvalidOperationException("Clipboard changed before fixture cleanup.");
            if (!EmptyClipboard() || CountClipboardFormats() != 0)
                throw new InvalidOperationException("Could not empty the fixture clipboard.");
        } finally {
            if (!CloseClipboard()) throw new InvalidOperationException("Could not release the clipboard.");
        }
    }
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint mode);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr child);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThread info);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder name, int length);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowLong(IntPtr hwnd, int index);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint message, IntPtr size, string text,
        uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint message, IntPtr size, [Out] System.Text.StringBuilder text,
        uint flags, uint timeout, out IntPtr result);
    [StructLayout(LayoutKind.Sequential)]
    struct GuiThread {
        public int size, flags;
        public IntPtr active, focus, capture, menu, move, caret;
        public int left, top, right, bottom;
    }
    // The dialog's combo box and its inner edit control need not have the
    // same accessible label or ID. Resolve the actual focused Edit HWND.
    public static IntPtr FocusedEdit(IntPtr dialog, IntPtr main, int pid) {
        if (dialog == main || GetForegroundWindow() != dialog || !OwnedBy(dialog, main, pid)) return IntPtr.Zero;
        uint owner;
        uint thread = GetWindowThreadProcessId(dialog, out owner);
        var info = new GuiThread { size = Marshal.SizeOf(typeof(GuiThread)) };
        var name = new System.Text.StringBuilder(64);
        if (thread == 0 || !GetGUIThreadInfo(thread, ref info) || info.active != dialog ||
            !IsChild(dialog, info.focus) || GetClassName(info.focus, name, name.Capacity) == 0 ||
            name.ToString() != "Edit") return IntPtr.Zero;
        const int GWL_STYLE = -16, ES_PASSWORD = 0x20, ES_READONLY = 0x800;
        int style = GetWindowLong(info.focus, GWL_STYLE);
        if (style == 0 || (style & (ES_PASSWORD | ES_READONLY)) != 0 ||
            !IsWindowEnabled(info.focus) || !IsWindowVisible(info.focus) ||
            GetWindowThreadProcessId(info.focus, out owner) != thread) return IntPtr.Zero;
        return info.focus;
    }
    // The file dialog's inner Edit can lack a UI Automation ValuePattern.
    // Use bounded Unicode messages to that HWND only, without touching the clipboard.
    public static void SetFileName(IntPtr field, IntPtr dialog, IntPtr main, int pid, string path) {
        const uint WM_SETTEXT = 0x000c, WM_GETTEXT = 0x000d;
        const uint flags = 0x0002 | 0x0020; // SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT
        IntPtr result;
        if (field == IntPtr.Zero || FocusedEdit(dialog, main, pid) != field)
            throw new InvalidOperationException("Lost the file name field.");
        if (SendMessageTimeout(field, WM_SETTEXT, IntPtr.Zero, path, flags, 3000, out result) == IntPtr.Zero ||
            result != new IntPtr(1)) throw new InvalidOperationException("Could not set the file name.");
        // Leave room for an extra character so a longer path cannot match by truncation.
        var actual = new System.Text.StringBuilder(path.Length + 2);
        if (FocusedEdit(dialog, main, pid) != field ||
            SendMessageTimeout(field, WM_GETTEXT, new IntPtr(actual.Capacity), actual, flags, 3000, out result) == IntPtr.Zero ||
            result.ToInt64() != path.Length || !String.Equals(actual.ToString(), path, StringComparison.Ordinal) ||
            FocusedEdit(dialog, main, pid) != field)
            throw new InvalidOperationException("Could not confirm the exact path in the focused file name field.");
    }
    public static bool OwnedBy(IntPtr target, IntPtr main, int pid) {
        uint owner;
        return main != IntPtr.Zero && target != IntPtr.Zero && GetWindowThreadProcessId(main, out owner) != 0 &&
            owner == pid && (target == main || GetAncestor(target, 3) == main);
    }
}
'@

# Match docs/INSTALLED_OFFLINE_TRIAL.md with LF, a final newline and UTF-8 without a BOM.
$lf = [string][char]10
$source = (@('export class Widget {', '  draw() { return "jade"; }', '  clear() { return 0; }', '}',
    ('export const color = "caf' + [char]0xe9 + '";'), '') -join $lf)
$changed = $source.Replace('return 0', 'return 7')
$edited = $source.Replace('jade', 'onyx')
$originalHash = 'bbe1014b21647ceff8c8641c3e2206fdbd7609877a9dbb468346762d14ad8e0e'
$editedHash = '41b0a4b49909224aea28784be2c8194d95b1d252155300e67950b442286aa284'
$prefix = '"widget.ts" ' + [char]0x2014 + ' '
$outline = @(($prefix + '4 rows'), '1-4 class Widget', '2 member Widget.draw', '3 member Widget.clear', '5 binding color') -join $lf
$filtered = $prefix + '1 rows' + $lf + '2 member Widget.draw'

function Get-Utf8Hash([string]$Value) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Value))).Replace('-', '').ToLowerInvariant()
    } finally { $sha.Dispose() }
}

function Test-ClipboardText([string]$Value, [string]$Expected) {
    # Windows may expand all line endings to CRLF. Do not trim any bytes.
    return $Value.Equals($Expected) -or $Value.Equals($Expected.Replace($lf, [Environment]::NewLine))
}

if ((Get-Utf8Hash $source) -ne $originalHash -or (Get-Utf8Hash $edited) -ne $editedHash -or
    $changed.Length -ne $source.Length -or $changed -ceq $source) { throw 'Unexpected TypeScript fixture.' }

if ($TestOnly) {
    if ([OutlineWindow]::OwnedBy([IntPtr]::Zero, [IntPtr]::Zero, $PID)) { throw 'Accepted a missing window.' }
    $refused = $false
    try { [OutlineWindow]::SetFileName([IntPtr]::Zero, [IntPtr]::Zero, [IntPtr]::Zero, $PID, 'widget.ts') }
    catch [Management.Automation.MethodInvocationException] {
        if ($_.Exception.InnerException.Message -cne 'Lost the file name field.') { throw }
        $refused = $true
    }
    if (!$refused) { throw 'Accepted a missing file name field.' }
    if (!(Test-ClipboardText $outline $outline) -or !(Test-ClipboardText ($edited.Replace($lf, [Environment]::NewLine)) $edited) -or
        $outline.Split([char]10).Count -ne 5) { throw 'Windows text conversion failed.' }
    foreach ($wrong in @($source, $changed, $edited.TrimEnd(), ($edited + $lf), $edited.Replace([char]0xe9, 'e'))) {
        if (Test-ClipboardText $wrong $edited) { throw 'Accepted a changed declaration, encoding or newline.' }
    }
    Write-Output 'Both documented digests, missing-window and missing-field refusals, LF/CRLF controls and five negative cases passed.'
    return
}

$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
if ((Test-Path -LiteralPath (Join-Path $env:APPDATA 'consilium\messaging.json')) -or
    (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $env:VERSION -or
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $env:OUTLINE_EXE_SHA256 -or
    [OutlineWindow]::CountClipboardFormats() -ne 0) { throw 'Expected verified installation, fresh profile and empty clipboard.' }

$descendants = [Windows.Automation.TreeScope]::Descendants
$button = [Windows.Automation.ControlType]::Button
$edit = [Windows.Automation.ControlType]::Edit
function Wait-For([string]$Label, [scriptblock]$Read, [int]$Seconds = 25) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $app.Refresh()
        if ($app.HasExited) { throw "App exited while waiting for $Label." }
        try {
            $result = & $Read
            if ($result) { return $result }
        } catch [Windows.Automation.ElementNotAvailableException] {}
        Start-Sleep -Milliseconds 150
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Label."
}

function Find-Control([string]$Name, $Kind = $button) {
    if (![OutlineWindow]::OwnedBy($main, $main, $app.Id)) { throw 'Lost the installed window.' }
    $root = [Windows.Automation.AutomationElement]::FromHandle($main)
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name, [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    foreach ($item in $root.FindAll($descendants, $condition)) {
        if ((!$Kind -or $item.Current.ControlType -eq $Kind) -and $item.Current.IsEnabled) { return $item }
    }
}
function Open-Control([string]$Name, [switch]$Summary) {
    $target = Wait-For $Name {
        if ($Summary) { Find-Control $Name $null } else { Find-Control $Name }
    }
    $pattern = $null
    if ($Summary -and $target.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
        if ($pattern.Current.ExpandCollapseState -ne [Windows.Automation.ExpandCollapseState]::Expanded) {
            $pattern.Expand()
        }
    } else {
        $target.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    Write-Host "Activated $Name."
}

# Send only fixed keys to a focused field in the verified main window.
function Send-Focused($Field, [string]$Keys) {
    if (![OutlineWindow]::OwnedBy($main, $main, $app.Id) -or
        [OutlineWindow]::GetForegroundWindow() -ne $main -or !$Field.Current.HasKeyboardFocus) {
        throw 'Lost the target field.'
    }
    [Windows.Forms.SendKeys]::SendWait($Keys)
}
function Focus-Field($Field) {
    [void][OutlineWindow]::SetForegroundWindow($main)
    $Field.SetFocus()
    [void](Wait-For 'focus within the installed app' {
        [OutlineWindow]::GetForegroundWindow() -eq $main -and $Field.Current.HasKeyboardFocus
    })
}
function Select-Source {
    # Chromium may include the selection state in a file input's accessible
    # name. Verify its position as well as its label within the launched app.
    $scope = Wait-For 'outline function scope' { Find-Control 'Top-level function' $edit }
    Focus-Field $scope
    Send-Focused $scope '+{TAB}'
    $picker = Wait-For 'focused source picker before function scope' {
        if ($scope.Current.HasKeyboardFocus -or [OutlineWindow]::GetForegroundWindow() -ne $main) { return }
        $root = [Windows.Automation.AutomationElement]::FromHandle($main)
        $focused = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::HasKeyboardFocusProperty, $true)
        foreach ($item in $root.FindAll($descendants, $focused)) {
            $info = $item.Current
            if ($info.IsEnabled -and !$info.IsPassword -and $info.Name -match '(?i)\b(Source file|Choose File|No file chosen|Browse)\b') {
                Write-Host "Confirmed adjacent file input ($($info.ControlType.ProgrammaticName))."
                return $item
            }
        }
    }
    Send-Focused $picker '{ENTER}'
    $seen = @{ popup = $false; owned = $false; native = $false }
    try {
        $dialog = Wait-For 'owned Open dialog' {
            $window = [OutlineWindow]::GetForegroundWindow()
            if ($window -eq $main -or $window -eq [IntPtr]::Zero) { return }
            $seen.popup = $true
            if (![OutlineWindow]::OwnedBy($window, $main, $app.Id)) { return }
            $seen.owned = $true
            $root = [Windows.Automation.AutomationElement]::FromHandle($window)
            if ($root.Current.ClassName -ne '#32770') { return }
            $seen.native = $true
            if ($root.Current.Name -ceq 'Open') { return $root }
        }
    } catch {
        Write-Host "File dialog observed=$($seen.popup) owned=$($seen.owned) native=$($seen.native)."
        throw
    }
    $handle = [IntPtr]$dialog.Current.NativeWindowHandle
    if (![OutlineWindow]::OwnedBy($handle, $main, $app.Id) -or [OutlineWindow]::GetForegroundWindow() -ne $handle) {
        throw 'The Open dialog lost focus.'
    }
    # Use the File name mnemonic after confirming a foreground English Open dialog.
    [Windows.Forms.SendKeys]::SendWait('%n')
    $fieldHandle = Wait-For 'focused Open dialog Edit control' {
        $focused = [OutlineWindow]::FocusedEdit($handle, $main, $app.Id)
        if ($focused -ne [IntPtr]::Zero) { return $focused }
    }
    [OutlineWindow]::SetFileName($fieldHandle, $handle, $main, $app.Id, $inputFile)
    [Windows.Forms.SendKeys]::SendWait('{ENTER}')
    [void](Wait-For 'file accepted by WebView2' {
        [OutlineWindow]::GetForegroundWindow() -eq $main -and (Find-Control 'Build outline')
    })
    Write-Host 'Selected widget.ts through the native picker.'
}

function Set-Editor([string]$Name, [string]$Previous, [string]$Next) {
    $field = Wait-For $Name { Find-Control $Name $edit }
    $value = $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    if ($field.Current.IsPassword -or !$value.Current.Value.Equals($Previous)) { throw "Unexpected original text in $Name." }
    Focus-Field $field
    if ([OutlineWindow]::CountClipboardFormats() -ne 0) { throw 'Expected an empty fixture clipboard.' }
    [Windows.Forms.Clipboard]::SetText($Next)
    $sequence = [OutlineWindow]::GetClipboardSequenceNumber()
    try {
        Send-Focused $field '^a'
        if ([OutlineWindow]::GetClipboardSequenceNumber() -ne $sequence) { throw 'Unexpected clipboard change.' }
        Send-Focused $field '^v'
        [void](Wait-For "updated $Name" { $value.Current.Value.Equals($Next) })
    } finally {
        [OutlineWindow]::ClearFixtureClipboard($sequence)
    }
}
function Assert-Copy([string]$Name, [string]$Expected) {
    if ([OutlineWindow]::CountClipboardFormats() -ne 0) { throw 'Stale clipboard before copy.' }
    $before = [OutlineWindow]::GetClipboardSequenceNumber()
    Open-Control $Name
    [void](Wait-For "$Name text" {
        [OutlineWindow]::GetClipboardSequenceNumber() -ne $before -and [Windows.Forms.Clipboard]::ContainsText()
    })
    $sequence = [OutlineWindow]::GetClipboardSequenceNumber()
    $actual = [Windows.Forms.Clipboard]::GetText()
    if (!(Test-ClipboardText $actual $Expected) -or [OutlineWindow]::GetClipboardSequenceNumber() -ne $sequence) {
        throw "Unexpected clipboard content from $Name."
    }
    [OutlineWindow]::ClearFixtureClipboard($sequence)
    Write-Host "Verified $Name with LF-normalized UTF-8 SHA256 $(Get-Utf8Hash $Expected)."
}

$base = Join-Path $env:RUNNER_TEMP ('consilium-outline-' + [guid]::NewGuid())
$profileDir = Join-Path $base 'profile'
$chats = Join-Path $profileDir 'conversations'
$id = [guid]::NewGuid().ToString()
$journal = Join-Path $chats "$id.jsonl"
$inputFile = Join-Path $base 'widget.ts'
$settings = Join-Path $profileDir 'council.json'
[void](New-Item -ItemType Directory -Path $base)
[void][IO.Directory]::CreateDirectory($chats)
$now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$meta = @{ id=$id; title='Outline fixture'; created=$now; updated=$now }
[IO.File]::WriteAllText((Join-Path $chats "$id.json"), ($meta | ConvertTo-Json))
[IO.File]::WriteAllText($journal, '')
[IO.File]::WriteAllText((Join-Path $profileDir 'custom-ais.json'), '[]')
[IO.File]::WriteAllText($settings, (@{
    members=@(); local_joined=@(); auto_install_updates=$false; auto_update_agent_clis=$false
    auto_update_switchblade=$false; auto_continue=$false; auto_run_commands=$false; auto_local_backup=$false
} | ConvertTo-Json))
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.UseShellExecute = $false
$start.WorkingDirectory = $base
$start.EnvironmentVariables.Clear()
foreach ($name in @('SystemRoot','windir','ComSpec','PATH','PATHEXT','OS','USERPROFILE','LOCALAPPDATA','APPDATA',
    'TEMP','TMP','ProgramFiles','ProgramFiles(x86)','ProgramW6432','ProgramData','USERNAME','COMPUTERNAME',
    'HOMEDRIVE','HOMEPATH','SystemDrive','PROCESSOR_ARCHITECTURE','NUMBER_OF_PROCESSORS')) {
    $value = [Environment]::GetEnvironmentVariable($name)
    if ($value) { $start.EnvironmentVariables[$name] = $value }
}
$start.EnvironmentVariables['CONSILIUM_DATA'] = $profileDir
$start.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = Join-Path $base 'webview'
$start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--force-renderer-accessibility'
$start.EnvironmentVariables['http_proxy'] = 'http://127.0.0.1:1'
$start.EnvironmentVariables['https_proxy'] = 'http://127.0.0.1:1'

$downloads = Join-Path $env:USERPROFILE 'Downloads'
$download = Join-Path $downloads 'edited-widget.ts.txt'
if (!(Test-Path -LiteralPath $downloads -PathType Container) -or
    @(Get-ChildItem -LiteralPath $downloads -Filter 'edited-widget*' -Force).Count) { throw 'Expected a clean download destination.' }

function Assert-Source([string]$Hash) {
    if ((Get-FileHash -LiteralPath $inputFile -Algorithm SHA256).Hash -ne $Hash) { throw 'Source was modified.' }
}
function Assert-Download {
    $copies = @(Get-ChildItem -LiteralPath $downloads -Filter 'edited-widget*' -Force)
    if ($copies.Count -ne 1) { throw "Expected one download, found $($copies.Count)." }
    if ($copies[0].FullName -cne $download) { throw 'Downloaded file name changed.' }
    if ($copies[0].Length -ne 106) { throw "Unexpected download size $($copies[0].Length)." }
    if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $editedHash) {
        throw 'Downloaded content differs from the edited fixture.'
    }
}

[IO.File]::WriteAllText($inputFile, $source)
Assert-Source $originalHash
$app = $null
$passed = $false
try {
    $app = [Diagnostics.Process]::Start($start)
    $main = Wait-For 'the installed main window' {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -ceq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 60
    Open-Control 'Settings'
    Open-Control 'Tools and terminal'
    Open-Control 'Offline skills' -Summary
    Open-Control 'Source outline' -Summary
    Select-Source
    Open-Control 'Build outline'
    Assert-Copy 'Copy outline' $outline
    # Reuse the same file after the compiler chunk loads. Re-selecting the
    # source here would conceal a worker that lost its previous session.
    Set-Editor 'Symbol filter' '' 'draw'
    Open-Control 'Build outline'
    Assert-Copy 'Copy outline' $filtered
    Open-Control 'Preview one declaration replacement' -Summary
    Set-Editor 'Declaration name' '' 'Widget.draw'
    Open-Control 'Read declaration'
    Set-Editor 'Replacement (up to 64 KiB)' 'draw() { return "jade"; }' 'draw() { return "onyx"; }'
    if (Find-Control 'Copy edited file') { throw 'Export offered before preview.' }
    Open-Control 'Preview replacement'
    Assert-Copy 'Copy edited file' $edited
    Assert-Source $originalHash
    Open-Control 'Download edited copy'
    # WebView2 may expose the destination before completing the transfer.
    # Require a released file that stays byte-exact beyond the panel's 1 s
    # blob URL lifetime before exercising stale export and closing the app.
    $settled = [Diagnostics.Stopwatch]::new()
    [void](Wait-For 'a stable, exclusively readable UTF-8 download' {
        try {
            $stream = [IO.File]::Open($download, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
            try { $length = $stream.Length } finally { $stream.Dispose() }
        } catch [IO.IOException] {
            $settled.Reset()
            return $false
        }
        if ($length -ne 106) { $settled.Reset(); return $false }
        Assert-Download
        $settled.Start()
        $settled.ElapsedMilliseconds -ge 2000
    })
    Assert-Download
    Assert-Source $originalHash
    Write-Output "Verified downloaded 106-byte text SHA256 $editedHash and original SHA256 $originalHash."

    # Change only Widget.clear without changing the byte count or Widget.draw.
    [IO.File]::WriteAllText($inputFile, $changed)
    $laterHash = Get-Utf8Hash $changed
    Assert-Source $laterHash
    if ([OutlineWindow]::CountClipboardFormats() -ne 0) { throw 'Unexpected clipboard data before refusal.' }
    $before = [OutlineWindow]::GetClipboardSequenceNumber()
    Open-Control 'Copy edited file'
    $failure = 'The selected file changed or became unreadable. Select the file again and rebuild its outline.'
    [void](Wait-For 'stale file rejection' {
        (Find-Control $failure $null) -and !(Find-Control 'Copy edited file') -and !(Find-Control 'Download edited copy')
    })
    if ([OutlineWindow]::GetClipboardSequenceNumber() -ne $before -or [OutlineWindow]::CountClipboardFormats() -ne 0) {
        throw 'Stale export changed the clipboard.'
    }
    Assert-Download
    Write-Output 'Stale copy refused with no clipboard change or extra download before exit.'
    if (!$app.CloseMainWindow() -or !$app.WaitForExit(20000) -or $app.ExitCode -ne 0) { throw 'Unexpected shutdown.' }
    Assert-Source $laterHash
    Assert-Download
    $saved = [IO.File]::ReadAllText($settings) | ConvertFrom-Json
    if ($saved.members.Count -or $saved.local_joined.Count -or $saved.auto_install_updates -ne $false -or
        $saved.auto_run_commands -ne $false) { throw 'Unexpected Council settings.' }
    foreach ($line in [IO.File]::ReadAllLines($journal)) {
        if ($line.Trim() -and ($line | ConvertFrom-Json).kind -cne 'system') { throw 'A message entered chat.' }
    }
    Write-Output 'Refused stale copy after an equal-length change. Both exports disappeared. Original change and single download preserved.'
    Remove-Item -LiteralPath $download -Force
    $passed = $true
} finally {
    if ($app -and !$app.HasExited) {
        [void]$app.CloseMainWindow()
        [void]$app.WaitForExit(5000)
    }
    # Short-lived desktop helpers can keep the inherited working directory
    # open after the GUI exits. Wait for release of this fixture only.
    if (!$app -or $app.HasExited) {
        if ($app) { $app.Dispose() }
        $cleanup = [Diagnostics.Stopwatch]::StartNew()
        while (Test-Path -LiteralPath $base -ErrorAction Stop) {
            try {
                Remove-Item -LiteralPath $base -Recurse -Force -ErrorAction Stop
            } catch {
                if (!$passed -or $cleanup.Elapsed.TotalSeconds -ge 60) {
                    if ($passed) { throw }
                    Write-Warning 'Cleanup also failed. The hosted runner will discard the test folder.'
                    break
                }
                Start-Sleep -Milliseconds 400
            }
        }
        if ($passed) { Write-Output "Removed the isolated folder after $($cleanup.ElapsedMilliseconds) ms." }
    }
}
if (!$passed) { throw 'Incomplete trial.' }
