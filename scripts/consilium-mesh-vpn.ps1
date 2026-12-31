[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('check', 'fix', 'undo', 'self-test')]
    [string]$Action = 'check',

    [Parameter(Position = 1)]
    [string]$Peer
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PeerLinkPort = 8470
$RuleId = 'Consilium-PeerLink-TCP-8470-Temporary-VPN-Repair'
$RuleName = 'Consilium PeerLink TCP 8470 (temporary VPN repair)'
$StateFile = Join-Path $env:APPDATA 'io.github.ag3nt47.consilium\mesh-vpn-repair.json'

function ConvertTo-IPv4Number([string]$Address) {
    $parsed = [Net.IPAddress]::Parse($Address)
    if ($parsed.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork -or $parsed.ToString() -cne $Address) {
        throw 'The peer must be a dotted-decimal IPv4 address.'
    }
    $bytes = $parsed.GetAddressBytes()
    return (([uint64]$bytes[0] -shl 24) -bor ([uint64]$bytes[1] -shl 16) -bor
        ([uint64]$bytes[2] -shl 8) -bor [uint64]$bytes[3])
}

function Test-PrivatePeer([string]$Address) {
    try { $number = ConvertTo-IPv4Number $Address } catch { return $false }
    $first = ($number -shr 24) -band 255
    $second = ($number -shr 16) -band 255
    return ($first -eq 10) -or
        ($first -eq 172 -and $second -ge 16 -and $second -le 31) -or
        ($first -eq 192 -and $second -eq 168) -or
        ($first -eq 169 -and $second -eq 254) -or
        ($first -eq 100 -and $second -ge 64 -and $second -le 127)
}

function Test-SameSubnet([string]$Left, [string]$Right, [int]$PrefixLength) {
    if ($PrefixLength -lt 1 -or $PrefixLength -gt 32) { return $false }
    # Windows PowerShell 5.1 parses 0xffffffff as signed -1 before the cast.
    $allIPv4Bits = [uint64]4294967295
    $mask = (($allIPv4Bits -shl (32 - $PrefixLength)) -band $allIPv4Bits)
    return ((ConvertTo-IPv4Number $Left) -band $mask) -eq
        ((ConvertTo-IPv4Number $Right) -band $mask)
}

function Test-TunnelName([string]$Name) {
    return $Name -match '(?i)proton|pvpn|wireguard|wintun|\btun\d*\b|\btap\d*\b'
}

function Assert-PrivatePeer([string]$Address) {
    if (-not $Address -or -not (Test-PrivatePeer $Address)) {
        throw 'Give one private, link-local, or Tailscale IPv4 peer address. Public and broad-subnet repairs are refused.'
    }
}

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-PhysicalCandidate([string]$Address) {
    $adapters = @{}
    Get-NetAdapter -IncludeHidden | ForEach-Object { $adapters[[int]$_.ifIndex] = $_ }
    $candidates = foreach ($local in Get-NetIPAddress -AddressFamily IPv4 -ErrorAction Stop) {
        $adapter = $adapters[[int]$local.InterfaceIndex]
        if ($null -eq $adapter -or -not $adapter.HardwareInterface -or
            $adapter.Status -ne 'Up' -or (Test-TunnelName ($adapter.Name + ' ' + $adapter.InterfaceDescription))) {
            continue
        }
        if (Test-SameSubnet $local.IPAddress $Address ([int]$local.PrefixLength)) {
            [pscustomobject]@{
                InterfaceIndex = [int]$local.InterfaceIndex
                Name = [string]$adapter.Name
                Address = [string]$local.IPAddress
                PrefixLength = [int]$local.PrefixLength
            }
        }
    }
    return @($candidates | Sort-Object InterfaceIndex | Select-Object -First 1)
}

function Get-RouteSummary([string]$Address) {
    try {
        $route = Find-NetRoute -RemoteIPAddress $Address -ErrorAction Stop |
            Where-Object { $null -ne $_.PSObject.Properties['DestinationPrefix'] } |
            Select-Object -First 1
        if ($null -eq $route) { return $null }
        $adapter = Get-NetAdapter -IncludeHidden -ErrorAction SilentlyContinue |
            Where-Object { $_.ifIndex -eq $route.InterfaceIndex } | Select-Object -First 1
        return [pscustomobject]@{
            Destination = [string]$route.DestinationPrefix
            InterfaceIndex = [int]$route.InterfaceIndex
            Interface = if ($adapter) { [string]$adapter.Name } else { 'unknown' }
            NextHop = [string]$route.NextHop
            Tunnel = if ($adapter) { Test-TunnelName ($adapter.Name + ' ' + $adapter.InterfaceDescription) } else { $false }
        }
    } catch {
        return $null
    }
}

