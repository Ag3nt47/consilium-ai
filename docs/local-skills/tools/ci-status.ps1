# ci-status: the GitHub checks for a commit, and the end of the log of each one that failed.
# Changes nothing. Needs the GitHub CLI (gh), signed in, and the network.
# Usage: & "...\ci-status.ps1" [COMMIT]     (default: the commit you are on)
param([string]$Commit = "HEAD")
$env:GIT_TERMINAL_PROMPT = "0"
git rev-parse --is-inside-work-tree 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "This folder is not a Git project."; exit 1 }
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
  "The GitHub CLI (gh) is not installed, so checks cannot be read from here."
  "The human can install it from https://cli.github.com and run: gh auth login"
  exit 1
}
$sha = (git rev-parse $Commit 2>$null | Out-String).Trim()
if (-not $sha) { "No such commit: $Commit"; exit 1 }
$short = $sha.Substring(0, 7)
$url = (git remote get-url origin 2>$null | Out-String).Trim()
if ($url -notmatch 'github\.com') { "The remote of this project is not on github.com, so there are no GitHub checks to read."; exit 1 }
$slug = ($url -replace '\.git$', '') -replace '^.*github\.com[:/]', ''
if (-not (git branch -r --contains $sha 2>$null)) {
  "Commit $short has not been pushed, so GitHub has not checked it. Push first: git push"
  exit 1
}
$jq = '.check_runs[] | [.id, .status, (.conclusion // "-"), .name] | @tsv'
$runs = @(gh api "repos/$slug/commits/$sha/check-runs?per_page=100" --jq $jq 2>&1)
if ($LASTEXITCODE -ne 0) {
  "GitHub did not answer: $($runs | Select-Object -First 1)"
  "If this says to sign in, the human runs: gh auth login"
  exit 1
}
$rows = @($runs | Where-Object { "$_".Trim() } | ForEach-Object { , ("$_" -split "`t") })
if ($rows.Count -eq 0) {
  "Checks for $short on ${slug}: none have started. Either they start in a minute, or this project has no checks for this branch."
  exit 0
}
"Checks for $short on ${slug}:"
foreach ($row in $rows) { "  {0,-12} {1,-10} {2}" -f $row[1], $row[2], $row[3] }
$running = @($rows | Where-Object { $_[1] -ne "completed" })
$failed = @($rows | Where-Object { $_[1] -eq "completed" -and @("success", "skipped", "neutral") -notcontains $_[2] })
if ($failed.Count -gt 0) {
  "RESULT: FAILED ($($failed.Count) of $($rows.Count))."
  foreach ($row in ($failed | Select-Object -First 3)) {
    "--- end of the log of: $($row[3]) ---"
    gh api "repos/$slug/actions/jobs/$($row[0])/logs" 2>$null | Select-Object -Last 40 | ForEach-Object {
      if ("$_".Length -gt 240) { "$_".Substring(0, 240) } else { "$_" }
    }
  }
  "Fix the first error shown, commit, push, and run this again."
} elseif ($running.Count -gt 0) {
  "RESULT: STILL RUNNING ($($running.Count) of $($rows.Count)). Run this again in a few minutes."
} else {
  "RESULT: ALL PASSED ($($rows.Count))."
}
exit 0
