# docs-search: finds where a name is defined in this project's installed packages, so you read its real signature. Changes nothing.
# Usage: & "...\docs-search.ps1" NAME [PACKAGE]     (PACKAGE narrows it to packages whose folder name contains that word)
# It looks in node_modules, a Python virtual environment, the crates in Cargo.lock and vendor. Exit 1 when NAME is not there.
param([string]$Name = "", [string]$Package = "")
if (-not $Name) { "Usage: docs-search NAME [PACKAGE]"; exit 2 }
if ($Name -notmatch '^[A-Za-z0-9_]+$') { "NAME must be one identifier (letters, digits and _): $Name"; exit 2 }
$script:roots = @()
function Add-Root($path) {
  if ($path -and (Test-Path -LiteralPath $path -PathType Container)) { $script:roots += $path }
}
function Add-Matching($parent) {
  Get-ChildItem -Path $parent -Directory -Filter "*$Package*" -ErrorAction SilentlyContinue | ForEach-Object { Add-Root $_.FullName }
}
if (Test-Path node_modules) {
  if ($Package) {
    Add-Matching "node_modules"
    Get-ChildItem -Path node_modules -Directory -Filter "@*" -ErrorAction SilentlyContinue | ForEach-Object { Add-Matching $_.FullName }
  } else { Add-Root "node_modules" }
}
foreach ($v in ".venv", "venv", "env") {
  if (-not (Test-Path $v)) { continue }
  if ($Package) {
    Add-Matching (Join-Path $v "Lib\site-packages")
    Get-ChildItem -Path (Join-Path $v "lib") -Directory -Filter "python*" -ErrorAction SilentlyContinue | ForEach-Object { Add-Matching (Join-Path $_.FullName "site-packages") }
  } else { Add-Root $v }
}
if (Test-Path Cargo.lock) {
  $cargoHome = $env:CARGO_HOME
  if (-not $cargoHome) { $cargoHome = Join-Path $HOME ".cargo" }
  $registry = Join-Path $cargoHome "registry\src"
  if (Test-Path $registry) {
    $indexes = @(Get-ChildItem -Path $registry -Directory -ErrorAction SilentlyContinue)
    $crate = ""
    foreach ($line in Get-Content Cargo.lock) {
      if ($line -match '^name = "(.+)"') { $crate = $Matches[1] }
      elseif ($crate -and $line -match '^version = "(.+)"') {
        $folder = "$crate-$($Matches[1])"
        $crate = ""
        if (-not $Package -or $folder -like "*$Package*") { foreach ($index in $indexes) { Add-Root (Join-Path $index.FullName $folder) } }
      }
    }
  }
}
if (Test-Path vendor) {
  if ($Package) {
    Add-Matching "vendor"
    Get-ChildItem -Path vendor -Directory -ErrorAction SilentlyContinue | ForEach-Object { Add-Matching $_.FullName }
  } else { Add-Root "vendor" }
}
if ($script:roots.Count -eq 0) {
  if ($Package) { "No installed package here has $Package in its name." }
  else {
    "No installed packages were found here (node_modules, .venv, the crates in Cargo.lock, vendor)."
    "Install the project's packages first; project-check shows the command."
  }
  exit 2
}
$kinds = "*.ts", "*.mts", "*.cts", "*.py", "*.pyi", "*.rs", "*.go", "*.php", "*.rb"
$here = (Get-Location).Path
function Show-Hit($hit) {
  $path = $hit.Path
  if ($path.StartsWith($here)) { $path = $path.Substring($here.Length).TrimStart('\', '/') }
  $text = "{0}:{1}:{2}" -f ($path -replace '\\', '/'), $hit.LineNumber, $hit.Line
  if ($text.Length -gt 240) { $text = $text.Substring(0, 240) }
  $text
}
$defs = "(^|[^A-Za-z0-9_])(fn|def|function|class|struct|enum|trait|interface|type|const|func|declare|var|let|macro_rules!)[ \t]+([(][^)]*[)][ \t]*)?$Name([^A-Za-z0-9_]|$)"
$found = @(Get-ChildItem -Path $script:roots -Recurse -File -Include $kinds -ErrorAction SilentlyContinue |
  Select-String -Pattern $defs -CaseSensitive | Select-Object -First 20)
if ($found.Count -gt 0) {
  $found | ForEach-Object { Show-Hit $_ }
  "RESULT: $($found.Count) definition(s) of $Name (20 at most are shown). Read the lines around one before you call it."
  exit 0
}
$mentions = @(Get-ChildItem -Path $script:roots -Recurse -File -Include $kinds -ErrorAction SilentlyContinue |
  Select-String -Pattern "(^|[^A-Za-z0-9_])$Name([^A-Za-z0-9_]|$)" -CaseSensitive | Select-Object -First 8)
if ($mentions.Count -gt 0) {
  "No definition of $Name was found. Places that mention it:"
  $mentions | ForEach-Object { Show-Hit $_ }
  "RESULT: MENTIONED ONLY. Read one of these files before you rely on $Name."
  exit 0
}
"RESULT: NOT FOUND. Nothing named $Name is in the installed packages, so do not call it: check the spelling or the package's version."
exit 1
