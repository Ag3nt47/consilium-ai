param(
    [Parameter(Mandatory)][ValidateSet('Inspect','Open','Probe','Select','Confirm','Dismiss','Cleanup')][string]$Action,
    [Parameter(Mandatory)][int]$CandidatePid,
    [Parameter(Mandatory)][string]$Exe,
    [string]$Reason,
    [string]$TargetLabel,
    [string]$Preview
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Window control acceptance requires a disposable GitHub-hosted Windows runner.'
}
$roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'Unexpected shared Signal configuration.'
}
$candidate = Get-Process -Id $CandidatePid
if ($candidate.Path -ne $Exe) { throw 'Candidate process executable does not match.' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class CandidateControlUi {
    private delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr extra);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr extra);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll", SetLastError=true)] private static extern IntPtr SendMessageTimeout(
        IntPtr hwnd, uint message, UIntPtr wparam, IntPtr lparam, uint flags, uint timeout, out UIntPtr result);
    public static IntPtr[] Windows(int process, string exactTitle) {
        var matches = new List<IntPtr>();
        EnumWindows(delegate(IntPtr hwnd, IntPtr extra) {
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != process || !IsWindowVisible(hwnd)) return true;
            var title = new StringBuilder(256);
            GetWindowText(hwnd, title, title.Capacity);
            if (title.ToString() == exactTitle) matches.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        return matches.ToArray();
    }
    public static uint ReadMessage(IntPtr hwnd, uint message) {
        UIntPtr result;
        if (SendMessageTimeout(hwnd, message, UIntPtr.Zero, IntPtr.Zero, 2, 2000, out result) == IntPtr.Zero)
            throw new InvalidOperationException("The exact fixture dialog stopped responding.");
        return (uint)result.ToUInt64();
    }
}
'@

function Wait-For([scriptblock]$Read, [string]$Description, [int]$Seconds = 30) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [System.Windows.Automation.ElementNotAvailableException] {}
        $candidate.Refresh()
        if ($candidate.HasExited) { throw 'The isolated candidate exited.' }
        Start-Sleep -Milliseconds 150
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Description."
}

function Exact-Window([string]$Title) {
    $matches = @([CandidateControlUi]::Windows($CandidatePid, $Title))
    if ($matches.Count -gt 1) { throw "Ambiguous candidate-owned window: $Title" }
    if ($matches.Count -eq 1) { return $matches[0] }
}

function Main-Root {
    $handle = Exact-Window 'Consilium'
    if ($handle) { return [Windows.Automation.AutomationElement]::FromHandle($handle) }
}

function Dialog-Root {
    $handle = Exact-Window 'Consilium window control'
    if ($handle) { return [Windows.Automation.AutomationElement]::FromHandle($handle) }
}

function Elements($Root, $Type = $null) {
    if (!$Root) { return }
    $condition = [Windows.Automation.Condition]::TrueCondition
    if ($Type) { $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Type) }
    foreach ($item in $Root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)) { $item }
}

function Named($Root, $Type, [string]$Name) {
    $matches = @(Elements $Root $Type | Where-Object { $_.Current.Name -eq $Name -and $_.Current.IsEnabled })
    if ($matches.Count -gt 1) { throw "Ambiguous control in candidate window: $Name" }
    if ($matches.Count -eq 1) { return $matches[0] }
}

