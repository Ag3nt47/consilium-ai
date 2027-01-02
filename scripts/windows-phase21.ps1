param([Parameter(Mandatory)][string]$Fixture)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This trial requires a disposable hosted Windows runner.'
}
$roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'Unexpected shared messaging configuration.'
}
if ((Split-Path $Fixture -Parent) -ne $env:RUNNER_TEMP -or
    (Split-Path $Fixture -Leaf) -notmatch '^consilium-measure-[A-Za-z0-9]{6}$') {
    throw 'Missing disposable measurement fixture.'
}
$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
$env:CONSILIUM_DATA = Join-Path $Fixture 'profile'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Fixture 'webview'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
$env:WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER = $null
$bench = Join-Path $env:CONSILIUM_DATA 'evals\benchmark.jsonl'
$ratings = Join-Path $env:CONSILIUM_DATA 'ratings.jsonl'
if ((Test-Path -LiteralPath $bench) -or (Test-Path -LiteralPath $ratings)) { throw 'Expected a new profile.' }
$cases = [IO.File]::ReadAllText((Join-Path $Fixture 'inputs.json')) | ConvertFrom-Json
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
$descendants = [Windows.Automation.TreeScope]::Descendants
$buttonType = [Windows.Automation.ControlType]::Button

function Wait-Control([scriptblock]$Read, [string]$Description, [int]$Seconds = 30) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $app.Refresh()
        if ($app.HasExited) { throw 'Consilium exited during the trial.' }
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [Windows.Automation.ElementNotAvailableException] {
            # WebView2 can replace a control on refresh.
        }
        Start-Sleep -Milliseconds 200
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Description."
}

function Window-Root {
    if ($app.MainWindowHandle -ne $window) { throw 'Original window lost.' }
    [Windows.Automation.AutomationElement]::FromHandle($window)
}

function Named-Control($Root, [string]$Name, $Type = $null) {
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name,
        [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    if ($Type) {
        $kind = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
        $condition = [Windows.Automation.AndCondition]::new([Windows.Automation.Condition[]]@($condition, $kind))
    }
    $Root.FindFirst($descendants, $condition)
}

function Read-Dialog([string]$Name) {
    foreach ($kind in @([Windows.Automation.ControlType]::Window, [Windows.Automation.ControlType]::Pane, [Windows.Automation.ControlType]::Group)) {
        $dialog = Named-Control (Window-Root) $Name $kind
        if ($dialog) { return $dialog }
    }
}

function Press-Control($Button, [switch]$OpenRoom) {
    if (!$Button.Current.IsEnabled) { throw 'Cannot press disabled control.' }
    $action = $null
    if ($Button.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$action)) {
        $action.Invoke()
    } elseif ($Button.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$action)) {
        $action.Toggle()
    } else {
        # WebView2 may expose the sidebar button with aria-haspopup="dialog"
        # as an expandable control. Permit Expand only for that exact button.
        if ($OpenRoom -and $Button.Current.Name -match '^Control Room(\s*\d+\s*(need you|working))*$' -and
            $Button.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$action)) {
            if ($action.Current.ExpandCollapseState -ne [Windows.Automation.ExpandCollapseState]::Expanded) {
                $action.Expand()
            }
            return
        }
        $patterns = @($Button.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -join ', '
        throw "The selected control has no supported action. Available patterns: $patterns"
    }
}

function Read-Count([string]$Path) {
    if (!(Test-Path -LiteralPath $Path)) { return 0 }
    [IO.File]::ReadAllLines($Path).Count
}

function Open-Tile([string]$Title) {
    $tile = Wait-Control {
        $room = Read-Dialog 'Control Room'
        if (!$room) { return }
        foreach ($suffix in @(' On', 'On', ' Ready', 'Ready', '')) {
            $entry = Named-Control $room ($Title + $suffix) $buttonType
            if ($entry -and $entry.Current.IsEnabled) { return $entry }
        }
    } "$Title tile"
    Write-Output "Selecting $Title."
    Press-Control $tile
    [void](Wait-Control { Read-Dialog $Title } "$Title panel")
    Write-Output "Opened $Title."
}

function Press-PanelButton([string]$Title, [string]$Label) {
    $target = Wait-Control {
        $panel = Read-Dialog $Title
        if (!$panel) { return }
        $entry = Named-Control $panel $Label $buttonType
        if ($entry -and $entry.Current.IsEnabled) { return $entry }
    } "$Label in $Title"
    Write-Output "Selecting $Label in $Title."
    Press-Control $target
}

