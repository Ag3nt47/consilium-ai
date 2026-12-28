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
$RuleName = 'Consilium PeerLink TCP 8470 (temporary VPN repair)'
$StateFile = Join-Path $env:APPDATA 'io.github.ag3nt47.consilium\mesh-vpn-repair.json'

function ConvertTo-IPv4Number([string]$Address) {
    $parsed = [Net.IPAddress]::Parse($Address)
    if ($parsed.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork) {
        throw 'The peer must be an IPv4 address.'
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
    $mask = (([uint64]0xffffffff -shl (32 - $PrefixLength)) -band [uint64]0xffffffff)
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
            $adapter.Status -eq 'Disabled' -or (Test-TunnelName ($adapter.Name + ' ' + $adapter.InterfaceDescription))) {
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
            Sort-Object RouteMetric, InterfaceMetric | Select-Object -First 1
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

function Invoke-Fix([string]$Address) {
    Assert-PrivatePeer $Address
    if (-not (Test-Administrator)) {
        throw 'The bounded host route and firewall rule need one human-approved Run as administrator invocation.'
    }
    if (Test-Path -LiteralPath $StateFile) {
        throw "A prior repair state exists at $StateFile. Run undo before applying another repair."
    }
    $physical = @(Get-PhysicalCandidate $Address) | Select-Object -First 1
    if ($null -eq $physical) {
        throw 'No active physical adapter shares the peer subnet. The script will not guess a gateway or add a broad route.'
    }
    $destination = "$Address/32"
    $existing = @(Get-NetRoute -DestinationPrefix $destination -InterfaceIndex $physical.InterfaceIndex -ErrorAction SilentlyContinue)
    $createdRoute = $existing.Count -eq 0
    if ($createdRoute) {
        New-NetRoute -DestinationPrefix $destination -InterfaceIndex $physical.InterfaceIndex `
            -NextHop '0.0.0.0' -RouteMetric 1 -PolicyStore ActiveStore -Confirm:$false | Out-Null
    }
    $existingRule = Get-NetFirewallRule -DisplayName $RuleName -ErrorAction SilentlyContinue
    $createdRule = $null -eq $existingRule
    if ($createdRule) {
        New-NetFirewallRule -DisplayName $RuleName -Direction Inbound -Action Allow -Protocol TCP `
            -LocalPort $PeerLinkPort -Profile Private -InterfaceAlias $physical.Name | Out-Null
    }
    $state = [ordered]@{
        schema = 1
        peer = $Address
        destination = $destination
        interfaceIndex = [int]$physical.InterfaceIndex
        interfaceName = [string]$physical.Name
        createdRoute = $createdRoute
        createdRule = $createdRule
        ruleName = $RuleName
    }
    $folder = Split-Path -Parent $StateFile
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    $state | ConvertTo-Json | Set-Content -LiteralPath $StateFile -Encoding UTF8
    Show-Check $Address
}

function Invoke-Undo {
    if (-not (Test-Administrator)) {
        throw 'Undo needs one human-approved Run as administrator invocation because the original repair did.'
    }
    if (-not (Test-Path -LiteralPath $StateFile)) {
        throw "No repair state exists at $StateFile."
    }
    $state = Get-Content -LiteralPath $StateFile -Raw | ConvertFrom-Json
    if ($state.schema -ne 1 -or -not (Test-PrivatePeer ([string]$state.peer)) -or
        [string]$state.destination -ne (([string]$state.peer) + '/32') -or
        [int]$state.interfaceIndex -le 0 -or [string]$state.ruleName -ne $RuleName) {
        throw 'The saved repair state is invalid; nothing was removed.'
    }
    if ([bool]$state.createdRoute) {
        Get-NetRoute -DestinationPrefix $state.destination -InterfaceIndex $state.interfaceIndex `
            -PolicyStore ActiveStore -ErrorAction SilentlyContinue |
            Where-Object { $_.NextHop -eq '0.0.0.0' } |
            Remove-NetRoute -Confirm:$false -ErrorAction Stop
    }
    if ([bool]$state.createdRule) {
        Get-NetFirewallRule -DisplayName $RuleName -ErrorAction SilentlyContinue |
            Remove-NetFirewallRule -ErrorAction Stop
    }
    Remove-Item -LiteralPath $StateFile -Force
    'Removed only the exact Consilium host route and firewall rule recorded by fix.'
}

function Invoke-SelfTest {
    if (-not (Test-PrivatePeer '10.1.2.3') -or -not (Test-PrivatePeer '100.64.1.2') -or
        (Test-PrivatePeer '8.8.8.8') -or -not (Test-SameSubnet '192.168.4.2' '192.168.4.90' 24) -or
        (Test-SameSubnet '192.168.4.2' '192.168.5.90' 24) -or -not (Test-TunnelName 'ProtonVPN Tunnel')) {
        throw 'Self-test failed.'
    }
    'consilium-mesh-vpn.ps1 self-test passed'
}

switch ($Action) {
    'check' { Show-Check $Peer }
    'fix' { Invoke-Fix $Peer }
    'undo' { Invoke-Undo }
    'self-test' { Invoke-SelfTest }
}
