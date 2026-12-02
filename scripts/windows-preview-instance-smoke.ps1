param(
    [Parameter(Mandatory)][string]$Installer,
    [string]$BaselineInstaller,
    [string]$ReceiptDirectory,
    [switch]$CheckProfiles,
    [switch]$CheckAudio
)

$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not $IsWindows) {
    throw 'This test uses the default Windows profile of a disposable hosted runner.'
}

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public sealed class ConsiliumPreviewWindowInfo {
    public IntPtr Handle { get; set; }
    public uint ProcessId { get; set; }
    public string Title { get; set; }
    public string ClassName { get; set; }
    public bool Visible { get; set; }
    public bool Responsive { get; set; }
    public long Style { get; set; }
    public long ExtendedStyle { get; set; }
    public int ClientLeft { get; set; }
    public int ClientTop { get; set; }
    public int ClientRight { get; set; }
    public int ClientBottom { get; set; }
    public int ClientWidth { get { return ClientRight - ClientLeft; } }
    public int ClientHeight { get { return ClientBottom - ClientTop; } }
    public bool ToolWindow { get { return (ExtendedStyle & 0x80L) != 0; } }
}

public static class ConsiliumPreviewWindow {
    private const int GWL_STYLE = -16;
    private const int GWL_EXSTYLE = -20;
    private const uint WM_CLOSE = 0x0010;

    private delegate bool EnumWindowsCallback(IntPtr window, IntPtr parameter);

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsCallback callback, IntPtr parameter);
    [DllImport("user32.dll")]
    public static extern bool ShowWindowAsync(IntPtr window, int command);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    private static extern bool IsHungAppWindow(IntPtr window);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowTextLengthW(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowTextW(IntPtr window, StringBuilder text, int maximum);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassNameW(IntPtr window, StringBuilder text, int maximum);
    [DllImport("user32.dll")]
    private static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    private static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern bool PostMessageW(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);

    private static string WindowText(IntPtr window) {
        int length = GetWindowTextLengthW(window);
        var text = new StringBuilder(Math.Max(length + 1, 1));
        GetWindowTextW(window, text, text.Capacity);
        return text.ToString();
    }

    private static string WindowClass(IntPtr window) {
        var text = new StringBuilder(256);
        GetClassNameW(window, text, text.Capacity);
        return text.ToString();
    }

    private static ConsiliumPreviewWindowInfo Inspect(IntPtr window) {
        uint processId;
        if (GetWindowThreadProcessId(window, out processId) == 0) return null;
        Rect client;
        if (!GetClientRect(window, out client)) client = new Rect();
        return new ConsiliumPreviewWindowInfo {
            Handle = window,
            ProcessId = processId,
            Title = WindowText(window),
            ClassName = WindowClass(window),
            Visible = IsWindowVisible(window),
            Responsive = !IsHungAppWindow(window),
            Style = GetWindowLongPtr(window, GWL_STYLE).ToInt64(),
            ExtendedStyle = GetWindowLongPtr(window, GWL_EXSTYLE).ToInt64(),
            ClientLeft = client.Left,
            ClientTop = client.Top,
            ClientRight = client.Right,
            ClientBottom = client.Bottom,
        };
    }

    public static ConsiliumPreviewWindowInfo[] ForProcess(uint processId) {
        var windows = new List<ConsiliumPreviewWindowInfo>();
        EnumWindows(delegate(IntPtr window, IntPtr parameter) {
            var info = Inspect(window);
            if (info != null && info.ProcessId == processId) windows.Add(info);
            return true;
        }, IntPtr.Zero);
        return windows.ToArray();
    }

    public static bool IsOwnedBy(IntPtr window, uint processId) {
        var info = Inspect(window);
        return info != null && info.ProcessId == processId;
    }

    public static bool IsRealMain(IntPtr window, uint processId) {
        var info = Inspect(window);
        return info != null && info.ProcessId == processId &&
            String.Equals(info.Title, "Consilium", StringComparison.Ordinal) &&
            info.Visible && info.Responsive && !info.ToolWindow &&
            info.ClientWidth > 0 && info.ClientHeight > 0;
    }

    public static bool Close(IntPtr window) {
        return PostMessageW(window, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
    }
}
'@

Add-Type -Path (Join-Path $PSScriptRoot 'windows-audio-session-tracker.cs')

$installed = Join-Path $env:LOCALAPPDATA 'Consilium/consilium.exe'
$children = [System.Collections.Generic.List[System.Diagnostics.Process]]::new()
$mainWindows = [System.Collections.Generic.Dictionary[int, System.IntPtr]]::new()

function Wait-For([scriptblock]$Condition, [string]$Failure, [int]$Seconds = 20) {
    $deadline = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 150
    } while ($deadline.Elapsed.TotalSeconds -lt $Seconds)
    throw $Failure
}

