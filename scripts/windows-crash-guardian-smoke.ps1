param([string]$OutputDirectory, [switch]$OrdinaryProfilePaths, [string]$GuardianTemplate)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'This fixture needs Windows.' }
if ($PSVersionTable.PSEdition -ne 'Desktop' -or $PSVersionTable.PSVersion.Major -ne 5) {
    throw 'Run this fixture with the native WindowsPowerShell/v1.0/powershell.exe (5.1).'
}
$root = Split-Path -Parent $PSScriptRoot
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $root 'test-artifacts' }
$base = [IO.Directory]::CreateDirectory([IO.Path]::GetFullPath($OutputDirectory)).FullName
$output = Join-Path $base ('crash-guardian-' + [Guid]::NewGuid().ToString('N'))
if (Test-Path -LiteralPath $output) { throw 'The disposable fixture directory already exists.' }
$output = [IO.Directory]::CreateDirectory($output).FullName
if (-not $GuardianTemplate) { $GuardianTemplate = Join-Path $root 'src-tauri\src\crash_guardian.ps1' }
$template = [IO.File]::ReadAllText($GuardianTemplate)
# Compile the production native identity/session probes in the test driver too.
$native = [regex]::Match($template, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@").Groups[1].Value
Add-Type -TypeDefinition $native
$fixture = Join-Path $output 'CrashGuardianFixture.exe'
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $compiler /nologo /target:winexe "/out:$fixture" (Join-Path $root 'tests\fixtures\crash-guardian-process.cs')
if ($LASTEXITCODE -ne 0) { throw 'The separate native fixture did not compile.' }
# Match Rust's extended Win32 path support instead of the .NET fixture's legacy default.
[IO.File]::WriteAllText(($fixture + '.config'), '<configuration><runtime><AppContextSwitchOverrides value="Switch.System.IO.UseLegacyPathHandling=false;Switch.System.IO.BlockLongPaths=false" /></runtime></configuration>')
$nativePowerShell = Join-Path ([Environment]::GetFolderPath('System')) 'WindowsPowerShell\v1.0\powershell.exe'
$originalProfile = $env:CONSILIUM_DATA
$guardianTimeoutSeconds = 30
$guardianTimeoutMilliseconds = $guardianTimeoutSeconds * 1000
$cases = [Collections.Generic.List[object]]::new()
$owned = [Collections.Generic.List[object]]::new()
$ownedCases = [Collections.Generic.List[string]]::new()

function Assert($condition, [string]$message) { if (-not $condition) { throw $message } }
function Quote([string]$text) { return "'" + $text.Replace("'", "''") + "'" }
function Wait-For([scriptblock]$condition, [int]$seconds, [string]$message) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        try { if (& $condition) { return } } catch [IO.IOException] { }
        if ($timer.Elapsed.TotalSeconds -ge $seconds) { throw $message }
        Start-Sleep -Milliseconds 50
    }
}
function New-Case([string]$name, [int]$exitCode = 17, [string]$mode = 'hold') {
    $data = [IO.Directory]::CreateDirectory((Join-Path $output $name)).FullName
    $ownedCases.Add($data)
    [void][IO.Directory]::CreateDirectory((Join-Path $data 'watchdog'))
    $key = [ConsiliumCrashNative]::ProfileKey($data)
    [IO.File]::WriteAllText((Join-Path $data 'fixture.mutex'), $key)
    [IO.File]::WriteAllText((Join-Path $data 'fixture.mode'), $mode)
    $env:CONSILIUM_DATA = $data
    $process = Start-Process -FilePath $fixture -ArgumentList @('watch', [string]$exitCode) -WindowStyle Hidden -PassThru
    $null = $process.Handle
    $owned.Add($process)
    Wait-For { Test-Path -LiteralPath (Join-Path $data 'fixture-original.ready') } 10 'Original fixture did not start.'
    return @{name=$name;data=$data;key=$key;process=$process;ready=(Join-Path $data 'guardian.ready');arm=(Join-Path $data 'guardian.arm')}
}
function Start-Guardian($case, [long]$ticksOffset = 0, [string]$targetOverride = '', [switch]$ThroughJob) {
    $generation = [Guid]::NewGuid().ToString('N')
    $case.ready = Join-Path $case.data ("guardian-$generation.ready")
    $case.arm = Join-Path $case.data ("guardian-$generation.arm")
    # Production Rust supplies canonical paths. WinPS5 -File and WMI accept these,
    # but its provider-specific Join-Path throws before a guardian can log or arm.
    $scriptData = if ($OrdinaryProfilePaths) { $case.data } else { '\\?\' + $case.data }
    $scriptReady = if ($OrdinaryProfilePaths) { $case.ready } else { '\\?\' + $case.ready }
    $scriptArm = if ($OrdinaryProfilePaths) { $case.arm } else { '\\?\' + $case.arm }
    $case.script_data = $scriptData
    $target = if ($targetOverride) { $targetOverride } else { $fixture }
    $ticks = $case.process.StartTime.ToUniversalTime().Ticks + $ticksOffset
    $prefix = @(
        ('$oldPid = ' + $case.process.Id),
        ('$oldStartedTicks = [int64]' + $ticks),
        ('$target = ' + (Quote $target)),
        ('$data = ' + (Quote $scriptData)),
        ('$profileMutex = ' + (Quote $case.key)),
        ('$readyPath = ' + (Quote $scriptReady)),
        ('$armPath = ' + (Quote $scriptArm))
    ) -join [Environment]::NewLine
    $helper = Join-Path $case.data ("guardian-$generation.ps1")
    if (-not $OrdinaryProfilePaths) { $helper = '\\?\' + $helper }
    [IO.File]::WriteAllText($helper, $prefix + [Environment]::NewLine + $template, [Text.UTF8Encoding]::new($true))
    if ($ThroughJob) {
        $launcher = Join-Path $case.data 'launcher.ps1'
        if (-not $OrdinaryProfilePaths) { $launcher = '\\?\' + $launcher }
        $workingDirectory = [IO.Path]::GetDirectoryName($helper)
        $command = '"' + $nativePowerShell + '" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $helper + '"'
        $launchScript = @"
`$ErrorActionPreference='Stop'
`$si=New-CimInstance -CimClass (Get-CimClass -ClassName Win32_ProcessStartup) -ClientOnly -Property @{ShowWindow=[uint16]0}
`$result=Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine=$(Quote $command);CurrentDirectory=$(Quote $workingDirectory);ProcessStartupInformation=`$si}
if(`$result.ReturnValue -ne 0){throw 'WMI rejected fixture guardian launch.'}
"@
        [IO.File]::WriteAllText($launcher, $launchScript, [Text.UTF8Encoding]::new($true))
        $jobReceipt = Join-Path $case.data 'job-escape.txt'
        $jobArgs = @('jobhost', $launcher, $case.ready, $jobReceipt) | ForEach-Object { '"' + $_ + '"' }
        $hostProcess = Start-Process -FilePath $fixture -ArgumentList ($jobArgs -join ' ') -WindowStyle Hidden -PassThru
        $owned.Add($hostProcess)
        Wait-For { Test-Path -LiteralPath $jobReceipt } 35 'The job fixture did not verify the detached helper.'
        Assert ([IO.File]::ReadAllText($jobReceipt) -eq 'outside') 'Guardian remained in the GUI launcher job.'
        Assert ($hostProcess.WaitForExit(5000)) 'Disposable job host did not exit.'
        $guardian = Get-Process -Id ([int][IO.File]::ReadAllText($case.ready))
    } else {
        $guardian = Start-Process -FilePath $nativePowerShell -ArgumentList @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', ('"'+$helper+'"')) -WindowStyle Hidden -PassThru
    }
    $null = $guardian.Handle
    Assert ($guardian.SessionId -eq $case.process.SessionId) 'Guardian was launched outside the original GUI session.'
    $owned.Add($guardian)
    $case.guardian = $guardian
    if ($ticksOffset -ne 0) {
        Assert ($guardian.WaitForExit(10000)) 'Identity mismatch did not refuse promptly.'
        Assert ($guardian.ExitCode -ne 0) 'Identity mismatch was accepted.'
        Assert (-not (Test-Path -LiteralPath $case.ready)) 'Identity mismatch promised readiness.'
        return
    }
    Wait-For { Test-Path -LiteralPath $case.ready } $guardianTimeoutSeconds 'Guardian did not confirm its exact process identity.'
    Assert ([int][IO.File]::ReadAllText($case.ready) -eq $guardian.Id) 'Readiness came from a different helper.'
    [IO.File]::WriteAllText($case.arm, 'armed')
    $coverage = Join-Path $case.data ("watchdog\crash-{0}-{1}.coverage.json" -f $case.process.Id, $ticks)
    Wait-For { Test-Path -LiteralPath $coverage } $guardianTimeoutSeconds 'Guardian did not publish armed coverage.'
}
function Finish-Original($case) {
    [IO.File]::WriteAllText((Join-Path $case.data 'fixture-original.stop'), 'stop')
    Assert ($case.process.WaitForExit(5000)) 'Original fixture did not exit.'
}
function Starts($case) {
    $path = Join-Path $case.data 'fixture-starts.log'
    if (-not (Test-Path -LiteralPath $path)) { return @() }
    return @([IO.File]::ReadAllLines($path))
}
function Stop-Replacements($case) {
    [IO.File]::WriteAllText((Join-Path $case.data 'fixture-replacement.stop'), 'stop')
    foreach ($line in @(Starts $case)) {
        $id = [int]($line -split '\|', 2)[0]
        $process = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($null -ne $process) { try { Assert ($process.WaitForExit(5000)) 'Replacement fixture did not stop.' } finally { $process.Dispose() } }
    }
}
function Passed($case, [int]$count) {
    Assert (@(Starts $case).Count -eq $count) ($case.name + ': replacement count differs.')
    $cases.Add(@{name=$case.name;status='passed';replacements=$count})
}

try {
    $case = New-Case 'abnormal-exit'
    Start-Guardian $case
    Finish-Original $case
    Wait-For { @(Starts $case).Count -eq 1 } 15 'Abnormal exit did not start a replacement.'
    $line = @(Starts $case)[0] -split '\|', 3
    Assert ($line[1] -eq $case.script_data -and [ConsiliumCrashNative]::ProfileKey($line[1]) -eq $case.key) 'Replacement inherited a different physical profile.'
    Assert ([int]$line[2] -eq [Diagnostics.Process]::GetCurrentProcess().SessionId) 'Replacement was outside the interactive user session.'
    Stop-Replacements $case
    Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Guardian did not stop after replacement clean exit.'
    Passed $case 1

    $case = New-Case 'normal-close' 0
    Start-Guardian $case
    Finish-Original $case
    Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Clean exit was not accepted.'
    Passed $case 0

    $case = New-Case 'session-termination-exit' -1073741510
    Start-Guardian $case
    Finish-Original $case
    Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Session termination exit was restarted.'
    Passed $case 0

    $case = New-Case 'identity-mismatch' 0
    Start-Guardian $case -ticksOffset 1
    Finish-Original $case
    Passed $case 0

    $case = New-Case 'extended-path-identity' 0
    Start-Guardian $case -targetOverride ('\\?\' + $fixture)
    Finish-Original $case
    Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Extended path clean exit did not finish.'
    Passed $case 0

    foreach ($guard in @('update', 'deliberate-quit', 'retry-limit', 'future-budget', 'negative-budget', 'malformed-budget', 'oversized-budget')) {
        $case = New-Case $guard
        Start-Guardian $case
        if ($guard -eq 'update') {
            [void][IO.Directory]::CreateDirectory((Join-Path $case.data 'update'))
            [IO.File]::WriteAllText((Join-Path $case.data 'update\installing.lock'), 'fixture')
        } elseif ($guard -eq 'deliberate-quit') {
            [IO.File]::WriteAllText((Join-Path $case.data 'deliberate_quit.flag'), 'fixture')
        } elseif ($guard -eq 'malformed-budget') {
            [IO.File]::WriteAllText((Join-Path $case.data 'watchdog\crash-restarts.json'), '{malformed')
        } elseif ($guard -eq 'oversized-budget') {
            [IO.File]::WriteAllText((Join-Path $case.data 'watchdog\crash-restarts.json'), (' ' * 32769))
        } else {
            $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            $attempts = if ($guard -eq 'future-budget') { @($now + 60000) } elseif ($guard -eq 'negative-budget') { @(-1) } else { @($now, $now, $now) }
            [IO.File]::WriteAllText((Join-Path $case.data 'watchdog\crash-restarts.json'), (@{schema=1;attempts=@($attempts)} | ConvertTo-Json -Compress))
        }
        Finish-Original $case
        Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) ($guard + ': suppression did not finish.')
        Passed $case 0
    }

    $case = New-Case 'existing-replacement'
    Start-Guardian $case
    $env:CONSILIUM_DATA = $case.data
    $existing = Start-Process -FilePath $fixture -WindowStyle Hidden -PassThru
    $owned.Add($existing)
    Wait-For { @(Starts $case).Count -eq 1 } 5 'Existing replacement fixture did not start.'
    Finish-Original $case
    Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Guardian ignored the live profile admission owner.'
    Assert (-not $existing.HasExited) 'Guardian stopped an existing replacement.'
    Stop-Replacements $case
    Passed $case 1

    foreach ($lockName in @('exit.lock', 'detached-exit.lock')) {
        $case = New-Case ('coordination-' + $lockName)
        Start-Guardian $case
        $coordination = [IO.File]::Open((Join-Path $case.data ('watchdog\' + $lockName)), 'OpenOrCreate', 'ReadWrite', 'ReadWrite')
        try {
            $coordination.Lock(0, 1)
            Finish-Original $case
            Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Guardian ignored existing exit coordination.'
            Passed $case 0
        } finally { $coordination.Dispose() }
    }

    $case = New-Case ("locked-log handoff space ' Unicode " + [char]0x03bb)
    $diagnosticLock = [IO.File]::Open((Join-Path $case.data 'watchdog\crash.log'), 'OpenOrCreate', 'ReadWrite', 'None')
    try {
    Start-Guardian $case
    $firstGuardian = $case.guardian
    Finish-Original $case
    Wait-For { @(Starts $case).Count -eq 1 } 15 'Handoff fixture did not recover its first crash.'
    $replacementId = [int]((@(Starts $case)[0] -split '\|', 2)[0])
    $replacementProcess = Get-Process -Id $replacementId
    $null = $replacementProcess.Handle
    $owned.Add($replacementProcess)
    $handoff = @{name=$case.name;data=$case.data;key=$case.key;process=$replacementProcess}
    Start-Guardian $handoff
    Assert ($firstGuardian.WaitForExit($guardianTimeoutMilliseconds)) 'Original guardian did not transfer to the armed replacement guardian.'
    [IO.File]::WriteAllText((Join-Path $case.data 'fixture-replacement.stop'), '17')
    Assert ($replacementProcess.WaitForExit(5000)) 'Handoff fixture did not exit abnormally.'
    Remove-Item -LiteralPath (Join-Path $case.data 'fixture-replacement.stop')
    Wait-For { @(Starts $case).Count -eq 2 } 15 'Replacement guardian did not recover the next generation.'
    $savedBudget = [IO.File]::ReadAllText((Join-Path $case.data 'watchdog\crash-restarts.json')) | ConvertFrom-Json
    Assert (@($savedBudget.attempts).Count -eq 2) 'Retry budget was not shared across guardian generations.'
    Stop-Replacements $case
    Assert ($handoff.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Second guardian did not accept normal close.'
    Passed $case 2
    } finally { $diagnosticLock.Dispose() }

    $case = New-Case 'early-replacement-crash-budget' 17 'crash'
    Start-Guardian $case
    Finish-Original $case
    Assert ($case.guardian.WaitForExit(40000)) 'Repeated early crashes did not reach the retry limit.'
    Assert ($case.guardian.ExitCode -ne 0) 'Retry exhaustion was not reported.'
    Passed $case 3

    $case = New-Case 'outlives-launcher-job'
    Start-Guardian $case -ThroughJob
    Assert (-not $case.guardian.HasExited) 'Detached guardian died with its launcher job.'
    Finish-Original $case
    Wait-For { @(Starts $case).Count -eq 1 } 15 'Detached guardian did not recover after launcher exit.'
    Stop-Replacements $case
    Assert ($case.guardian.WaitForExit($guardianTimeoutMilliseconds)) 'Detached guardian did not finish.'
    $jobLine = @(Starts $case)[0] -split '\|', 3
    Assert ([int]$jobLine[2] -eq [Diagnostics.Process]::GetCurrentProcess().SessionId) 'WMI recovery launched the replacement outside the original user session.'
    Passed $case 1

    $receipt = @{status='passed';powershell=$PSVersionTable.PSVersion.ToString();profile_paths=if($OrdinaryProfilePaths){'ordinary'}else{'canonical extended data/helper/launcher/ready/arm and WMI cwd'};fixture=$fixture;cases=@($cases);production_template_sha256=(Get-FileHash -LiteralPath $GuardianTemplate -Algorithm SHA256).Hash.ToLowerInvariant()}
    [IO.File]::WriteAllText((Join-Path $output 'receipt.json'), ($receipt | ConvertTo-Json -Depth 5))
    $receipt | ConvertTo-Json -Depth 5
} finally {
    $env:CONSILIUM_DATA = $originalProfile
    # Request only normal fixture exits. Never enumerate or terminate real Consilium processes.
    foreach ($caseDirectory in $ownedCases) {
        $item = Get-Item -LiteralPath $caseDirectory -Force
        if ($item.Parent.FullName -ne $output -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { continue }
        [IO.File]::WriteAllText((Join-Path $caseDirectory 'fixture-original.stop'), 'stop')
        [IO.File]::WriteAllText((Join-Path $caseDirectory 'fixture-replacement.stop'), 'stop')
    }
    foreach ($process in $owned) { $process.Dispose() }
}
