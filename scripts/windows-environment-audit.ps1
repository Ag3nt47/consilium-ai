# Called by the Windows-only fixture. Never drive an existing desktop session.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This check requires a disposable hosted Windows runner.'
}
$fixture = (Get-Location).Path
if ((Split-Path $fixture -Parent) -ne $env:RUNNER_TEMP -or
    (Split-Path $fixture -Leaf) -notmatch '^consilium-audit-[A-Za-z0-9]{6}$' -or
    $env:CONSILIUM_DATA -ne (Join-Path $fixture 'profile') -or $env:OLLAMA_MODELS -ne (Join-Path $fixture 'models')) {
    throw 'Missing disposable audit fixture.'
}
$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$descendants = [Windows.Automation.TreeScope]::Descendants
$all = [Windows.Automation.Condition]::TrueCondition
$button = [Windows.Automation.ControlType]::Button
$textOnly = [Windows.Automation.PropertyCondition]::new(
    [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Text)

function Wait-For([scriptblock]$Read, [string]$Description, [int]$Seconds = 25) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $app.Refresh()
        if ($app.HasExited) { throw 'The installed app exited during the audit.' }
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [Windows.Automation.ElementNotAvailableException] {
            # The settings pane or report may have just been replaced.
        }
        Start-Sleep -Milliseconds 200
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Description."
}

function Get-Root {
    if ($app.MainWindowHandle -ne $window) { throw 'The original window was lost.' }
    [Windows.Automation.AutomationElement]::FromHandle($window)
}

function By-Name([string]$Name) {
    [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,
        $Name, [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
}

function Open-Control([string]$Name, [switch]$Summary) {
    $control = Wait-For {
        $root = Get-Root
        $condition = if ($Name -eq 'Tools count') { $all } else { By-Name $Name }
        foreach ($element in $root.FindAll($descendants, $condition)) {
            $current = $element.Current
            if ($Name -eq 'Tools count' -and $current.Name -notmatch '^Tools \([1-9][0-9]* found\)$') { continue }
            if (!$current.IsEnabled -or (!$Summary -and $current.ControlType -ne $button)) { continue }
            $action = $null
            if ($Summary -and $element.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$action)) {
                return @{ label = $current.Name; action = $action; expand = $true }
            }
            if ($element.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$action)) {
                return @{ label = $current.Name; action = $action; expand = $false }
            }
        }
    } $Name
    if ($control.expand) {
        if ($control.action.Current.ExpandCollapseState -ne [Windows.Automation.ExpandCollapseState]::Expanded) {
            $control.action.Expand()
        }
    } else {
        $control.action.Invoke()
    }
    Write-Host "Opened $Name."
    $control.label
}

function Get-ReportRange($Report) {
    # Ask the document for this descendant only. Never read DocumentRange,
    # which would include unrelated settings and conversations.
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $parent = $walker.GetParent($Report)
    while ($parent -and $parent.Current.ControlType -ne [Windows.Automation.ControlType]::Document) {
        $parent = $walker.GetParent($parent)
    }
    $provider = $null
    if ($parent -and $parent.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern, [ref]$provider)) {
        try {
            $range = $provider.RangeFromChild($Report)
            if ($range) { return $range.GetText(16384) }
        } catch [System.ArgumentException] {
            # Some WebViews expose an embedded object instead of its text.
        } catch [System.InvalidOperationException] {
            # The raw children remain available when ranges are unsupported.
        }
    }
}

function Read-Report([string]$Tools) {
    $node = (Get-Root).FindFirst($descendants, (By-Name 'Project dependencies (2)'))
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    while ($node -and $node.Current.ControlType -ne [Windows.Automation.ControlType]::Document) {
        if ($node.FindFirst($descendants, (By-Name 'Run local audit'))) { return }
        if ($node.FindFirst($descendants, (By-Name $Tools)) -and
            $node.FindFirst($descendants, (By-Name 'Ollama manifests (1)'))) {
            # WebView2 can expose a code span or a list item through a control
            # other than Text. Collect leaf names once, omitting container echoes.
            $raw = [Windows.Automation.TreeWalker]::RawViewWalker
            $labels = @($node.FindAll($descendants, $textOnly) | ForEach-Object { $_.Current.Name })
            $leaves = @(foreach ($part in $node.FindAll($descendants, $all)) {
                if (!$raw.GetFirstChild($part) -and $part.Current.Name) { $part.Current.Name }
            })
            $range = @(Get-ReportRange $node)
            $counts = @(foreach ($view in @(@{items=$labels}, @{items=$range}, @{items=$leaves})) {
                $value = $view.items -join ' '
                if ($value -match 'registry\.local/library/test-ai:trial') {
                    [regex]::Matches($value, 'File\s+found|Unavailable').Count
                } else { 0 }
            })
            $script:observed = $counts -join ', '
            if (($counts | Measure-Object -Maximum).Maximum -ge 18) {
                Write-Host "Audit status counts from text, range and leaves: $script:observed."
                return @{ tools = $Tools; text = $labels; range = $range; leaves = $leaves }
            }
            return
        }
        $node = $walker.GetParent($node)
    }
}

$app = Start-Process -FilePath $exe -WorkingDirectory $fixture -PassThru
try {
    [void]$app.Handle
    $window = Wait-For {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 'the installed main window' 60
    [void](Open-Control 'Settings')
    [void](Open-Control 'Tools and terminal')
    [void](Open-Control 'Local environment audit' -Summary)
    [void](Open-Control 'Run local audit')
    $heading = Open-Control 'Tools count' -Summary
    [void](Open-Control 'Project dependencies (2)' -Summary)
    [void](Open-Control 'Ollama manifests (1)' -Summary)
    $script:observed = 'no scoped report'
    try {
        $report = Wait-For { Read-Report $heading } 'the expanded audit report'
    } catch {
        Write-Host "Last audit status counts from text, range and leaves: $script:observed."
        throw
    }
    [IO.File]::WriteAllText((Join-Path $fixture 'report.json'), ($report | ConvertTo-Json -Depth 3))
} finally {
    if (!$app.HasExited) {
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Cannot close Consilium normally.' }
    }
}
if ($app.ExitCode -ne 0) { throw 'Consilium exited unsuccessfully.' }
