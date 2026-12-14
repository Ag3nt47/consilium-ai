param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This probe requires a disposable GitHub-hosted Windows runner.'
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class MaterialSaveProbe {
    delegate bool Finder(IntPtr window, IntPtr raw);
    [StructLayout(LayoutKind.Sequential)]
    struct GuiThread {
        public uint Size, Flags;
        public IntPtr Active, Focus, Capture, Menu, MoveSize, Caret;
        public int Left, Top, Right, Bottom;
    }

    [DllImport("user32.dll")] static extern bool EnumWindows(Finder callback, IntPtr raw);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr window, Finder callback, IntPtr raw);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsHungAppWindow(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int count);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int count);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint kind);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThread data);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);

    static string Title(IntPtr window) {
        var buffer = new StringBuilder(256);
        GetWindowText(window, buffer, buffer.Capacity);
        return buffer.ToString();
    }

    public static IntPtr FindOwned(uint app, string title, string className) {
        IntPtr result = IntPtr.Zero;
        EnumWindows(delegate(IntPtr window, IntPtr raw) {
            uint pid;
            GetWindowThreadProcessId(window, out pid);
            if (pid != app || !IsWindowVisible(window) || IsHungAppWindow(window) || Title(window) != title) return true;
            var buffer = new StringBuilder(64);
            GetClassName(window, buffer, buffer.Capacity);
            if (!String.IsNullOrEmpty(className) && buffer.ToString() != className) return true;
            result = window;
            return false;
        }, IntPtr.Zero);
        return result;
    }

    public static bool Escape(IntPtr dialog, uint app) {
        uint pid;
        uint thread = GetWindowThreadProcessId(dialog, out pid);
        if (pid != app) return false;
        var data = new GuiThread { Size = (uint)Marshal.SizeOf(typeof(GuiThread)) };
        if (!GetGUIThreadInfo(thread, ref data) || data.Focus == IntPtr.Zero || GetAncestor(data.Focus, 2) != dialog) return false;
        return PostMessage(data.Focus, 0x100, new IntPtr(0x1B), new IntPtr(0x00010001))
            && PostMessage(data.Focus, 0x101, new IntPtr(0x1B), new IntPtr(unchecked((int)0xC0010001)));
    }

    public static bool Cancel(IntPtr dialog, uint app) {
        uint pid;
        GetWindowThreadProcessId(dialog, out pid);
        if (pid != app) return false;
        IntPtr cancel = IntPtr.Zero;
        EnumChildWindows(dialog, delegate(IntPtr window, IntPtr raw) {
            if (Title(window).Replace("&", "") != "Cancel" || !IsWindowVisible(window)) return true;
            cancel = window;
            return false;
        }, IntPtr.Zero);
        return cancel != IntPtr.Zero && PostMessage(cancel, 0x00F5, IntPtr.Zero, IntPtr.Zero);
    }
}
'@

function Wait-Until([scriptblock]$Poll, [string]$Message, [int]$Seconds = 25) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        $value = & $Poll
        if ($value) { return $value }
        Start-Sleep -Milliseconds 150
    }
    throw $Message
}

$root = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
$env:CONSILIUM_DATA = Join-Path $root 'profile'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'webview'
New-Item -ItemType Directory -Path $env:CONSILIUM_DATA | Out-Null
'{"auto_install_updates":false,"members":[]}' | Set-Content -LiteralPath (Join-Path $env:CONSILIUM_DATA 'council.json')
$setup = Start-Process -FilePath $Installer -ArgumentList '/S', '/UPDATE' -Wait -PassThru
$program = Join-Path $env:LOCALAPPDATA 'Consilium/consilium.exe'
if ($setup.ExitCode -ne 0 -or (Get-Item -LiteralPath $program).VersionInfo.ProductVersion -ne '0.3.76') {
    throw 'The verified release installer did not produce v0.3.76.'
}
Write-Host 'Verified installed Consilium v0.3.76 and an isolated runner profile.'
$title = 'Hosted Windows Save Probe'
$filename = 'consilium-material-cancel-hosted-20261213.md'
$material = @{version=1; title=$title; format='markdown'; content='# Isolated export proof'; filename=$filename }
$fence = ([string][char]96) * 3
$message = $fence + "material`n" + ($material | ConvertTo-Json -Compress) + "`n" + $fence
& $program new $title | Out-Host
if ($LASTEXITCODE -ne 0) { throw 'Could not create the disposable test chat.' }
& $program say --conversation $title -- $message | Out-Host
if ($LASTEXITCODE -ne 0) { throw 'Could not add the disposable material card.' }
$events = @(Get-ChildItem -LiteralPath (Join-Path $env:CONSILIUM_DATA 'conversations') -Filter '*.jsonl' |
    Get-Content | ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.kind -eq 'message' -and $_.text -like "*$filename*" })
