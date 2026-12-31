#!/bin/bash
# repo-status: where this Git project stands, on one screen. Leaves working files alone.
# Usage: bash repo-status.sh [--fetch]     (refresh only the reported origin branches)
export GIT_TERMINAL_PROMPT=0
if ! command -v git >/dev/null 2>&1; then echo "git is not installed."; exit 1; fi
if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "This folder is not a Git project. Start one with: git init"
  exit 1
fi
branch=$(git branch --show-current 2>/dev/null)
echo "Branch: ${branch:-(no branch: detached at $(git rev-parse --short HEAD 2>/dev/null))}"
remote=$(git remote get-url origin 2>/dev/null | sed -E 's#//[^/@]*@#//#')
if [ -z "$remote" ]; then
  echo "Remote: none. Nothing can be pushed or pulled until one is added."
else
  echo "Remote: $remote"
fi
main=$(git symbolic-ref --short refs/remotes/origin/HEAD 2>/dev/null | sed 's#^origin/##')
if [ -z "$main" ]; then
  for name in main master; do
    if git show-ref --verify --quiet "refs/remotes/origin/$name"; then main=$name; break; fi
  done
fi
if [ "$1" = "--fetch" ] && [ -n "$remote" ]; then
  # An empty ref list would fetch every configured branch. Keep FETCH_HEAD for handoffs.
  refs=()
  [ -n "$main" ] && refs+=("refs/heads/$main")
  if [ -n "$branch" ]; then
    track=$(git for-each-ref --format='%(upstream:remotename):%(upstream:remoteref)' "refs/heads/$branch")
    case "$track" in
      origin:refs/heads/*) [ "${track#origin:}" = "refs/heads/$main" ] || refs+=("${track#origin:}") ;;
      :|"") ;;
      *) echo "Only origin is refreshed. Using the last known upstream." ;;
    esac
  fi
  if [ "${#refs[@]}" -eq 0 ]; then
    echo "No known origin branches to compare. Fetch the named branch first."
  elif ! git fetch --quiet --no-tags --no-prune --no-recurse-submodules --no-write-fetch-head origin "${refs[@]}" 2>/dev/null; then
    echo "Could not refresh the requested branches. Comparisons may be stale."
  fi
fi
report_branch_comparison() {
  local counts
  if ! counts=$(git rev-list --left-right --count "$1...HEAD" 2>/dev/null) ||
     [[ ! $counts =~ ^([0-9]+)[[:blank:]]+([0-9]+)$ ]]; then
    echo "Commit counts for $1 are unknown."
  elif [ "$2" = default ]; then
    echo "Compared with $1: ${BASH_REMATCH[2]} commit(s) of this branch are not in it, ${BASH_REMATCH[1]} new there."
  else
    echo "Compared with $1: ${BASH_REMATCH[2]} commit(s) not pushed, ${BASH_REMATCH[1]} to pull."
  fi
}
if upstream=$(git rev-parse --verify --quiet --abbrev-ref --symbolic-full-name '@{u}' 2>/dev/null) && [ -n "$upstream" ]; then
  report_branch_comparison "$upstream" upstream
elif [ -n "$remote" ] && [ -n "$branch" ]; then
  echo "Upstream comparison unknown. Check for an existing branch before publishing."
fi
if [ -n "$main" ] && [ "$branch" != "$main" ]; then
  report_branch_comparison "origin/$main" default
fi
if ! changed=$(git status --short --untracked-files=normal 2>/dev/null); then
  echo "Changed files unknown. Git status failed."
elif [ -z "$changed" ]; then
  echo "Changed files: none. Everything is committed."
else
  count=$(printf '%s\n' "$changed" | wc -l | tr -d ' ')
  echo "Changed files ($count), not committed:"
  printf '%s\n' "$changed" | head -20
  [ "$count" -gt 20 ] && echo "  ... and $((count - 20)) more"
fi
if git rev-parse --verify --quiet HEAD >/dev/null; then
  echo "Last commits:"
  git log --oneline -5 2>/dev/null
else
  echo "No commits yet."
fi
