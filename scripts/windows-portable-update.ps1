# Hosted-only native portable update. No update source, release receipt or account is supplied.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or !$env:RUNNER_TEMP -or $env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai') {
    throw 'Use a disposable GitHub-hosted Windows runner.'
}
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$installed = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
if ((Test-Path -LiteralPath $installed) -or (Test-Path -LiteralPath (Join-Path $env:APPDATA 'consilium')) -or
    (Get-Process -Name consilium -ErrorAction SilentlyContinue)) { throw 'Expected a clean runner.' }
$base = Join-Path $env:RUNNER_TEMP ('consilium-update-' + [guid]::NewGuid())
[void](New-Item -ItemType Directory -Path $base)
$exe = Join-Path $base 'consilium.exe'

function Get-VerifiedSetup([string]$Version, [string]$Commit, [string]$Digest) {
    git fetch --quiet --no-tags --depth=1 https://github.com/Ag3nt47/consilium-ai.git "refs/tags/v$Version"
    if ($LASTEXITCODE -ne 0 -or (git rev-parse 'FETCH_HEAD^{commit}') -ne $Commit) { throw 'Release tag changed.' }
    $setup = Join-Path $base "setup-$Version.exe"
    curl.exe --proto '=https' --proto-redir '=https' --fail --silent --show-error --location --retry 3 "https://github.com/Ag3nt47/consilium-ai/releases/download/v$Version/Consilium-Windows-Setup.exe" -o $setup
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash -ne $Digest) {
        throw 'Installer download failed or its published digest changed.'
    }
    Write-Host "Verified $Version at $Commit, NSIS SHA256 $Digest"
    return $setup
}