if ($events.Count -ne 1 -or $events[0].text -cne $message) {
    throw 'The official CLI did not save the exact material fence in the test chat.'
}
Write-Host 'Verified that the official CLI stored the complete, exact material fence.'

$uia = Join-Path $PSScriptRoot 'windows-material-cancel-uia.ps1'
function Read-Card([string]$Action) {
    $result = & powershell.exe -NoProfile -NonInteractive -STA -File $uia -Window $main.ToInt64() -ConsiliumPid $gui.Id -Action $Action 2>&1
    $script:LastCardProbe = ($result | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { return $null }
    return ($script:LastCardProbe | ConvertFrom-Json)
}

function Test-NoFile {
    $folders = @($root, [Environment]::GetFolderPath('MyDocuments'), [Environment]::GetFolderPath('Desktop'),
        (Join-Path $env:USERPROFILE 'Downloads'), $env:GITHUB_WORKSPACE) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
    foreach ($folder in $folders) {
        if (Get-ChildItem -LiteralPath $folder -Filter $filename -File -Recurse -ErrorAction SilentlyContinue |
            Select-Object -First 1) { throw 'The cancelled export created a file.' }
    }
}

$gui = Start-Process -FilePath $program -WorkingDirectory $root -PassThru
try {
    $main = Wait-Until {
        $gui.Refresh()
        if ($gui.HasExited) { throw "Consilium quit before showing a window ($($gui.ExitCode))." }
        $value = [MaterialSaveProbe]::FindOwned($gui.Id, 'Consilium', $null)
        if ($value -ne [IntPtr]::Zero) { $value }
    } 'The released app never opened its main window.'
    Write-Host "Found the released app's genuine main window."
    $null = Wait-Until { $state = Read-Card 'probe'; if ($state.ready) { $state } } 'Material card did not expose its Export and Copy source controls.' 45
    $unverifiedPaths = 0
    foreach ($action in @('Escape','Cancel')) {
        $state = Read-Card 'export'
        if (-not $state.ready) { throw 'Could not open the real Save dialog.' }
        $dialog = Wait-Until {
            $value = [MaterialSaveProbe]::FindOwned($gui.Id, ('Export ' + $title), '#32770')
            if ($value -ne [IntPtr]::Zero) { $value }
        } 'The process did not open a native Save dialog.'
        Write-Host "Opened owned Windows Save dialog: Export $title (class #32770)."
        $destination = Join-Path $root $filename
        $setting = & powershell.exe -NoProfile -NonInteractive -STA -File $uia -Window $dialog.ToInt64() -ConsiliumPid $gui.Id -Action 'destination' -Destination $destination
        if ($LASTEXITCODE -ne 0) { throw 'Could not inspect the verified Save dialog.' }
        $location = $setting | ConvertFrom-Json
        $expectedFile = if ($location.set) {
            Write-Host "Set the dialog's filename to the isolated output path."
            $destination
        } elseif ($location.folder) {
            Write-Host "Read the Save dialog's destination: $($location.address)"
            Join-Path $location.folder $filename
        } else {
            Write-Host "Save dialog destination could not be mapped: $($location.address)"
            $unverifiedPaths++
            $null
        }
        if ($expectedFile -and (Test-Path -LiteralPath $expectedFile)) {
            throw 'The unique fixture output already existed before cancellation.'
        }
        $posted = if ($action -eq 'Escape') { [MaterialSaveProbe]::Escape($dialog, $gui.Id) }
        else { [MaterialSaveProbe]::Cancel($dialog, $gui.Id) }
        if (-not $posted) { throw "Could not send $action to the verified Save dialog." }
        $null = Wait-Until {
            -not [MaterialSaveProbe]::IsWindow($dialog)
        } "The real Save dialog remained open after $action."
        $state = Wait-Until { $value = Read-Card 'probe'; if ($value.ready) { $value } } 'The card became unresponsive.'
        if ($state.status) { throw "Unexpected export status after ${action}: $($state.status)" }
        if ([MaterialSaveProbe]::FindOwned($gui.Id, 'Consilium', $null) -ne $main) { throw 'The app was unresponsive after dismissal.' }
        if ($expectedFile -and (Test-Path -LiteralPath $expectedFile)) {
            throw 'The cancelled export created a file at the verified dialog destination.'
        }
        Test-NoFile
        Write-Host "Observed: $action destroyed the native Windows Save dialog, the card and app remained responsive, and no file or export status appeared."
    }
    if ($unverifiedPaths) { throw 'The dialog actions worked but the exact output folder was not verified for both.' }
    Write-Host 'PASS: Both cancellations kept the verified output path empty.'
}
catch {
    if ($script:LastCardProbe) { Write-Host "Latest isolated UI Automation probe: $script:LastCardProbe" }
    throw
}
finally {
    if (-not $gui.HasExited) { Stop-Process -Id $gui.Id }
}
