[CmdletBinding(DefaultParameterSetName = 'Candidate')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Candidate')][string]$Executable,
    [Parameter(Mandatory, ParameterSetName = 'Candidate')][string]$CandidateCommit,
    [Parameter(ParameterSetName = 'Candidate')][string]$Receipt,
    [Parameter(Mandatory, ParameterSetName = 'SelfTest')][switch]$SelfTest,
    [string]$PythonExecutable = 'python'
)

$ErrorActionPreference = 'Stop'
$outcomes = [Collections.Generic.List[object]]::new()

function Add-Outcome([string]$Check, [bool]$Passed = $true) {
    $outcomes.Add([ordered]@{ check = $Check; passed = $Passed })
}

# Exact read-only consumer from the staged Invoke-CouncilIdleDefender.ps1.
# Full source SHA256: 722293e8fc00494f4b66f78c0d650389fae90f70e489645eb8ee302b4b3ae9ae
# LF-normalized function SHA256: 549215d34ecfb594ab3021998af595270959be6808619a75e72c2305b7456bca
# No scheduling, Defender settings, or scan implementation is included in this fixture.
function Get-HivemindBusyReason {
    $configuration = Join-Path $DataDirectory 'link\link.json'
    if (!(Test-Path -LiteralPath $configuration -PathType Leaf)) { return $null }
    try {
        $link = [IO.File]::ReadAllText($configuration) | ConvertFrom-Json
        if (!$link.PSObject.Properties['enabled'] -or !$link.PSObject.Properties['peers']) { throw 'Unexpected link configuration' }
        $configuredPeers = @($link.peers | Where-Object { $_ })
        if (!$link.enabled -or !$configuredPeers.Count) { return $null }
        $path = Join-Path $DataDirectory 'hivemind-status.json'
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { return 'Authenticated linked Council idle status is unavailable.' }
        $snapshot = [IO.File]::ReadAllText($path) | ConvertFrom-Json
        if ($snapshot.version -ne 1 -or !($snapshot.PSObject.Properties['writer_pid']) -or !($snapshot.PSObject.Properties['writer_started_ms']) -or !($snapshot.PSObject.Properties['peers'])) {
            return 'Linked Council status schema or live writer identity is unavailable.'
        }
        $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        $at = [long]$snapshot.at_ms
        # The publisher writes immediately on state changes and refreshes unchanged status every thirty seconds.
        if ($at -le 0 -or $at -gt $now + 5000 -or $now - $at -gt 45000) { return 'Linked Council idle status is stale.' }
        $writerId = [int]$snapshot.writer_pid
        $writerStarted = [long]$snapshot.writer_started_ms
        if ($writerId -le 0 -or $writerStarted -le 0 -or $writerStarted -gt $at) { return 'Linked Council status has no live writer.' }
        $writer = Get-Process -Id $writerId -ErrorAction SilentlyContinue
        if (!$writer -or $writer.ProcessName -ne 'consilium' -or [math]::Abs(([DateTimeOffset]$writer.StartTime).ToUnixTimeMilliseconds() - $writerStarted) -gt 1) {
            return 'Linked Council status writer has stopped or restarted.'
        }
        if ($snapshot.state -ne 'idle' -or $snapshot.local.state -ne 'idle') { return 'Hivemind reports busy or unknown Council activity.' }
        $reports = @($snapshot.peers | Where-Object { $_ })
        if ($reports.Count -ne $configuredPeers.Count) { return 'Not every linked Council peer has an idle report.' }
        foreach ($peer in $configuredPeers) {
            $match = @($reports | Where-Object { $_.node -ceq $peer.node_id })
            if ($match.Count -ne 1 -or $match[0].state -ne 'idle') { return 'A linked Council peer is busy or unknown.' }
            $reportedAt = [long]$match[0].at_ms
            if ($reportedAt -le 0 -or $reportedAt -gt $at -or $at - $reportedAt -gt 10000) {
                return 'A linked Council peer report was stale when published.'
            }
        }
        return $null
    } catch {
        return 'Linked Council idle status could not be verified.'
    }
}

function Test-PathUnder([string]$Child, [string]$Parent) {
    $prefix = [IO.Path]::GetFullPath($Parent).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
    return [IO.Path]::GetFullPath($Child).StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)
}

