param(
    [Parameter(Mandatory)][int]$AppId,
    [Parameter(Mandatory)][long]$Window,
    [Parameter(Mandatory)][ValidateSet('Offline', 'Ready', 'Show', 'Poll')][string]$Phase,
    [ValidatePattern('^Willow [0-9a-f]{8}$')][string]$PollTitle
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai' -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This check requires a disposable hosted Windows desktop.'
}
$fixture = (Get-Location).Path
if ((Split-Path $fixture -Parent) -ne $env:RUNNER_TEMP -or (Split-Path $fixture -Leaf) -notmatch '^willow-hud-[a-z0-9_]+$' -or
    $env:CONSILIUM_DATA -ne (Join-Path $fixture 'profile') -or $env:AURELIA_HOME -ne (Join-Path $fixture 'hud')) {
    throw 'Expected the isolated trial profile.'
}

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
function Find-SceneButton($Root, [string]$Name) {
    $type = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
    $label = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name)
    $both = [Windows.Automation.AndCondition]::new([Windows.Automation.Condition[]]@($type, $label))
    $found = $Root.FindAll([Windows.Automation.TreeScope]::Descendants, $both)
    if ($found.Count -gt 1) { throw 'Ambiguous scene controls.' }
    if ($found.Count -eq 1) { return $found[0] }
}

$app = Get-Process -Id $AppId
if ($app.Path -ne (Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe')) { throw 'Unexpected process.' }
$timer = [Diagnostics.Stopwatch]::StartNew()
$target = $null
$expected = 'Show in Aurelia'
if ($Phase -eq 'Poll') {
    if (!$PollTitle) { throw 'Missing trial poll title.' }
    $expected = "Show $PollTitle on the Aurelia HUD"
}
do {
    $app.Refresh()
    if ($app.HasExited -or $app.MainWindowHandle.ToInt64() -ne $Window) { throw 'Lost original window.' }
    try {
        $root = [Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Window)
        $offline = Find-SceneButton $root 'Look for Aurelia'
        $present = Find-SceneButton $root $expected
        if ($Phase -eq 'Offline' -and $offline -and !$present -and $offline.Current.IsEnabled) {
            Write-Output 'Verified Look for Aurelia while offline. No retry button was pressed.'
            exit 0
        }
        if ($Phase -ne 'Offline' -and !$offline -and $present -and $present.Current.IsEnabled) {
            $target = $present
            break
        }
    } catch [Windows.Automation.ElementNotAvailableException] {
        # The scene chip can refresh while discovery changes.
    }
    Start-Sleep -Milliseconds 200
} while ($timer.Elapsed.TotalSeconds -lt 28)
if (!$target) { throw "Missing exact scene button in phase $Phase." }
if ($Phase -eq 'Ready') {
    Write-Output 'Verified automatic reconnect. Show in Aurelia is available.'
    exit 0
}
if ($Phase -notin 'Show', 'Poll' -or $target.Current.Name -cne $expected -or !$target.Current.IsEnabled) {
    throw 'Unexpected action.'
}
# This is the only invocation. Never retry a click with an uncertain result.
if ($Phase -eq 'Poll') { New-Item -ItemType File -Path (Join-Path $fixture 'present') | Out-Null }
$target.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
Write-Output "Invoked $expected once in the original Consilium window."