function Install-Preview([string]$Package = $Installer) {
    $setup = Start-Process -FilePath $Package -ArgumentList '/S', '/UPDATE' -Wait -PassThru
    if ($setup.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $installed -PathType Leaf)) {
        throw "Windows preview installation failed with exit code $($setup.ExitCode)."
    }
}

function Write-AudioBinaryReceipt {
    if (-not $ReceiptDirectory) { return }
    New-Item -ItemType Directory -Path $ReceiptDirectory -Force | Out-Null
    $installerCopy = Join-Path $ReceiptDirectory 'Consilium-Windows-Setup.exe'
    $executableCopy = Join-Path $ReceiptDirectory 'consilium.exe'
    Copy-Item -LiteralPath $Installer -Destination $installerCopy -Force
    Copy-Item -LiteralPath $installed -Destination $executableCopy -Force
    $installerFile = Get-Item -LiteralPath $installerCopy
    $executableFile = Get-Item -LiteralPath $executableCopy
    $receipt = [ordered]@{
        source_sha = $env:CONSILIUM_ACCEPTANCE_SOURCE_SHA
        preview_run = $env:CONSILIUM_ACCEPTANCE_PREVIEW_RUN
        installer = [ordered]@{
            file = $installerFile.Name
            bytes = $installerFile.Length
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $installerCopy).Hash.ToLowerInvariant()
        }
        executable = [ordered]@{
            file = $executableFile.Name
            bytes = $executableFile.Length
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $executableCopy).Hash.ToLowerInvariant()
        }
    }
    $receipt | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $ReceiptDirectory 'receipt.json') -Encoding utf8NoBOM
    Write-Output "Preserved the audio-tested installer and executable: installer SHA-256 $($receipt.installer.sha256), executable SHA-256 $($receipt.executable.sha256)."
}

function Get-AudioProcessTree([int]$RootProcessId) {
    $observedFrom = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $all = @(Get-CimInstance -ClassName Win32_Process)
    $observedTo = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $ids = [System.Collections.Generic.HashSet[uint32]]::new()
    $null = $ids.Add([uint32]$RootProcessId)
    do {
        $added = $false
        foreach ($candidate in $all) {
            if ($ids.Contains([uint32]$candidate.ParentProcessId) -and $ids.Add([uint32]$candidate.ProcessId)) {
                $added = $true
            }
        }
    } while ($added)
    return @($all | Where-Object { $ids.Contains([uint32]$_.ProcessId) } | ForEach-Object {
        [ordered]@{
            observed_from_unix_ms = $observedFrom
            observed_to_unix_ms = $observedTo
            pid = [uint32]$_.ProcessId
            parent_pid = [uint32]$_.ParentProcessId
            name = $_.Name
            command_line = $_.CommandLine
        }
    })
}

function Test-AudioProcessMembership(
    [object[]]$ProcessHistory,
    [uint32]$ProcessId,
    [long]$ObservedAtUnixMs,
    [int]$ToleranceMs = 750
) {
    foreach ($membership in $ProcessHistory) {
        if ([uint32]$membership.pid -eq $ProcessId -and
            $ObservedAtUnixMs -ge ([long]$membership.observed_from_unix_ms - $ToleranceMs) -and
            $ObservedAtUnixMs -le ([long]$membership.observed_to_unix_ms + $ToleranceMs)) {
            return $true
        }
    }
    return $false
}

