param(
    [Parameter(Mandatory)][ValidateSet('low-memory','local-fallback','local-fallback-restart','clipboard-image')][string]$Case,
    [Parameter(Mandatory)][int]$CandidatePid,
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Profile,
    [Parameter(Mandatory)][string]$Marker,
    [Parameter(Mandatory)][string]$Evidence
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Native UI Automation requires the disposable hosted Windows runner.'
}
$roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'Unexpected shared Signal configuration.'
}
$candidate = Get-Process -Id $CandidatePid
if ($candidate.Path -ne $Exe) { throw 'The candidate process executable does not match.' }

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CandidateUiInput {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
}
'@

function Wait-For([scriptblock]$Read, [string]$Description, [int]$Seconds = 25) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            # React can replace a button while a new snapshot is being published.
        }
        Start-Sleep -Milliseconds 150
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Description."
}

$window = Wait-For {
    $candidate.Refresh()
    if ($candidate.HasExited) { throw 'Candidate exited before native UI Automation attached.' }
    if ($candidate.MainWindowHandle -ne [IntPtr]::Zero -and $candidate.MainWindowTitle -eq 'Consilium') {
        return $candidate.MainWindowHandle
    }
} 'candidate main window' 60

function Root {
    $candidate.Refresh()
    if ($candidate.HasExited -or $candidate.MainWindowHandle -ne $window) {
        throw 'The original candidate window is gone.'
    }
    [Windows.Automation.AutomationElement]::FromHandle($window)
}

