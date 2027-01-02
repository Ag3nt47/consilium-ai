param([Parameter(Mandatory)][string]$Fixture)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This trial requires a disposable hosted Windows runner.'
}
$roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'Unexpected shared messaging configuration.'
}
$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
$env:CONSILIUM_DATA = Join-Path $Fixture 'profile'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Fixture 'webview'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
$env:WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER = $null
$log = Join-Path $Fixture 'server.log'
$started = Join-Path $env:CONSILIUM_DATA 'mcp-started'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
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
            # The inbox refreshes after a decision.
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
    if (!$Button.Current.IsEnabled) { throw 'Cannot press disabled control.' }
    $Button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Assert-Unstarted {
    if (!(Test-Path -LiteralPath $log) -or [IO.File]::ReadAllText($log) -match 'tools/call' -or
        ((Test-Path -LiteralPath $started) -and [IO.Directory]::GetFiles($started).Length)) {
        throw 'No call may start before Run once.'
    }
}

function Review-Call([string]$Summary, [string]$Title, [string]$Argument, [string]$Decision) {
    $opener = Wait-Control {
        $inbox = Read-Dialog 'Waiting for you'
        if (!$inbox -or !(Named-Control $inbox $Summary)) { return }
        $button = Named-Control $inbox 'Review tool call' $buttonType
        if ($button -and $button.Current.IsEnabled) { return $button }
    } "$Summary and an available tool review"
    Press-Control $opener
    $action = Wait-Control {
        $dialog = Read-Dialog 'Review tool call'
        if (!$dialog) { return }
        $names = foreach ($part in $dialog.FindAll($descendants, [Windows.Automation.Condition]::TrueCondition)) {
            $part.Current.Name
        }
        $text = ($names -join ' ') -replace '\s+', ' '
        if ($text -notmatch [regex]::Escape($Title) -or $text -notmatch 'fixture / echo' -or
            $text -notmatch ('\{\s*"text"\s*:\s*"' + [regex]::Escape($Argument) + '"\s*\}')) { return }
        $button = Named-Control $dialog $Decision $buttonType
        if ($button -and $button.Current.IsEnabled) { return $button }
    } "exact $Title server, tool, arguments and $Decision control"
    Assert-Unstarted
    Write-Output "Verified $Summary. Reviewed fixture / echo for $Title ($Argument). No call yet. Choosing $Decision."
    Press-Control $action
}

$app = Start-Process -FilePath $exe -WorkingDirectory $Fixture -PassThru
try {
    # Keep the native handle open to read the exit code after CloseMainWindow.
    [void]$app.Handle
    $window = Wait-Control {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 'installed Consilium window' 60
    # A cold server can finish listing after the first read. The inbox polls once a minute.
    $open = Wait-Control {
        $root = Window-Root
        foreach ($name in @('Waiting for you 2', 'Waiting for you2')) {
            $button = Named-Control $root $name $buttonType
            if ($button -and $button.Current.IsEnabled) { return $button }
        }
    } 'two waiting cards' 100
    Press-Control $open
    Review-Call '2 waiting in 2 conversations' 'Amber fixture' 'amber-deny' 'Deny'
    Review-Call '1 waiting in 1 conversation' 'Willow fixture' 'willow-allow' 'Run once'
    [void](Wait-Control {
        $inbox = Read-Dialog 'Waiting for you'
        $inbox -and (Named-Control $inbox 'Nothing is waiting for you.') -and
            !(Named-Control $inbox 'Review tool call' $buttonType)
    } 'empty approval inbox')
    Write-Output 'Verified the empty approval inbox.'
} catch {
    # Only fixed synthetic status flags are useful on failure. Never dump a WebView,
    # the environment, profile contents or any other application's window.
    if (Test-Path -LiteralPath $log) {
        $records = [IO.File]::ReadAllLines($log)
        Write-Host "Initialized: $($records -contains 'initialize'). Listed tools: $($records -contains 'tools/list')."
    }
    throw
} finally {
    if (!$app.HasExited) {
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Could not close Consilium normally.' }
    }
}
if ($app.ExitCode -ne 0) { throw 'Consilium exited unsuccessfully.' }
