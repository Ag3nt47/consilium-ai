# Use only the synthetic profile on a disposable GitHub desktop.
param([switch]$TestOnly)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or !$env:RUNNER_TEMP -or $env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai') {
    throw 'Disposable hosted Windows runner required.'
}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms,System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public static class SummonDesktop {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int action);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindow(string cls, string title);
    public static IntPtr FindPrompt(string title) { return FindWindow(null, title); }
    [DllImport("user32.dll")] public static extern int CountClipboardFormats();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);

    [StructLayout(LayoutKind.Sequential)]
    struct Point { public int x, y; }
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);

    // Windows may leave a minimized window foreground. Only the empty test
    // form in this PowerShell process can receive a focus click.
    public static void FocusForm(IntPtr window) {
        RequireOwner(window, Process.GetCurrentProcess().Id);
        var point = new Point { x = 24, y = 24 };
        Point actual;
        if (!IsWindowVisible(window) || !ClientToScreen(window, ref point) || WindowFromPoint(point) != window ||
            !SetCursorPos(point.x, point.y) || !GetCursorPos(out actual) || WindowFromPoint(actual) != window)
            throw new InvalidOperationException("The test form does not own the target point.");
        mouse_event(2, 0, 0, 0, UIntPtr.Zero);
        mouse_event(4, 0, 0, 0, UIntPtr.Zero);
    }

    public static void RequireOwner(IntPtr window, int pid) {
        uint owner;
        if (window == IntPtr.Zero || pid < 1 || GetWindowThreadProcessId(window, out owner) == 0 || owner != pid)
            throw new InvalidOperationException("Window identity changed.");
    }
    public static void RequireFocus(IntPtr window, int pid) {
        RequireOwner(window, pid);
        if (GetForegroundWindow() != window || IsIconic(window) || !IsWindowVisible(window))
            throw new InvalidOperationException("Fixture lost focus.");
    }
    public static void Close(IntPtr window, int pid) {
        RequireOwner(window, pid);
        if (!PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero))
            throw new InvalidOperationException("WM_CLOSE failed.");
    }
    static void Down(byte key) { keybd_event(key, 0, 0, UIntPtr.Zero); }
    static void Up(byte key) { keybd_event(key, 0, 2, UIntPtr.Zero); }

    // The only global shortcut starts in the fixture's own foreground form.
    public static void Summon(IntPtr window, int pid) {
        RequireFocus(window, pid);
        try {
            Down(0x11); Down(0x12);
            RequireFocus(window, pid);
            Down(0x20);
        } finally { Up(0x20); Up(0x12); Up(0x11); }
    }
    // Synthetic keydown does not guarantee auto-repeat. Repeat explicitly and
    // stop immediately if the foreground window changes before keyup.
    public static int HoldReturn(IntPtr editor, int pid) {
        RequireFocus(editor, pid);
        var clock = Stopwatch.StartNew();
        int repeats = 0;
        try {
            Down(0x0D);
            Thread.Sleep(450);
            do {
                RequireFocus(editor, pid);
                Down(0x0D);
                repeats++;
                Thread.Sleep(80);
            } while (clock.ElapsedMilliseconds < 2400);
            RequireFocus(editor, pid);
        } finally { Up(0x0D); }
        return repeats;
    }
}
'@

function Same-Text([string]$Text, [string]$Expected) {
    return $Text.Replace([Environment]::NewLine, [string][char]10) -ceq $Expected
}
if ($TestOnly) {
    $sample = 'Cedar' + [char]10 + 'Birch'
    if (!(Same-Text ("Cedar" + [Environment]::NewLine + "Birch") $sample) -or
        (Same-Text ($sample + $sample) $sample) -or (Same-Text (' ' + $sample) $sample)) {
        throw 'Multiline text checks failed.'
    }
    try {
        [SummonDesktop]::RequireFocus([IntPtr]::Zero, $PID)
        throw 'Missing window accepted.'
    } catch {
        if ($_.Exception.GetBaseException().Message -ne 'Window identity changed.') { throw }
    }
    try {
        [SummonDesktop]::FocusForm([IntPtr]::Zero)
        throw 'Missing focus target accepted.'
    } catch {
        if ($_.Exception.GetBaseException().Message -ne 'Window identity changed.') { throw }
    }
    Write-Output 'Confirmed missing-window refusal and exact multiline comparisons.'
    return
}

function Get-TrialHash([string]$Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($Path)
    try {
        return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
    } finally { $stream.Dispose(); $sha.Dispose() }
}

