#!/bin/bash
# repo-status: where this Git project stands, on one screen. Changes nothing.
# Usage: bash repo-status.sh [--fetch]     (--fetch asks the remote first; needs the network)
export GIT_TERMINAL_PROMPT=0
if ! command -v git >/dev/null 2>&1; then echo "git is not installed."; exit 1; fi
if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "This folder is not a Git project. Start one with: git init"
  exit 1
fi
if [ "$1" = "--fetch" ]; then
  git fetch --quiet origin 2>/dev/null || echo "Could not reach the remote; what follows is as of the last fetch."
fi
branch=$(git branch --show-current 2>/dev/null)
[ -z "$branch" ] && branch="(no branch: detached at $(git rev-parse --short HEAD 2>/dev/null))"
echo "Branch: $branch"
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
upstream=$(git rev-parse --abbrev-ref --symbolic-full-name '@{u}' 2>/dev/null)
if [ -n "$upstream" ]; then
  set -- $(git rev-list --left-right --count "$upstream...HEAD" 2>/dev/null)
  echo "Compared with $upstream: ${2:-0} commit(s) not pushed, ${1:-0} to pull."
elif [ -n "$remote" ]; then
  echo "This branch is not on the remote yet. First push: git push -u origin $branch"
fi
if [ -n "$main" ] && [ "$branch" != "$main" ]; then
  set -- $(git rev-list --left-right --count "origin/$main...HEAD" 2>/dev/null)
  echo "Compared with origin/$main: ${2:-0} commit(s) of this branch are not in it, ${1:-0} new there."
fi
changed=$(git status --short 2>/dev/null)
if [ -z "$changed" ]; then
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
