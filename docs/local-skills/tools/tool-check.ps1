# tool-check: which developer programs this computer has, with versions. Changes nothing.
# Usage: & "...\tool-check.ps1"
# A missing executable should not trigger discovery across installed PowerShell modules.
$PSModuleAutoLoadingPreference = 'None'
Import-Module Microsoft.PowerShell.Management -ErrorAction Stop
$clock = [Diagnostics.Stopwatch]::StartNew()
$missing = @()
$unchecked = @()
"Installed:"
$tools = @(
  @("git", "--version"), @("gh", "--version"), @("node", "--version"), @("npm", "--version"),
  @("python", "--version"), @("py", "--version"), @("pip", "--version"), @("cargo", "--version"),
  @("rustc", "--version"), @("go", "version"), @("java", "-version"), @("dotnet", "--version"),
  @("make", "--version"), @("cmake", "--version"), @("rg", "--version"), @("jq", "--version"),
  @("curl.exe", "--version"), @("docker", "--version"), @("ollama", "--version"), @("winget", "--version")
)

function Get-ToolVersion([string]$Path, [string]$Flag) {
  # Leave time for startup and cleanup inside the installed check's 30-second limit.
  $budget = [Math]::Min(2000, 20000 - [int]$clock.ElapsedMilliseconds)
  if ($budget -le 0) { return "<not checked: time limit>" }
  $base = Join-Path ([IO.Path]::GetTempPath()) ("consilium-tool-" + [Guid]::NewGuid().ToString("N"))
  $stdoutPath = "$base.out"
  $stderrPath = "$base.err"
  $file = $Path
  $arguments = $Flag
  $process = $null
  try {
    # Start-Process with redirected files is available in Windows PowerShell 5.1 and avoids
    # both ArgumentList (PowerShell 7 only) and pipe back-pressure from noisy tools.
    if ([IO.Path]::GetExtension($Path) -in @(".cmd", ".bat")) {
      $file = [IO.Path]::Combine([Environment]::SystemDirectory, "cmd.exe")
      $arguments = '/d /v:off /s /c ""' + $Path + '" ' + $Flag + '"'
    }
    $process = Start-Process -FilePath $file -ArgumentList $arguments -RedirectStandardOutput $stdoutPath -RedirectStandardError $stderrPath -WindowStyle Hidden -PassThru
    if (-not $process.WaitForExit($budget)) {
      if ("Win32NT" -eq [Environment]::OSVersion.Platform) {
        & taskkill.exe /PID $process.Id /T /F 2>$null | Out-Null
      } else {
        try { $process.Kill() } catch { }
      }
      [void]$process.WaitForExit(250)
      # Preserve a bounded first line already emitted before a noisy probe was killed.
      try {
        $partial = ""
        if (Test-Path -LiteralPath $stdoutPath) { $partial += [IO.File]::ReadAllText($stdoutPath) }
        if (Test-Path -LiteralPath $stderrPath) { $partial += [Environment]::NewLine + [IO.File]::ReadAllText($stderrPath) }
        foreach ($line in ($partial -split "\r?\n")) {
          if ($line -and $line -notmatch "^Picked up") { return $line }
        }
      } catch { }
      return "<timed out>"
    }
    $output = ""
    if (Test-Path -LiteralPath $stdoutPath) { $output += [IO.File]::ReadAllText($stdoutPath) }
    if (Test-Path -LiteralPath $stderrPath) { $output += [Environment]::NewLine + [IO.File]::ReadAllText($stderrPath) }
    foreach ($line in ($output -split "\r?\n")) {
      if ($line -and $line -notmatch "^Picked up") { return $line }
    }
    return "<no version reported>"
  } catch {
    return "<failed to read version>"
  } finally {
    if ($process) { $process.Dispose() }
    foreach ($path in @($stdoutPath, $stderrPath)) { try { if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) } } catch { } }
  }
}
foreach ($tool in $tools) {
  $name = $tool[0]
  if ($clock.ElapsedMilliseconds -ge 20000) {
    $unchecked += $name
    continue
  }
  # A host can expose more than one application record; probe only the first resolved path.
  $program = @(Get-Command -Name $name -CommandType Application -ErrorAction SilentlyContinue)[0]
  if ($program) {
    $version = Get-ToolVersion $program.Path $tool[1]
    if ($version.Length -gt 70) { $version = $version.Substring(0, 70) }
    "  {0,-9} {1}" -f $name, $version
  } else {
    $missing += $name
  }
}
if ($missing.Count -gt 0) { "Not found: " + ($missing -join " ") }
if ($unchecked.Count -gt 0) { "Not checked (time limit): " + ($unchecked -join " ") }
"Use only what is installed. To add one, ask the human with a REQUEST: line."
exit 0
