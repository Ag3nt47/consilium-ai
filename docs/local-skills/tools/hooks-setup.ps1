# hooks-setup: adds a pre-commit hook to this Git project that stops a commit holding a key or a silenced check.
# Usage: & "...\hooks-setup.ps1"            (adds the hook)        & "...\hooks-setup.ps1" remove    (takes it out again)
# It writes one file, the project's pre-commit hook, and never replaces a hook it did not write.
param([string]$Action = "")
$mark = "consilium-hook"
$tools = $PSScriptRoot -replace '\\', '/'
git rev-parse --is-inside-work-tree 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "This folder is not a Git project."; exit 2 }
$hook = "$(git rev-parse --git-path hooks/pre-commit)".Trim()
if (-not [System.IO.Path]::IsPathRooted($hook)) { $hook = Join-Path (Get-Location).Path $hook }
$ours = (Test-Path -LiteralPath $hook) -and ((Get-Content -Raw -LiteralPath $hook) -match $mark)
if ($Action -eq "remove") {
  if ($ours) {
    Remove-Item -LiteralPath $hook -Force
    "Removed the Consilium hook ($hook)."
  } else { "There is no Consilium hook in this project." }
  exit 0
}
if ((Test-Path -LiteralPath $hook) -and -not $ours) {
  "This project already has a pre-commit hook that Consilium did not write, so nothing was changed:"
  "  $hook"
  "To add the check for silenced checks to it, put this line in that file:"
  "  bash `"$tools/cheat-check.sh`" --staged || exit 1"
  exit 1
}
$body = @'
keys='AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|[^A-Za-z0-9_-]sk-(proj-|ant-|live-)?[A-Za-z0-9_]{20,}|xox[abprs]-[A-Za-z0-9-]{10,}|-{5}BEGIN [A-Z ]*PRIVATE KEY-{5}'
leaks=$(git diff --cached -U0 --no-color | grep -E "^\+\+\+ |^\+.*($keys)" | awk '/^[+][+][+] /{f=substr($0,7);next}{print "  " f}' | sort -u)
if [ -n "$leaks" ]; then
  echo "Commit stopped: the staged change looks like it holds a key or token in:"
  echo "$leaks"
  echo "Take it out of the file, keep it in an environment variable, and stage the file again."
  exit 1
fi
if command -v gitleaks >/dev/null 2>&1; then
  gitleaks protect --staged --no-banner --redact || exit 1
fi
bash "$tools/cheat-check.sh" --staged
case $? in
  0) exit 0 ;;
  1) echo "Commit stopped: fix what cheat-check lists above, then commit again." ;;
  *) echo "Commit stopped: cheat-check could not check the staged change." ;;
esac
exit 1
'@
# Git runs the hook with its own sh, which needs Unix line ends and no byte-order mark.
$text = "#!/bin/sh`n# ${mark}: written by Consilium's hooks-setup. Take it out with: hooks-setup remove`ntools='$tools'`n" + ($body -replace "`r`n", "`n") + "`n"
$folder = Split-Path -Parent $hook
if (-not (Test-Path -LiteralPath $folder)) { New-Item -ItemType Directory -Force -Path $folder | Out-Null }
[System.IO.File]::WriteAllText($hook, $text, (New-Object System.Text.UTF8Encoding($false)))
"Added the pre-commit hook ($hook)."
"A commit in this project now stops when the staged change holds a key or token, or silences a check."
