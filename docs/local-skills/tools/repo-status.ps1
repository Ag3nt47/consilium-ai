# repo-status: where this Git project stands, on one screen. Changes nothing.
# Usage: & "...\repo-status.ps1" [-Fetch]     (-Fetch asks the remote first; needs the network)
param([switch]$Fetch)
$env:GIT_TERMINAL_PROMPT = "0"
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { "git is not installed."; exit 1 }
git rev-parse --is-inside-work-tree 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "This folder is not a Git project. Start one with: git init"; exit 1 }
if ($Fetch) {
  git fetch --quiet origin 2>$null
  if ($LASTEXITCODE -ne 0) { "Could not reach the remote; what follows is as of the last fetch." }
}
$branch = (git branch --show-current 2>$null | Out-String).Trim()
if (-not $branch) { $branch = "(no branch: detached at " + (git rev-parse --short HEAD 2>$null | Out-String).Trim() + ")" }
"Branch: $branch"
$remote = (git remote get-url origin 2>$null | Out-String).Trim() -replace '//[^/@]*@', '//'
if (-not $remote) { "Remote: none. Nothing can be pushed or pulled until one is added." } else { "Remote: $remote" }
$main = (git symbolic-ref --short refs/remotes/origin/HEAD 2>$null | Out-String).Trim() -replace '^origin/', ''
if (-not $main) {
  foreach ($name in "main", "master") {
    git show-ref --verify --quiet "refs/remotes/origin/$name" 2>$null
    if ($LASTEXITCODE -eq 0) { $main = $name; break }
  }
}
$upstream = (git rev-parse --abbrev-ref --symbolic-full-name "@{u}" 2>$null | Out-String).Trim()
if ($upstream) {
  $n = ((git rev-list --left-right --count "$upstream...HEAD" 2>$null | Out-String).Trim() -split '\s+')
  "Compared with ${upstream}: $($n[1]) commit(s) not pushed, $($n[0]) to pull."
} elseif ($remote) {
  "This branch is not on the remote yet. First push: git push -u origin $branch"
}
if ($main -and $branch -ne $main) {
  $n = ((git rev-list --left-right --count "origin/$main...HEAD" 2>$null | Out-String).Trim() -split '\s+')
  "Compared with origin/${main}: $($n[1]) commit(s) of this branch are not in it, $($n[0]) new there."
}
$changed = @(git status --short 2>$null)
if ($changed.Count -eq 0) {
  "Changed files: none. Everything is committed."
} else {
  "Changed files ($($changed.Count)), not committed:"
  $changed | Select-Object -First 20
  if ($changed.Count -gt 20) { "  ... and $($changed.Count - 20) more" }
}
git rev-parse --verify --quiet HEAD 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { "Last commits:"; git log --oneline -5 2>$null } else { "No commits yet." }
exit 0
