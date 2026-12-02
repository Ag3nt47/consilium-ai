param(
    [Parameter(Mandatory)][string]$Installer,
    [string]$BaselineInstaller,
    [switch]$CheckProfiles,
    [switch]$CheckAudio
)

$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not $IsWindows) {
    throw 'This test uses the default Windows profile of a disposable hosted runner.'
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ConsiliumPreviewWindow {
    [DllImport("user32.dll")]
    public static extern bool ShowWindowAsync(IntPtr window, int command);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
}
'@

$installed = Join-Path $env:LOCALAPPDATA 'Consilium/consilium.exe'
$children = [System.Collections.Generic.List[System.Diagnostics.Process]]::new()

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

function Get-ReadyWindow([System.Diagnostics.Process]$Process) {
    Wait-For {
        $Process.Refresh()
        if ($Process.HasExited) { throw "The installed app exited while launching ($($Process.ExitCode))." }
        $Process.MainWindowHandle -ne [IntPtr]::Zero -and $Process.Responding
    } 'The installed app did not open a responsive desktop window.'
    return $Process.MainWindowHandle
}

function Test-Duplicate([System.Diagnostics.Process]$Primary, [string]$Alias = '') {
    $window = Get-ReadyWindow $Primary
    $minimize = 6 # SW_MINIMIZE
    if (-not [ConsiliumPreviewWindow]::ShowWindowAsync($window, $minimize)) {
        throw 'Could not minimize the original test window.'
    }
    Wait-For { [ConsiliumPreviewWindow]::IsIconic($window) } 'The original test window did not minimize.'

    $duplicate = Start-App $Alias
    if (-not $duplicate.WaitForExit(15000) -or $duplicate.ExitCode -ne 0) {
        throw 'The second launch did not exit successfully.'
    }
    try {
        Wait-For {
            $Primary.Refresh()
            [uint32]$owner = 0
            $thread = [ConsiliumPreviewWindow]::GetWindowThreadProcessId($window, [ref]$owner)
            -not $Primary.HasExited -and $thread -ne 0 -and $owner -eq $Primary.Id -and
                [ConsiliumPreviewWindow]::IsWindowVisible($window) -and -not [ConsiliumPreviewWindow]::IsIconic($window)
        } 'The duplicate launch did not restore the original window.'
    } catch {
        [uint32]$owner = 0
        $null = [ConsiliumPreviewWindow]::GetWindowThreadProcessId($window, [ref]$owner)
        $visible = [ConsiliumPreviewWindow]::IsWindowVisible($window)
        $minimized = [ConsiliumPreviewWindow]::IsIconic($window)
        throw "$_ Primary $($Primary.Id), original window $window, owner $owner, visible $visible, minimized $minimized."
    }
}

function Close-App([System.Diagnostics.Process]$Process) {
    $Process.Refresh()
    if ($Process.HasExited) { return }
    if (-not $Process.CloseMainWindow() -or -not $Process.WaitForExit(15000)) {
        throw 'The original app did not exit after a normal window close.'
    }
}

function Test-NativeAudio {
    $audioDirectory = Join-Path $env:RUNNER_TEMP 'consilium-native-audio-profile'
    New-TestDirectory $audioDirectory
    $fixture = Join-Path $env:RUNNER_TEMP 'consilium-native-audio-fixture.wav'
    powershell.exe -NoProfile -NonInteractive -File ./scripts/windows-preview-audio-fixture.ps1 -WavePath $fixture
    if ($LASTEXITCODE -ne 0) { throw 'Could not make the Windows speech fixture.' }

    $port = 47923
    try {
        $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $audioDirectory 'WebView2'
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-address=127.0.0.1 --remote-debugging-port=$port " +
            "--use-fake-device-for-media-stream --use-fake-ui-for-media-stream " +
            "--use-file-for-fake-audio-capture=`"$fixture%noloop`""
        $audioApp = Start-App $audioDirectory
    } finally {
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null
        $env:WEBVIEW2_USER_DATA_FOLDER = $null
    }
    $null = Get-ReadyWindow $audioApp
    node ./scripts/windows-preview-audio-smoke.mjs $port $fixture
    if ($LASTEXITCODE -ne 0) { throw 'The installed Windows audio checks failed.' }
    Close-App $audioApp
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
    if ($CheckAudio) { Test-NativeAudio }

    $primary = Start-App
    Test-Duplicate $primary
    Close-App $primary
    Write-Output 'The installed default-profile duplicate restored the original window and exited.'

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
        $null = Get-ReadyWindow $second
        Test-Duplicate $first $aliasA
        $null = Get-ReadyWindow $second
        $null = Get-ReadyWindow $relaunched
        Write-Output 'Distinct profiles coexisted and a junction activation restored its owning window.'
    }
} finally {
    $env:CONSILIUM_DATA = $null
    foreach ($process in $children) {
        $process.Refresh()
        if (-not $process.HasExited) {
            if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000)) {
                Stop-Process -InputObject $process -ErrorAction SilentlyContinue
            }
        }
        $process.Dispose()
    }
}
