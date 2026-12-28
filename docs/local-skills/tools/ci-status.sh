#!/bin/bash
# ci-status: the GitHub checks for a commit, and the end of the log of each one that failed.
# Changes nothing. Needs the GitHub CLI (gh), signed in, and the network.
# Usage: bash ci-status.sh [COMMIT]     (default: the commit you are on)
export GIT_TERMINAL_PROMPT=0
if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then echo "This folder is not a Git project."; exit 1; fi
if ! command -v gh >/dev/null 2>&1; then
  echo "The GitHub CLI (gh) is not installed, so checks cannot be read from here."
  echo "The human can install it from https://cli.github.com and run: gh auth login"
  exit 1
fi
sha=$(git rev-parse "${1:-HEAD}" 2>/dev/null)
if [ -z "$sha" ]; then echo "No such commit: ${1:-HEAD}"; exit 1; fi
url=$(git remote get-url origin 2>/dev/null)
slug=$(printf '%s' "$url" | sed -E 's#\.git$##; s#^.*github\.com[:/]##')
case "$url" in
  *github.com*) ;;
  *) echo "The remote of this project is not on github.com, so there are no GitHub checks to read."; exit 1 ;;
esac
if ! git branch -r --contains "$sha" 2>/dev/null | grep -q .; then
  echo "Commit ${sha:0:7} has not been pushed, so GitHub has not checked it. Push first: git push"
  exit 1
fi
runs=$(gh api "repos/$slug/commits/$sha/check-runs?per_page=100" \
  --jq '.check_runs[] | [.id, .status, (.conclusion // "-"), .name, (.html_url // "-")] | @tsv' 2>&1)
if [ $? -ne 0 ]; then
  echo "GitHub did not answer: $(printf '%s' "$runs" | head -1)"
  echo "If this says to sign in, the human runs: gh auth login"
  exit 1
fi
if [ -z "$runs" ]; then
  echo "Checks for ${sha:0:7} on $slug: none have started. Either they start in a minute, or this project has no checks for this branch."
  exit 0
fi
total=$(printf '%s\n' "$runs" | wc -l | tr -d ' ')
running=$(printf '%s\n' "$runs" | awk -F'\t' '$2 != "completed"' | wc -l | tr -d ' ')
failed=$(printf '%s\n' "$runs" | awk -F'\t' '$2 == "completed" && $3 != "success" && $3 != "skipped" && $3 != "neutral"')
echo "Checks for ${sha:0:7} on $slug:"
printf '%s\n' "$runs" | awk -F'\t' '{ printf "  %-12s %-10s %s\n", $2, $3, $4 }'
if [ -n "$failed" ]; then
  echo "RESULT: FAILED ($(printf '%s\n' "$failed" | wc -l | tr -d ' ') of $total)."
  printf '%s\n' "$failed" | head -3 | while IFS=$'\t' read -r id status conclusion name page; do
    # Keep gh's terminal protections enabled, including on partial log errors.
    if ! excerpt=$(set -o pipefail; gh api "repos/$slug/actions/jobs/$id/logs" 2>/dev/null | tail -40 | cut -c1-240) || [ -z "$excerpt" ]; then
      if [[ "$page" != "https://github.com/$slug/actions/runs/"* || ! "$page" =~ /actions/runs/[0-9]+/job/[0-9]+$ ]]; then
        page="https://github.com/$slug/commit/$sha"
      fi
      echo "Log unavailable for $name. See $page"
      continue
    fi
    echo "--- end of the log of: $name ---"
    printf '%s\n' "$excerpt"
  done
  echo "Check the first failure before making changes."
elif [ "$running" -gt 0 ]; then
  echo "RESULT: STILL RUNNING ($running of $total). Run this again in a few minutes."
else
  echo "RESULT: ALL PASSED ($total)."
fi