$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
if ((Test-Path -LiteralPath (Join-Path $env:APPDATA 'consilium\messaging.json')) -or
    (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $env:VERSION -or
    (Get-TrialHash $exe) -ne $env:SUMMON_EXE_SHA256) {
    throw 'Unexpected installation or messaging profile.'
}

function Wait-For([string]$Label, [scriptblock]$Read, [int]$Seconds = 25) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($app.HasExited) { throw "App exited while waiting for $Label." }
        [Windows.Forms.Application]::DoEvents()
        try {
            $result = & $Read
            if ($result) { return $result }
        } catch [Windows.Automation.ElementNotAvailableException] {}
        Start-Sleep -Milliseconds 100
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    if ($main -and $other) {
        $front = [SummonDesktop]::GetForegroundWindow()
        $floating = Get-Prompt
        Write-Host "Main minimized=$([SummonDesktop]::IsIconic($main)), main focused=$($front -eq $main), form focused=$($front -eq $other.Handle), prompt open=$($null -ne $floating), prompt focused=$($front -eq $floating)."
    }
    throw "Timed out waiting for $Label."
}

function Get-Root([IntPtr]$Window) {
    [SummonDesktop]::RequireOwner($Window, $app.Id)
    return [Windows.Automation.AutomationElement]::FromHandle($Window)
}
function Find-Control([string]$Name, $Kind = [Windows.Automation.ControlType]::Button) {
    $label = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name, [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    $type = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Kind)
    $match = [Windows.Automation.AndCondition]::new([Windows.Automation.Condition[]]@($label,$type))
    $root = Get-Root $main
    $control = $root.FindFirst([Windows.Automation.TreeScope]::Descendants, $match)
    if ($control -and $control.Current.IsEnabled) { return $control }
}

# Read exact draft values in this app only. No clipboard text or UI tree is logged.
function Find-Edit([IntPtr]$Window, [string]$Expected, [bool]$Focused) {
    $root = Get-Root $Window
    $edit = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Edit)
    foreach ($field in $root.FindAll([Windows.Automation.TreeScope]::Descendants, $edit)) {
        if (!$field.Current.IsEnabled -or $field.Current.IsPassword -or ($Focused -and !$field.Current.HasKeyboardFocus)) { continue }
        $pattern = $null
        if ($field.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            if (Same-Text $pattern.Current.Value $Expected) { return $field }
        }
    }
}
function Send-To([IntPtr]$Window, $Field, [string]$Keys) {
    [SummonDesktop]::RequireFocus($Window, $app.Id)
    if (!$Field.Current.HasKeyboardFocus) { throw 'Unexpected control focus.' }
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 100
}
function Focus-Control([string]$Name) {
    $button = Wait-For $Name { Find-Control $Name }
    $button.SetFocus()
    [void](Wait-For "focus on $Name" {
        [SummonDesktop]::GetForegroundWindow() -eq $main -and $button.Current.HasKeyboardFocus
    })
    return $button
}
function Open-Control([string]$Name) {
    $button = Focus-Control $Name
    Send-To $main $button '{ENTER}'
}

function Get-Prompt {
    $title = 'Consilium ' + [char]0xb7 + ' Quick prompt'
    $handle = [SummonDesktop]::FindPrompt($title)
    if ($handle -ne [IntPtr]::Zero) {
        [SummonDesktop]::RequireOwner($handle, $app.Id)
        return $handle
    }
}
function Send-Shortcut([bool]$Minimize) {
    # Establish both preconditions before sending exactly one global shortcut.
    $focusAttempt = @{ clicked = $false }
    [void](Wait-For 'test form in front and minimized app' {
        if (![SummonDesktop]::IsIconic($main)) {
            if ($Minimize) { [void][SummonDesktop]::ShowWindowAsync($main, 6) }
            return $false
        }
        if ([SummonDesktop]::GetForegroundWindow() -ne $other.Handle) {
            if (!$focusAttempt.clicked) {
                $other.BringToFront()
                $other.Activate()
                [void][SummonDesktop]::SetForegroundWindow($other.Handle)
                [Windows.Forms.Application]::DoEvents()
                if ([SummonDesktop]::GetForegroundWindow() -ne $other.Handle) {
                    [SummonDesktop]::FocusForm($other.Handle)
                    $focusAttempt.clicked = $true
                }
            }
            return $false
        }
        Start-Sleep -Milliseconds 150
        [Windows.Forms.Application]::DoEvents()
        [SummonDesktop]::GetForegroundWindow() -eq $other.Handle -and [SummonDesktop]::IsIconic($main)
    })
    [SummonDesktop]::Summon($other.Handle, $PID)
}
function Open-Prompt([string]$Expected = '', [bool]$Minimize = $true) {
    Send-Shortcut $Minimize
    return Wait-For 'focused floating prompt' {
        $window = Get-Prompt
        if ($window -and [SummonDesktop]::GetForegroundWindow() -eq $window -and (Find-Edit $window $Expected $true)) {
            return $window
        }
    }
}
function Write-Note([IntPtr]$Window) {
    $field = Wait-For 'blank note' { Find-Edit $Window '' $true }
    Send-To $Window $field 'Cedar'
    Send-To $Window $field '+{ENTER}'
    Send-To $Window $field 'Birch'
    return Wait-For 'exact multiline note' { Find-Edit $Window $note $true }
}