function Test-ConsumerSource {
    $tokens = $null
    $errors = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($PSCommandPath, [ref]$tokens, [ref]$errors)
    if ($errors.Count) { throw 'The acceptance wrapper could not be parsed.' }
    $function = $ast.Find({ param($node)
        $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Get-HivemindBusyReason'
    }, $true)
    if (!$function) { throw 'The staged consumer is missing.' }
    $normalized = $function.Extent.Text.Replace("`r`n", "`n")
    $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($normalized))).ToLowerInvariant()
    if ($hash -cne '549215d34ecfb594ab3021998af595270959be6808619a75e72c2305b7456bca') {
        throw 'The copied Defender consumer differs from the staged read-only function.'
    }
    Write-Host 'PASS exact staged Defender consumer function'
}

function New-ExclusivePortReservation([int]$Port) {
    $socket = [Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::InterNetwork,
        [Net.Sockets.SocketType]::Stream, [Net.Sockets.ProtocolType]::Tcp)
    try {
        $socket.ExclusiveAddressUse = $true
        $socket.Bind([Net.IPEndPoint]::new([Net.IPAddress]::Any, $Port))
        return $socket
    } catch {
        $socket.Dispose()
        throw
    }
}

function Test-PortReservation {
    # Use an ephemeral port in the local self-test, never the product's port.
    $reservation = New-ExclusivePortReservation 0
    $contender = [Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::InterNetwork,
        [Net.Sockets.SocketType]::Stream, [Net.Sockets.ProtocolType]::Tcp)
    $loopback = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    try {
        $rejected = $false
        try { $contender.Bind($reservation.LocalEndPoint) }
        catch [Net.Sockets.SocketException] { $rejected = $true }
        if (!$rejected) { throw 'The exclusive wildcard reservation allowed a second bind.' }

        $loopback.Start()
        $client = [Net.Sockets.TcpClient]::new()
        try {
            $client.Connect([Net.IPAddress]::Loopback, $loopback.LocalEndpoint.Port)
            $accepted = $loopback.AcceptTcpClient()
            $accepted.Dispose()
        } finally { $client.Dispose() }
        Write-Host 'PASS non-listening wildcard reservation blocks a second bind and preserves independent loopback connections'
    } finally {
        $loopback.Stop()
        $contender.Dispose()
        $reservation.Dispose()
    }
}

$python = (Get-Command $PythonExecutable -CommandType Application | Select-Object -First 1).Source
$fixtureSource = Join-Path $PSScriptRoot 'windows-hivemind-loopback-peer.py'
Test-ConsumerSource
Add-Outcome 'exact staged Defender consumer'
Test-PortReservation
Add-Outcome 'exclusive non-listening wildcard port reservation'
& $python -B -u $fixtureSource --self-test
if ($LASTEXITCODE -ne 0) { throw 'The synthetic PeerLink fixture self-test failed.' }
Add-Outcome 'PeerLink signature and loopback self-test'
if ($SelfTest) { return }

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Candidate acceptance requires a disposable GitHub-hosted Windows runner.'
}
if (!$env:APPDATA -or !$env:RUNNER_TEMP) { throw 'Runner profile or temporary directory is unavailable.' }
$roaming = [Environment]::GetFolderPath('ApplicationData')
if (!$roaming -or (Test-Path -LiteralPath (Join-Path $roaming 'consilium/messaging.json'))) {
    throw 'A global messaging configuration exists. The candidate was not launched.'
}
if (@(Get-Process -Name consilium -ErrorAction SilentlyContinue).Count) { throw 'A Consilium process already exists on this runner.' }
if ($CandidateCommit -cnotmatch '^[0-9a-f]{40}$') { throw 'Require a full lowercase candidate SHA.' }

if ($Receipt) {
    $Receipt = [IO.Path]::GetFullPath($Receipt)
    if ((Test-Path -LiteralPath $Receipt) -or !(Test-Path -LiteralPath ([IO.Path]::GetDirectoryName($Receipt)) -PathType Container) -or
        (!(Test-PathUnder $Receipt $env:RUNNER_TEMP) -and
         (!$env:GITHUB_WORKSPACE -or !(Test-PathUnder $Receipt $env:GITHUB_WORKSPACE)))) {
        throw 'The receipt must be a fresh path in an existing runner workspace or temporary directory.'
    }
}

