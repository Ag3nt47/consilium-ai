param(
    [Parameter(Mandatory)][ValidateSet('low-memory','local-fallback','local-fallback-restart','process-inventory')][string]$Case,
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

function Get-ProcessDialog {
    Find-Dialog 'Processes on this computer'
}

function Find-ProcessGrid {
    $dialog = Get-ProcessDialog
    if (!$dialog) { return }
    $table = Find-Name 'Local process inventory' $dialog
    if (!$table) { return }
    $grid = $null
    if (!$table.TryGetCurrentPattern([Windows.Automation.GridPattern]::Pattern, [ref]$grid)) {
        throw 'Local process table does not expose its native grid pattern.'
    }
    if ($grid.Current.ColumnCount -ne 10) { throw 'Unexpected process inventory column count.' }
    $grid
}

function Cell-Text($Grid, [int]$Row, [int]$Column) {
    $cell = $Grid.GetItem($Row, $Column)
    if (!$cell) { return '' }
    if ($cell.Current.Name) { return $cell.Current.Name.Trim() }
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Text)
    $names = foreach ($text in $cell.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)) { $text.Current.Name }
    ($names -join ' ').Trim()
}

function Read-ProcessPids($Grid) {
    $count = $Grid.Current.RowCount
    for ($i = 0; $i -lt $count; $i++) {
        $pidText = Cell-Text $Grid $i 1
        if ($pidText -match '^\d+$') { [long]$pidText }
    }
}

function Read-OwnProcessRow {
    $grid = Find-ProcessGrid
    if (!$grid) { return }
    $count = $grid.Current.RowCount
    for ($i = 0; $i -lt $count; $i++) {
        if ((Cell-Text $grid $i 1) -eq [string]$CandidatePid) {
            return [pscustomobject]@{
                name = Cell-Text $grid $i 0
                cpu = Cell-Text $grid $i 3
                average = Cell-Text $grid $i 4
                memory = Cell-Text $grid $i 5
                read_rate = Cell-Text $grid $i 6
                write_rate = Cell-Text $grid $i 7
                started = Cell-Text $grid $i 9
            }
        }
    }
}

function Find-ProcessText([string]$Pattern) {
    $dialog = Get-ProcessDialog
    if (!$dialog) { return }
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Text)
    foreach ($text in $dialog.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)) {
        if ($text.Current.Name -match $Pattern) { return $text.Current.Name }
    }
}

function Read-ProcessCount {
    $pattern = '(\d+) of (\d+) processes'
    $text = Find-ProcessText $pattern
    if (!$text) { return }
    $match = [regex]::Match($text, $pattern, [Text.RegularExpressions.RegexOptions]::IgnoreCase)
    [pscustomobject]@{ filtered = [int]$match.Groups[1].Value; total = [int]$match.Groups[2].Value }
}

function Set-ProcessSearch([string]$Value) {
    $dialog = Get-ProcessDialog
    $search = Find-Name 'Search processes' $dialog ([Windows.Automation.ControlType]::Edit)
    if (!$search) { throw 'Process search input is unavailable.' }
    Ensure-Foreground
    $search.SetFocus()
    [void](Wait-For { (Focus-Name) -eq 'Search processes' } 'process search focused')
    Send-Key '^a'
    if ($Value) { Send-Key $Value } else { Send-Key '{BACKSPACE}' }
}

function Assert-PidOrder([bool]$Ascending) {
    [void](Wait-For {
        $grid = Find-ProcessGrid
        $count = Read-ProcessCount
        if (!$grid -or !$count -or $count.filtered -ne $count.total) { return }
        $pids = @(Read-ProcessPids $grid)
        if ($pids.Count -lt 2 -or $pids.Count -ne $count.total) { return }
        for ($i = 1; $i -lt $pids.Count; $i++) {
            if (($Ascending -and $pids[$i] -lt $pids[$i-1]) -or
                (!$Ascending -and $pids[$i] -gt $pids[$i-1])) { return }
        }
        return $true
    } 'unfiltered native table in requested PID order' 40)
}

