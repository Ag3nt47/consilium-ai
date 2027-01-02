param([Parameter(Mandatory)][string]$Fixture)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Only a disposable hosted Windows desktop may run the local audit.'
}
$roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium\messaging.json'))) {
    throw 'Unexpected shared messaging configuration.'
}
$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
$env:CONSILIUM_DATA = Join-Path $Fixture 'profile'
$env:OLLAMA_MODELS = Join-Path $Fixture 'models'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Fixture 'webview'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-renderer-accessibility'
$env:WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER = $null

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AuditWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
}
'@
$below = [Windows.Automation.TreeScope]::Descendants
$buttonType = [Windows.Automation.ControlType]::Button
$textOnly = [Windows.Automation.PropertyCondition]::new(
    [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Text)

function Wait-Control([scriptblock]$Read, [string]$Description, [int]$Seconds = 30) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $app.Refresh()
        if ($app.HasExited) { throw 'Consilium exited during the trial.' }
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [Windows.Automation.ElementNotAvailableException] {
            # The settings sections load asynchronously.
        }
        Start-Sleep -Milliseconds 200
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Description."
}

function Window-Root {
    if ($app.MainWindowHandle -ne $window) { throw 'Original window lost.' }
    [Windows.Automation.AutomationElement]::FromHandle($window)
}

function Find-Control([string]$Name, [switch]$Summary) {
    $named = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name,
        [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    foreach ($element in (Window-Root).FindAll($below, $named)) {
        if (!$element.Current.IsEnabled) { continue }
        if ($element.Current.ControlType -eq $buttonType -or ($Summary -and $element.Current.IsKeyboardFocusable)) {
            return $element
        }
    }
}

# WebView buttons with disclosure states may lack InvokePattern. Use the
# keyboard only after checking both the application and the exact control.
function Press-Control([string]$Name, [switch]$Summary) {
    $element = Wait-Control { Find-Control $Name -Summary:$Summary } $Name
    if ([AuditWindow]::GetForegroundWindow() -ne $window) { [void][AuditWindow]::SetForegroundWindow($window) }
    $element.SetFocus()
    [void](Wait-Control {
        $focus = [Windows.Automation.AutomationElement]::FocusedElement
        $focus -and [Windows.Automation.Automation]::Compare($focus, $element) -and
            [AuditWindow]::GetForegroundWindow() -eq $window
    } "focus on $Name" 10)
    [Windows.Forms.SendKeys]::SendWait('{ENTER}')
    Write-Output "Selected $Name."
}

$app = Start-Process -FilePath $exe -WorkingDirectory $Fixture -PassThru
try {
    [void]$app.Handle
    $window = Wait-Control {
        if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'Consilium' -and $app.Path -eq $exe) {
            return $app.MainWindowHandle
        }
    } 'installed Windows app' 60
    Press-Control 'Settings'
    Press-Control 'Tools and terminal'
    Press-Control 'Local environment audit' -Summary
    Press-Control 'Run local audit'
    $dependencies = 'Project dependencies (2)'
    $models = 'Ollama manifests (1)'
    [void](Wait-Control { Find-Control $dependencies -Summary } 'two project dependencies')
    $tools = Wait-Control {
        foreach ($part in (Window-Root).FindAll($below, [Windows.Automation.Condition]::TrueCondition)) {
            if ($part.Current.Name -match '^Tools \(\d+ found\)$') { return $part.Current.Name }
        }
    } 'installed tools count'
    Press-Control $tools -Summary
    Press-Control $dependencies -Summary
    Press-Control $models -Summary

    # Walk up from the dependencies heading to the shared report. Read only
    # static text below that group. No profile or window dump goes to the log.
    $report = Wait-Control {
        $group = Find-Control $dependencies -Summary
        for ($i = 0; $i -lt 5 -and $group; $i++) {
            $group = [Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($group)
            if (!$group -or $group.Current.ControlType -eq [Windows.Automation.ControlType]::Document) { break }
            $parts = @($group.FindAll($below, $textOnly) | ForEach-Object { $_.Current.Name })
            $visible = $parts -join ' '
            if ($visible -match 'x86_64' -and $visible -match 'File found' -and $visible -match 'Lockfile mismatch' -and
                $visible -match 'registry\.local/') {
                return @{ tools = $tools; parts = $parts }
            }
        }
    } 'expanded Windows audit report'
    $json = ConvertTo-Json -InputObject $report -Compress
    [IO.File]::WriteAllText((Join-Path $Fixture 'report.json'), $json, [Text.UTF8Encoding]::new($false))
} finally {
    if (!$app.HasExited) {
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Could not close Consilium normally.' }
    }
}
if ($app.ExitCode -ne 0) { throw 'Consilium exited unsuccessfully.' }