function Assert-Chat([string]$Digest) {
    $logs = @(Get-ChildItem -LiteralPath $chats -Filter '*.jsonl' -Force)
    $folders = @(Get-ChildItem -LiteralPath $chats -Filter '*.files' -Force)
    $files = @(Get-ChildItem -LiteralPath $folder -Force)
    if ($logs.Count -ne 1 -or $logs[0].FullName -ne $journal -or
        $folders.Count -ne 1 -or $folders[0].FullName -ne $folder -or
        $files.Count -ne 1 -or $files[0].FullName -ne $png -or (Get-TrialHash $png) -ne $Digest) {
        throw 'The original chat or attachment changed.'
    }
    foreach ($line in [IO.File]::ReadAllLines($journal)) {
        if (!$line.Trim()) { continue }
        $row = $line | ConvertFrom-Json
        if ($row.kind -cne 'system' -or $row.conversation -cne $id) { throw 'A message entered chat.' }
    }
}

function Add-Picture {
    if ([SummonDesktop]::CountClipboardFormats() -ne 0 -or (Test-Path -LiteralPath $folder)) {
        throw 'Expected a fresh clipboard and chat.'
    }
    $picture = [Drawing.Bitmap]::new(38,25)
    $paint = [Drawing.Graphics]::FromImage($picture)
    try { $paint.Clear([Drawing.Color]::FromArgb(34,153,85)) } finally { $paint.Dispose() }
    try {
        [Windows.Forms.Clipboard]::SetImage($picture)
        $sequence = [SummonDesktop]::GetClipboardSequenceNumber()
        try {
            Open-Control 'Attach clipboard image'
            [void](Wait-For 'unsent PNG' { Find-Control $remove })
        } finally {
            if ([SummonDesktop]::GetClipboardSequenceNumber() -eq $sequence) { [Windows.Forms.Clipboard]::Clear() }
        }
    } finally { $picture.Dispose() }
    $files = @(Get-ChildItem -LiteralPath $folder -Force)
    if ($files.Count -ne 1 -or $files[0].Name -cnotmatch '^[0-9a-f]{8}-clipboard-1\.png$') {
        throw 'Expected one synthetic attachment.'
    }
    $file = $files[0].FullName
    $saved = [Drawing.Bitmap]::new($file)
    try {
        if ($saved.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid -or
            $saved.Width -ne 38 -or $saved.Height -ne 25 -or
            $saved.GetPixel(10,8).ToArgb() -ne [Drawing.Color]::FromArgb(34,153,85).ToArgb()) {
            throw 'Unexpected synthetic PNG.'
        }
    } finally { $saved.Dispose() }
    return $file
}

$base = Join-Path $env:RUNNER_TEMP ('consilium-summon-' + [guid]::NewGuid())
$profileDir = Join-Path $base 'profile'
$chats = Join-Path $profileDir 'conversations'
$id = [guid]::NewGuid().ToString()
$journal = Join-Path $chats "$id.jsonl"
$folder = Join-Path $chats "$id.files"
$settings = Join-Path $profileDir 'council.json'
[void](New-Item -ItemType Directory -Path $base)
[void][IO.Directory]::CreateDirectory($chats)
$now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$meta = @{ id=$id; title='Quick summon fixture'; created=$now; updated=$now }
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

