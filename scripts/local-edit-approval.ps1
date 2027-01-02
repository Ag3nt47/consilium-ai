param([int]$DesktopPid, [string]$AppPath, [ValidateSet('review', 'run', 'close')][string]$Stage)
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai' -or
    [IO.Path]::GetDirectoryName($root) -ne $env:RUNNER_TEMP -or
    [IO.Path]::GetFileName($root) -notlike 'edit-proof-*' -or
    $env:CONSILIUM_DATA -ne (Join-Path $root 'profile') -or
    $env:WEBVIEW2_USER_DATA_FOLDER -ne (Join-Path $root 'webview') -or
    [IO.Path]::GetFileName($AppPath) -ne 'consilium.exe') {
    throw 'Invalid hosted Windows edit fixture.'
}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$descendants = [Windows.Automation.TreeScope]::Descendants
$buttonType = [Windows.Automation.ControlType]::Button
$app = Get-Process -Id $DesktopPid
$script:verified = @()

function Wait-EditControl([string]$Label, [scriptblock]$Read) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $app.Refresh()
        if ($app.HasExited -or $app.Path -ne $AppPath) { throw 'Unexpected desktop process.' }
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [Windows.Automation.ElementNotAvailableException] {
            # A WebView refresh can retire the previous dialog.
        }
        Start-Sleep -Milliseconds 250
    } while ($timer.Elapsed.TotalSeconds -lt 65)
    Write-Host "Review checks $script:verified"
    throw "Timed out at $Label."
}

function Read-EditWindow {
    $app.Refresh()
    if ($app.HasExited -or $app.Path -ne $AppPath -or $app.MainWindowHandle -ne $window) {
        throw 'Installed window identity changed.'
    }
    [Windows.Automation.AutomationElement]::FromHandle($window)
}

function Find-EditElement($Parent, [string]$Label, $Kind = $null) {
    $name = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Label,
        [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    if ($Kind) {
        $type = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Kind)
        $name = [Windows.Automation.AndCondition]::new([Windows.Automation.Condition[]]@($name, $type))
    }
    $matchesFound = $Parent.FindAll($descendants, $name)
    if ($matchesFound.Count -gt 1) { throw "Ambiguous $Label." }
    if ($matchesFound.Count -eq 1) { return $matchesFound[0] }
}

function Read-EditDialog([string]$Label) {
    $view = Read-EditWindow
    foreach ($kind in @([Windows.Automation.ControlType]::Window, [Windows.Automation.ControlType]::Pane, [Windows.Automation.ControlType]::Group)) {
        $item = Find-EditElement $view $Label $kind
        if ($item) { return $item }
    }
}

function Read-ReviewedEdit {
    $dialog = Read-EditDialog 'Review command'
    if (!$dialog) { return }
    $names = foreach ($item in $dialog.FindAll($descendants, [Windows.Automation.Condition]::TrueCondition)) {
        $item.Current.Name
    }
    $shown = ($names -join '') -replace '\s+', ''
    $script:verified = foreach ($label in @("Message $env:REVIEW_EVENT", 'Command 1', 'edit-file.ps1', 'widget.ts',
        $env:REVIEW_DIGEST, 'export const shade = "jade";', '---- replace with ----', $env:REVIEW_CHANGE)) {
        $shown.Contains(($label -replace '\s+', ''))
    }
    if ($script:verified -contains $false) { return }
    $button = Find-EditElement $dialog 'Run once' $buttonType
    if ($button -and $button.Current.IsEnabled) { return $button }
}

function Press-EditControl($Button) {
    [void](Read-EditWindow)
    if (!$Button.Current.IsEnabled) { throw 'Disabled control.' }
    Write-Host "Pressing $($Button.Current.Name)"
    $Button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}

# Only the model power card has aria-pressed. WebView2 exposes this button
# through TogglePattern. Approval and Run once remain exact Invoke actions.
function Read-QwenPower([string]$Label, [Windows.Automation.ToggleState]$Expected) {
    $item = Find-EditElement (Read-EditWindow) $Label $buttonType
    if (!$item -or !$item.Current.IsEnabled) { return }
    [object]$power = $null
    if ($item.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$power) -and
        $power.Current.ToggleState -eq $Expected) {
        return $power
    }
}

$window = Wait-EditControl 'installed window' {
    if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium') {
        $app.MainWindowHandle
    }
}
if ($Stage -eq 'review') {
    # The CLI's standby model starts switched off in a fresh desktop.
    $toggle = Wait-EditControl 'Turn On Qwen with power off' {
        Read-QwenPower 'Turn On Qwen' ([Windows.Automation.ToggleState]::Off)
    }
    [void](Read-EditWindow)
    Write-Host 'Switching on Qwen once'
    $toggle.Toggle()
    [void](Wait-EditControl 'powered Qwen' {
        Read-QwenPower 'Turn Off Qwen' ([Windows.Automation.ToggleState]::On)
    })
    Write-Host 'Confirmed Qwen power is on'
    $open = Wait-EditControl 'one waiting item' {
        $view = Read-EditWindow
        foreach ($label in @('Waiting for you 1', 'Waiting for you1')) {
            $item = Find-EditElement $view $label $buttonType
            if ($item -and $item.Current.IsEnabled) { return $item }
        }
    }
    Press-EditControl $open
    $review = Wait-EditControl 'command review in a single conversation' {
        $dialog = Read-EditDialog 'Waiting for you'
        if (!$dialog -or !(Find-EditElement $dialog '1 waiting in 1 conversation')) { return }
        Find-EditElement $dialog 'Review command' $buttonType
    }
    Press-EditControl $review
    [void](Wait-EditControl 'bound command' { Read-ReviewedEdit })
} elseif ($Stage -eq 'run') {
    Press-EditControl (Wait-EditControl 'Run once' { Read-ReviewedEdit })
} else {
    [void](Wait-EditControl 'empty approval inbox' {
        $dialog = Read-EditDialog 'Waiting for you'
        $dialog -and (Find-EditElement $dialog 'Nothing is waiting for you.') -and
            !(Find-EditElement $dialog 'Review command' $buttonType) -and !(Find-EditElement $dialog 'Run once' $buttonType)
    })
    [void](Read-EditWindow)
    if (!$app.CloseMainWindow()) { throw 'Could not close the installed window normally.' }
}
