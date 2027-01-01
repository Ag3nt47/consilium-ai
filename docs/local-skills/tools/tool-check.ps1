# tool-check: which developer programs this computer has, with versions. Changes nothing.
# Usage: & "...\tool-check.ps1"
# A missing executable should not trigger discovery across installed PowerShell modules.
$PSModuleAutoLoadingPreference = 'None'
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
  $process = [Diagnostics.Process]::new()
  try {
    $info = $process.StartInfo
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    # Windows PowerShell 5.1 uses .NET Framework. Arguments is a single fixed
    # flag from the table above. A batch launcher (such as npm.cmd) needs cmd.
    $info.FileName = $Path
    $info.Arguments = $Flag
    if ([IO.Path]::GetExtension($Path) -in @(".cmd", ".bat")) {
      $info.FileName = [IO.Path]::Combine([Environment]::SystemDirectory, "cmd.exe")
      $info.EnvironmentVariables["CONSILIUM_TOOL_PATH"] = $Path
      $info.Arguments = '/d /v:off /s /c ""%CONSILIUM_TOOL_PATH%" ' + $Flag + '"'
    }
    if (-not $process.Start()) { return "<failed to start>" }
    $process.StandardInput.Close()
    # Either pipe can fill before exit. A lingering helper may also inherit a
    # pipe, so never wait indefinitely for its end after the parent has exited.
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit($budget)) {
      try { $process.Kill() } catch { }
      [void]$process.WaitForExit(250)
      return "<timed out>"
    }
    if (-not $stdout.Wait(250) -or -not $stderr.Wait(250)) { return "<output timed out>" }
    foreach ($line in (($stdout.Result + "`n" + $stderr.Result) -split "\r?\n")) {
      if ($line -and $line -notmatch "^Picked up") { return $line }
    }
    return "<no version reported>"
  } catch {
    return "<failed to read version>"
  } finally {
    $process.Dispose()
  }
}

foreach ($tool in $tools) {
  $name = $tool[0]
  if ($clock.ElapsedMilliseconds -ge 20000) {
    $unchecked += $name
    continue
  }
  # An explicit Application lookup can return every matching executable on PATH.
  # Select the first one, as a normal invocation does, rather than passing an
  # array of paths to ProcessStartInfo.FileName.
  $program = Get-Command -Name $name -CommandType Application -ErrorAction SilentlyContinue -TotalCount 1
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