function Show-Check([string]$Address) {
    Assert-PrivatePeer $Address
    $route = Get-RouteSummary $Address
    $physical = @(Get-PhysicalCandidate $Address) | Select-Object -First 1
    $proton = @(Get-Process -Name 'ProtonVPN*' -ErrorAction SilentlyContinue).Count -gt 0
    $tcp = Test-NetConnection -ComputerName $Address -Port $PeerLinkPort -InformationLevel Quiet -WarningAction SilentlyContinue
    [pscustomobject]@{
        Peer = $Address
        PeerLinkTcp8470 = [bool]$tcp
        ProtonVpnRunning = $proton
        SelectedRoute = $route
        DirectLanCandidate = $physical
        Guidance = if ($tcp) {
            'PeerLink is reachable; no repair is needed.'
        } elseif ($route -and $route.Tunnel) {
            'The peer is routed through a VPN tunnel. In Proton VPN enable Settings > Connection > Advanced settings > Allow LAN connections, apply/reconnect, then re-run check.'
        } else {
            'Enable Proton VPN Allow LAN connections and keep kill-switch policy unchanged. Run fix as administrator only if a direct LAN candidate is shown.'
        }
    } | ConvertTo-Json -Depth 5
}

function Invoke-RepairOperation([scriptblock]$Operation) {
    if (-not (Test-Administrator)) {
        throw 'Changing the host route or firewall rule needs one human-approved Run as administrator invocation.'
    }
    $folder = Split-Path -Parent $StateFile
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    $lock = [IO.File]::Open("$StateFile.lock", 'OpenOrCreate', 'ReadWrite', 'None')
    try { & $Operation } finally { $lock.Dispose() }
}

function Get-RepairRoute([string]$Destination, [int]$InterfaceIndex) {
    Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop |
        Where-Object { $_.DestinationPrefix -eq $Destination -and $_.InterfaceIndex -eq $InterfaceIndex }
}

function Get-RepairFirewallRule {
    Get-NetFirewallRule -PolicyStore PersistentStore -ErrorAction Stop |
        Where-Object { $_.Name -eq $RuleId }
}

