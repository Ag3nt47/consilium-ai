param([Parameter(Mandatory)][string]$Fixture)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai' -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This trial requires a disposable hosted Windows runner.'
}
$roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'Unexpected shared messaging configuration.'
}
if ((Split-Path $Fixture -Parent) -ne $env:RUNNER_TEMP -or
    (Split-Path $Fixture -Leaf) -notmatch '^consilium-inbox-[A-Za-z0-9]{6}$') {
    throw 'Missing disposable inbox fixture.'
}
$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
$env:CONSILIUM_DATA = Join-Path $Fixture 'profile'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Fixture 'webview'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
$env:WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER = $null
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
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

function Press-Control($Button) {
    if (!$Button.Current.IsEnabled -or $Button.Current.Name -notmatch '^(Terminal|Waiting for you\s*1|Close|Show in chat|Deny)$') {
        throw 'Unexpected control. Do not select a window or approve any action.'
    }
    $action = $null
    if ($Button.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$action)) {
        $action.Invoke()
    } elseif ($Button.Current.Name -eq 'Terminal' -and
        $Button.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$action)) {
        $action.Toggle()
    } else { throw 'No supported action on the named button.' }
}

function Read-Drawer {
    $node = Named-Control (Window-Root) 'Show every conversation' ([Windows.Automation.ControlType]::CheckBox)
    if (!$node) { return }
    $width = (Window-Root).Current.BoundingRectangle.Width
    for ($i = 0; $i -lt 8; $i++) {
        $node = [Windows.Automation.TreeWalker]::RawViewWalker.GetParent($node)
        if (!$node -or $node.Current.BoundingRectangle.Width -ge $width) { return }
        if ((Named-Control $node 'Freeze controls' $buttonType) -and (Named-Control $node 'Close' $buttonType) -and
            (Named-Control $node 'Live terminal')) { return $node }
    }
}

function Open-Inbox {
    $open = Wait-Control {
        $root = Window-Root
        foreach ($name in @('Waiting for you 1', 'Waiting for you1')) {
            $entry = Named-Control $root $name $buttonType
            if ($entry -and $entry.Current.IsEnabled) { return $entry }
        }
    } 'a single waiting item' 60
    Press-Control $open
    Wait-Control {
        $dialog = Read-Dialog 'Waiting for you'
        if (!$dialog -or !(Named-Control $dialog '1 waiting in 1 conversation')) { return }
        $names = foreach ($part in $dialog.FindAll($descendants, [Windows.Automation.Condition]::TrueCondition)) {
            $part.Current.Name
        }
        $text = ($names -join ' ') -replace '\s+', ' '
        if (!$text.Contains('Amber review') -or !$text.Contains('Window control') -or !$text.Contains('localreader') -or
            !$text.Contains('{"action":"inspect","reason":"Read the Amber example window"}')) { return }
        $buttons = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $buttonType)
        $actions = @($dialog.FindAll($descendants, $buttons) | ForEach-Object { $_.Current.Name })
        if (($actions -join '|') -ne 'Close|Show in chat') { throw 'Unexpected inbox actions for window control.' }
        return $dialog
    } 'unmodified Amber action with only Close and Show in chat'
}

function Assert-Unstarted {
    foreach ($folder in @('computer-control-started', 'mcp-started', 'run-started')) {
        $path = Join-Path $env:CONSILIUM_DATA $folder
        if ((Test-Path -LiteralPath $path) -and [IO.Directory]::GetFileSystemEntries($path).Length) {
            throw 'An action started without approval.'
        }
    }
}

$app = Start-Process -FilePath $exe -WorkingDirectory $Fixture -PassThru
try {
    [void]$app.Handle
    $window = Wait-Control {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 'installed Consilium window' 90
    $terminal = Wait-Control {
        $root = Window-Root
        if ((Named-Control $root 'Willow has no pending actions') -and !(Named-Control $root 'Read window controls')) {
            return Named-Control $root 'Terminal' $buttonType
        }
    } 'Willow history and Terminal button' 60
    Write-Output 'Opened in Willow. Selecting Terminal.'
    Press-Control $terminal
    $drawer = Wait-Control { Read-Drawer } 'Live terminal drawer'
    Start-Sleep -Milliseconds 600
    $area = $drawer.Current.BoundingRectangle
    $inbox = Open-Inbox
    Assert-Unstarted
    # UI Automation Invoke alone bypasses an overlay. Require a hit on this
    # exact button at its centre, in the area occupied by the open drawer.
    $close = Wait-Control {
        $button = Named-Control $inbox 'Close' $buttonType
        if (!$button -or $button.Current.IsOffscreen) { return }
        $box = $button.Current.BoundingRectangle
        if ($box.IsEmpty) { return }
        $point = [Windows.Point]::new($box.Left + $box.Width / 2, $box.Top + $box.Height / 2)
        if (!$area.Contains($point)) { return }
        $hit = [Windows.Automation.AutomationElement]::FromPoint($point)
        for ($i = 0; $hit -and $i -lt 3; $i++) {
            if ([Windows.Automation.Automation]::Compare($hit, $button)) { return $button }
            $hit = [Windows.Automation.TreeWalker]::RawViewWalker.GetParent($hit)
        }
    } 'inbox Close above the drawer at the centre of the button'
    Press-Control $close
    $drawer = Wait-Control { if (!(Read-Dialog 'Waiting for you')) { Read-Drawer } } 'drawer still open after closing inbox'
    Write-Output 'Hit-tested inbox Close above the live terminal. Only the inbox closed.'
    Press-Control (Named-Control $drawer 'Close' $buttonType)
    [void](Wait-Control { !(Read-Drawer) } 'closed drawer')
    $inbox = Open-Inbox
    Press-Control (Named-Control $inbox 'Show in chat' $buttonType)
    $choose = 'Choose window' + [char]0x2026
    $deny = Wait-Control {
        $root = Window-Root
        if (!(Read-Dialog 'Waiting for you') -and (Named-Control $root 'Read window controls') -and
            (Named-Control $root 'Read the Amber example window') -and (Named-Control $root $choose $buttonType) -and
            !(Named-Control $root 'Willow has no pending actions')) {
            return Named-Control $root 'Deny' $buttonType
        }
    } 'Amber source card with a window picker and Deny'
    Assert-Unstarted
    Write-Output 'Show in chat opened the exact Amber action. Selecting Deny without choosing a window.'
    Press-Control $deny
    [void](Wait-Control {
        $root = Window-Root
        (Named-Control $root 'Denied') -and !(Named-Control $root $choose $buttonType) -and
            !(Named-Control $root 'Waiting for you 1' $buttonType) -and !(Named-Control $root 'Waiting for you1' $buttonType)
    } 'denied source card and cleared inbox count')
    Assert-Unstarted
    Write-Output 'Denied in the source chat. The inbox count cleared without starting a control action.'
} finally {
    if (!$app.HasExited) {
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Could not close Consilium normally.' }
    }
}
if ($app.ExitCode -ne 0) { throw 'Consilium exited unsuccessfully.' }