function Copy-PublishedProgram([string]$Setup, [string]$Version, [string]$Target) {
    $process = Start-Process -FilePath $Setup -ArgumentList '/S', '/UPDATE' -Wait -PassThru
    if ($process.ExitCode -ne 0 -or (Get-Item -LiteralPath $installed).VersionInfo.ProductVersion -ne $Version) {
        throw "Could not prepare $Version."
    }
    $hash = (Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash
    Copy-Item -LiteralPath $installed -Destination $Target
    if ((Get-FileHash -LiteralPath $Target -Algorithm SHA256).Hash -ne $hash) { throw 'Executable copy differs.' }
    Write-Host "Portable $Version SHA256 $hash"
    return $hash
}

# Verify both immutable pins before running either installer.
$oldSetup = Get-VerifiedSetup '0.6.26' '5e1733558a97f1fe9a0ccc84707db8e9315d4fbd' '077d501dec7a01d2c9f6c4a7525e0d4e3c88bb8ab8711af680332d3e679ba502'
$newSetup = Get-VerifiedSetup '0.6.27' '58c98240b53d1955ecc05ea7d1027f0affad1f79' 'f6fb21bf0a0a59a81040c961241e0a5a514a996ba8e5e8e4edf8c625fcfd68ad'
$oldHash = Copy-PublishedProgram $oldSetup '0.6.26' $exe
if ($oldHash -ne '2093d007b9c5b655149e1dfcb4e4c8884e55462ebb06dc68b2b5d25b69dade35') { throw 'Unexpected starting executable.' }

$profileDir = Join-Path $base 'profile'
$chats = Join-Path $profileDir 'conversations'
$id = [guid]::NewGuid().ToString()
$journal = Join-Path $chats "$id.jsonl"
$settings = Join-Path $profileDir 'council.json'
[void][IO.Directory]::CreateDirectory($chats)
$now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$meta = @{ id=$id; title='Portable update fixture'; created=$now; updated=$now }
[IO.File]::WriteAllText((Join-Path $chats "$id.json"), ($meta | ConvertTo-Json))
[IO.File]::WriteAllText($journal, '')
[IO.File]::WriteAllText((Join-Path $profileDir 'custom-ais.json'), '[]')
[IO.File]::WriteAllText($settings, (@{
    members=@(); local_joined=@(); auto_install_updates=$false; auto_update_agent_clis=$false
    auto_update_switchblade=$false; auto_continue=$false; auto_run_commands=$false; auto_local_backup=$false
} | ConvertTo-Json))
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.UseShellExecute = $false
$start.WorkingDirectory = $base
$start.EnvironmentVariables.Clear()
foreach ($name in @('SystemRoot','windir','ComSpec','PATH','PATHEXT','OS','USERPROFILE','LOCALAPPDATA','APPDATA',
    'TEMP','TMP','ProgramFiles','ProgramFiles(x86)','ProgramW6432','ProgramData','USERNAME','COMPUTERNAME',
    'HOMEDRIVE','HOMEPATH','SystemDrive','ALLUSERSPROFILE','PUBLIC','CommonProgramFiles','CommonProgramFiles(x86)','PROCESSOR_ARCHITECTURE','NUMBER_OF_PROCESSORS')) {
    $value = [Environment]::GetEnvironmentVariable($name)
    if ($value) { $start.EnvironmentVariables[$name] = $value }
}
# Give the native updater's inbox Windows PowerShell the standard module path for its CIM launch.
$start.EnvironmentVariables['PSModulePath'] = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\Modules'
$start.EnvironmentVariables['CONSILIUM_DATA'] = $profileDir
$start.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = Join-Path $base 'webview'
$start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--force-renderer-accessibility'
$start.EnvironmentVariables['http_proxy'] = 'http://127.0.0.1:1'
$start.EnvironmentVariables['https_proxy'] = 'http://127.0.0.1:1'

$update = Join-Path $profileDir 'update'
$next = Join-Path $update 'next'
[void][IO.Directory]::CreateDirectory($next)
$payload = Join-Path $next 'consilium.exe'
$newHash = Copy-PublishedProgram $newSetup '0.6.27' $payload
if ($newHash -ne 'e33ef1542890b6619fce16240d62d4e748f9e1a083c41dee5d2fbeb40a7931b5') { throw 'Unexpected replacement executable.' }
[IO.File]::WriteAllText((Join-Path $next 'VERSION'), '0.6.27')
$log = Join-Path $update 'install.log'

function Get-UpdateButton($App) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $label = 'Update Now ' + [char]0xb7 + ' 0.6.27'
    # WebView2 can include the emblem's accessible name in the button name.
    $names = @($label, "Consilium updates come from GitHub $label", "Consilium updates come from GitHub$label")
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
    do {
        Start-Sleep -Milliseconds 300
        $App.Refresh()
        if ($App.HasExited -or $App.Path -ne $exe) { throw 'Lost starting process.' }
        if (!$App.MainWindowHandle.ToInt64() -or $App.MainWindowTitle -ne 'Consilium') { continue }
        $root = [Windows.Automation.AutomationElement]::FromHandle($App.MainWindowHandle)
        if ($root.Current.ProcessId -ne $App.Id) { throw 'Unexpected window owner.' }
        foreach ($item in $root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)) {
            $name = ($item.Current.Name -replace '\s+', ' ').Trim()
            if ($item.Current.IsEnabled -and $names -icontains $name) {
                Write-Host "Matched $name."
                return $item.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
            }
        }
    } while ($timer.Elapsed.TotalSeconds -lt 60)
    throw 'No enabled Update Now control for the staged version.'
}

