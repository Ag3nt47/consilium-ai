#!/bin/bash
# edit-file: replace one exact piece of text in a file. It changes the file only when the text
# is found exactly once, so it can never change the wrong place.
# Usage:
#   bash edit-file.sh FILE <<'EDIT'
#   the text to find, copied exactly from the file
#   ---- replace with ----
#   the new text
#   EDIT
# Nothing after the middle line deletes the text. For a new file use: cat > FILE <<'EOF'
sep='---- replace with ----'
file=$1
expected=$2
# Generated EDIT boxes also carry the original file's SHA-256. Check it at execution
# time, including every directory in the path, since approval may have waited.
verify_target() {
  [ -n "$expected" ] || return 0
  local part="$file" actual
  case "/$part/" in *//*|*/../*|*/./*) return 1 ;; esac
  while :; do
    [ ! -L "$part" ] || return 1
    [[ "$part" == */* ]] || break
    part=${part%/*}
  done
  [ -f "$file" ] || return 1
  if command -v sha256sum >/dev/null; then
    actual=$(sha256sum < "$file") || return 1
  else
    actual=$(shasum -a 256 < "$file") || return 1
  fi
  [ "${actual%% *}" = "$expected" ]
}
unchanged_or_stop() {
  verify_target || { echo "Could not verify the original $file. Read it again. Nothing was changed."; exit 1; }
}
if [ -z "$file" ]; then echo "Usage: bash edit-file.sh FILE, then the old text, the line '$sep', and the new text."; exit 2; fi
unchanged_or_stop
if [ ! -f "$file" ]; then echo "No such file: $file"; exit 1; fi
input=$(cat; printf x); input=${input%x}
nl=$'\n'; cr=$'\r'; crlf=$'\r\n'
input=${input//"$cr"/}
case "$input" in
  *"$nl$sep$nl"*) old=${input%%"$nl$sep$nl"*}; new=${input#*"$nl$sep$nl"} ;;
  *"$nl$sep") old=${input%"$nl$sep"}; new="" ;;
  *) echo "The line '$sep' is missing between the old text and the new text. Nothing was changed."; exit 2 ;;
esac
new=${new%"$nl"}
if [ -z "$old" ]; then echo "There is no text to find above the line '$sep'. Nothing was changed."; exit 2; fi
content=$(cat < "$file" && printf x) || exit 1
content=${content%x}
case "$content" in
  *"$crlf"*) old=${old//"$nl"/$crlf}; new=${new//"$nl"/$crlf}; nl=$crlf ;;
esac
count=0; rest=$content
while [[ $rest == *"$old"* ]]; do rest=${rest#*"$old"}; count=$((count + 1)); done
if [ "$count" -eq 0 ]; then
  echo "Not found in $file, so nothing was changed. The text must match exactly, spaces included."
  first=$(printf '%s\n' "$old" | sed -E 's/^[[:space:]]+//; s/[[:space:]]+$//' | grep -v '^$' | head -1)
  if [ -n "$first" ]; then
    near=$(grep -n -F -- "$first" "$file" | head -3 | cut -c1-200)
    if [ -n "$near" ]; then echo "Its first line is in the file here; copy the lines again from there:"; echo "$near"; fi
  fi
  exit 1
fi
if [ "$count" -gt 1 ]; then
  echo "Found $count times in $file, so nothing was changed. Add a line before or after to the old text so it is found once."
  exit 1
fi
before=${content%%"$old"*}
after=${content#*"$old"}
# Deleting whole lines takes their line end too.
if [ -z "$new" ] && [[ $after == "$nl"* ]]; then after=${after#"$nl"}; fi
tmp=$(mktemp "$file.edit-file.XXXXXXXX") || exit 1
trap 'rm -f -- "$tmp"' EXIT
printf '%s%s%s' "$before" "$new" "$after" > "$tmp" || exit 1
unchanged_or_stop
cat < "$tmp" > "$file" || exit 1
line=$(printf '%s' "$before" | wc -l | tr -d ' ')
echo "Changed $file at line $((line + 1)). Check it: git diff -- $file"