# WebView2 can still own the clipboard immediately after Copy all. Retry
# transient contention only. Never click Copy a second time or accept stale data.
function Read-TrialClipboard {
    try {
        [System.Windows.Forms.Clipboard]::GetText()
    } catch {
        if ($_.Exception.GetBaseException() -isnot [System.Runtime.InteropServices.ExternalException]) { throw }
    }
}

function Clear-TrialClipboard {
    [void](Wait-Control {
        try {
            [System.Windows.Forms.Clipboard]::Clear()
            return ![System.Windows.Forms.Clipboard]::ContainsText()
        } catch {
            if ($_.Exception.GetBaseException() -isnot [System.Runtime.InteropServices.ExternalException]) { throw }
        }
    } 'a clear trial clipboard' 15)
}

function Copy-Cases([string]$Sample, [int]$Count, [string]$File) {
    $title = 'Edge cases for a program'
    $field = Wait-Control {
        $panel = Read-Dialog $title
        if ($panel) { Named-Control $panel 'Sample' ([Windows.Automation.ControlType]::Edit) }
    } 'sample field'
    $field.SetFocus()
    $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($Sample)
    Press-PanelButton $title 'Make edge cases'
    [void](Wait-Control {
        $panel = Read-Dialog $title
        $panel -and (Named-Control $panel "$Count records")
    } "$Count generated records")
    # Read only after clearing this disposable runner's clipboard. Never log its contents.
    Clear-TrialClipboard
    try {
        Press-PanelButton $title 'Copy all'
        $result = Wait-Control { Read-TrialClipboard } 'generated records on clipboard'
        if ($result.Length -gt 16384 -or ($File -eq 'cases.txt' -and !$result.StartsWith('{')) -or
            ($File -eq 'cases.csv' -and !$result.StartsWith('count,flag'))) {
            throw 'Unexpected clipboard output.'
        }
        [IO.File]::WriteAllText((Join-Path $Fixture $File), $result)
    } finally {
        Clear-TrialClipboard
    }
    Write-Output "Captured $Count generated records."
}

$app = Start-Process -FilePath $exe -WorkingDirectory $Fixture -PassThru
try {
    [void]$app.Handle
    $window = Wait-Control {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 'installed Consilium window' 90
    [void](Wait-Control { (Read-Count $bench) -eq 1 } 'automatic benchmark at startup' 90)
    Write-Output 'One automatic benchmark completed before opening Control Room.'
    $open = Wait-Control {
        $kind = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $buttonType)
        foreach ($entry in (Window-Root).FindAll($descendants, $kind)) {
            if ($entry.Current.Name -match '^Control Room(\s*\d+\s*(need you|working))*$' -and $entry.Current.IsEnabled) {
                return $entry
            }
        }
    } 'Control Room button' 90
    Write-Output 'Opening the Control Room dialog.'
    Press-Control $open -OpenRoom
    [void](Wait-Control { Read-Dialog 'Control Room' } 'Control Room dialog')
    Open-Tile 'Efficiency benchmark'
    [void](Wait-Control {
        $panel = Read-Dialog 'Efficiency benchmark'
        $panel -and (Named-Control $panel 'cloud AI, a week of work') -and (Named-Control $panel '10 of 10')
    } 'the measured long conversation and the guard count')
    if ((Read-Count $bench) -ne 1) { throw 'Unexpected automatic run count.' }
    Press-PanelButton 'Efficiency benchmark' 'Measure now'
    [void](Wait-Control { (Read-Count $bench) -eq 2 } 'requested benchmark')
    Press-PanelButton 'Efficiency benchmark' 'Done'
    Write-Output 'Requested a second run from the benchmark panel.'

    Open-Tile 'Private ratings'
    [void](Wait-Control {
        $panel = Read-Dialog 'Private ratings'
        $panel -and (Named-Control $panel $cases.preview)
    } 'the synthetic answer in the ratings panel')
    Press-PanelButton 'Private ratings' 'Good'
    [void](Wait-Control { (Read-Count $ratings) -eq 1 } 'first rating')
    Press-PanelButton 'Private ratings' 'Not good'
    [void](Wait-Control {
        $panel = Read-Dialog 'Private ratings'
        (Read-Count $ratings) -eq 2 -and $panel -and (Named-Control $panel 'Reason')
    } 'the revised rating and optional reason field')
    Press-PanelButton 'Private ratings' 'Done'
    Write-Output 'Rated and revised one answer.'

    Open-Tile 'Edge cases for a program'
    Copy-Cases $cases.json 18 'cases.txt'
    Copy-Cases $cases.csv 9 'cases.csv'
    Press-PanelButton 'Edge cases for a program' 'Done'
} finally {
    if (!$app.HasExited) {
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Could not close Consilium normally.' }
    }
}
if ($app.ExitCode -ne 0) { throw 'Consilium exited unsuccessfully.' }