function Get-AudioRouteSessions(
    [object[]]$Samples,
    [object[]]$ProcessHistory,
    [string]$ResultsFile
) {
    if (-not (Test-Path -LiteralPath $ResultsFile -PathType Leaf)) { return @() }
    $evidence = Get-Content -LiteralPath $ResultsFile -Raw | ConvertFrom-Json
    $routes = [System.Collections.Generic.List[object]]::new()
    foreach ($name in @(
        'Installed local read-aloud',
        'HTMLAudioElement and WASAPI playback',
        'Web Audio and WASAPI playback'
    )) {
        $check = $evidence.checks.PSObject.Properties[$name].Value
        # Keep route/session evidence even when a later assertion failed. The
        # result is saved before assertions by the browser harness.
        if (-not $check -or -not $check.result) { continue }
        $started = [long]$check.result.playbackStartedAtUnixMs
        $ended = [long]$check.result.playbackEndedAtUnixMs
        if ($started -le 0 -or $ended -lt $started) { continue }
        $routeSamples = @($Samples | Where-Object {
            $_.State -eq 1 -and $_.Peak -gt 0.002 -and
            $_.ObservedAtUnixMs -ge $started -and $_.ObservedAtUnixMs -le $ended -and
            (Test-AudioProcessMembership $ProcessHistory ([uint32]$_.ProcessId) ([long]$_.ObservedAtUnixMs))
        })
        $processIds = @($routeSamples | ForEach-Object { [uint32]$_.ProcessId } | Sort-Object -Unique)
        $routes.Add([ordered]@{
            name = $name
            playback_started_unix_ms = $started
            playback_ended_unix_ms = $ended
            active_session_process_ids = $processIds
            active_session_samples = $routeSamples.Count
            max_session_peak = if ($routeSamples.Count) {
                ($routeSamples | Measure-Object -Property Peak -Maximum).Maximum
            } else { 0 }
        })
    }
    return @($routes)
}

function Complete-AudioBinaryReceipt(
    [System.Diagnostics.Process]$Process,
    [bool]$ClosedNormally,
    [object[]]$ProcessHistory,
    [object[]]$AudioSessionSamples,
    [object[]]$AudioSessionRoutes,
    [string]$MonitoredEndpointId
) {
    if (-not $ReceiptDirectory) { return }
    $Process.Refresh()
    $hasExited = $Process.HasExited
    $exitCode = if ($hasExited) { $Process.ExitCode } else { $null }
    $processTree = @($ProcessHistory | Group-Object -Property pid | ForEach-Object {
        $observations = @($_.Group | Sort-Object -Property observed_from_unix_ms)
        $first = $observations[0]
        $last = $observations[-1]
        [ordered]@{
            pid = [uint32]$first.pid
            parent_pid = [uint32]$first.parent_pid
            name = $first.name
            command_line = $first.command_line
            first_observed_unix_ms = [long]$first.observed_from_unix_ms
            last_observed_unix_ms = [long]$last.observed_to_unix_ms
            observations = $observations.Count
        }
    })
    $receiptFile = Join-Path $ReceiptDirectory 'receipt.json'
    $receipt = Get-Content -LiteralPath $receiptFile -Raw | ConvertFrom-Json
    $receipt | Add-Member -NotePropertyName process -NotePropertyValue ([ordered]@{
        pid = $Process.Id
        has_exited = $hasExited
        exit_code = $exitCode
        closed_normally = $ClosedNormally -and $hasExited -and $exitCode -eq 0
        monitored_render_endpoint_id = $MonitoredEndpointId
        tree = $processTree
        process_membership = @($ProcessHistory | ForEach-Object {
            [ordered]@{
                observed_from_unix_ms = [long]$_.observed_from_unix_ms
                observed_to_unix_ms = [long]$_.observed_to_unix_ms
                process_id = [uint32]$_.pid
            }
        })
        webview_process_ids = @($ProcessHistory | Where-Object { $_.name -eq 'msedgewebview2.exe' } |
            ForEach-Object { $_.pid } | Sort-Object -Unique)
        active_audio_session_process_ids = @($AudioSessionRoutes |
            ForEach-Object { $_.active_session_process_ids } | Sort-Object -Unique)
        audio_session_routes = @($AudioSessionRoutes)
        audio_session_samples = @($AudioSessionSamples | ForEach-Object {
            [ordered]@{
                observed_at_unix_ms = $_.ObservedAtUnixMs
                process_id = $_.ProcessId
                state = $_.State
                peak = $_.Peak
            }
        })
    })
    $receipt | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $receiptFile -Encoding utf8NoBOM
}