$candidateFile = Get-Item -LiteralPath $Executable
if ($candidateFile.Name -cne 'consilium.exe' -or ($candidateFile.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    (!(Test-PathUnder $candidateFile.FullName $env:RUNNER_TEMP) -and
     (!$env:GITHUB_WORKSPACE -or !(Test-PathUnder $candidateFile.FullName $env:GITHUB_WORKSPACE)))) {
    throw 'Use the verified portable consilium.exe artifact in the runner workspace or temporary directory.'
}
$candidateFolder = $candidateFile.DirectoryName
if (([IO.File]::ReadAllText((Join-Path $candidateFolder 'CANDIDATE_COMMIT.txt'))).Trim() -cne $CandidateCommit) {
    throw 'The portable artifact is for a different commit.'
}
$sums = ([IO.File]::ReadAllText((Join-Path $candidateFolder 'SHA256SUMS.txt'))).Trim()
$digest = [regex]::Match($sums, '^([0-9a-f]{64}) \*consilium\.exe$')
if (!$digest.Success) { throw 'Invalid portable artifact digest manifest.' }
$executableSha = (Get-FileHash -LiteralPath $candidateFile.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
if ($executableSha -cne $digest.Groups[1].Value) {
    throw 'The candidate executable does not match its verified artifact digest.'
}
Write-Host "PASS verified portable candidate $CandidateCommit"
Add-Outcome 'verified portable candidate commit and executable digest'

$testRoot = Join-Path $env:RUNNER_TEMP ('consilium-hivemind-smoke-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot | Out-Null
$fixtureCopy = Join-Path $testRoot 'loopback_peer.py'
Copy-Item -LiteralPath $fixtureSource -Destination $fixtureCopy
$fixtureLog = Join-Path $testRoot 'fixture.stdout.log'
$fixtureError = Join-Path $testRoot 'fixture.stderr.log'
$DataDirectory = $null
$modeFile = $null
$fixtureProcess = $null
$candidateProcess = $null
$portBlocker = $null
$peerNode = $null

function Set-FixtureMode([string]$Mode) {
    [IO.File]::WriteAllText($modeFile, "$Mode`n", [Text.UTF8Encoding]::new($false))
}

function Read-HivemindStatus {
    if ($candidateProcess.HasExited) { throw 'The isolated Consilium candidate exited unexpectedly.' }
    if ($fixtureProcess.HasExited) { throw 'The synthetic peer fixture exited unexpectedly.' }
    if (!(Test-Path -LiteralPath (Join-Path $DataDirectory 'deliberate_quit.flag'))) {
        throw 'The disposable candidate crash-suppression flag is missing.'
    }
    $path = Join-Path $DataDirectory 'hivemind-status.json'
    try { $snapshot = [IO.File]::ReadAllText($path) | ConvertFrom-Json }
    catch { return $null }
    $started = ([DateTimeOffset]$candidateProcess.StartTime).ToUnixTimeMilliseconds()
    if ($snapshot.version -ne 1 -or $snapshot.writer_pid -ne $candidateProcess.Id -or
        [math]::Abs([long]$snapshot.writer_started_ms - $started) -gt 1 -or
        [long]$snapshot.writer_started_ms -gt [long]$snapshot.at_ms) {
        throw 'The live status writer identity differs from the verified candidate process.'
    }
    $reports = @($snapshot.peers | Where-Object { $_ })
    if ($reports.Count -ne 1 -or $reports[0].node -cne $peerNode) {
        throw 'The status contains a peer other than the synthetic fixture.'
    }
    return $snapshot
}

function Wait-Status {
    param([string]$Label, [string]$Aggregate, [string]$PeerState, [string]$LocalState = 'idle',
          [ValidateSet('Any', 'Present', 'Missing')][string]$PeerTimestamp = 'Any',
          [int]$DoingTasks = -1, [int]$Turns = -1, [int]$TimeoutSeconds = 50)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $last = $null
    $reason = $null
    while ($timer.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        $last = Read-HivemindStatus
        if ($null -ne $last -and $last.state -eq $Aggregate -and $last.local.state -eq $LocalState -and
            $last.peers[0].state -eq $PeerState -and
            ($PeerTimestamp -eq 'Any' -or ($PeerTimestamp -eq 'Present' -and [long]$last.peers[0].at_ms -gt 0) -or
             ($PeerTimestamp -eq 'Missing' -and $null -eq $last.peers[0].at_ms)) -and
            ($DoingTasks -lt 0 -or $last.local.doing_tasks -eq $DoingTasks) -and
            ($Turns -lt 0 -or $last.local.turns -eq $Turns)) {
            $reason = Get-HivemindBusyReason
            if (($Aggregate -eq 'idle' -and $null -eq $reason) -or
                ($Aggregate -ne 'idle' -and ![string]::IsNullOrWhiteSpace($reason))) {
                Write-Host "PASS $Label ($Aggregate; local $LocalState; peer $PeerState)"
                Add-Outcome $Label
                return $last
            }
        }
        Start-Sleep -Milliseconds 250
    }
    if ($last) { Write-Host ($last | ConvertTo-Json -Depth 5 -Compress) }
    throw "Timed out waiting for $Label. Consumer reason: $reason"
}

function Use-BoardLock([scriptblock]$Action) {
    $lockPath = Join-Path $DataDirectory 'conversations/network.tasks.lock'
    $share = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
    $stream = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, $share)
    $locked = $false
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        while (!$locked -and $timer.Elapsed.TotalSeconds -lt 5) {
            try { $stream.Lock(0, 1); $locked = $true }
            catch [IO.IOException] { Start-Sleep -Milliseconds 100 }
        }
        if (!$locked) { throw 'Could not acquire the isolated canonical board lock.' }
        & $Action
    } finally {
        try {
            if ($locked) { $stream.Unlock(0, 1) }
        } finally { $stream.Dispose() }
    }
}

function Write-Board([string]$Text) {
    $path = Join-Path $DataDirectory 'conversations/network.tasks.json'
    $temporary = $path + '.' + [guid]::NewGuid().ToString('N') + '.tmp'
    try {
        [IO.File]::WriteAllText($temporary, $Text, [Text.UTF8Encoding]::new($false))
        for ($attempt = 0; $attempt -lt 20; $attempt++) {
            try { [IO.File]::Move($temporary, $path, $true); return }
            catch [IO.IOException] { Start-Sleep -Milliseconds 50 }
        }
        throw 'Could not atomically replace the synthetic board.'
    } finally {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary }
    }
}

