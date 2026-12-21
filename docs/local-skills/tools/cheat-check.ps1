# cheat-check: finds lines in your change that silence a check instead of fixing the fault. Changes nothing.
# Usage: & "...\cheat-check.ps1" [BASE]     (BASE is a commit or branch to compare with; default HEAD)
# It reads what is not committed yet (and, with BASE, every commit since). Exit 1 when it finds something.
param([string]$Base = "HEAD")
git rev-parse --is-inside-work-tree 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "This folder is not a Git project."; exit 2 }
git rev-parse --verify --quiet "$Base^{commit}" 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "There is no commit named $Base to compare with."; exit 2 }

$rules = @(
  @('@ts-(ignore|expect-error|nocheck)', 'silences a TypeScript error'),
  @('#[ \t]*type:[ \t]*ignore', 'silences a Python type error'),
  @('#[ \t]*noqa|pylint:[ \t]*disable', 'silences a Python lint rule'),
  @('eslint-disable', 'silences an ESLint rule'),
  @('#!?[[]allow[(]', 'silences a Rust lint'),
  @('//[ \t]*nolint', 'silences a Go lint'),
  @('#[[]ignore|[.]skip[(]|(^|[^A-Za-z_])(xit|xdescribe|xtest)[(]|@pytest[.]mark[.](skip|xfail)|@unittest[.]skip|[.]Skip[(]|@Disabled|@Ignore', 'skips a test'),
  @('[.]only[(]', 'runs only this test, so the others do not run'),
  @('catch[ \t]*([(][^)]*[)])?[ \t]*[{][ \t]*[}]|except[^:]*:[ \t]*pass([ \t]|$)', 'an empty catch hides the failure'),
  @('--no-verify', 'bypasses the commit hooks')
)
$script:found = 0; $script:added = 0; $script:removed = 0; $script:files = 0
$script:file = ""; $script:n = 0

function Test-Line([string]$line) {
  if ($script:file -match '[.](md|txt|rst)$') { return }
  $why = @()
  foreach ($rule in $rules) { if ($line -cmatch $rule[0]) { $why += $rule[1] } }
  if ($script:file -match '[.]tsx?$' -and $line -cmatch '(as|:)[ \t]+any([^A-Za-z_]|$)') { $why += 'any switches type checking off' }
  foreach ($reason in $why) {
    $script:found++
    if ($script:found -le 40) {
      $shown = if ($line.Length -gt 160) { $line.Substring(0, 160) } else { $line }
      "{0}:{1}: {2}" -f $script:file, $script:n, $reason
      "    $shown"
    }
  }
  if ($line -cmatch 'assert|expect[(]') { $script:added++ }
}

foreach ($row in @(git diff -U0 --no-color $Base -- . 2>$null)) {
  $text = "$row"
  if ($text.StartsWith("+++ ")) { $script:file = $text.Substring([Math]::Min(6, $text.Length)); $script:files++ }
  elseif ($text.StartsWith("--- ")) { }
  elseif ($text.StartsWith("@@")) { if ($text -match '[+]([0-9]+)') { $script:n = [int]$Matches[1] } }
  elseif ($text.StartsWith("+")) { Test-Line $text.Substring(1); $script:n++ }
  elseif ($text.StartsWith("-")) { if ($script:file -notmatch '[.](md|txt|rst)$' -and $text -cmatch 'assert|expect[(]') { $script:removed++ } }
}
# A new file Git does not know yet is all added lines.
foreach ($new in @(git ls-files --others --exclude-standard 2>$null)) {
  $path = "$new"
  if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
  $full = (Resolve-Path -LiteralPath $path).ProviderPath
  $bytes = [System.IO.File]::ReadAllBytes($full)
  if ($bytes.Length -eq 0 -or [Array]::IndexOf($bytes, [byte]0, 0, [Math]::Min($bytes.Length, 8000)) -ge 0) { continue }
  $script:file = $path; $script:files++; $script:n = 1
  foreach ($line in [System.IO.File]::ReadAllLines($full)) { Test-Line $line; $script:n++ }
}

if ($script:found -gt 40) { "...and {0} more." -f ($script:found - 40) }
if ($script:removed -gt $script:added) {
  "Lines with an assertion: {0} removed, {1} added. Check that no test was weakened." -f $script:removed, $script:added
  $script:found++
}
if ($script:found -gt 0) {
  "RESULT: {0} FOUND in the change since {1}. Fix the fault each one hides, or say in a comment on that line why it is right." -f $script:found, $Base
  exit 1
}
"RESULT: CLEAN ({0} changed files since {1}; nothing silences a check)." -f $script:files, $Base
exit 0
