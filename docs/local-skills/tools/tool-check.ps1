# tool-check: which developer programs this computer has, with versions. Changes nothing.
# Usage: & "...\tool-check.ps1"
$missing = @()
"Installed:"
$tools = @(
  @("git", "--version"), @("gh", "--version"), @("node", "--version"), @("npm", "--version"),
  @("python", "--version"), @("py", "--version"), @("pip", "--version"), @("cargo", "--version"),
  @("rustc", "--version"), @("go", "version"), @("java", "-version"), @("dotnet", "--version"),
  @("make", "--version"), @("cmake", "--version"), @("rg", "--version"), @("jq", "--version"),
  @("curl.exe", "--version"), @("docker", "--version"), @("ollama", "--version"), @("winget", "--version")
)
foreach ($tool in $tools) {
  $name = $tool[0]
  if (Get-Command $name -ErrorAction SilentlyContinue) {
    $version = ""
    try { $version = "$(& $name $tool[1] 2>&1 | Where-Object { "$_" -notmatch '^Picked up' } | Select-Object -First 1)" } catch { }
    if ($version.Length -gt 70) { $version = $version.Substring(0, 70) }
    "  {0,-9} {1}" -f $name, $version
  } else {
    $missing += $name
  }
}
if ($missing.Count -gt 0) { "Not found: " + ($missing -join " ") }
"Use only what is installed. To add one, ask the human with a REQUEST: line."
exit 0
