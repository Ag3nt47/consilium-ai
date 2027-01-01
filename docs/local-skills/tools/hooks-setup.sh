#!/bin/bash
# hooks-setup: adds a pre-commit hook to this Git project that stops a commit holding a key or a silenced check.
# Usage: bash hooks-setup.sh            (adds the hook)        bash hooks-setup.sh remove    (takes it out again)
# It writes one file, the project's pre-commit hook, and never replaces a hook it did not write.
tools=$(cd "$(dirname "$0")" && pwd)
mark="consilium-hook"
if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "This folder is not a Git project."
  exit 2
fi
hook=$(git rev-parse --git-path hooks/pre-commit)
if [ "$1" = "remove" ]; then
  if [ -f "$hook" ] && grep -q "$mark" "$hook"; then
    rm -f "$hook"
    echo "Removed the Consilium hook ($hook)."
  else
    echo "There is no Consilium hook in this project."
  fi
  exit 0
fi
if [ -f "$hook" ] && ! grep -q "$mark" "$hook"; then
  echo "This project already has a pre-commit hook that Consilium did not write, so nothing was changed:"
  echo "  $hook"
  echo "To add the check for silenced checks to it, put this line in that file:"
  echo "  bash \"$tools/cheat-check.sh\" --staged || exit 1"
  exit 1
fi
mkdir -p "$(dirname "$hook")"
{
  echo '#!/bin/sh'
  echo "# $mark: written by Consilium's hooks-setup. Take it out with: hooks-setup remove"
  echo "tools='$tools'"
  cat <<'HOOK'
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
HOOK
} > "$hook"
chmod +x "$hook"
echo "Added the pre-commit hook ($hook)."
echo "A commit in this project now stops when the staged change holds a key or token, or silences a check."
