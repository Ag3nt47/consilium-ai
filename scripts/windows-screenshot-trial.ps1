# Disposable desktop only. Never use an existing profile or upload a picture.
param([switch]$TestOnly)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$blue = [Drawing.Color]::FromArgb(34,85,170)
$green = [Drawing.Color]::FromArgb(51,119,85)

# Cut with Left, then Cover with Right and Shift+Up. Both start with the middle
# 30 percent. Cover leaves two steps on the left and one at the bottom visible.
function Test-Picture($Picture, [int]$Width, [int]$Height) {
    $w = [Math]::Floor($Width * 0.3 + 0.5)
    $h = [Math]::Floor($Height * 0.3 + 0.5)
    $step = [Math]::Max(1, [int][Math]::Floor([Math]::Max($Width,$Height) / 100 + 0.5))
    $split = [Math]::Floor($Height / 2) - [Math]::Floor($Height * 0.35 + 0.5)
    if ($Picture.Width -ne $w -or $Picture.Height -ne $h -or $w -le 2 * $step -or $split -ge $h - $step -or $split -lt 1) {
        throw 'Wrong crop dimensions.'
    }
    $black = 0
    for ($y = 0; $y -lt $h; $y++) {
        for ($x = 0; $x -lt $w; $x++) {
            if ($x -ge 2 * $step -and $y -lt $h - $step) {
                $expected = [Drawing.Color]::Black
                $black++
            } elseif ($y -lt $split) { $expected = $blue } else { $expected = $green }
            if ($Picture.GetPixel($x,$y).ToArgb() -ne $expected.ToArgb()) { throw "Unexpected pixel at $x,$y." }
        }
    }
    return $black
}

# The detached crash guardian can hold profile\watchdog briefly after a clean
# GUI exit. Retry only the isolated directory removal, never the UI actions.
function Invoke-TrialRemoval([scriptblock]$Remove, [int]$Attempts = 26) {
    for ($attempt = 1; $attempt -le $Attempts; $attempt++) {
        try { & $Remove; return }
        catch {
            if ($attempt -eq $Attempts) { throw }
            Start-Sleep -Milliseconds 200
        }
    }
}

if ($TestOnly) {
    $image = [Drawing.Bitmap]::new(30,24)
    $paint = [Drawing.Graphics]::FromImage($image)
    $upper = [Drawing.SolidBrush]::new($blue)
    try {
        $paint.Clear($green)
        $paint.FillRectangle($upper,0,0,30,12)
        $paint.FillRectangle([Drawing.Brushes]::Black,2,0,28,23)
    } finally { $paint.Dispose(); $upper.Dispose() }
    try {
        if ((Test-Picture $image 100 80) -ne 644) { throw 'Bad reference count.' }
        try { Test-Picture $image 95 80; throw 'Wrong width accepted.' }
        catch { if ($_.Exception.Message -ne 'Wrong crop dimensions.') { throw } }
        foreach ($change in @(@(0,12,$blue), @(2,0,$blue), @(29,23,[Drawing.Color]::Black))) {
            $x,$y,$color = $change
            $before = $image.GetPixel($x,$y)
            $image.SetPixel($x,$y,$color)
            try { Test-Picture $image 100 80; throw 'Damaged picture accepted.' }
            catch { if ($_.Exception.Message -ne "Unexpected pixel at $x,$y.") { throw } }
            $image.SetPixel($x,$y,$before)
        }
    } finally { $image.Dispose() }
    Write-Output 'Verified reference crop and four deliberate failures.'
    $probe = @{ tries=0 }
    Invoke-TrialRemoval {
        $probe.tries++
        if ($probe.tries -lt 3) { throw 'Temporary profile lock.' }
    } 3
    if ($probe.tries -ne 3) { throw 'Did not retry the temporary profile lock.' }
    $probe.tries = 0
    try {
        Invoke-TrialRemoval { $probe.tries++; throw 'Persistent profile lock.' } 2
        throw 'Ignored a persistent profile lock.'
    } catch {
        if ($_.Exception.Message -ne 'Persistent profile lock.' -or $probe.tries -ne 2) { throw }
    }
    Write-Output 'Verified retries for transient and persistent removal failures.'
    return
}

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or !$env:RUNNER_TEMP -or $env:GITHUB_REPOSITORY -ne 'Ag3nt47/consilium-ai') {
    throw 'Capture requires a disposable hosted Windows runner.'
}
$exe = Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe'
if ((Test-Path -LiteralPath (Join-Path $env:APPDATA 'consilium\messaging.json')) -or
    (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $env:VERSION) { throw 'Unexpected installation or profile.' }
function Get-TrialHash([string]$Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($Path)
    try {
        return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
    } finally { $stream.Dispose(); $sha.Dispose() }
}
$installed = Get-TrialHash $exe
if ($installed -cne $env:EXE_SHA256) {
    throw 'Unexpected installed executable.'
}

Add-Type -Name Window -Namespace Trial -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr handle);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr handle);
'@
[void][Trial.Window]::SetProcessDPIAware()
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms

