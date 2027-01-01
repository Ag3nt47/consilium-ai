# tool-check: which developer programs this computer has, with versions. Changes nothing.
# Usage: & "...\tool-check.ps1"
$missing = @()
$probeTimeoutMs = 2000
"Installed:"
$tools = @(
  @("git", "--version"), @("gh", "--version"), @("node", "--version"), @("npm", "--version"),
  @("python", "--version"), @("py", "--version"), @("pip", "--version"), @("cargo", "--version"),
  @("rustc", "--version"), @("go", "version"), @("java", "-version"), @("dotnet", "--version"),
  @("make", "--version"), @("cmake", "--version"), @("rg", "--version"), @("jq", "--version"),
  @("curl.exe", "--version"), @("docker", "--version"), @("ollama", "--version"), @("winget", "--version")
)

function Get-Version {
  param([string]$Name, [string]$Argument)
  $command = Get-Command $Name -ErrorAction SilentlyContinue
  if (-not $command) { return $null }
  $process = $null
  try {
    $info = [System.Diagnostics.ProcessStartInfo]::new()
    $info.FileName = if ($command.Source) { $command.Source } else { $command.Path }
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    if ($Argument) { [void]$info.ArgumentList.Add($Argument) }
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $info
    if (-not $process.Start()) { return "<failed to start>" }
    if (-not $process.WaitForExit($probeTimeoutMs)) {
      try { $process.Kill($true) } catch { try { $process.Kill() } catch { } }
      [void]$process.WaitForExit(1000)
      return "<timed out after $probeTimeoutMs ms>"
    }
    $output = ($process.StandardOutput.ReadToEnd() + "`n" + $process.StandardError.ReadToEnd())
    return [string](($output -split "`r?`n" | Where-Object { $_ -and $_ -notmatch "^Picked up" } | Select-Object -First 1))
  } catch {
    return "<failed>"
  } finally {
    if ($process) { $process.Dispose() }
  }
}

foreach ($tool in $tools) {
  $name = $tool[0]
  if (Get-Command $name -ErrorAction SilentlyContinue) {
    $version = Get-Version $name $tool[1]
    if ($version.Length -gt 70) { $version = $version.Substring(0, 70) }
    "  {0,-9} {1}" -f $name, $version
  } else {
    $missing += $name
  }
}
if ($missing.Count -gt 0) { "Not found: " + ($missing -join " ") }
"Use only what is installed. To add one, ask the human with a REQUEST: line."
exit 0
