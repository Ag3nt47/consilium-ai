#!/bin/bash
# tool-check: which developer programs this computer has, with versions. Changes nothing.
# Usage: bash tool-check.sh
check() {
  name=$1; shift
  if command -v "$name" >/dev/null 2>&1; then
    version=$("$name" "$@" 2>&1 | grep -v "^Picked up" | head -1 | cut -c1-70)
    printf '  %-9s %s\n' "$name" "$version"
  else
    missing="$missing $name"
  fi
}
missing=""
echo "Installed:"
check git --version
check gh --version
check node --version
check npm --version
check python3 --version
check python --version
check pip3 --version
check cargo --version
check rustc --version
check go version
check java -version
check dotnet --version
check make --version
check cmake --version
check rg --version
check jq --version
check curl --version
check docker --version
check ollama --version
[ -n "$missing" ] && echo "Not found:$missing"
echo "Use only what is installed. To add one, ask the human with a REQUEST: line."