function Run-ProcessInventory {
    Activate-Button 'System Status'
    Activate-Button 'Processes'
    [void](Wait-For { (Get-ProcessDialog) -and (Find-ProcessGrid) } 'read-only local process table' 90)
    [void](Wait-For { (Focus-Name) -eq 'Search processes' } 'initial process search focus')
    $columns = @('Process','PID','Parent PID','CPU','CPU avg.','Memory','Read/s','Write/s','Status','Started')
    $dialog = Get-ProcessDialog
    foreach ($column in $columns) {
        if (!(Find-Button $column $dialog)) { throw "Missing sortable process column $column." }
    }
    $buttonCondition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
    foreach ($button in $dialog.FindAll([Windows.Automation.TreeScope]::Descendants, $buttonCondition)) {
        if ($button.Current.Name -match '^(Allow|Stop|Block|Undo|Kill|Terminate)(\s|$)') {
            throw 'The read-only process view exposed a process action.'
        }
    }
    [void](Wait-For { Find-ProcessText 'Windows reports all process I/O' } 'Windows all-I/O explanation')
    [void](Wait-For {
        $legend = Find-ProcessText 'A dash means'
        if ($legend -match 'comparable|not reported|unavailable') { return $legend }
    } 'unknown measurement explanation')
    [void](Wait-For { Find-ProcessText '\d+(\.\d+)?s interval' } 'observed process sample interval')

    Set-ProcessSearch ([string]$CandidatePid)
    $filtered = Wait-For {
        $count = Read-ProcessCount
        if ($count -and $count.filtered -gt 0 -and $count.filtered -lt $count.total -and (Read-OwnProcessRow)) {
            return $count
        }
    } 'filter matching the actual candidate PID'
    $initial = Read-OwnProcessRow
    if (!$initial -or $initial.name -notmatch '^consilium(\.exe)?$') { throw 'The filtered row is not the tested Consilium process.' }
    $dash = [string][char]0x2014
    $percent = '^\d+(\.\d+)?%$'
    $cpuReported = $false
    $averageReported = $false
    $own = $initial
    $observation = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $row = Read-OwnProcessRow
            if ($row) {
                $own = $row
                if (($row.cpu -ne $dash -and $row.cpu -notmatch $percent) -or
                    ($row.average -ne $dash -and $row.average -notmatch $percent)) {
                    throw 'The observed CPU columns must contain a percentage or unavailable measurement.'
                }
                $cpuReported = $cpuReported -or ($row.cpu -match $percent)
                $averageReported = $averageReported -or ($row.average -match $percent)
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            # A live table sample can replace an accessible row between observations.
        }
        if ($cpuReported -and $averageReported) { break }
        Start-Sleep -Milliseconds 750
    } while ($observation.Elapsed.TotalSeconds -lt 60)
    $bytes = '^\d+(\.\d+)? (B|KiB|MiB|GiB|TiB)$'
    $rate = '^(' + $dash + '|\d+(\.\d+)? (B|KiB|MiB|GiB|TiB)/s)$'
    if ($own.memory -notmatch $bytes -or $own.read_rate -notmatch $rate -or $own.write_rate -notmatch $rate -or
        !$own.started -or $own.started -eq $dash) { throw 'The candidate resource columns have unexpected units or identity.' }
    if ($initial.average -ne $dash -and $initial.average -notmatch '^\d+(\.\d+)?%$') {
        throw 'Unexpected unavailable/average CPU presentation.'
    }

    Set-ProcessSearch ''
    Activate-Button 'PID'
    Assert-PidOrder $true
    Activate-Button 'PID'
    Assert-PidOrder $false
    Activate-Button 'Back to System Status'
    [void](Wait-For { !(Get-ProcessDialog) -and (Find-Dialog 'System Status') -and (Focus-Name) -eq 'Processes' } 'System Status overview and Processes focus')
    Activate-Button 'Close'
    [void](Wait-For { !(Find-Dialog 'System Status') -and (Focus-Name) -eq 'System Status' } 'System Status sidebar focus')
    # Keep the receipt restricted to this candidate and aggregate counts, not host process names or PIDs.
    @{
        own_pid = $CandidatePid; own_process_present = $true; observed_total = $filtered.total
        filtered_count = $filtered.filtered; columns = $columns; io_scope = 'all_io'
        interval_reported = $true; memory_reported = $true; start_reported = $true
        cpu_reported = $cpuReported; recent_cpu_reported = $averageReported; initial_average_unavailable = ($initial.average -eq $dash)
        pid_sort_ascending = $true; pid_sort_descending = $true
        back_focus = $true; close_focus = $true; process_actions_present = $false
    }
}

try {
    Ensure-Foreground
    $results = if ($Case -eq 'low-memory') { @{ warnings = @(Run-LowMemory) } }
        elseif ($Case -eq 'process-inventory') { Run-ProcessInventory }
        else { Run-Fallback }
    $results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Evidence -Encoding utf8
    Write-Output "PASS: native Windows UI Automation $Case"
} catch {
    # The fixture has only synthetic data. A short inventory of accessible control types and
    # names helps diagnose browser accessibility differences without printing configuration.
    try {
        if ($Case -eq 'process-inventory') {
            $dialog = Get-ProcessDialog
            Write-Host ("Process view present: {0}" -f [bool]$dialog)
            if ($dialog) {
                $table = Find-Name 'Local process inventory' $dialog
                Write-Host ("Process table present: {0}" -f [bool]$table)
                if ($table) { Write-Host ("Process table control type: {0}" -f $table.Current.ControlType.ProgrammaticName) }
            }
        } else {
        Write-Host ("Native focused control: {0}" -f (Focus-Name))
        $inventory = (Root).FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
        foreach ($item in $inventory) {
            $current = $item.Current
            if ($current.Name -match 'fixture|backup position|local ai|add an ai|start anyway|cancel|off$|done|low memory' -or
                $current.ControlType -eq [Windows.Automation.ControlType]::Window) {
                Write-Host ("UIA {0}: {1}" -f $current.ControlType.ProgrammaticName, $current.Name)
            }
        }
        }
    } catch {}
    throw
}