function New-TestDirectory([string]$Directory) {
    New-Item -ItemType Directory -Path $Directory -Force | Out-Null
    $settings = Join-Path $Directory 'council.json'
    if (Test-Path -LiteralPath $settings) {
        throw "A profile already exists in the hosted test directory: $Directory"
    }
    '{"auto_install_updates":false,"members":[]}' | Set-Content -LiteralPath $settings
}

function Start-App([string]$DataDirectory = '') {
    if ($DataDirectory) { $env:CONSILIUM_DATA = $DataDirectory }
    else { $env:CONSILIUM_DATA = $null }
    $process = Start-Process -FilePath $installed -PassThru
    $children.Add($process)
    return $process
}

function Write-WindowInventory([System.Diagnostics.Process]$Process, [object[]]$Candidates) {
    if ($Candidates.Count -eq 0) {
        Write-Host "Window inventory for PID $($Process.Id): no owned top-level windows."
        return
    }
    foreach ($candidate in $Candidates) {
        $title = $candidate.Title.Replace("'", "''")
        $class = $candidate.ClassName.Replace("'", "''")
        Write-Host (("Window candidate: hwnd=0x{0:X} pid={1} title='{2}' class='{3}' visible={4} " +
            "responsive={5} style=0x{6:X16} exStyle=0x{7:X16} toolWindow={8} " +
            "client=({9},{10})-({11},{12}) size={13}x{14}") -f
            $candidate.Handle.ToInt64(), $candidate.ProcessId, $title, $class,
            $candidate.Visible, $candidate.Responsive, $candidate.Style, $candidate.ExtendedStyle,
            $candidate.ToolWindow, $candidate.ClientLeft, $candidate.ClientTop,
            $candidate.ClientRight, $candidate.ClientBottom, $candidate.ClientWidth, $candidate.ClientHeight)
    }
}

function Get-ReadyWindow([System.Diagnostics.Process]$Process) {
    $deadline = [Diagnostics.Stopwatch]::StartNew()
    $candidates = @()
    do {
        $Process.Refresh()
        if ($Process.HasExited) { throw "The installed app exited while launching ($($Process.ExitCode))." }
        $candidates = @([ConsiliumPreviewWindow]::ForProcess([uint32]$Process.Id))
        $main = @($candidates | Where-Object {
            $_.Title -ceq 'Consilium' -and $_.Visible -and $_.Responsive -and -not $_.ToolWindow -and
                $_.ClientWidth -gt 0 -and $_.ClientHeight -gt 0
        })
        if ($main.Count -gt 1) {
            Write-WindowInventory $Process $candidates
            throw "The installed app opened more than one qualifying Consilium window for PID $($Process.Id)."
        }
        if ($main.Count -eq 1) {
            $window = [IntPtr]$main[0].Handle
            $mainWindows[$Process.Id] = $window
            Write-WindowInventory $Process $candidates
            Write-Host ("Pinned real Consilium main window 0x{0:X} for PID {1}." -f $window.ToInt64(), $Process.Id)
            return $window
        }
        Start-Sleep -Milliseconds 150
    } while ($deadline.Elapsed.TotalSeconds -lt 20)
    Write-WindowInventory $Process $candidates
    throw 'The installed app did not open one visible, responsive, non-tool Consilium window with a nonzero client rectangle.'
}

function Minimize-TestWindow([IntPtr]$Window) {
    $minimize = 6 # SW_MINIMIZE
    if (-not [ConsiliumPreviewWindow]::ShowWindowAsync($Window, $minimize)) {
        throw 'Could not minimize the test window.'
    }
    Wait-For { [ConsiliumPreviewWindow]::IsIconic($Window) } 'The test window did not minimize.'
}