# Check availability without creating any helper, handoff or receipt.
$probe = [Diagnostics.ProcessStartInfo]::new((Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'))
$probe.UseShellExecute = $false
$probe.EnvironmentVariables.Clear()
foreach ($key in $start.EnvironmentVariables.Keys) { $probe.EnvironmentVariables[$key] = $start.EnvironmentVariables[$key] }
$probe.Arguments = '-NoProfile -NonInteractive -Command "if (!(Get-CimClass -ClassName Win32_ProcessStartup -ErrorAction Stop)) { exit 1 }"'
$timer = [Diagnostics.Stopwatch]::StartNew()
$test = [Diagnostics.Process]::Start($probe)
if (!$test.WaitForExit(90000) -or $test.ExitCode -ne 0) { throw 'Native Windows CIM startup probe failed.' }
Write-Host "Cold PowerShell CIM probe $($timer.ElapsedMilliseconds) ms."
$app = [Diagnostics.Process]::Start($start)
$replacement = $null
try {
    $button = Get-UpdateButton $app
    if ((Test-Path -LiteralPath $log) -or (Get-FileHash -LiteralPath $payload).Hash -ne $newHash -or
        (Get-FileHash -LiteralPath $exe).Hash -ne $oldHash) { throw 'Stage changed before the click.' }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $click = [DateTimeOffset]::UtcNow
    $button.Invoke()
    Write-Host "Invoked Update Now at $($click.ToString('o'))."
    if (!$app.WaitForExit(60000)) {
        Write-Host "Stage remains: $(Test-Path -LiteralPath $next). Native log: $(Test-Path -LiteralPath $log)."
        if (Test-Path -LiteralPath $log) {
            Get-Content -LiteralPath $log -Tail 4 | ForEach-Object { Write-Host $_.Substring(0,[Math]::Min(200,$_.Length)) }
        }
        $root = [Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
        foreach ($item in $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)) {
            $label = $item.Current.Name
            if ($label -match 'Update failed|Windows launcher|Updating|update helper|installer through Windows') {
                Write-Host $label.Substring(0,[Math]::Min(240,$label.Length))
            }
        }
        throw 'Starting app did not exit.'
    }
    do {
        Start-Sleep -Milliseconds 200
        if (Test-Path -LiteralPath $log) {
            $lines = @(Get-Content -LiteralPath $log)
            if ($lines.Count -ge 2) { break }
        }
    } while ($clock.Elapsed.TotalSeconds -lt 140)
    Write-Host "Native record count $($lines.Count)."
    if ($lines.Count -ne 2 -or $lines[0] -notmatch '^(\S+) update helper started for attempt ([0-9a-f-]{36}) for pid (\d+)$') {
        throw 'Expected exactly one native update attempt and a confirmation.'
    }
    $helper = [DateTimeOffset]::Parse($Matches[1])
    $nonce = [guid]::Parse($Matches[2]).ToString()
    if ([int]$Matches[3] -ne $app.Id) { throw 'Wrong update parent.' }
    if ($lines[1] -notmatch '^(\S+) new frontend Ready: frontend confirmed$') { throw "Replacement not confirmed by the helper. $($lines[1])" }
    $ready = [DateTimeOffset]::Parse($Matches[1])
    if ($helper -lt $click -or $ready -lt $helper -or ($ready - $click).TotalMilliseconds -gt $clock.ElapsedMilliseconds + 1000) {
        throw 'Inconsistent native timestamps.'
    }
    $receipt = Get-Content -Raw -LiteralPath (Join-Path $profileDir "watchdog\startup-$nonce\ready.json") | ConvertFrom-Json
    if ($receipt.nonce -ne $nonce -or $receipt.build.version -ne '0.6.27' -or $receipt.process.pid -eq $app.Id -or
        $receipt.data.Replace('\\?\','') -ne $profileDir -or $receipt.process.exe.Replace('\\?\','') -ne $exe) {
        throw 'Startup receipt does not identify this profile and replacement.'
    }
    $child = Get-Process -Id $receipt.process.pid
    if ($child.Path -ne $exe -or $receipt.process.generation -ne "windows:$($child.StartTime.ToFileTimeUtc())") {
        throw 'Different child process generation.'
    }
    $replacement = $child
    $wait = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 300
        $child.Refresh()
        $left = @(Get-ChildItem -LiteralPath $update -Filter 'windows-install-*') + @(Get-ChildItem -LiteralPath $base -Filter 'consilium.exe.update-*')
        if ($child.MainWindowHandle.ToInt64() -and $child.MainWindowTitle -eq 'Consilium' -and !$left.Count) { break }
    } while ($wait.Elapsed.TotalSeconds -lt 30)
    if (!$child.MainWindowHandle.ToInt64() -or $child.MainWindowTitle -ne 'Consilium' -or $left.Count -or
        (Test-Path -LiteralPath $next) -or (Get-FileHash -LiteralPath $exe).Hash -ne $newHash -or
        (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne '0.6.27') { throw 'Window, program or cleanup check failed.' }
    $saved = Get-Content -Raw -LiteralPath (Join-Path $chats "$id.json") | ConvertFrom-Json
    if ($saved.id -ne $id -or $saved.title -ne $meta.title -or !(Test-Path -LiteralPath $journal)) { throw 'Conversation lost.' }
    Write-Host "Verified new process, window, conversation and cleanup. Native confirmation at $($ready.ToString('o'))."
    Write-Host "Click to helper $([int]($helper - $click).TotalMilliseconds) ms, click to frontend confirmation $([int]($ready - $click).TotalMilliseconds) ms."
} finally {
    foreach ($process in @($app,$replacement)) {
        if ($process -and !$process.HasExited) {
            [void]$process.CloseMainWindow()
            [void]$process.WaitForExit(10000)
        }
    }
}
