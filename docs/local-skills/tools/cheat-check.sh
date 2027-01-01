#!/bin/bash
# cheat-check: finds lines in your change that silence a check instead of fixing the fault. Changes nothing.
# Usage: bash cheat-check.sh [BASE]     (working tree against a commit or branch, default HEAD)
# The Git hook uses --staged to check just the proposed commit. Exit 1 for findings, 2 on error.
base=${1:-HEAD}
if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "This folder is not a Git project."
  exit 2
fi
if [ "$base" != "--staged" ] && ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null 2>&1; then
  echo "There is no commit named $base to compare with."
  exit 2
fi
changes() {
  if [ "$base" = "--staged" ]; then
    # Git supplies the index for this commit. Omitting HEAD also covers the first commit.
    git diff --cached -U0 --no-color --no-ext-diff --no-textconv -- . || return 2
    return 0
  fi
  git diff -U0 --no-color "$base" -- . || return 2
  # A new file Git does not know yet is all added lines.
  git ls-files --others --exclude-standard | while IFS= read -r new; do
    grep -Iq . "$new" 2>/dev/null || continue
    echo "+++ b/$new"
    echo "@@ -0,0 +1 @@"
    sed 's/^/+/' "$new"
  done
}
# Hold only the bounded report so a failed diff cannot print a clean verdict.
set -o pipefail
report=$(changes | awk -v base="$base" '
function report(why) {
  found++
  if (found <= 40) printf "%s:%d: %s\n    %s\n", file, n, why, substr(line, 1, 160)
}
function check() {
  if (file ~ /[.](md|txt|rst)$/) return
  if (line ~ /@ts-(ignore|expect-error|nocheck)/) report("silences a TypeScript error")
  if (line ~ /#[ \t]*type:[ \t]*ignore/) report("silences a Python type error")
  if (line ~ /#[ \t]*noqa|pylint:[ \t]*disable/) report("silences a Python lint rule")
  if (line ~ /eslint-disable/) report("silences an ESLint rule")
  if (line ~ /#!?[[]allow[(]/) report("silences a Rust lint")
  if (line ~ /\/\/[ \t]*nolint/) report("silences a Go lint")
  if (line ~ /#[[]ignore|[.]skip[(]|(^|[^A-Za-z_])(xit|xdescribe|xtest)[(]|@pytest[.]mark[.](skip|xfail)|@unittest[.]skip|[.]Skip[(]|@Disabled|@Ignore/) report("skips a test")
  if (line ~ /[.]only[(]/) report("runs only this test, so the others do not run")
  if (line ~ /catch[ \t]*([(][^)]*[)])?[ \t]*[{][ \t]*[}]|except[^:]*:[ \t]*pass([ \t]|$)/) report("an empty catch hides the failure")
  if (file ~ /[.]tsx?$/ && line ~ /(as|:)[ \t]+any([^A-Za-z_]|$)/) report("any switches type checking off")
  if (line ~ /--no-verify/) report("bypasses the commit hooks")
  if (line ~ /assert|expect[(]/) added++
}
/^[+][+][+] / { file = substr($0, 7); files++; next }
/^--- / { next }
/^@@/ { match($0, /[+][0-9]+/); n = substr($0, RSTART + 1, RLENGTH - 1) + 0; next }
/^[+]/ { line = substr($0, 2); check(); n++; next }
/^-/ { if (file !~ /[.](md|txt|rst)$/ && $0 ~ /assert|expect[(]/) removed++; next }
END {
  if (found > 40) printf "...and %d more.\n", found - 40
  if (removed > added) {
    printf "Lines with an assertion: %d removed, %d added. Check that no test was weakened.\n", removed, added
    found++
  }
  if (found) {
    scope = base == "--staged" ? "the staged change" : "the change since " base
    printf "RESULT: %d FOUND in %s. Fix the fault each one hides, or say in a comment on that line why it is right.\n", found, scope
    exit 1
  }
  scope = base == "--staged" ? "staged files" : "changed files since " base
  printf "RESULT: CLEAN (%d %s; nothing silences a check).\n", files, scope
}')
status=$?
if [ "$status" -gt 1 ]; then
  echo "cheat-check could not read the changes." >&2
  exit 2
fi
printf '%s\n' "$report"
exit "$status"