function Test-LocalActivity {
    $original = Use-BoardLock {
        $path = Join-Path $DataDirectory 'conversations/network.tasks.json'
        $saved = [IO.File]::ReadAllText($path)
        $board = $saved | ConvertFrom-Json -AsHashtable
        if ($board.version -ne 1 -or $board.id -ne 'network-task-board-v1' -or !$board.legacy_migrated -or
            @($board.board.tasks).Count -or $board.records.Count -or $board.tombstones.Count) {
            throw 'Expected the fixture-owned empty canonical board.'
        }
        $task = [ordered]@{ id = 1; title = 'Synthetic Hivemind acceptance'; owner = 'human'; status = 'doing';
                           by = 'human'; updated = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
        $board.counter = [long]$board.counter + 1
        $board.next_floor = [math]::Max(1, [long]$board.next_floor)
        $board.preferred_floor = [math]::Max(1, [long]$board.preferred_floor)
        $board.board.tasks = @($task)
        $board.board.next = $board.next_floor
        $key = "$($board.replica):$($board.counter.ToString('x16'))"
        $board.records[$key] = @{ key = $key; preferred_id = 1; task = $task;
                                 revision = @{ counter = $board.counter; replica = $board.replica } }
        Write-Board ($board | ConvertTo-Json -Depth 12)
        return $saved
    }
    try {
        $null = Wait-Status 'local canonical doing task blocks idle' busy idle -LocalState busy -DoingTasks 1
    } finally {
        Use-BoardLock { Write-Board $original }
    }
    $null = Wait-Status 'empty board restores idle' idle idle -DoingTasks 0

    $turnPath = Join-Path $DataDirectory ('conversations/' + [guid]::NewGuid().ToString() + '.turn.lock')
    $share = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
    $turn = [IO.File]::Open($turnPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::ReadWrite, $share)
    $locked = $false
    try {
        $turn.Lock(0, 1)
        $locked = $true
        $null = Wait-Status 'local held turn lock blocks idle' busy idle -LocalState busy -Turns 1
    } finally {
        try {
            if ($locked) { $turn.Unlock(0, 1) }
        } finally {
            $turn.Dispose()
            Remove-Item -LiteralPath $turnPath -ErrorAction SilentlyContinue
        }
    }
    $null = Wait-Status 'released turn lock restores idle' idle idle -Turns 0
}

function Test-Refresh {
    $first = Wait-Status 'idle before periodic refresh' idle idle -PeerTimestamp Present
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 45) {
        $snapshot = Read-HivemindStatus
        if ($snapshot) {
            if ($snapshot.state -ne 'idle' -or $snapshot.local.state -ne 'idle' -or $snapshot.peers[0].state -ne 'idle' -or
                $null -ne (Get-HivemindBusyReason)) { throw 'Idle did not remain stable during periodic refresh.' }
            $delta = [long]$snapshot.at_ms - [long]$first.at_ms
            if ($delta -ge 29000 -and $delta -le 45000) {
                Write-Host "PASS unchanged status refreshed after $delta ms and consumer still permits idle"
                Add-Outcome 'unchanged status refresh and idle consumer'
                return
            }
        }
        Start-Sleep -Milliseconds 500
    }
    throw 'The unchanged idle status did not refresh within its 45-second consumer window.'
}