function Wait-For([string]$What, [scriptblock]$Read, [int]$Seconds = 30) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($app.HasExited) { throw "App quit waiting for $What." }
        [Windows.Forms.Application]::DoEvents()
        try {
            $value = & $Read
            if ($value) { return $value }
        } catch [Windows.Automation.ElementNotAvailableException] {}
        Start-Sleep -Milliseconds 80
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $What."
}

function Find-Control([string]$Name) {
    $root = [Windows.Automation.AutomationElement]::FromHandle($window)
    $match = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name, [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    if ($Name -notlike 'Picture of the screen,*') {
        $button = [Windows.Automation.PropertyCondition]::new(
            [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
        $match = [Windows.Automation.AndCondition]::new([Windows.Automation.Condition[]]@($match,$button))
    }
    $item = $root.FindFirst([Windows.Automation.TreeScope]::Descendants, $match)
    if ($item -and $item.Current.IsEnabled) { return $item }
}

function Invoke-Control([string]$Name, [string[]]$Keys = @('{ENTER}')) {
    $control = Wait-For $Name { Find-Control $Name }
    if ([Trial.Window]::GetForegroundWindow() -ne $window) {
        [void][Trial.Window]::SetForegroundWindow($window)
        if ([Trial.Window]::GetForegroundWindow() -ne $window) {
            $shell = New-Object -ComObject WScript.Shell
            [void]$shell.AppActivate($app.Id)
        }
    }
    $control.SetFocus()
    [void](Wait-For "focus on $Name in installed app" {
        [Trial.Window]::GetForegroundWindow() -eq $window -and
            [Windows.Automation.AutomationElement]::FocusedElement.Current.Name -eq $Name
    } 5)
    foreach ($key in $Keys) {
        if ([Trial.Window]::GetForegroundWindow() -ne $window -or
            [Windows.Automation.AutomationElement]::FocusedElement.Current.Name -ne $Name) { throw 'Focus changed.' }
        [Windows.Forms.SendKeys]::SendWait($key)
        Start-Sleep -Milliseconds 100
    }
}

$base = Join-Path $env:RUNNER_TEMP ('consilium-shot-' + [guid]::NewGuid())
$profileDir = Join-Path $base 'profile'
$chats = Join-Path $profileDir 'conversations'
$id = [guid]::NewGuid().ToString()
$journal = Join-Path $chats "$id.jsonl"
$folder = Join-Path $chats "$id.files"
$raw = Join-Path $profileDir 'screen-shot'
$settings = Join-Path $profileDir 'council.json'
[void](New-Item -ItemType Directory -Path $base)
[void][IO.Directory]::CreateDirectory($chats)
$now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$meta = @{ id=$id; title='Screenshot fixture'; created=$now; updated=$now }
[IO.File]::WriteAllText((Join-Path $chats "$id.json"), ($meta | ConvertTo-Json))
[IO.File]::WriteAllText($journal, '')
[IO.File]::WriteAllText($settings, (@{
    members=@(); local_joined=@(); auto_install_updates=$false; auto_update_agent_clis=$false
    auto_update_switchblade=$false; auto_continue=$false; auto_run_commands=$false; auto_local_backup=$false
} | ConvertTo-Json))
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.UseShellExecute = $false
$start.WorkingDirectory = $base
$start.EnvironmentVariables['CONSILIUM_DATA'] = $profileDir
$start.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = Join-Path $base 'webview'
$start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--force-renderer-accessibility'
$start.EnvironmentVariables.Remove('WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER')

$display = [Windows.Forms.SystemInformation]::VirtualScreen
$width,$height = $display.Width,$display.Height
$backdrop = [Windows.Forms.Form]::new()
$app = $null
$receipt = $null
try {
    $backdrop.FormBorderStyle = 'None'
    $backdrop.StartPosition = 'Manual'
    $backdrop.Bounds = $display
    $backdrop.BackColor = $green
    $stripe = [Windows.Forms.Panel]::new()
    $stripe.BackColor = $blue
    $stripe.SetBounds(0,0,$width,[Math]::Floor($height / 2))
    $backdrop.Controls.Add($stripe)
    $backdrop.Show()
    $backdrop.Refresh()
    [Windows.Forms.Application]::DoEvents()
    if ($backdrop.Bounds -ne $display -or !$backdrop.Visible) { throw 'Missing full synthetic background.' }

    $app = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'original window' {
        $app.Refresh()
        if ($app.MainWindowTitle -eq 'Consilium' -and $app.MainWindowHandle -ne [IntPtr]::Zero) { $app.MainWindowHandle }
    } 60
    Invoke-Control 'Screenshot'
    Invoke-Control 'Take the picture'
    [void](Wait-For 'native hide' { ![Trial.Window]::IsWindowVisible($window) } 5)
    [void](Wait-For 'native return' { [Trial.Window]::IsWindowVisible($window) })
    $stage = "Picture of the screen, $width by $height. Arrow keys place a part, with Shift they size it, Enter applies it."
    [void](Wait-For 'full desktop in the editor' { Find-Control $stage })
    if (!(Test-Path -LiteralPath $raw) -or @(Get-ChildItem -LiteralPath $raw -Force).Count -or (Test-Path -LiteralPath $folder)) {
        throw 'Raw capture retained or attachment saved before Add.'
    }
    Write-Host 'Verified window hide and return, editor dimensions and raw file removal.'
    Invoke-Control 'Cut to'
    Invoke-Control $stage @('{LEFT}','{ENTER}')
    [void](Wait-For 'committed cut' { Find-Control 'Undo' })
    Invoke-Control 'Cover'
    Invoke-Control $stage @('{RIGHT}','+{UP}','{ENTER}')
    Invoke-Control 'Add to the message'
    $file = Wait-For 'one screenshot' {
        if (Test-Path -LiteralPath $folder) {
            $files = @(Get-ChildItem -LiteralPath $folder -Force)
            if ($files.Count -eq 1 -and $files[0].Name -cmatch '^[a-f0-9]{8}-screen-\d{4}(-\d{2}){5}\.png$') { $files[0] }
        }
    }
    $remove = 'Remove ' + $file.Name.Substring(9)
    [void](Wait-For 'unsent draft attachment' { Find-Control $remove })
    Write-Host 'Verified one unsent screenshot attachment in the composer.'
    $png = (Get-TrialHash $file.FullName)
    if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000) -or $app.ExitCode -ne 0) { throw 'Abnormal exit.' }

    $logs = @(Get-ChildItem -LiteralPath $chats -Filter '*.jsonl' -Force)
    $attachments = @(Get-ChildItem -LiteralPath $chats -Filter '*.files' -Force)
    if ($logs.Count -ne 1 -or $logs[0].FullName -ne $journal -or
        $attachments.Count -ne 1 -or $attachments[0].FullName -ne $folder -or
        @(Get-ChildItem -LiteralPath $folder -Force).Count -ne 1 -or
        @(Get-ChildItem -LiteralPath $raw -Force).Count -or
        (Get-TrialHash $file.FullName) -ne $png -or
        (Get-TrialHash $exe) -ne $installed) { throw 'Unexpected files after exit.' }
    foreach ($line in [IO.File]::ReadAllLines($journal)) {
        if (!$line.Trim()) { continue }
        $eventRow = $line | ConvertFrom-Json
        if ($eventRow.kind -cne 'system' -or $eventRow.conversation -ne $id) { throw 'Message entered chat.' }
    }
    $saved = [IO.File]::ReadAllText($settings) | ConvertFrom-Json
    if ($saved.members.Count -or $saved.local_joined.Count -or $saved.auto_install_updates -ne $false -or
        $saved.auto_run_commands -ne $false) { throw 'Unexpected Council settings.' }
    $picture = [Drawing.Bitmap]::new($file.FullName)
    try {
        if ($picture.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid) { throw 'Expected a PNG.' }
        $black = Test-Picture $picture $width $height
        $receipt = @{
            version=$env:VERSION; commit=$env:COMMIT; executable_sha256=$installed; png_sha256=$png
            display=@($width,$height); crop=@($picture.Width,$picture.Height); opaque_black=$black
            pixels_checked=$picture.Width * $picture.Height; chat_messages=0; draft_shown=$true
        } | ConvertTo-Json -Compress
    } finally { $picture.Dispose() }
} finally {
    try {
        $backdrop.Dispose()
        if ($app -and !$app.HasExited) {
            [void]$app.CloseMainWindow()
            [void]$app.WaitForExit(15000)
        }
        if (!$app -or $app.HasExited) {
            Invoke-TrialRemoval {
                if (Test-Path -LiteralPath $base) {
                    Remove-Item -LiteralPath $base -Force -Recurse -ErrorAction Stop
                }
            }
        }
    } catch {
        # Preserve the first failed assertion if the desktop also failed to close.
        if ($null -ne $receipt) { throw }
        Write-Warning 'Trial cleanup also failed. The runner will discard the isolated desktop.'
    }
}
Write-Output $receipt