function Find-Name([string]$Name, $ScopeRoot = $null, $Type = $null) {
    if ($null -eq $ScopeRoot) { $ScopeRoot = Root }
    # Netrunner displays many labels with text-transform: uppercase, and Chromium
    # exposes that displayed casing in some UIA names.
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name,
        [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    if ($null -ne $Type) {
        $typeCondition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
        $condition = [Windows.Automation.AndCondition]::new([Windows.Automation.Condition[]]@($condition, $typeCondition))
    }
    $ScopeRoot.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
}

function Find-Button([string]$Name, $ScopeRoot = $null) {
    Find-Name $Name $ScopeRoot ([Windows.Automation.ControlType]::Button)
}

function Find-Dialog([string]$Name) {
    foreach ($type in @([Windows.Automation.ControlType]::Window, [Windows.Automation.ControlType]::Pane, [Windows.Automation.ControlType]::Group)) {
        $dialog = Find-Name $Name $null $type
        if ($dialog) { return $dialog }
    }
}

function Focus-Name {
    $element = [Windows.Automation.AutomationElement]::FocusedElement
    if ($element) { return $element.Current.Name }
}

function Ensure-Foreground {
    if ([CandidateUiInput]::GetForegroundWindow() -ne $window) {
        [void][CandidateUiInput]::ShowWindowAsync($window, 9)
        [void][CandidateUiInput]::SetForegroundWindow($window)
        if ([CandidateUiInput]::GetForegroundWindow() -ne $window) {
            $shell = New-Object -ComObject WScript.Shell
            [void]$shell.AppActivate($CandidatePid)
        }
    }
    [void](Wait-For { [CandidateUiInput]::GetForegroundWindow() -eq $window } 'candidate foreground window' 5)
}

function Send-Key([string]$Key) {
    Ensure-Foreground
    [Windows.Forms.SendKeys]::SendWait($Key)
}

function Activate-Element($Button) {
    $name = $Button.Current.Name
    Ensure-Foreground
    $Button.SetFocus()
    [void](Wait-For { (Focus-Name) -ceq $name } "focus on $name" 5)
    Send-Key '{ENTER}'
}

function Activate-Button([string]$Name) {
    $button = Wait-For {
        $element = Find-Button $Name
        if ($element -and $element.Current.IsEnabled) { return $element }
    } "button $Name" 90
    Activate-Element $button
}

function Activate-AddAiChoice {
    $button = Wait-For {
        $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
        foreach ($element in (Root).FindAll([Windows.Automation.TreeScope]::Descendants, $condition)) {
            if ($element.Current.IsEnabled -and $element.Current.Name -match '^Add an AI(\s+Set up a provider|$)') {
                return $element
            }
        }
    } 'Add an AI choice'
    Activate-Element $button
}

function Assert-NoLauncher {
    if (Test-Path -LiteralPath $Marker) { throw 'The inert fixture launcher ran during dismissal.' }
}

function Warning-Report {
    $heading = 'Start Memory fixture with low memory?'
    [void](Wait-For {
        $dialog = Find-Dialog $heading
        $dialog -and (Find-Button 'Cancel' $dialog) -and (Find-Button 'Start anyway' $dialog)
    } 'native memory warning')
    $pattern = 'needs about ([\d.]+) GB of free memory and ([\d.]+) GB is free'
    $text = Wait-For {
        $dialog = Find-Dialog $heading
        if (!$dialog) { return }
        $all = $dialog.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
        $pieces = @($dialog.Current.HelpText)
        foreach ($item in $all) {
            foreach ($value in @($item.Current.Name, $item.Current.HelpText)) {
                if ($value -match $pattern) { return $value }
                if ($value) { $pieces += $value }
            }
        }
        $combined = ($pieces -join ' ') -replace '\s+', ' '
        if ($combined -match $pattern) { return $combined }
    } 'native warning memory figures'
    $match = [regex]::Match($text, $pattern, [Text.RegularExpressions.RegexOptions]::IgnoreCase)
    $culture = [Globalization.CultureInfo]::InvariantCulture
    $need = [double]::Parse($match.Groups[1].Value, $culture)
    $free = [double]::Parse($match.Groups[2].Value, $culture)
    if ($need -le $free) { throw 'The report did not show a real memory shortfall.' }
    [void](Wait-For { (Focus-Name) -eq 'Cancel' } 'Cancel initial focus')
    @{ needGB = $need; availableGB = $free }
}

function Dismissed-Warning {
    [void](Wait-For {
        $parent = Find-Dialog 'Add an AI'
        if (!$parent) { return }
        $power = Find-Button 'Turn On Memory fixture' $parent
        !(Find-Dialog 'Start Memory fixture with low memory?') -and
            $power -and $power.Current.IsEnabled -and
            (Focus-Name) -eq 'Turn On Memory fixture'
    } 'parent Add AI dialog retained and offline power button refocused')
    Assert-NoLauncher
}

function Click-Backdrop {
    Ensure-Foreground
    # The modal covers the WebView client. Its warning heading and actions are centred.
    # Click a client corner outside all three actual accessible controls.
    $rect = New-Object CandidateUiInput+Rect
    $origin = New-Object CandidateUiInput+Point
    if (![CandidateUiInput]::GetClientRect($window, [ref]$rect) -or
        ![CandidateUiInput]::ClientToScreen($window, [ref]$origin)) { throw 'Cannot locate candidate client area.' }
    $targets = @((Find-Name 'Start Memory fixture with low memory?'), (Find-Button 'Cancel'), (Find-Button 'Start anyway'))
    $point = @(($origin.X + 8), ($origin.Y + 8))
    foreach ($target in $targets) {
        if (!$target -or $target.Current.BoundingRectangle.Contains([double]$point[0], [double]$point[1])) {
            throw 'Could not find a client corner outside the memory warning.'
        }
    }
    if (![CandidateUiInput]::SetCursorPos($point[0], $point[1])) { throw 'Could not position native mouse.' }
    [CandidateUiInput]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [CandidateUiInput]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}

function Test-ClipboardImage {
    Add-Type -AssemblyName System.Drawing
    $chats = Join-Path $Profile 'conversations'
    $remove = 'Remove clipboard-1.png'
    [void](Wait-For {
        $button = Find-Button 'Attach clipboard image'
        $button -and $button.Current.IsEnabled
    } 'clipboard button in the installed composer' 90)
    if ((Find-Button $remove) -or @(Get-ChildItem -LiteralPath $chats -Filter '*.files' -Directory).Count) {
        throw 'Unexpected attachment before the clipboard trial.'
    }

    # An off-centre patch on an odd-sized bitmap catches flipped rows and red/blue swaps.
    $bitmap = [Drawing.Bitmap]::new(41, 31)
    $blue = [Drawing.Color]::FromArgb(34, 85, 170)
    $red = [Drawing.Color]::FromArgb(219, 77, 28)
    try {
        for ($y = 0; $y -lt 31; $y++) {
            for ($x = 0; $x -lt 41; $x++) {
                $pixel = if ($x -lt 11 -and $y -lt 7) { $red } else { $blue }
                $bitmap.SetPixel($x, $y, $pixel)
            }
        }
        $mode = $env:CONSILIUM_DELAYED_CLIPBOARD
        if ($mode) {
            if ($mode -notin @('control','candidate')) { throw 'Unknown delayed clipboard test.' }
            Add-Type -Path (Join-Path $PSScriptRoot 'windows-delayed-clipboard.cs') -ReferencedAssemblies 'System.dll','System.Windows.Forms.dll','System.Drawing.dll'
            $stream = [IO.MemoryStream]::new()
            try {
                # The fixed build must reject a picture that differs from the accepted retry.
                if ($mode -eq 'candidate') { $bitmap.SetPixel(0, 0, [Drawing.Color]::Lime) }
                $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
                $bitmap.SetPixel(0, 0, $red)
                $owner = [DelayedClipboard]::new($stream.ToArray())
            } finally { $stream.Dispose() }
            try {
                $owner.CheckIdle()
                Activate-Button 'Attach clipboard image'
                $owner.WaitForRequest()
                $cancelButton = Wait-For {
                    $control = Find-Button 'Cancel clipboard attachment'
                    if ($control -and $control.Current.IsEnabled) { $control }
                } 'native pending image cancellation' 8
                Activate-Element $cancelButton
                [void](Wait-For {
                    $attach = Find-Button 'Attach clipboard image'
                    $attach -and $attach.Current.IsEnabled -and !(Find-Button 'Cancel clipboard attachment')
                } 'native cancellation before rendering' 6)
                $owner.ConfirmCancelled()
                $delay = $owner.DelayMilliseconds
                if ($delay -lt 2000 -or $delay -gt 25000) { throw 'Unexpected delayed image timing.' }
                Start-Sleep -Milliseconds 3000
                if (Find-Button $remove) { throw 'Cancelled image appeared in the draft.' }
                $late = @(Get-ChildItem -LiteralPath $chats -File -Recurse -Filter '*.png').Count
                $expected = if ($mode -eq 'candidate') { 0 } else { 1 }
                if ($late -ne $expected) { throw "Expected $expected delayed files and found $late." }
                Write-Host "Native $mode cancellation verified before the reply at $delay ms. Late PNGs: $late."
            } finally { $owner.Dispose() }
        }
        if ($mode -ne 'control') {
            [Windows.Forms.Clipboard]::SetImage($bitmap)
            try {
                Activate-Button 'Attach clipboard image'
                [void](Wait-For { Find-Button $remove } 'pending clipboard-1.png in the draft')
            } finally {
                [Windows.Forms.Clipboard]::Clear()
            }
        }
        $files = @(Get-ChildItem -LiteralPath $chats -File -Recurse -Filter '*-clipboard-1.png')
        if ($files.Count -ne 1) { throw 'Expected a single saved clipboard PNG.' }
        # Decode and hash the same bytes. Windows PowerShell can inherit a module
        # path without Get-FileHash when launched from a PowerShell Core job.
        $bytes = [IO.File]::ReadAllBytes($files[0].FullName)
        $stream = [IO.MemoryStream]::new($bytes, $false)
        $saved = $null
        try {
            $saved = [Drawing.Bitmap]::new($stream)
            if ($saved.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid -or
                $saved.Width -ne $bitmap.Width -or $saved.Height -ne $bitmap.Height) {
                throw 'Unexpected attachment format or dimensions.'
            }
            $count = 0
            for ($y = 0; $y -lt $saved.Height; $y++) {
                for ($x = 0; $x -lt $saved.Width; $x++) {
                    if ($saved.GetPixel($x, $y).ToArgb() -ne $bitmap.GetPixel($x, $y).ToArgb()) {
                        throw "Wrong RGBA pixel at $x,$y."
                    }
                    $count++
                }
            }
            $sha = [Security.Cryptography.SHA256]::Create()
            try {
                $hash = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').ToLowerInvariant()
            } finally {
                $sha.Dispose()
            }
            $proof = @{ draft_shown = ($mode -ne 'control'); png_sha256 = $hash; width = $saved.Width; height = $saved.Height; pixels_checked = $count }
            if ($mode) {
                $proof += @{ cancellation_before_reply = $true; delay_ms = $delay; late_files = $late; late_draft = $false; phase = $mode }
            }
            return $proof
        } finally {
            if ($saved) { $saved.Dispose() }
            $stream.Dispose()
        }
    } finally {
        $bitmap.Dispose()
    }
}

function Run-LowMemory {
    Activate-Button 'Add an AI or device'
    Activate-AddAiChoice
    $results = @()
    foreach ($method in @('Escape', 'Cancel', 'backdrop')) {
        Activate-Button 'Turn On Memory fixture'
        $report = Warning-Report
        if ($method -eq 'Escape') {
            foreach ($key in @('{TAB}', '{TAB}', '+{TAB}', '+{TAB}')) {
                $expected = if ((Focus-Name) -eq 'Cancel') { 'Start anyway' } else { 'Cancel' }
                Send-Key $key
                [void](Wait-For { (Focus-Name) -eq $expected } "Tab focus on $expected")
            }
            Send-Key '{ESC}'
        } elseif ($method -eq 'Cancel') {
            Activate-Button 'Cancel'
        } else {
            Click-Backdrop
        }
        Dismissed-Warning
        $report.method = $method
        $results += $report
    }
    Send-Key '{ESC}'
    [void](Wait-For { !(Find-Name 'Add an AI') -and (Focus-Name) -eq 'Add an AI or device' } 'Add AI dialog dismissed and opener refocused')
    $results
}

function Toggle-State($Button, [string]$Name) {
    $pattern = $null
    if ($Button.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
        return $pattern.Current.ToggleState -eq [Windows.Automation.ToggleState]::On
    }
    # Chromium versions that expose aria-pressed as an ordinary button may instead
    # provide the changing title as its accessible description.
    if ($Button.Current.HelpText -eq "Clear $Name as favorite") { return $true }
    if ($Button.Current.HelpText -eq "Make $Name your favorite") { return $false }
    throw 'The native favorite control does not expose its pressed state.'
}

function Read-LocalRows {
    $dialog = Find-Dialog 'Local AIs'
    if (!$dialog) { return }
    $list = Find-Name 'Local AI backup order' $dialog
    if (!$list) { $list = $dialog }
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::ListItem)
    $rows = $list.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
    if ($rows.Count -ne 3) { return }
    foreach ($row in $rows) {
        $names = @($row.Current.Name)
        foreach ($element in $row.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)) {
            if ($element.Current.Name) { $names += $element.Current.Name }
        }
        $name = @('Fixture coder','Fixture backup one','Fixture backup two') | Where-Object { Find-Button "Favorite $_" $row }
        $rankMatch = [regex]::Match(($names -join ' '), 'Backup position\s*(\d+)', [Text.RegularExpressions.RegexOptions]::IgnoreCase)
        if (@($name).Count -ne 1 -or !$rankMatch.Success -or
            !(Find-Name 'Off' $row)) { return }
        $rank = [int]$rankMatch.Groups[1].Value
        $favorite = Find-Button "Favorite $name" $row
        if (!$favorite) { return }
        [pscustomobject]@{ name = [string]$name; rank = $rank; favorite = (Toggle-State $favorite $name); state = 'Off' }
    }
}