function Invoke-Fix([string]$Address) {
    Assert-PrivatePeer $Address
    if (Test-Path -LiteralPath $StateFile) {
        throw "A prior repair state exists at $StateFile. Run undo before applying another repair."
    }
    $physical = @(Get-PhysicalCandidate $Address) | Select-Object -First 1
    if ($null -eq $physical) {
        throw 'No active physical adapter shares the peer subnet. The script will not guess a gateway or add a broad route.'
    }
    $destination = "$Address/32"
    $needsRoute = @(Get-RepairRoute $destination $physical.InterfaceIndex).Count -eq 0
    if (Get-RepairFirewallRule) {
        throw "A firewall rule already uses the repair identity $RuleId, but no repair state exists. Nothing was changed."
    }
    $state = [ordered]@{
        schema = 2
        peer = $Address
        destination = $destination
        interfaceIndex = [int]$physical.InterfaceIndex
        interfaceName = [string]$physical.Name
        createdRoute = $needsRoute
        createdRule = $true
        ruleId = $RuleId
        ruleName = $RuleName
    }
    # Record the exact intended changes before the first mutation. Undo also handles an absent object.
    $pendingState = "$StateFile.$PID.tmp"
    try {
        [IO.File]::WriteAllText($pendingState, ($state | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
        [IO.File]::Move($pendingState, $StateFile)
    } finally {
        if (Test-Path -LiteralPath $pendingState) { Remove-Item -LiteralPath $pendingState -Force }
    }
    $createdRoute = $false
    try {
        if ($needsRoute) {
            New-NetRoute -DestinationPrefix $destination -InterfaceIndex $physical.InterfaceIndex `
                -NextHop '0.0.0.0' -RouteMetric 1 -PolicyStore ActiveStore -Confirm:$false | Out-Null
            $createdRoute = $true
        }
        New-NetFirewallRule -Name $RuleId -DisplayName $RuleName -Direction Inbound -Action Allow `
            -Protocol TCP -LocalPort $PeerLinkPort -RemoteAddress $Address -Profile Private `
            -InterfaceAlias $physical.Name -PolicyStore PersistentStore | Out-Null
    } catch {
        $failure = $_
        $rollbackFailures = [Collections.Generic.List[string]]::new()
        try {
            if (Get-RepairFirewallRule) { $rollbackFailures.Add('the firewall rule still exists') }
        } catch {
            $rollbackFailures.Add("firewall rule lookup: $($_.Exception.Message)")
        }
        if ($needsRoute) {
            try {
                $remainingRoute = Get-RepairRoute $destination $physical.InterfaceIndex |
                    Where-Object { $_.NextHop -eq '0.0.0.0' -and $_.RouteMetric -eq 1 }
                if ($createdRoute -and $remainingRoute) {
                    $remainingRoute | Remove-NetRoute -Confirm:$false -ErrorAction Stop
                } elseif ($remainingRoute) {
                    $rollbackFailures.Add('the host route still exists')
                }
            } catch {
                $rollbackFailures.Add("host route: $($_.Exception.Message)")
            }
        }
        if ($rollbackFailures.Count -gt 0) {
            throw "$($failure.Exception.Message) Rollback incomplete: $($rollbackFailures -join '; '). Repair state retained at $StateFile; run undo to retry."
        }
        Remove-Item -LiteralPath $StateFile -Force
        throw $failure
    }
    Show-Check $Address
}

function Invoke-Undo {
    if (-not (Test-Path -LiteralPath $StateFile)) {
        throw "No repair state exists at $StateFile."
    }
    $state = Get-Content -LiteralPath $StateFile -Raw | ConvertFrom-Json
    if ($state.schema -ne 2 -or -not (Test-PrivatePeer ([string]$state.peer)) -or
        [string]$state.destination -ne (([string]$state.peer) + '/32') -or
        [int]$state.interfaceIndex -le 0 -or [string]$state.ruleId -ne $RuleId -or
        [string]$state.ruleName -ne $RuleName) {
        throw 'The saved repair state is invalid; nothing was removed.'
    }
    if ($state.createdRoute -isnot [bool] -or $state.createdRule -isnot [bool]) {
        throw 'The saved repair state is invalid; nothing was removed.'
    }
    if ($state.createdRoute) {
        $route = Get-RepairRoute $state.destination $state.interfaceIndex |
            Where-Object { $_.NextHop -eq '0.0.0.0' -and $_.RouteMetric -eq 1 }
        if ($route) { $route | Remove-NetRoute -Confirm:$false -ErrorAction Stop }
    }
    if ($state.createdRule) {
        $rule = Get-RepairFirewallRule
        if ($rule) { $rule | Remove-NetFirewallRule -ErrorAction Stop }
    }
    Remove-Item -LiteralPath $StateFile -Force
    'Removed only the exact Consilium host route and firewall rule recorded by fix.'
}

function Invoke-SelfTest {
    if (-not (Test-PrivatePeer '10.1.2.3') -or -not (Test-PrivatePeer '100.64.1.2') -or
        (Test-PrivatePeer '8.8.8.8') -or (Test-PrivatePeer '10.010.1.1') -or
        -not (Test-SameSubnet '192.168.4.2' '192.168.4.90' 24) -or
        (Test-SameSubnet '192.168.4.2' '192.168.5.90' 24) -or
        -not (Test-SameSubnet '192.168.4.2' '192.168.4.3' 31) -or
        (Test-SameSubnet '192.168.4.2' '192.168.4.4' 31) -or
        -not (Test-SameSubnet '192.168.4.2' '192.168.4.2' 32) -or
        (Test-SameSubnet '192.168.4.2' '192.168.4.3' 32) -or
        -not (Test-TunnelName 'ProtonVPN Tunnel')) {
        throw 'Self-test failed.'
    }

    # Find-NetRoute returns the local address and the selected route as separate objects.
    function Find-NetRoute {
        [CmdletBinding()]
        param([string]$RemoteIPAddress)
        [pscustomobject]@{ IPAddress = '10.8.0.3'; InterfaceIndex = 7 }
        [pscustomobject]@{ DestinationPrefix = '10.8.0.0/24'; InterfaceIndex = 7; NextHop = '0.0.0.0' }
    }
    function Get-NetAdapter {
        [CmdletBinding()]
        param([switch]$IncludeHidden)
        [pscustomobject]@{ ifIndex = 7; Name = 'ProtonVPN'; InterfaceDescription = 'Proton VPN Tunnel' }
    }
    $route = Get-RouteSummary '10.8.0.8'
    if ($null -eq $route -or $route.Destination -ne '10.8.0.0/24' -or
        $route.NextHop -ne '0.0.0.0' -or $route.InterfaceIndex -ne 7 -or -not $route.Tunnel) {
        throw 'Self-test failed to extract the selected route from Find-NetRoute.'
    }

    # Windows keeps a disconnected adapter's last address, so a matching subnet alone is not a link.
    & {
        function Get-NetIPAddress {
            [CmdletBinding()]
            param([string]$AddressFamily)
            [pscustomobject]@{ InterfaceIndex = 13; IPAddress = '192.168.4.163'; PrefixLength = 24 }
            [pscustomobject]@{ InterfaceIndex = 23; IPAddress = '192.168.4.164'; PrefixLength = 24 }
        }
        function Get-NetAdapter {
            [CmdletBinding()]
            param([switch]$IncludeHidden)
            [pscustomobject]@{ ifIndex = 13; Name = 'Wi-Fi'; InterfaceDescription = 'Fixture wireless'; HardwareInterface = $true; Status = 'Disconnected' }
            [pscustomobject]@{ ifIndex = 23; Name = 'Ethernet'; InterfaceDescription = 'Fixture wired'; HardwareInterface = $true; Status = $wiredStatus }
        }
        $wiredStatus = 'Up'
        $chosen = @(Get-PhysicalCandidate '192.168.4.90')
        if ($chosen.Count -ne 1 -or $chosen[0].InterfaceIndex -ne 23) {
            throw 'Self-test chose a disconnected adapter over the connected one.'
        }
        $wiredStatus = 'Disconnected'
        if (@(Get-PhysicalCandidate '192.168.4.90').Count -ne 0) {
            throw 'Self-test offered a repair with no connected adapter.'
        }
    }
    $folder = Join-Path ([IO.Path]::GetTempPath()) "consilium-mesh-test-$([guid]::NewGuid())"
    $StateFile = Join-Path $folder 'repair.json'
    $fixture = @{ RoutePresent = $false; PermitRemoval = $false }
    function Get-PhysicalCandidate {
        param([string]$Address)
        [pscustomobject]@{ InterfaceIndex = 7; Name = 'Fixture Ethernet' }
    }
    function Get-RepairFirewallRule {}
    function Remove-NetFirewallRule { throw 'Self-test should never remove a real firewall rule.' }
    function Get-RepairRoute {
        param([string]$Destination, [int]$InterfaceIndex)
        if ($fixture.RoutePresent) { [pscustomobject]@{ NextHop = '0.0.0.0'; RouteMetric = 1 } }
    }
    function New-NetRoute {
        [CmdletBinding(SupportsShouldProcess)]
        param($DestinationPrefix, $InterfaceIndex, $NextHop, $RouteMetric, $PolicyStore)
        if (-not (Test-Path -LiteralPath $StateFile)) { throw 'Undo record was missing before route creation.' }
        $fixture.RoutePresent = $true
    }
    function New-NetFirewallRule {
        param($Name, $DisplayName, $Direction, $Action, $Protocol, $LocalPort, $RemoteAddress,
            $Profile, $InterfaceAlias, $PolicyStore)
        throw 'Simulated firewall creation failure.'
    }
    function Remove-NetRoute {
        [CmdletBinding(SupportsShouldProcess)]
        param([Parameter(ValueFromPipeline)]$Route)
        process {
            if (-not $fixture.PermitRemoval) { throw 'Simulated route removal failure.' }
            $fixture.RoutePresent = $false
        }
    }

    New-Item -ItemType Directory -Path $folder | Out-Null
    try {
        try {
            Invoke-Fix '192.168.4.90'
            throw 'Expected repair failure.'
        } catch {
            if ($_.Exception.Message -notmatch 'Simulated firewall creation failure.*Simulated route removal failure.*Repair state retained') { throw }
        }
        if (-not $fixture.RoutePresent -or -not (Test-Path -LiteralPath $StateFile)) {
            throw 'Self-test lost the undo record after failed route rollback.'
        }
        $fixture.PermitRemoval = $true
        Invoke-Undo | Out-Null
        if ($fixture.RoutePresent -or (Test-Path -LiteralPath $StateFile)) {
            throw 'Self-test failed to retry the previously failed route rollback.'
        }
    } finally {
        Remove-Item -LiteralPath $folder -Recurse -Force
    }
    'consilium-mesh-vpn.ps1 self-test passed'
}

switch ($Action) {
    'check' { Show-Check $Peer }
    'fix' { Invoke-RepairOperation { Invoke-Fix $Peer } }
    'undo' { Invoke-RepairOperation { Invoke-Undo } }
    'self-test' { Invoke-SelfTest }
}