function Test-Duplicate([System.Diagnostics.Process]$Primary, [string]$Alias = '') {
    $window = Get-ReadyWindow $Primary
    Minimize-TestWindow $window
    $duplicate = Start-App $Alias
    if (-not $duplicate.WaitForExit(15000) -or $duplicate.ExitCode -ne 0) {
        throw 'The second launch did not exit successfully.'
    }
    try {
        Wait-For {
            $Primary.Refresh()
            -not $Primary.HasExited -and
                [ConsiliumPreviewWindow]::IsRealMain($window, [uint32]$Primary.Id) -and
                -not [ConsiliumPreviewWindow]::IsIconic($window)
        } 'The duplicate launch did not restore the original window.'
    } catch {
        $minimized = [ConsiliumPreviewWindow]::IsIconic($window)
        $candidates = @([ConsiliumPreviewWindow]::ForProcess([uint32]$Primary.Id))
        Write-WindowInventory $Primary $candidates
        throw "$_ Primary $($Primary.Id), pinned real main window $window, owned $([ConsiliumPreviewWindow]::IsOwnedBy($window, [uint32]$Primary.Id)), minimized $minimized."
    }
}

function Close-App([System.Diagnostics.Process]$Process) {
    $Process.Refresh()
    if ($Process.HasExited) { return }
    [IntPtr]$window = [IntPtr]::Zero
    if (-not $mainWindows.TryGetValue($Process.Id, [ref]$window)) {
        throw "No verified Consilium main window was pinned for PID $($Process.Id)."
    }
    if (-not [ConsiliumPreviewWindow]::IsOwnedBy($window, [uint32]$Process.Id)) {
        throw "The pinned Consilium main window no longer belongs to PID $($Process.Id)."
    }
    if (-not [ConsiliumPreviewWindow]::Close($window) -or -not $Process.WaitForExit(15000)) {
        throw 'The original app did not exit after a normal window close.'
    }
    $mainWindows.Remove($Process.Id) | Out-Null
}