function Stop-Candidate {
    if (!$candidateProcess) { return }
    try {
        # The prelaunch marker also covers an abnormal exit before this cleanup runs.
        $flag = Join-Path $DataDirectory 'deliberate_quit.flag'
        if (!(Test-Path -LiteralPath $flag)) { [IO.File]::WriteAllText($flag, "fixture complete`n") }
    } finally {
        if (!$candidateProcess.HasExited -and
            (!$candidateProcess.CloseMainWindow() -or !$candidateProcess.WaitForExit(10000))) {
            $candidateProcess.Kill($true)
            if (!$candidateProcess.WaitForExit(10000)) { throw 'The isolated candidate could not be stopped.' }
        }
    }
}

$acceptancePassed = $false
try {
    # Hosted only, with no pre-existing Consilium. Reserve the exact wildcard address the
    # product binds, without ever listening or providing an inbound service on its port.
    $portBlocker = New-ExclusivePortReservation 8470

    $fixtureProcess = Start-Process -FilePath $python -ArgumentList @('-B', '-u', ('"' + $fixtureCopy + '"'), '--serve') `
        -WorkingDirectory $testRoot -WindowStyle Hidden -RedirectStandardOutput $fixtureLog `
        -RedirectStandardError $fixtureError -PassThru
    $ready = $null
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 20 -and !$fixtureProcess.HasExited) {
        $line = Get-Content -LiteralPath $fixtureLog -ErrorAction SilentlyContinue | Where-Object { $_.StartsWith('READY ') } | Select-Object -First 1
        if ($line) { $ready = $line.Substring(6) | ConvertFrom-Json; break }
        Start-Sleep -Milliseconds 100
    }
    if (!$ready) { throw 'The loopback fixture did not provide its disposable profile.' }
    foreach ($path in @($ready.profile, $ready.webview, $ready.mode_file)) {
        if (!(Test-PathUnder $path $testRoot)) { throw 'A fixture path escaped the runner temporary directory.' }
    }
    if ($ready.endpoint -cnotmatch '^127\.0\.0\.1:[0-9]+$' -or $ready.endpoint -eq '127.0.0.1:8470') {
        throw 'The fixture should expose only its high loopback port.'
    }
    $DataDirectory = $ready.profile
    $modeFile = $ready.mode_file
    $peerNode = $ready.peer
    Set-FixtureMode disconnect
    # The exact Windows guardian checks this marker after an abnormal exit. A disposable smoke
    # candidate must never relaunch itself if it crashes during acceptance.
    [IO.File]::WriteAllText((Join-Path $DataDirectory 'deliberate_quit.flag'), "hosted fixture`n")

    $start = [Diagnostics.ProcessStartInfo]::new($candidateFile.FullName)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $candidateFolder
    foreach ($name in @($start.Environment.Keys)) {
        if ($name -match '(?i)^(CONSILIUM_|WEBVIEW2_)|(?:^|_)(?:TOKEN|SECRET|PASSWORD|API_KEY|AUTH_KEY|ACCESS_KEY|PRIVATE_KEY|CREDENTIALS?)(?:_|$)') {
            $null = $start.Environment.Remove($name)
        }
    }
    $start.Environment['CONSILIUM_DATA'] = $DataDirectory
    $start.Environment['WEBVIEW2_USER_DATA_FOLDER'] = $ready.webview
    $start.Environment['CONSILIUM_NO_WARM_AGY'] = '1'
    $candidateProcess = [Diagnostics.Process]::Start($start)
    $null = Wait-Status 'initial configured peer is unknown before authentication' unknown unknown -PeerTimestamp Missing
    if (@(Get-NetTCPConnection -State Listen | Where-Object { $_.LocalPort -eq 8470 }).Count) {
        throw 'A listener unexpectedly acquired the reserved normal PeerLink port.'
    }
    Add-Outcome 'candidate could not advertise the default PeerLink port'

    $phases = @(
        @{ Mode = 'idle'; State = 'idle'; Peer = 'idle'; Seen = 'Present'; Label = 'authenticated peer allows idle' },
        @{ Mode = 'busy'; State = 'busy'; Peer = 'busy'; Seen = 'Present'; Label = 'authenticated peer busy blocks idle' },
        @{ Mode = 'unknown'; State = 'unknown'; Peer = 'unknown'; Seen = 'Present'; Label = 'authenticated unknown blocks idle' },
        @{ Mode = 'idle'; State = 'idle'; Peer = 'idle'; Seen = 'Present'; Label = 'fresh idle restores eligibility' },
        @{ Mode = 'stale'; State = 'unknown'; Peer = 'unknown'; Seen = 'Missing'; Label = 'stale signed observation blocks idle' },
        @{ Mode = 'idle'; State = 'idle'; Peer = 'idle'; Seen = 'Present'; Label = 'fresh idle follows stale report' },
        @{ Mode = 'missing'; State = 'unknown'; Peer = 'unknown'; Seen = 'Missing'; Label = 'missing signed activity blocks idle' },
        @{ Mode = 'idle'; State = 'idle'; Peer = 'idle'; Seen = 'Present'; Label = 'fresh idle follows missing report' },
        @{ Mode = 'silent'; State = 'unknown'; Peer = 'unknown'; Seen = 'Any'; Label = 'silent authenticated connection blocks idle' },
        @{ Mode = 'idle'; State = 'idle'; Peer = 'idle'; Seen = 'Present'; Label = 'reconnect after silence restores idle' },
        @{ Mode = 'disconnect'; State = 'unknown'; Peer = 'unknown'; Seen = 'Any'; Label = 'disconnected peer blocks idle' },
        @{ Mode = 'idle'; State = 'idle'; Peer = 'idle'; Seen = 'Present'; Label = 'authenticated reconnect restores idle' }
    )
    foreach ($phase in $phases) {
        Set-FixtureMode $phase.Mode
        $null = Wait-Status $phase.Label $phase.State $phase.Peer -PeerTimestamp $phase.Seen
    }

    Test-LocalActivity
    Test-Refresh
    Stop-Candidate
    if ([string]::IsNullOrWhiteSpace((Get-HivemindBusyReason))) { throw 'The consumer allowed idle after the live writer stopped.' }
    Write-Host 'PASS stopped writer blocks idle'
    Add-Outcome 'stopped writer blocks idle'
    $acceptancePassed = $true
    Write-Host "PASS Hivemind candidate $CandidateCommit (disposable fixture $testRoot)"
} catch {
    Add-Outcome 'candidate acceptance' $false
    throw
} finally {
    try {
        try { Stop-Candidate } finally {
            try {
                try {
                    if ($modeFile) { Set-FixtureMode stop }
                } finally {
                    if ($fixtureProcess -and !$fixtureProcess.HasExited -and !$fixtureProcess.WaitForExit(5000)) {
                        $fixtureProcess.Kill($true)
                        if (!$fixtureProcess.WaitForExit(5000)) { throw 'The fixture peer process could not be stopped.' }
                    }
                }
            } finally {
                if ($portBlocker) { $portBlocker.Dispose() }
                if ($fixtureProcess) { $fixtureProcess.Dispose() }
                if ($candidateProcess) { $candidateProcess.Dispose() }
            }
        }
    } catch {
        $acceptancePassed = $false
        Add-Outcome 'fixture shutdown' $false
        throw
    } finally {
        if ($Receipt) {
            $result = [ordered]@{ candidate_commit = $CandidateCommit; executable_sha256 = $executableSha;
                                  passed = $acceptancePassed; checks = $outcomes.ToArray() }
            $receiptStream = [IO.File]::Open($Receipt, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
            try {
                $bytes = [Text.Encoding]::UTF8.GetBytes(($result | ConvertTo-Json -Depth 5))
                $receiptStream.Write($bytes, 0, $bytes.Length)
            } finally { $receiptStream.Dispose() }
        }
    }
}
