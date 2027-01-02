param([Parameter(Mandatory)][string]$Fixture, [Parameter(Mandatory)][string]$Conversation)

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
$asks = Join-Path $env:CONSILIUM_DATA 'feature-asks'
$shed = Join-Path $env:CONSILIUM_DATA 'agent-shed.json'
$expected = [IO.File]::ReadAllText((Join-Path $Fixture 'expected.json')) | ConvertFrom-Json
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

# Approve only one chat-only role from our own synthetic proposal. The app
# independently checks the action digest and its originating message.
function Read-Proposal {
    if (!(Test-Path -LiteralPath $asks)) { return }
    $files = @(Get-ChildItem -LiteralPath $asks -Filter '*.json' -File)
    if ($files.Count -eq 0) { return }
    if ($files.Count -ne 1 -or $files[0].BaseName -cnotmatch '^[0-9a-f]{12}$') { throw 'Unexpected request set.' }
    $ask = [IO.File]::ReadAllText($files[0].FullName) | ConvertFrom-Json
    $action = $ask.action
    $role = $action.draft
    if ($ask.conversation -cne $Conversation -or $ask.feature -cne 'agent_shed' -or
        $action.do -cne 'create' -or $action.version -ne 0 -or $action.by -cne 'shedpilot' -or
        $action.role -cne $expected.role -or $role.role -cne $expected.role -or
        $role.purpose -cne $expected.purpose -or $role.instructions -cne $expected.instructions -or
        $role.tier -cne 'balanced' -or $role.tools.Count -ne 0 -or
        $role.memory.Count -ne 1 -or $role.memory[0] -cne 'project' -or
        !$ask.request.EndsWith("(once, ask $($files[0].BaseName))") -or (Test-Path -LiteralPath $shed)) {
        throw 'Unexpected Agent Shed request or the role already exists.'
    }
    return $ask.request
}

$app = Start-Process -FilePath $exe -WorkingDirectory $Fixture -PassThru
try {
    [void]$app.Handle
    $window = Wait-Control {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 'installed Consilium window' 60
    $request = Wait-Control { Read-Proposal } 'a single matching role creation request' 45
    $open = Wait-Control {
        $root = Window-Root
        foreach ($name in @('Waiting for you 1', 'Waiting for you1')) {
            $button = Named-Control $root $name $buttonType
            if ($button -and $button.Current.IsEnabled) { return $button }
        }
    } 'one waiting request' 100
    Press-Control $open
    $approve = Wait-Control {
        $dialog = Read-Dialog 'Waiting for you'
        if (!$dialog -or !(Named-Control $dialog '1 waiting in 1 conversation')) { return }
        $names = foreach ($part in $dialog.FindAll($descendants, [Windows.Automation.Condition]::TrueCondition)) {
            $part.Current.Name
        }
        $text = ($names -join ' ') -replace '\s+', ' '
        if (!$text.Contains($request) -or !$text.Contains('may not read files, sees project memory')) { return }
        $button = Named-Control $dialog 'Approve' $buttonType
        if ($button -and $button.Current.IsEnabled) { return $button }
    } 'the full proposal and its approval button'
    if ((Read-Proposal) -cne $request) { throw 'The request changed before approval.' }
    Press-Control $approve
    [void](Wait-Control {
        $dialog = Read-Dialog 'Waiting for you'
        (Test-Path -LiteralPath $shed) -and $dialog -and (Named-Control $dialog 'Nothing is waiting for you.')
    } 'the approved role and empty inbox')
    Write-Output 'Approved one matching, chat-only Agent Shed proposal in the installed window.'
} finally {
    if (!$app.HasExited) {
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Could not close Consilium normally.' }
    }
}
if ($app.ExitCode -ne 0) { throw 'Consilium exited unsuccessfully.' }