function ConvertTo-NativeCommandArgument([string]$Argument) {
    if ($null -eq $Argument -or $Argument.Length -eq 0) { return '""' }
    if ($Argument -notmatch '[\s"]') { return $Argument }
    $escaped = $Argument -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Test-NativeAudio {
    Write-Output "Runner CPU supports AVX2=$([System.Runtime.Intrinsics.X86.Avx2]::IsSupported), AVX512F=$([System.Runtime.Intrinsics.X86.Avx512F]::IsSupported)."
    Write-AudioBinaryReceipt
    $audioDirectory = Join-Path $env:RUNNER_TEMP 'consilium-native-audio-profile'
    New-TestDirectory $audioDirectory
    $modelDirectory = Join-Path $audioDirectory 'transcription'
    New-Item -ItemType Directory -Path $modelDirectory | Out-Null
    $model = Join-Path $modelDirectory 'ggml-base.en.bin'
    $modelUrl = 'https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.en.bin'
    curl.exe --fail --silent --show-error --location --connect-timeout 15 --max-time 100 --retry 2 --output $model $modelUrl
    if ($LASTEXITCODE -ne 0 -or (Get-Item -LiteralPath $model).Length -ne 147964211 -or
        (Get-FileHash -LiteralPath $model).Hash -ne 'a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002') {
        throw 'The pinned Whisper model could not be prepared for the disposable test profile.'
    }
    Write-Output 'Prepared the verified model in the disposable Windows profile.'
    $fixture = Join-Path $env:RUNNER_TEMP 'consilium-native-audio-fixture.wav'
    powershell.exe -NoProfile -NonInteractive -File ./scripts/windows-preview-audio-fixture.ps1 -WavePath $fixture
    if ($LASTEXITCODE -ne 0) { throw 'Could not make the Windows speech fixture.' }

    $port = 47923
    $browserArguments = "--remote-debugging-address=127.0.0.1 --remote-debugging-port=$port"
    # The disposable Windows runner is elevated, so WebView2 reads these overrides
    # from machine policy. Both values are scoped to the installed Consilium executable.
    $policyRoot = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2'
    $application = 'consilium.exe'
    $overrides = @{
        AdditionalBrowserArguments = $browserArguments
        UserDataFolder = (Join-Path $audioDirectory 'WebView2')
    }
    $configured = [System.Collections.Generic.List[string]]::new()
    try {
        foreach ($policy in $overrides.GetEnumerator()) {
            $path = Join-Path $policyRoot $policy.Key
            if ($null -ne (Get-ItemPropertyValue -LiteralPath $path -Name $application -ErrorAction SilentlyContinue)) {
                throw 'Unexpected pre-existing Consilium WebView2 policy on the disposable runner.'
            }
            if (-not (Test-Path -LiteralPath $path)) {
                New-Item -Path $path -Force | Out-Null
            }
            New-ItemProperty -LiteralPath $path -Name $application -Value $policy.Value -PropertyType String | Out-Null
            $configured.Add($path)
        }
        $audioApp = Start-App $audioDirectory
        $null = Get-ReadyWindow $audioApp
        $audioResults = if ($ReceiptDirectory) {
            Join-Path $ReceiptDirectory 'audio-results.json'
        } else {
            Join-Path $env:RUNNER_TEMP 'consilium-native-audio-results.json'
        }
        $audioSessionSamples = @()
        $audioProcessHistory = [System.Collections.Generic.List[object]]::new()
        $audioExitCode = 1
        $nodeProcess = $null
        $nodeStdout = Join-Path $env:RUNNER_TEMP 'consilium-native-audio-node.stdout.log'
        $nodeStderr = Join-Path $env:RUNNER_TEMP 'consilium-native-audio-node.stderr.log'
        $nodeArguments = @(
            (ConvertTo-NativeCommandArgument (Join-Path $PSScriptRoot 'windows-preview-audio-smoke.mjs'))
            [string]$port
            (ConvertTo-NativeCommandArgument $fixture)
            (ConvertTo-NativeCommandArgument $audioResults)
        ) -join ' '
        [ConsiliumAudioSessionTracker]::Start()
        try {
            $nodeCommand = (Get-Command node -ErrorAction Stop).Source
            $nodeProcess = Start-Process -FilePath $nodeCommand -ArgumentList $nodeArguments -NoNewWindow -PassThru `
                -RedirectStandardOutput $nodeStdout -RedirectStandardError $nodeStderr
            do {
                foreach ($membership in @(Get-AudioProcessTree $audioApp.Id)) {
                    $audioProcessHistory.Add($membership)
                }
            } while (-not $nodeProcess.WaitForExit(250))
            $nodeProcess.WaitForExit()
            $audioExitCode = $nodeProcess.ExitCode
        } finally {
            try {
                foreach ($membership in @(Get-AudioProcessTree $audioApp.Id)) {
                    $audioProcessHistory.Add($membership)
                }
            } catch {
                Write-Output "Final audio process-tree snapshot failed: $($_.Exception.Message)"
            }
            if ($nodeProcess -and -not $nodeProcess.HasExited) {
                $nodeProcess.Kill()
                $nodeProcess.WaitForExit()
            }
            $audioSessionSamples = @([ConsiliumAudioSessionTracker]::Stop())
        }
        if (Test-Path -LiteralPath $nodeStdout -PathType Leaf) {
            Get-Content -LiteralPath $nodeStdout | Write-Output
        }
        if (Test-Path -LiteralPath $nodeStderr -PathType Leaf) {
            Get-Content -LiteralPath $nodeStderr | ForEach-Object { Write-Output "Audio harness stderr: $_" }
        }
        $processAudioSessionSamples = @($audioSessionSamples | Where-Object {
            Test-AudioProcessMembership $audioProcessHistory ([uint32]$_.ProcessId) ([long]$_.ObservedAtUnixMs)
        })
        $audioSessionRoutes = @(Get-AudioRouteSessions $processAudioSessionSamples $audioProcessHistory $audioResults)
        $webviewProcessIds = @($audioProcessHistory | Where-Object { $_.name -eq 'msedgewebview2.exe' } |
            ForEach-Object { $_.pid } | Sort-Object -Unique)
        $activeAudioSessionProcessIds = @($audioSessionRoutes |
            ForEach-Object { $_.active_session_process_ids } | Sort-Object -Unique)
        $monitoredEndpointId = [ConsiliumAudioSessionTracker]::MonitoredEndpointId
        Write-Output "Audio capture target PID $($audioApp.Id); WebView2 process-tree PIDs $($webviewProcessIds -join ', ')."
        Write-Output "Monitored default multimedia render endpoint '$monitoredEndpointId' across $($audioProcessHistory.Count) timestamped process-membership observations."
        Write-Output "Measured active Windows audio-session PID(s) $($activeAudioSessionProcessIds -join ', ') in the Consilium process tree."
        foreach ($route in $audioSessionRoutes) {
            Write-Output "Audio route '$($route.name)' used active session PID(s) $($route.active_session_process_ids -join ', ') across $($route.active_session_samples) peak samples."
        }
        $missingRouteSession = @($audioSessionRoutes | Where-Object {
            @($_.active_session_process_ids).Count -eq 0
        }).Count -gt 0 -or $audioSessionRoutes.Count -ne 3
        $trackerFailure = [ConsiliumAudioSessionTracker]::Failure
        $missingEndpoint = [string]::IsNullOrWhiteSpace($monitoredEndpointId)
        if ($audioExitCode -ne 0 -or $trackerFailure -or $missingEndpoint -or $missingRouteSession) {
            if ($trackerFailure) { Write-Output "Windows audio-session tracking failed: $trackerFailure" }
            if ($missingEndpoint) { Write-Output 'Windows audio-session tracking did not identify its render endpoint.' }
            if ($missingRouteSession) {
                Write-Output 'One or more playback routes had no measured active Windows audio session in the Consilium process tree.'
            }
            $audioApp.Refresh()
            if ($audioApp.HasExited) { Write-Output "The test app exited with code $($audioApp.ExitCode)." }
            else { Write-Output 'The test app process was still running.' }
            $browsers = @(Get-CimInstance -ClassName Win32_Process -Filter "Name='msedgewebview2.exe'" |
                Where-Object { $_.ParentProcessId -eq $audioApp.Id -or $_.CommandLine -like '*consilium-native-audio-profile*' })
            foreach ($browser in $browsers) {
                $debugArgument = $browser.CommandLine -match "--remote-debugging-port=$port(?:\s|$)"
                $fakeArgument = $browser.CommandLine -match '--use-fake-device-for-media-stream(?:\s|$)'
                Write-Output "WebView2 PID $($browser.ProcessId), parent $($browser.ParentProcessId), debug argument $debugArgument, fake audio argument $fakeArgument."
            }
            $listeners = @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)
            Write-Output "Observed $($browsers.Count) associated WebView2 processes and $($listeners.Count) debugger listeners."
            $sounds = @(Get-CimInstance -ClassName Win32_SoundDevice)
            $services = @(Get-Service -Name Audiosrv, AudioEndpointBuilder | ForEach-Object { "$($_.Name)=$($_.Status)" })
            Write-Output "Runner audio devices: $($sounds.Count); services: $($services -join ', ')."
            foreach ($device in $sounds) { Write-Output "Audio device $($device.Name): $($device.Status)." }
            Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Id = 1000; StartTime = (Get-Date).AddMinutes(-5) } -ErrorAction SilentlyContinue |
                Where-Object { $_.Message -match '\b(consilium|msedgewebview2)\.exe\b' } |
                Select-Object -First 3 -ExpandProperty Message | Write-Output
            Complete-AudioBinaryReceipt $audioApp $false $audioProcessHistory $processAudioSessionSamples $audioSessionRoutes $monitoredEndpointId
            throw 'The installed Windows audio checks failed.'
        }
        Close-App $audioApp
        $audioApp.Refresh()
        Complete-AudioBinaryReceipt $audioApp $true $audioProcessHistory $processAudioSessionSamples $audioSessionRoutes $monitoredEndpointId
        Write-Output "The installed audio-test app closed normally with exit code $($audioApp.ExitCode)."
    } finally {
        foreach ($path in $configured) {
            Remove-ItemProperty -LiteralPath $path -Name $application
        }
    }
}

try {
    $appData = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
    $defaultDirectory = Join-Path $appData 'io.github.ag3nt47.consilium'
    New-TestDirectory $defaultDirectory
    $marker = Join-Path $defaultDirectory 'preview-acceptance-marker.txt'
    if ($BaselineInstaller) {
        Install-Preview $BaselineInstaller
        $baselineHash = (Get-FileHash -LiteralPath $installed).Hash
        $baselineApp = Start-App
        $null = Get-ReadyWindow $baselineApp
        Close-App $baselineApp
        'preserve this profile' | Set-Content -LiteralPath $marker
        Install-Preview
        if ($baselineHash -eq (Get-FileHash -LiteralPath $installed).Hash) {
            throw 'The update left the published v0.3.67 binary in place.'
        }
        if ((Get-Content -LiteralPath $marker) -ne 'preserve this profile') {
            throw 'The update from published v0.3.67 did not preserve the existing profile.'
        }
        Write-Output 'The standard update replaced the published v0.3.67 executable and preserved its profile.'
    } else {
        Install-Preview
    }
    $primary = Start-App
    Test-Duplicate $primary
    Close-App $primary
    Write-Output 'The installed default-profile duplicate restored the original window and exited.'

    if ($CheckAudio) { Test-NativeAudio }

    'preserve this profile' | Set-Content -LiteralPath $marker
    Install-Preview
    if ((Get-Content -LiteralPath $marker) -ne 'preserve this profile') {
        throw 'The update did not preserve the existing profile marker.'
    }
    $relaunched = Start-App
    Test-Duplicate $relaunched
    Write-Output 'The standard update install preserved the profile and the relaunched app restored its original window.'

    if ($CheckProfiles) {
        $profileA = Join-Path $env:RUNNER_TEMP 'consilium-instance-profile-a'
        $profileB = Join-Path $env:RUNNER_TEMP 'consilium-instance-profile-b'
        $aliasA = Join-Path $env:RUNNER_TEMP 'consilium-instance-profile-a-alias'
        New-TestDirectory $profileA
        New-TestDirectory $profileB
        New-Item -ItemType Junction -Path $aliasA -Target $profileA | Out-Null
        $first = Start-App $profileA
        $second = Start-App $profileB
        $secondWindow = Get-ReadyWindow $second
        $defaultWindow = Get-ReadyWindow $relaunched
        Minimize-TestWindow $secondWindow
        Minimize-TestWindow $defaultWindow
        Test-Duplicate $first $aliasA
        Start-Sleep -Milliseconds 600
        if (-not [ConsiliumPreviewWindow]::IsOwnedBy($secondWindow, [uint32]$second.Id) -or
            -not [ConsiliumPreviewWindow]::IsIconic($secondWindow) -or
            -not [ConsiliumPreviewWindow]::IsOwnedBy($defaultWindow, [uint32]$relaunched.Id) -or
            -not [ConsiliumPreviewWindow]::IsIconic($defaultWindow)) {
            throw 'A junction activation affected another profile window.'
        }
        Write-Output 'Distinct profiles coexisted and a junction activation restored its owning window.'
    }
} finally {
    $env:CONSILIUM_DATA = $null
    foreach ($process in $children) {
        $process.Refresh()
        if (-not $process.HasExited) {
            [IntPtr]$window = [IntPtr]::Zero
            $pinned = $mainWindows.TryGetValue($process.Id, [ref]$window)
            if (-not $pinned -or -not [ConsiliumPreviewWindow]::IsOwnedBy($window, [uint32]$process.Id) -or
                -not [ConsiliumPreviewWindow]::Close($window) -or -not $process.WaitForExit(5000)) {
                Stop-Process -InputObject $process -ErrorAction SilentlyContinue
            }
        }
        $process.Dispose()
    }
}
