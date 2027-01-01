#!/bin/bash
# page-check: loads one of this project's pages in a browser on this computer, with no window, and says what a person would get: a blank page, script errors, files that did not load. Changes nothing.
# Usage: bash page-check.sh FILE.html      or      bash page-check.sh http://localhost:PORT/path
# Only a file here or an address on this computer. Exit 1 when the page has a problem, 2 when it could not be checked.
target=$1
if [ -z "$target" ]; then
  echo "Usage: page-check FILE.html   or   page-check http://localhost:PORT/path"
  exit 2
fi
own='^https?://(localhost|127\.0\.0\.1|\[::1\])(:[0-9]+)?(/[^@\\]*)?$'
if [[ "$target" =~ $own ]]; then
  # Keep this in parity with the PowerShell tool: reject control characters and
  # quoted text before handing the address to the browser URL parser.
  if [[ "$target" == *'"'* || "$target" == *elif [[ "$target" == *://* ]]; then
  echo "page-check opens this project's own pages only: a file here, or an address that starts with http://localhost"
  exit 2
elif [ -f "$target" ]; then
  # Keep URL delimiters in a file name from selecting another page.
  case "$target" in
    /*) url="file://$target" ;;
    *) url="file://$PWD/$target" ;;
  esac
  url=${url//%/%25}
  url=${url//\#/%23}
  url=${url//\?/%3F}
  url=${url//\\/%5C}
  url=${url// /%20}
else
  echo "No such file: $target"
  exit 2
fi
browser=${PAGE_CHECK_BROWSER:-}
if [ -z "$browser" ]; then
  for name in google-chrome google-chrome-stable chromium chromium-browser microsoft-edge brave-browser; do
    if command -v "$name" >/dev/null 2>&1; then browser=$(command -v "$name"); break; fi
  done
fi
if [ -z "$browser" ]; then
  for app in "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge" "/Applications/Chromium.app/Contents/MacOS/Chromium" "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"; do
    if [ -x "$app" ]; then browser=$app; break; fi
  done
fi
if [ -z "$browser" ] || [ ! -x "$browser" ]; then
  echo "No browser that can run without a window was found (Chrome, Chromium, Edge or Brave)."
  echo "Check the page another way, or ask the human with a REQUEST: line to install one."
  exit 2
fi
work=$(mktemp -d 2>/dev/null || mktemp -d -t page-check) || { echo "Could not prepare a temporary browser profile."; exit 2; }
trap 'rm -rf "$work"' EXIT # its own temporary folder
args=(--headless --disable-gpu --no-first-run --no-default-browser-check --disable-extensions --disable-background-networking --disable-component-update --disable-sync --no-pings --user-data-dir="$work/profile" --virtual-time-budget=5000 --enable-logging=stderr --v=0)
if [ "$(id -u)" = "0" ]; then args+=(--no-sandbox); fi
"$browser" "${args[@]}" --dump-dom "$url" > "$work/dom.html" 2> "$work/log.txt" & # its own temporary folder
pid=$!
waited=0
while kill -0 "$pid" 2>/dev/null; do
  if [ "$waited" -ge 45 ]; then
    kill "$pid" 2>/dev/null
    echo "The browser did not finish loading $target in 45 seconds."
    exit 2
  fi
  sleep 1
  waited=$((waited + 1))
done
if grep -qE 'ERR_CONNECTION_REFUSED|ERR_NAME_NOT_RESOLVED|ERR_ADDRESS_UNREACHABLE' "$work/log.txt"; then
  echo "Nothing answered at $target. Is the project's server running, and on that port?"
  exit 2
fi
if ! wait "$pid"; then
  echo "The browser failed while checking $target."
  exit 2
fi
if ! grep -Eiq '<html[[:space:]>]' "$work/dom.html"; then
  echo "The browser gave no page for $target."
  grep -v '^$' "$work/log.txt" | tail -n 2 | cut -c1-200
  exit 2
fi
flat=$(tr '\r\n\t' '   ' < "$work/dom.html")
if printf '%s' "$flat" | grep -q 'id="main-frame-error"'; then
  echo "Nothing answered at $target. Is the project's server running, and on that port?"
  exit 2
fi
title=$(printf '%s' "$flat" | sed -n 's/.*<title[^>]*>\([^<]*\)<\/title>.*/\1/p' | head -n 1)
text=$(printf '%s' "$flat" | awk '{ gsub(/</, "\n<"); print }' | awk '
  {
    if ($0 ~ /^<\/(script|style|template|noscript|head|svg)>/) skip = 0
    else if ($0 ~ /^<(script|style|template|noscript|head|svg)[ >]/) skip = 1
    if (skip) next
    sub(/^<[^>]*>/, "")
    gsub(/&nbsp;/, " ")
    n = split($0, parts, " ")
    for (i = 1; i <= n; i++) print parts[i]
  }')
words=0
if [ -n "$text" ]; then words=$(printf '%s\n' "$text" | wc -l | tr -d ' '); fi
tags() { printf '%s' "$flat" | grep -oE "$1"; }
images=$(tags '<img[ >][^>]*>' | wc -l | tr -d ' ')
no_alt=$(tags '<img[ >][^>]*>' | grep -vc ' alt=')
fields=$(tags '<(input|select|textarea)[ >][^>]*>' | grep -vE 'type="(hidden|submit|button|reset|image)"' | grep -vcE ' (id|aria-label|aria-labelledby|title)=')
headings=$(tags '<h1[ >]' | wc -l | tr -d ' ')
problems=$(grep 'CONSOLE' "$work/log.txt" | sed -E 's/^\[[^]]*\] //' | grep -E '^"Uncaught|Failed to load resource|^"Refused to |blocked by CORS' | cut -c1-220)
count=0
echo "Page: ${title:-(no title)}"
if [ "$words" -eq 0 ]; then
  echo "Text: none. The page is blank: nothing was put on it."
  count=$((count + 1))
else
  echo "Text: $words words. Starts: $(printf '%s\n' "$text" | head -n 14 | tr '\n' ' ' | cut -c1-120)"
fi
if [ -n "$problems" ]; then
  echo "Script errors and files that did not load:"
  printf '%s\n' "$problems" | head -n 6 | sed 's/^/  /'
  count=$((count + $(printf '%s\n' "$problems" | wc -l | tr -d ' ')))
else
  echo "Script errors: none"
fi
echo "Worth a look:"
advice=0
note() { echo "  $1"; advice=$((advice + 1)); }
if [ -z "$title" ]; then note "No <title>."; fi
if [ "$no_alt" -gt 0 ]; then note "$no_alt of $images images have no alt text."; fi
if [ "$fields" -gt 0 ]; then note "$fields form fields have no id, aria-label or title, so they may have no label."; fi
if ! printf '%s' "$flat" | grep -qE '<html[^>]* lang='; then note "No lang on <html>."; fi
if ! printf '%s' "$flat" | grep -qE '<meta[^>]*name="viewport"'; then note "No viewport meta tag, so the page will not fit a phone."; fi
if [ "$headings" -ne 1 ]; then note "$headings <h1> headings (a page has one)."; fi
if [ "$advice" -eq 0 ]; then echo "  nothing"; fi
if [ "$count" -gt 0 ]; then
  echo "RESULT: PROBLEMS ($count). Fix them and run page-check again."
  exit 1
fi
echo "RESULT: OK"
exit 0
\r'* || "$target" == *elif [[ "$target" == *://* ]]; then
  echo "page-check opens this project's own pages only: a file here, or an address that starts with http://localhost"
  exit 2
elif [ -f "$target" ]; then
  # Keep URL delimiters in a file name from selecting another page.
  case "$target" in
    /*) url="file://$target" ;;
    *) url="file://$PWD/$target" ;;
  esac
  url=${url//%/%25}
  url=${url//\#/%23}
  url=${url//\?/%3F}
  url=${url//\\/%5C}
  url=${url// /%20}
else
  echo "No such file: $target"
  exit 2
fi
browser=${PAGE_CHECK_BROWSER:-}
if [ -z "$browser" ]; then
  for name in google-chrome google-chrome-stable chromium chromium-browser microsoft-edge brave-browser; do
    if command -v "$name" >/dev/null 2>&1; then browser=$(command -v "$name"); break; fi
  done
fi
if [ -z "$browser" ]; then
  for app in "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge" "/Applications/Chromium.app/Contents/MacOS/Chromium" "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"; do
    if [ -x "$app" ]; then browser=$app; break; fi
  done
fi
if [ -z "$browser" ] || [ ! -x "$browser" ]; then
  echo "No browser that can run without a window was found (Chrome, Chromium, Edge or Brave)."
  echo "Check the page another way, or ask the human with a REQUEST: line to install one."
  exit 2
fi
work=$(mktemp -d 2>/dev/null || mktemp -d -t page-check) || { echo "Could not prepare a temporary browser profile."; exit 2; }
trap 'rm -rf "$work"' EXIT # its own temporary folder
args=(--headless --disable-gpu --no-first-run --no-default-browser-check --disable-extensions --disable-background-networking --disable-component-update --disable-sync --no-pings --user-data-dir="$work/profile" --virtual-time-budget=5000 --enable-logging=stderr --v=0)
if [ "$(id -u)" = "0" ]; then args+=(--no-sandbox); fi
"$browser" "${args[@]}" --dump-dom "$url" > "$work/dom.html" 2> "$work/log.txt" & # its own temporary folder
pid=$!
waited=0
while kill -0 "$pid" 2>/dev/null; do
  if [ "$waited" -ge 45 ]; then
    kill "$pid" 2>/dev/null
    echo "The browser did not finish loading $target in 45 seconds."
    exit 2
  fi
  sleep 1
  waited=$((waited + 1))
done
if grep -qE 'ERR_CONNECTION_REFUSED|ERR_NAME_NOT_RESOLVED|ERR_ADDRESS_UNREACHABLE' "$work/log.txt"; then
  echo "Nothing answered at $target. Is the project's server running, and on that port?"
  exit 2
fi
if ! wait "$pid"; then
  echo "The browser failed while checking $target."
  exit 2
fi
if ! grep -Eiq '<html[[:space:]>]' "$work/dom.html"; then
  echo "The browser gave no page for $target."
  grep -v '^$' "$work/log.txt" | tail -n 2 | cut -c1-200
  exit 2
fi
flat=$(tr '\r\n\t' '   ' < "$work/dom.html")
if printf '%s' "$flat" | grep -q 'id="main-frame-error"'; then
  echo "Nothing answered at $target. Is the project's server running, and on that port?"
  exit 2
fi
title=$(printf '%s' "$flat" | sed -n 's/.*<title[^>]*>\([^<]*\)<\/title>.*/\1/p' | head -n 1)
text=$(printf '%s' "$flat" | awk '{ gsub(/</, "\n<"); print }' | awk '
  {
    if ($0 ~ /^<\/(script|style|template|noscript|head|svg)>/) skip = 0
    else if ($0 ~ /^<(script|style|template|noscript|head|svg)[ >]/) skip = 1
    if (skip) next
    sub(/^<[^>]*>/, "")
    gsub(/&nbsp;/, " ")
    n = split($0, parts, " ")
    for (i = 1; i <= n; i++) print parts[i]
  }')
words=0
if [ -n "$text" ]; then words=$(printf '%s\n' "$text" | wc -l | tr -d ' '); fi
tags() { printf '%s' "$flat" | grep -oE "$1"; }
images=$(tags '<img[ >][^>]*>' | wc -l | tr -d ' ')
no_alt=$(tags '<img[ >][^>]*>' | grep -vc ' alt=')
fields=$(tags '<(input|select|textarea)[ >][^>]*>' | grep -vE 'type="(hidden|submit|button|reset|image)"' | grep -vcE ' (id|aria-label|aria-labelledby|title)=')
headings=$(tags '<h1[ >]' | wc -l | tr -d ' ')
problems=$(grep 'CONSOLE' "$work/log.txt" | sed -E 's/^\[[^]]*\] //' | grep -E '^"Uncaught|Failed to load resource|^"Refused to |blocked by CORS' | cut -c1-220)
count=0
echo "Page: ${title:-(no title)}"
if [ "$words" -eq 0 ]; then
  echo "Text: none. The page is blank: nothing was put on it."
  count=$((count + 1))
else
  echo "Text: $words words. Starts: $(printf '%s\n' "$text" | head -n 14 | tr '\n' ' ' | cut -c1-120)"
fi
if [ -n "$problems" ]; then
  echo "Script errors and files that did not load:"
  printf '%s\n' "$problems" | head -n 6 | sed 's/^/  /'
  count=$((count + $(printf '%s\n' "$problems" | wc -l | tr -d ' ')))
else
  echo "Script errors: none"
fi
echo "Worth a look:"
advice=0
note() { echo "  $1"; advice=$((advice + 1)); }
if [ -z "$title" ]; then note "No <title>."; fi
if [ "$no_alt" -gt 0 ]; then note "$no_alt of $images images have no alt text."; fi
if [ "$fields" -gt 0 ]; then note "$fields form fields have no id, aria-label or title, so they may have no label."; fi
if ! printf '%s' "$flat" | grep -qE '<html[^>]* lang='; then note "No lang on <html>."; fi
if ! printf '%s' "$flat" | grep -qE '<meta[^>]*name="viewport"'; then note "No viewport meta tag, so the page will not fit a phone."; fi
if [ "$headings" -ne 1 ]; then note "$headings <h1> headings (a page has one)."; fi
if [ "$advice" -eq 0 ]; then echo "  nothing"; fi
if [ "$count" -gt 0 ]; then
  echo "RESULT: PROBLEMS ($count). Fix them and run page-check again."
  exit 1
fi
echo "RESULT: OK"
exit 0
\n'* ]]; then
    echo "Invalid page address."
    exit 2
  fi
  url=$target
elif [[ "$target" == *://* ]]; then
  echo "page-check opens this project's own pages only: a file here, or an address that starts with http://localhost"
  exit 2
elif [ -f "$target" ]; then
  # Keep URL delimiters in a file name from selecting another page.
  case "$target" in
    /*) url="file://$target" ;;
    *) url="file://$PWD/$target" ;;
  esac
  url=${url//%/%25}
  url=${url//\#/%23}
  url=${url//\?/%3F}
  url=${url//\\/%5C}
  url=${url// /%20}
else
  echo "No such file: $target"
  exit 2
fi
browser=${PAGE_CHECK_BROWSER:-}
if [ -z "$browser" ]; then
  for name in google-chrome google-chrome-stable chromium chromium-browser microsoft-edge brave-browser; do
    if command -v "$name" >/dev/null 2>&1; then browser=$(command -v "$name"); break; fi
  done
fi
if [ -z "$browser" ]; then
  for app in "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge" "/Applications/Chromium.app/Contents/MacOS/Chromium" "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"; do
    if [ -x "$app" ]; then browser=$app; break; fi
  done
fi
if [ -z "$browser" ] || [ ! -x "$browser" ]; then
  echo "No browser that can run without a window was found (Chrome, Chromium, Edge or Brave)."
  echo "Check the page another way, or ask the human with a REQUEST: line to install one."
  exit 2
fi
work=$(mktemp -d 2>/dev/null || mktemp -d -t page-check) || { echo "Could not prepare a temporary browser profile."; exit 2; }
trap 'rm -rf "$work"' EXIT # its own temporary folder
args=(--headless --disable-gpu --no-first-run --no-default-browser-check --disable-extensions --disable-background-networking --disable-component-update --disable-sync --no-pings --user-data-dir="$work/profile" --virtual-time-budget=5000 --enable-logging=stderr --v=0)
if [ "$(id -u)" = "0" ]; then args+=(--no-sandbox); fi
"$browser" "${args[@]}" --dump-dom "$url" > "$work/dom.html" 2> "$work/log.txt" & # its own temporary folder
pid=$!
waited=0
while kill -0 "$pid" 2>/dev/null; do
  if [ "$waited" -ge 45 ]; then
    kill "$pid" 2>/dev/null
    echo "The browser did not finish loading $target in 45 seconds."
    exit 2
  fi
  sleep 1
  waited=$((waited + 1))
done
if grep -qE 'ERR_CONNECTION_REFUSED|ERR_NAME_NOT_RESOLVED|ERR_ADDRESS_UNREACHABLE' "$work/log.txt"; then
  echo "Nothing answered at $target. Is the project's server running, and on that port?"
  exit 2
fi
if ! wait "$pid"; then
  echo "The browser failed while checking $target."
  exit 2
fi
if ! grep -Eiq '<html[[:space:]>]' "$work/dom.html"; then
  echo "The browser gave no page for $target."
  grep -v '^$' "$work/log.txt" | tail -n 2 | cut -c1-200
  exit 2
fi
flat=$(tr '\r\n\t' '   ' < "$work/dom.html")
if printf '%s' "$flat" | grep -q 'id="main-frame-error"'; then
  echo "Nothing answered at $target. Is the project's server running, and on that port?"
  exit 2
fi
title=$(printf '%s' "$flat" | sed -n 's/.*<title[^>]*>\([^<]*\)<\/title>.*/\1/p' | head -n 1)
text=$(printf '%s' "$flat" | awk '{ gsub(/</, "\n<"); print }' | awk '
  {
    if ($0 ~ /^<\/(script|style|template|noscript|head|svg)>/) skip = 0
    else if ($0 ~ /^<(script|style|template|noscript|head|svg)[ >]/) skip = 1
    if (skip) next
    sub(/^<[^>]*>/, "")
    gsub(/&nbsp;/, " ")
    n = split($0, parts, " ")
    for (i = 1; i <= n; i++) print parts[i]
  }')
words=0
if [ -n "$text" ]; then words=$(printf '%s\n' "$text" | wc -l | tr -d ' '); fi
tags() { printf '%s' "$flat" | grep -oE "$1"; }
images=$(tags '<img[ >][^>]*>' | wc -l | tr -d ' ')
no_alt=$(tags '<img[ >][^>]*>' | grep -vc ' alt=')
fields=$(tags '<(input|select|textarea)[ >][^>]*>' | grep -vE 'type="(hidden|submit|button|reset|image)"' | grep -vcE ' (id|aria-label|aria-labelledby|title)=')
headings=$(tags '<h1[ >]' | wc -l | tr -d ' ')
problems=$(grep 'CONSOLE' "$work/log.txt" | sed -E 's/^\[[^]]*\] //' | grep -E '^"Uncaught|Failed to load resource|^"Refused to |blocked by CORS' | cut -c1-220)
count=0
echo "Page: ${title:-(no title)}"
if [ "$words" -eq 0 ]; then
  echo "Text: none. The page is blank: nothing was put on it."
  count=$((count + 1))
else
  echo "Text: $words words. Starts: $(printf '%s\n' "$text" | head -n 14 | tr '\n' ' ' | cut -c1-120)"
fi
if [ -n "$problems" ]; then
  echo "Script errors and files that did not load:"
  printf '%s\n' "$problems" | head -n 6 | sed 's/^/  /'
  count=$((count + $(printf '%s\n' "$problems" | wc -l | tr -d ' ')))
else
  echo "Script errors: none"
fi
echo "Worth a look:"
advice=0
note() { echo "  $1"; advice=$((advice + 1)); }
if [ -z "$title" ]; then note "No <title>."; fi
if [ "$no_alt" -gt 0 ]; then note "$no_alt of $images images have no alt text."; fi
if [ "$fields" -gt 0 ]; then note "$fields form fields have no id, aria-label or title, so they may have no label."; fi
if ! printf '%s' "$flat" | grep -qE '<html[^>]* lang='; then note "No lang on <html>."; fi
if ! printf '%s' "$flat" | grep -qE '<meta[^>]*name="viewport"'; then note "No viewport meta tag, so the page will not fit a phone."; fi
if [ "$headings" -ne 1 ]; then note "$headings <h1> headings (a page has one)."; fi
if [ "$advice" -eq 0 ]; then echo "  nothing"; fi
if [ "$count" -gt 0 ]; then
  echo "RESULT: PROBLEMS ($count). Fix them and run page-check again."
  exit 1
fi
echo "RESULT: OK"
exit 0