$other = [Windows.Forms.Form]::new()
$other.Text = 'Shortcut focus fixture'
$other.StartPosition = 'Manual'
$other.SetBounds(16,16,210,115)
$other.TopMost = $true
$remove = 'Remove clipboard-1.png'
$draft = 'Alder draft'
$note = 'Cedar' + [char]10 + 'Birch'
$app = $null
$passed = $false
try {
    $other.Show()
    $app = [Diagnostics.Process]::Start($start)
    $main = Wait-For 'original main window' {
        $app.Refresh()
        if ($app.MainWindowTitle -ceq 'Consilium' -and $app.MainWindowHandle -ne [IntPtr]::Zero) {
            return $app.MainWindowHandle
        }
    } 60
    [void](Wait-For 'installed composer' { Find-Control 'Attach clipboard image' } 90)
    [void][SummonDesktop]::SetForegroundWindow($main)
    [void](Focus-Control 'Attach clipboard image')
    Write-Output 'The installed app is focused on the clipboard button before default summon.'
    Send-Shortcut $true
    $composer = Wait-For 'default shortcut restored and focused the composer' {
        if ([SummonDesktop]::GetForegroundWindow() -eq $main -and ![SummonDesktop]::IsIconic($main)) {
            Find-Edit $main '' $true
        }
    }
    if (Get-Prompt) { throw 'Unexpected floating window by default.' }
    Send-To $main $composer $draft
    [void](Wait-For 'typed original draft' { Find-Edit $main $draft $true })
    Write-Output 'Default Ctrl+Alt+Space restored the minimized window and focused the composer.'

    $png = Add-Picture
    $digest = Get-TrialHash $png
    Assert-Chat $digest
    Open-Control 'Settings'
    Open-Control 'App and updates'
    $preferenceName = 'Use a floating prompt for quick summon'
    $check = Wait-For 'floating preference' { Find-Control $preferenceName ([Windows.Automation.ControlType]::CheckBox) }
    $toggle = $check.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
    if ($toggle.Current.ToggleState -ne [Windows.Automation.ToggleState]::Off) { throw 'Expected default shortcut.' }
    $toggle.Toggle()
    [void](Wait-For 'floating preference enabled' { $toggle.Current.ToggleState -eq [Windows.Automation.ToggleState]::On })
    $check.SetFocus()
    [void](Wait-For 'Settings focus' { $check.Current.HasKeyboardFocus })
    Send-To $main $check '{ESC}'
    [void](Wait-For 'return to draft after Settings' {
        !(Find-Control 'App and updates') -and (Find-Edit $main $draft $false) -and (Find-Control $remove)
    })
    Write-Output 'Enabled the floating prompt in Settings with the original draft and PNG intact.'

    $first = Open-Prompt
    [void](Write-Note $first)
    $second = Open-Prompt $note $false
    if ($second -ne $first) { throw 'Re-summon replaced the editor.' }
    $editor = Find-Edit $first $note $true
    Send-To $first $editor '{ESC}'
    [void](Wait-For 'floating prompt dismissed' { !(Get-Prompt) })
    [void][SummonDesktop]::ShowWindowAsync($main, 9)
    [void][SummonDesktop]::SetForegroundWindow($main)
    [void](Wait-For 'original draft after Escape' {
        ![SummonDesktop]::IsIconic($main) -and (Find-Edit $main $draft $false) -and (Find-Control $remove)
    })
    Assert-Chat $digest
    Write-Output 'Re-summon kept the same multiline note. Escape preserved the unsent draft.'

    foreach ($hold in @($true,$false)) {
        $prompt = Open-Prompt
        $editor = Write-Note $prompt
        if ($hold) {
            if (!$editor.Current.HasKeyboardFocus) { throw 'Unfocused editor before hold.' }
            $repeats = [SummonDesktop]::HoldReturn($prompt,$app.Id)
            if ($repeats -lt 2) { throw 'Missing repeated Enter keydowns.' }
        } else {
            Send-To $prompt $editor '{ENTER}'
        }
        $draft = $draft + [char]10 + [char]10 + $note
        [void](Wait-For 'exact appended draft and restored main window' {
            !(Get-Prompt) -and [SummonDesktop]::GetForegroundWindow() -eq $main -and
                (Find-Edit $main $draft $false) -and (Find-Control $remove)
        })
        Assert-Chat $digest
        if ($hold) { Write-Output "Held Enter for at least 2.4 s with $repeats repeats. Added one note on release." }
        else { Write-Output 'A new identical note added a second copy.' }
    }

    $final = Open-Prompt
    [SummonDesktop]::RequireFocus($final,$app.Id)
    [SummonDesktop]::Close($main,$app.Id)
    if (!$app.WaitForExit(20000) -or $app.ExitCode -ne 0 -or (Get-Prompt)) { throw 'Unexpected shutdown.' }
    Assert-Chat $digest
    $saved = [IO.File]::ReadAllText($settings) | ConvertFrom-Json
    if ($saved.members.Count -or $saved.local_joined.Count -or $saved.auto_install_updates -ne $false -or
        $saved.auto_run_commands -ne $false) { throw 'Unexpected Council settings.' }
    Write-Output 'Normal exit closed the open prompt. The original PNG and system-only journal remain.'
    $passed = $true
} finally {
    $other.Dispose()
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
Write-Output "Quit closed the open prompt. Zero chat messages. Unchanged 38 x 25 PNG SHA256 $digest."
