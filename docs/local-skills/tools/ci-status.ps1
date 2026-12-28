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
# Windows PowerShell 5.1 strips quotes inside native arguments. Read gh's JSON
# directly so a pending check's null conclusion needs no quoted jq fallback.
$runs = @(gh api "repos/$slug/commits/$sha/check-runs?per_page=100" 2>&1)
if ($LASTEXITCODE -ne 0) {
  "GitHub did not answer: $($runs | Select-Object -First 1)"
  "If this says to sign in, the human runs: gh auth login"
  exit 1
}
try {
  $response = ($runs -join "`n") | ConvertFrom-Json -ErrorAction Stop
  if ($response.check_runs -isnot [array]) { throw "Missing check runs" }
  $rows = $response.check_runs
} catch {
  "Could not read the GitHub check runs for $short."
  exit 1
}
if ($rows.Count -eq 0) {
  "Checks for $short on ${slug}: none have started. Either they start in a minute, or this project has no checks for this branch."
  exit 0
}
"Checks for $short on ${slug}:"
foreach ($row in $rows) {
  $result = if ($row.conclusion) { $row.conclusion } else { "-" }
  "  {0,-12} {1,-10} {2}" -f $row.status, $result, $row.name
}
$running = @($rows | Where-Object { $_.status -ne "completed" })
$failed = @($rows | Where-Object { $_.status -eq "completed" -and @("success", "skipped", "neutral") -notcontains $_.conclusion })
if ($failed.Count -gt 0) {
  "RESULT: FAILED ($($failed.Count) of $($rows.Count))."
  foreach ($row in ($failed | Select-Object -First 3)) {
    # gh can refuse unsafe terminal output. Keep that protection and show the
    # check page when the job log is unavailable or empty.
    $tail = @(gh api "repos/$slug/actions/jobs/$($row.id)/logs" 2>$null | Select-Object -Last 40)
    if ($LASTEXITCODE -ne 0 -or $tail.Count -eq 0) {
      $page = "https://github.com/$slug/commit/$sha"
      if ($row.html_url -match "^https://github\.com/$([regex]::Escape($slug))/actions/runs/[0-9]+/job/[0-9]+$") {
        $page = $row.html_url
      }
      "Log unavailable for $($row.name). See $page"
      continue
    }
    "--- end of the log of: $($row.name) ---"
    $tail | ForEach-Object {
      if ("$_".Length -gt 240) { "$_".Substring(0, 240) } else { "$_" }
    }
  }
  "Check the first failure before making changes."
} elseif ($running.Count -gt 0) {
  "RESULT: STILL RUNNING ($($running.Count) of $($rows.Count)). Run this again in a few minutes."
} else {
  "RESULT: ALL PASSED ($($rows.Count))."
}
exit 0
