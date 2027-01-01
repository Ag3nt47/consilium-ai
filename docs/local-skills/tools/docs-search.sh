#!/bin/bash
# docs-search: finds where a name is defined in this project's installed packages, so you read its real signature. Changes nothing.
# Usage: bash docs-search.sh NAME [PACKAGE]     (PACKAGE narrows it to packages whose folder name contains that word)
# It looks in node_modules, a Python virtual environment, the crates in Cargo.lock and vendor. Exit 1 when NAME is not there.
name=$1
pkg=${2:-}
if [ -z "$name" ]; then
  echo "Usage: docs-search NAME [PACKAGE]"
  exit 2
fi
case "$name" in
  *[!A-Za-z0-9_]*) echo "NAME must be one identifier (letters, digits and _): $name"; exit 2 ;;
esac
roots=()
add() { if [ -d "$1" ]; then roots+=("$1"); fi; }
if [ -d node_modules ]; then
  if [ -n "$pkg" ]; then
    for d in node_modules/*"$pkg"* node_modules/@*/*"$pkg"*; do add "$d"; done
  else
    add node_modules
  fi
fi
for v in .venv venv env; do
  [ -d "$v" ] || continue
  if [ -n "$pkg" ]; then
    for d in "$v"/lib/python*/site-packages/*"$pkg"* "$v"/Lib/site-packages/*"$pkg"*; do add "$d"; done
  else
    add "$v"
  fi
done
if [ -f Cargo.lock ]; then
  reg="${CARGO_HOME:-$HOME/.cargo}/registry/src"
  while IFS= read -r crate; do
    case "$crate" in
      *"$pkg"*) for d in "$reg"/*/"$crate"; do add "$d"; done ;;
    esac
  done < <(awk -F'"' '/^name = /{n=$2} /^version = /{if(n!=""){print n "-" $2; n=""}}' Cargo.lock)
fi
if [ -d vendor ]; then
  if [ -n "$pkg" ]; then
    for d in vendor/*"$pkg"* vendor/*/*"$pkg"*; do add "$d"; done
  else
    add vendor
  fi
fi
if [ ${#roots[@]} -eq 0 ]; then
  if [ -n "$pkg" ]; then
    echo "No installed package here has $pkg in its name."
  else
    echo "No installed packages were found here (node_modules, .venv, the crates in Cargo.lock, vendor)."
    echo "Install the project's packages first; project-check shows the command."
  fi
  exit 2
fi
kinds=(--include='*.ts' --include='*.mts' --include='*.cts' --include='*.py' --include='*.pyi' --include='*.rs' --include='*.go' --include='*.php' --include='*.rb')
defs='(^|[^A-Za-z0-9_])(fn|def|function|class|struct|enum|trait|interface|type|const|func|declare|var|let|macro_rules!)[ 	]+([(][^)]*[)][ 	]*)?'"$name"'([^A-Za-z0-9_]|$)'
found=$(grep -rnIE "${kinds[@]}" -e "$defs" "${roots[@]}" 2>/dev/null | head -20 | cut -c1-240)
if [ -n "$found" ]; then
  echo "$found"
  count=$(echo "$found" | wc -l | tr -d ' ')
  echo "RESULT: $count definition(s) of $name (20 at most are shown). Read the lines around one before you call it."
  exit 0
fi
mentions=$(grep -rnIwF "${kinds[@]}" -e "$name" "${roots[@]}" 2>/dev/null | head -8 | cut -c1-240)
if [ -n "$mentions" ]; then
  echo "No definition of $name was found. Places that mention it:"
  echo "$mentions"
  echo "RESULT: MENTIONED ONLY. Read one of these files before you rely on $name."
  exit 0
fi
echo "RESULT: NOT FOUND. Nothing named $name is in the installed packages, so do not call it: check the spelling or the package's version."
exit 1
