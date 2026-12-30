# Use a fresh executable path inside the disposable Windows CI runner.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Run this firewall integration test on a GitHub-hosted Windows runner.'
}

$rulePrefix = "Consilium-CI-$([Guid]::NewGuid().ToString('N'))"
$program = Join-Path $env:RUNNER_TEMP "$rulePrefix.exe"
$linkPort = 8470
$scriptPath = Join-Path $PSScriptRoot '..\src-tauri\src\link_firewall.ps1'

function Invoke-Fixture([string]$action) {
    & $scriptPath
}

try {
    New-Item -ItemType File -Path $program | Out-Null
    New-NetFirewallRule -PolicyStore PersistentStore -Name "$rulePrefix-FixtureBlock" `
        -DisplayName "$rulePrefix Fixture block" -Program $program -Direction Inbound `
        -Action Block -Profile Public -Protocol TCP -LocalPort $linkPort | Out-Null

    if ((Invoke-Fixture 'status') -ne 'absent') { throw 'Unexpected initial rule status.' }
    Invoke-Fixture 'allow'
    Invoke-Fixture 'allow'
    if ((Invoke-Fixture 'status') -ne 'saved') { throw 'The expected private rules were not saved.' }
    $saved = @(Get-NetFirewallRule -PolicyStore PersistentStore -Name "$rulePrefix-TCP", "$rulePrefix-UDP")
    if ($saved.Count -ne 2) { throw 'Repeated permission created a duplicate rule.' }

    Remove-NetFirewallRule -PolicyStore PersistentStore -Name "$rulePrefix-UDP"
    if ((Invoke-Fixture 'status') -ne 'incomplete') { throw 'The missing discovery rule was not reported.' }
    Invoke-Fixture 'allow'
    if ((Invoke-Fixture 'status') -ne 'saved') { throw 'The missing discovery rule was not restored.' }

    Invoke-Fixture 'remove'
    if ((Invoke-Fixture 'status') -ne 'absent') { throw 'Consilium rules were not removed.' }
    $block = Get-NetFirewallRule -PolicyStore PersistentStore -Name "$rulePrefix-FixtureBlock"
    if ($block.Action -ne 'Block' -or $block.Profile -ne 'Public') {
        throw 'The separate firewall block was changed.'
    }
} finally {
    Get-NetFirewallRule -PolicyStore PersistentStore |
        Where-Object Name -In @("$rulePrefix-TCP", "$rulePrefix-UDP", "$rulePrefix-FixtureBlock") |
        Remove-NetFirewallRule
    if (Test-Path -LiteralPath $program) { Remove-Item -LiteralPath $program }
}
Write-Output 'Verified the app-specific private firewall rules, repeated setup, missing-rule recovery and removal.'
