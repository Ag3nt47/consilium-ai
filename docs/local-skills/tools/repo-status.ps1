# repo-status: where this Git project stands, on one screen. Leaves working files alone.
# Usage: & "...\repo-status.ps1" [-Fetch]     (refresh only the reported origin branches)
param([switch]$Fetch)
$env:GIT_TERMINAL_PROMPT = "0"
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { "git is not installed."; exit 1 }
git rev-parse --is-inside-work-tree 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "This folder is not a Git project. Start one with: git init"; exit 1 }
$branch = (git branch --show-current 2>$null | Out-String).Trim()
if ($branch) { "Branch: $branch" }
else { "Branch: (no branch: detached at " + (git rev-parse --short HEAD 2>$null | Out-String).Trim() + ")" }
$remote = (git remote get-url origin 2>$null | Out-String).Trim() -replace '//[^/@]*@', '//'
if (-not $remote) { "Remote: none. Nothing can be pushed or pulled until one is added." } else { "Remote: $remote" }
$main = (git symbolic-ref --short refs/remotes/origin/HEAD 2>$null | Out-String).Trim() -replace '^origin/', ''
if (-not $main) {
  foreach ($name in "main", "master") {
    git show-ref --verify --quiet "refs/remotes/origin/$name" 2>$null
    if ($LASTEXITCODE -eq 0) { $main = $name; break }
  }
}
if ($Fetch -and $remote) {
  # An empty ref list would fetch every configured branch. Keep FETCH_HEAD for handoffs.
  $refs = @()
  if ($main) { $refs += "refs/heads/$main" }
  if ($branch) {
    $track = (git for-each-ref '--format=%(upstream:remotename):%(upstream:remoteref)' "refs/heads/$branch" | Out-String).Trim()
    if ($track -cmatch '^origin:(refs/heads/.+)$') {
      if ($refs -cnotcontains $Matches[1]) { $refs += $Matches[1] }
    } elseif ($track -and $track -ne ':') {
      "Only origin is refreshed. Using the last known upstream."
    }
  }
  if ($refs.Count -eq 0) {
    "No known origin branches to compare. Fetch the named branch first."
  } else {
    git fetch --quiet --no-tags --no-prune --no-recurse-submodules --no-write-fetch-head origin @refs 2>$null
    if ($LASTEXITCODE -ne 0) { "Could not refresh the requested branches. Comparisons may be stale." }
  }
}
function Write-BranchComparison([string]$Reference, [switch]$DefaultBranch) {
  $counts = (git rev-list --left-right --count "$Reference...HEAD" 2>$null | Out-String).Trim()
  if ($LASTEXITCODE -ne 0 -or $counts -notmatch '^([0-9]+)[ \t]+([0-9]+)$') {
    "Commit counts for $Reference are unknown."
  } elseif ($DefaultBranch) {
    "Compared with ${Reference}: $($Matches[2]) commit(s) of this branch are not in it, $($Matches[1]) new there."
  } else {
    "Compared with ${Reference}: $($Matches[2]) commit(s) not pushed, $($Matches[1]) to pull."
  }
}
$upstream = (git rev-parse --verify --quiet --abbrev-ref --symbolic-full-name "@{u}" 2>$null | Out-String).Trim()
if ($LASTEXITCODE -eq 0 -and $upstream) {
  Write-BranchComparison $upstream
} elseif ($remote -and $branch) {
  "Upstream comparison unknown. Check for an existing branch before publishing."
}
if ($main -and $branch -cne $main) {
  Write-BranchComparison "origin/$main" -DefaultBranch
}
$changed = @(git status --short --untracked-files=normal 2>$null)
if ($LASTEXITCODE -ne 0) {
  "Changed files unknown. Git status failed."
} elseif ($changed.Count -eq 0) {
  "Changed files: none. Everything is committed."
} else {
  "Changed files ($($changed.Count)), not committed:"
  $changed | Select-Object -First 20
  if ($changed.Count -gt 20) { "  ... and $($changed.Count - 20) more" }
}
git rev-parse --verify --quiet HEAD 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { "Last commits:"; git log --oneline -5 2>$null } else { "No commits yet." }
exit 0