function Expect-LocalRows([string[]]$Names, [string]$Favorite = '') {
    $rows = Wait-For {
        $actual = @(Read-LocalRows)
        if ($actual.Count -ne $Names.Count) { return }
        for ($i = 0; $i -lt $Names.Count; $i++) {
            if ($actual[$i].name -cne $Names[$i] -or $actual[$i].rank -ne ($i + 1) -or
                $actual[$i].favorite -ne ($Names[$i] -ceq $Favorite)) { return }
        }
        return ,$actual
    } 'numbered local AI rows, favorite state, and offline status' 40
    $rows
}

function Assert-Saved([string]$Favorite, [string[]]$Order) {
    $saved = Get-Content -LiteralPath (Join-Path $Profile 'council.json') -Raw | ConvertFrom-Json
    if ([string]$saved.local_ai_favorite -cne $Favorite -or
        (@($saved.local_ai_fallback_order) -join '|') -cne ($Order -join '|')) {
        throw 'The saved local AI favorite or order differs from the displayed rows.'
    }
}

function Close-LocalPreferences {
    Activate-Button 'Done'
    [void](Wait-For { !(Find-Dialog 'Local AIs') -and (Focus-Name) -eq 'Local AIs' } 'Local AIs control refocused')
}

function Run-Fallback {
    $favoriteName = 'Fixture backup two'
    $favoriteId = 'fixturebackuptwo'
    $order = @('fixturebackuptwo','fixturebackupone','fixturecoder')
    $orderNames = @('Fixture backup two','Fixture backup one','Fixture coder')
    Activate-Button 'Local AIs'
    if ($Case -eq 'local-fallback-restart') {
        $restarted = @(Expect-LocalRows $orderNames $favoriteName)
        Assert-Saved $favoriteId $order
        Close-LocalPreferences
        return @{ restarted = $restarted }
    }
    $initial = @(Expect-LocalRows @('Fixture coder','Fixture backup one','Fixture backup two'))
    Assert-Saved '' @()
    Activate-Button 'Favorite Fixture backup two'
    $starred = @(Expect-LocalRows @('Fixture backup two','Fixture coder','Fixture backup one') $favoriteName)
    Assert-Saved $favoriteId @()
    Activate-Button 'Move Fixture backup one up'
    $reordered = @(Expect-LocalRows $orderNames $favoriteName)
    Assert-Saved $favoriteId $order
    Close-LocalPreferences
    Activate-Button 'Local AIs'
    $reopened = @(Expect-LocalRows $orderNames $favoriteName)
    Assert-Saved $favoriteId $order
    Close-LocalPreferences
    @{ initial = $initial; starred = $starred; reordered = $reordered; reopened = $reopened }
}

try {
    Ensure-Foreground
    $results = switch ($Case) {
        'clipboard-image' { Test-ClipboardImage }
        'low-memory' { @{ warnings = @(Run-LowMemory) } }
        default { Run-Fallback }
    }
    $results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Evidence -Encoding utf8
    Write-Output "PASS: native Windows UI Automation $Case"
} catch {
    # The fixture has only synthetic data. A short inventory of accessible control types and
    # names helps diagnose browser accessibility differences without printing configuration.
    try {
        Write-Host ("Native focused control: {0}" -f (Focus-Name))
        $inventory = (Root).FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
        foreach ($item in $inventory) {
            $current = $item.Current
            if ($current.Name -match 'fixture|clipboard|backup position|local ai|add an ai|start anyway|cancel|off$|done|low memory' -or
                $current.ControlType -eq [Windows.Automation.ControlType]::Window) {
                Write-Host ("UIA {0}: {1}" -f $current.ControlType.ProgrammaticName, $current.Name)
            }
        }
    } catch {}
    throw
}
