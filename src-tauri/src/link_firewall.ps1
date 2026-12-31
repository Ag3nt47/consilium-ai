# Rust sets the action, path, rule prefix and PeerLink port before running this script.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# The elevated process must load NetSecurity from Windows, even if PSModulePath was customized.
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')
Import-Module ([IO.Path]::Combine($env:PSModulePath, 'NetSecurity', 'NetSecurity.psd1'))

$group = 'Consilium PeerLink Private Network'
$expected = @(
    @{ Name = "$rulePrefix-TCP"; Protocol = 'TCP'; Port = "$linkPort"; Label = 'connections' }
    @{ Name = "$rulePrefix-UDP"; Protocol = 'UDP'; Port = '5353'; Label = 'discovery' }
)

$names = @($expected | ForEach-Object { $_.Name })
$rules = @(Get-NetFirewallRule -PolicyStore PersistentStore | Where-Object Name -In $names)

function Assert-ConsiliumRule($rule) {
    $application = Get-NetFirewallApplicationFilter -AssociatedNetFirewallRule $rule
    if ($rule.Group -ne $group -or $application.Program -ne $program) {
        throw 'An existing firewall rule is using a Consilium rule name.'
    }
}

function Test-ConsiliumRule($rule, $spec) {
    Assert-ConsiliumRule $rule
    $port = Get-NetFirewallPortFilter -AssociatedNetFirewallRule $rule
    $address = Get-NetFirewallAddressFilter -AssociatedNetFirewallRule $rule
    return (
        $rule.Enabled -eq 'True' -and $rule.Action -eq 'Allow' -and
        $rule.Direction -eq 'Inbound' -and $rule.Profile -eq 'Private' -and
        $rule.EdgeTraversalPolicy -eq 'Block' -and
        $port.Protocol -eq $spec.Protocol -and ($port.LocalPort -join ',') -eq $spec.Port -and
        ($address.RemoteAddress -join ',') -eq 'LocalSubnet'
    )
}

if ($action -eq 'status') {
    $matching = @($expected | Where-Object {
        $spec = $_
        $rule = $rules | Where-Object Name -EQ $spec.Name
        $null -ne $rule -and (Test-ConsiliumRule $rule $spec)
    })
    if ($matching.Count -eq $expected.Count) { 'saved' }
    elseif ($rules.Count) { 'incomplete' }
    else { 'absent' }
    return
}

# Validate every matching rule before touching any of them. Never edit a separate block/allow rule.
foreach ($rule in $rules) { Assert-ConsiliumRule $rule }
if ($action -eq 'remove') {
    if ($rules.Count) { $rules | Remove-NetFirewallRule }
    if (Get-NetFirewallRule -PolicyStore PersistentStore | Where-Object Name -In $names) {
        throw 'Windows did not remove both Consilium rules.'
    }
    return
}
if ($action -ne 'allow') { throw 'Unknown firewall action.' }

foreach ($spec in $expected) {
    $rule = $rules | Where-Object Name -EQ $spec.Name
    if ($null -ne $rule -and -not (Test-ConsiliumRule $rule $spec)) {
        throw 'An existing Consilium rule was modified. Remove the Consilium rules before adding them again.'
    }
}

$existingNames = @($rules | ForEach-Object { $_.Name })
$created = @()
try {
    foreach ($spec in $expected) {
        if ($spec.Name -in $existingNames) { continue }
        $created += New-NetFirewallRule -PolicyStore PersistentStore -Name $spec.Name `
            -DisplayName "Consilium PeerLink ($($spec.Label))" -Group $group `
            -Program $program -Direction Inbound -Action Allow -Enabled True -Profile Private `
            -RemoteAddress LocalSubnet -EdgeTraversalPolicy Block -Protocol $spec.Protocol -LocalPort $spec.Port
    }
    $verified = @(Get-NetFirewallRule -PolicyStore PersistentStore | Where-Object Name -In $names)
    foreach ($spec in $expected) {
        $rule = $verified | Where-Object Name -EQ $spec.Name
        if ($null -eq $rule -or -not (Test-ConsiliumRule $rule $spec)) {
            throw 'Windows did not save the expected Consilium rules.'
        }
    }
} catch {
    if ($created.Count) { $created | Remove-NetFirewallRule }
    throw
}