function Has-Text($Root, [string]$Text) {
    if (!$Root -or !$Text) { return $false }
    foreach ($item in (Elements $Root)) {
        if ($item.Current.Name -and $item.Current.Name.IndexOf($Text, [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
    }
    return $false
}

function Review-Buttons($Root, [switch]$IncludeOffscreen) {
    foreach ($item in (Elements $Root ([Windows.Automation.ControlType]::Button))) {
        if ($item.Current.IsEnabled -and ($IncludeOffscreen -or !$item.Current.IsOffscreen) -and
            $item.Current.Name -match '^Choose window(?:\u2026|\.\.\.)$') { $item }
    }
}

function Foreground([IntPtr]$Handle) {
    if ([CandidateControlUi]::GetForegroundWindow() -ne $Handle) {
        [void][CandidateControlUi]::ShowWindowAsync($Handle, 9)
        [void][CandidateControlUi]::SetForegroundWindow($Handle)
        if ([CandidateControlUi]::GetForegroundWindow() -ne $Handle) {
            [void](New-Object -ComObject WScript.Shell).AppActivate($CandidatePid)
        }
    }
    [void](Wait-For { [CandidateControlUi]::GetForegroundWindow() -eq $Handle } 'exact candidate window foreground' 8)
}

function Activate($Element, [IntPtr]$Handle) {
    Foreground $Handle
    $Element.SetFocus()
    # This enters only the verified, focused candidate UI button. Do not use global coordinates.
    [void](Wait-For {
        $focused = [Windows.Automation.AutomationElement]::FocusedElement
        $focused -and [Windows.Automation.Automation]::Compare($focused, $Element) -and
            [CandidateControlUi]::GetForegroundWindow() -eq $Handle
    } "focus on exact candidate control" 8)
    [Windows.Forms.SendKeys]::SendWait('{ENTER}')
}

function Assert-DefaultCancel([IntPtr]$Handle) {
    # DM_GETDEFID returns DC_HASDEFID in its high word and the default button ID in its low word.
    $default = [CandidateControlUi]::ReadMessage($Handle, 0x400)
    if (($default -band 0xffff) -ne 2 -or ($default -shr 16) -ne 0x534b) {
        throw 'Native window-control dialog did not designate Cancel as the default.'
    }
}

function Assert-Review($Root, [string]$Button) {
    if (!(Has-Text $Root $Reason) -or !(Has-Text $Root $Preview) -or
        (!((Has-Text $Root 'Synthetic window agent requests') -or (Has-Text $Root 'controlfixture requests'))) -or
        !(Named $Root ([Windows.Automation.ControlType]::Button) 'Cancel')) {
        throw 'Requester, reason/action, or the Cancel choice was missing from the native review.'
    }
    $element = Named $Root ([Windows.Automation.ControlType]::Button) $Button
    if (!$element) { throw "Native review button is missing: $Button" }
    return $element
}

function Radio-Selected($Radio) {
    $pattern = $null
    if ($Radio.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
        return $pattern.Current.IsSelected
    }
    $child = [IntPtr]$Radio.Current.NativeWindowHandle
    if ($child -eq [IntPtr]::Zero) { throw 'The native radio selection cannot be verified.' }
    return [CandidateControlUi]::ReadMessage($child, 0xf0) -eq 1
}

switch ($Action) {
    'Inspect' {
        $root = Wait-For {
            $main = Main-Root
            if (Has-Text $main $Reason) { $main }
        } 'exact synthetic message rendered in the candidate' 90
        @{
            choices = @(Review-Buttons $root).Count
            all_choices = @(Review-Buttons $root -IncludeOffscreen).Count
            dialog = [bool](Dialog-Root)
            auto_run_on = ((Has-Text $root 'Auto-run on') -or (Has-Text $root 'Auto-run / auto-approve on'))
        } | ConvertTo-Json -Compress
    }
    'Open' {
        # Successful actions leave the synthetic app in front. Open the next review from
        # the candidate's actual foreground window, as required by the production adapter.
        $mainHandle = Wait-For { Exact-Window 'Consilium' } 'candidate main window' 90
        Foreground $mainHandle
        $root = Wait-For {
            $main = Main-Root
            if ((Has-Text $main $Reason) -and @(Review-Buttons $main).Count -eq 1) { $main }
        } 'one actionable synthetic message in the candidate' 90
        $button = @(Review-Buttons $root)[0]
        Activate $button $mainHandle
        @{ opened = $true } | ConvertTo-Json -Compress
    }
    'Probe' {
        $dialog = Dialog-Root
        $phase = 'none'
        if ($dialog) {
            if (Named $dialog ([Windows.Automation.ControlType]::Button) 'Allow once') { $phase = 'confirm' }
            elseif (Named $dialog ([Windows.Automation.ControlType]::Button) 'Review selected window') { $phase = 'picker' }
            else { $phase = 'other' }
        }
        @{ phase = $phase } | ConvertTo-Json -Compress
    }
    'Select' {
        $dialog = Wait-For {
            $root = Dialog-Root
            if (Named $root ([Windows.Automation.ControlType]::Button) 'Review selected window') { $root }
        } 'candidate native window picker'
        $handle = Exact-Window 'Consilium window control'
        $button = Assert-Review $dialog 'Review selected window'
        Assert-DefaultCancel $handle
        $radios = @(Elements $dialog ([Windows.Automation.ControlType]::RadioButton))
        $target = @($radios | Where-Object { $_.Current.Name -ceq $TargetLabel })
        if ($target.Count -ne 1) { throw 'Ordinary synthetic target is absent or ambiguous in the native picker.' }
        foreach ($radio in $radios) {
            if (Radio-Selected $radio) {
                throw 'Could not verify that every native window choice starts unselected.'
            }
        }
        Foreground $handle
        $target[0].SetFocus()
        [void](Wait-For {
            [Windows.Automation.Automation]::Compare([Windows.Automation.AutomationElement]::FocusedElement, $target[0]) -and
                [CandidateControlUi]::GetForegroundWindow() -eq $handle
        } 'exact synthetic window radio focus' 8)
        [Windows.Forms.SendKeys]::SendWait(' ')
        [void](Wait-For { Radio-Selected $target[0] } 'explicit synthetic target selection' 5)
        Activate $button $handle
        @{ target_selected = $true; no_default_target = $true; default_cancel = $true } | ConvertTo-Json -Compress
    }
    { $_ -in 'Confirm','Dismiss' } {
        $dialog = Wait-For {
            $root = Dialog-Root
            if (Named $root ([Windows.Automation.ControlType]::Button) 'Allow once') { $root }
        } 'candidate native final approval'
        $handle = Exact-Window 'Consilium window control'
        $allow = Assert-Review $dialog 'Allow once'
        if (!(Has-Text $dialog "Selected window: $TargetLabel")) { throw 'Final approval did not identify the exact synthetic target.' }
        Assert-DefaultCancel $handle
        $button = $allow
        if ($Action -eq 'Dismiss') { $button = Named $dialog ([Windows.Automation.ControlType]::Button) 'Cancel' }
        Activate $button $handle
        @{ reviewed = $true; default_cancel = $true; allowed = ($Action -eq 'Confirm') } | ConvertTo-Json -Compress
    }
    'Cleanup' {
        $dialog = Dialog-Root
        if ($dialog) {
            $cancel = Named $dialog ([Windows.Automation.ControlType]::Button) 'Cancel'
            if ($cancel) { Activate $cancel (Exact-Window 'Consilium window control') }
        }
        @{ done = $true } | ConvertTo-Json -Compress
    }
}
