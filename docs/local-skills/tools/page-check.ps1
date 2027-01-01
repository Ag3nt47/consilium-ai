# page-check: loads one of this project's pages in a browser on this computer, with no window, and says what a person would get: a blank page, script errors, files that did not load. Changes nothing.
# Usage: & "...\page-check.ps1" FILE.html      or      & "...\page-check.ps1" http://localhost:PORT/path
# Only a file here or an address on this computer. Exit 1 when the page has a problem, 2 when it could not be checked.
$target = "$($args[0])"
if (-not $target) {
  "Usage: page-check FILE.html   or   page-check http://localhost:PORT/path"
  exit 2
}
if ($target -match '^https?://(localhost|127\.0\.0\.1|\[::1\])(:[0-9]+)?(/[^@\\]*)?$') {
  if ($target -match '["\r\n]') { "Invalid page address."; exit 2 }
  $url = $target
} elseif ($target -match '://') {
  "page-check opens this project's own pages only: a file here, or an address that starts with http://localhost"
  exit 2
} elseif (Test-Path -LiteralPath $target -PathType Leaf) {
  $url = [Uri]::new((Resolve-Path -LiteralPath $target).ProviderPath, [UriKind]::Absolute).AbsoluteUri
} else {
  "No such file: $target"
  exit 2
}
$browser = $env:PAGE_CHECK_BROWSER
if (-not $browser) {
  $places = @(
    "$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe",
    "$env:LOCALAPPDATA\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
    "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\BraveSoftware\Brave-Browser\Application\brave.exe"
  )
  $browser = $places | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
}
if (-not $browser) {
  foreach ($name in @("chrome", "msedge", "chromium", "brave")) {
    $found = Get-Command $name -ErrorAction SilentlyContinue
    if ($found) { $browser = $found.Source; break }
  }
}
if (-not $browser -or -not (Test-Path -LiteralPath $browser)) {
  "No browser that can run without a window was found (Chrome, Edge, Chromium or Brave)."
  "Check the page another way, or ask the human with a REQUEST: line to install one."
  exit 2
}
# Reads what the browser wrote. Its helper programs can keep the file open for a moment after the
# browser itself has finished, so the file is read without asking for it alone, and tried again.
function Read-Output($path) {
  for ($try = 0; $try -lt 20; $try++) {
    if (-not (Test-Path -LiteralPath $path)) { return "" }
    try {
      $stream = [IO.File]::Open($path, [IO.FileMode]::Open, [IO.FileAccess]::Read, ([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
      try { return (New-Object IO.StreamReader($stream)).ReadToEnd() } finally { $stream.Dispose() }
    } catch {
      Start-Sleep -Milliseconds 250
    }
  }
  return ""
}
$work = Join-Path ([IO.Path]::GetTempPath()) ("page-check-" + [guid]::NewGuid())
$code = 0
try {
  New-Item -ItemType Directory -Path $work -ErrorAction Stop | Out-Null
  $profilePath = Join-Path $work "profile"
  $dom = Join-Path $work "dom.html"
  $log = Join-Path $work "log.txt"
  $list = "--headless --disable-gpu --no-first-run --no-default-browser-check --disable-extensions --disable-background-networking --disable-component-update --disable-sync --no-pings `"--user-data-dir=$profilePath`" --virtual-time-budget=5000 --enable-logging=stderr --v=0 --dump-dom `"$url`""
  $options = @{}
  if ([PlatformID]::Win32NT -eq [Environment]::OSVersion.Platform) { $options.WindowStyle = "Hidden" }
  $run = Start-Process -FilePath $browser -ArgumentList $list -RedirectStandardOutput $dom -RedirectStandardError $log -PassThru -ErrorAction Stop @options
  # Windows PowerShell can lose ExitCode on redirected processes after
  # WaitForExit. Acquire the process handle while the browser is running.
  $null = $run.Handle
  if (-not $run.WaitForExit(45000)) {
    try { $run.Kill() } catch { }
    "The browser did not finish loading $target in 45 seconds."
    exit 2
  }
  $status = $run.ExitCode
  if ($null -eq $status) {
    "The browser exit status was unavailable while checking $target."
    exit 2
  }
  if ($status -ne 0) {
    "The browser failed while checking $target. Exit code $status."
    exit 2
  }
  $page = "$(Read-Output $dom)"
  $logged = @("$(Read-Output $log)" -split "\r?\n")
  if ($logged -match 'ERR_CONNECTION_REFUSED|ERR_NAME_NOT_RESOLVED|ERR_ADDRESS_UNREACHABLE') {
    "Nothing answered at $target. Is the project's server running, and on that port?"
    exit 2
  }
  if ($page -notmatch '<html[\s>]') {
    "The browser gave no page for $target."
    $logged | Where-Object { $_ } | Select-Object -Last 2 | ForEach-Object { if ($_.Length -gt 200) { $_.Substring(0, 200) } else { $_ } }
    exit 2
  }
  $flat = $page -replace '\s+', ' '
  if ($flat -match 'id="main-frame-error"') {
    "Nothing answered at $target. Is the project's server running, and on that port?"
    exit 2
  }
  $title = ""
  if ($flat -match '<title[^>]*>([^<]*)</title>') { $title = $Matches[1].Trim() }
  $shown = [regex]::Replace($flat, '<(script|style|template|noscript|head|svg)[ >].*?</\1>', ' ')
  $shown = ([regex]::Replace($shown, '<[^>]*>', ' ')) -replace '&nbsp;', ' '
  $words = @($shown -split '\s+' | Where-Object { $_ })
  $images = @([regex]::Matches($flat, '<img[ >][^>]*>') | ForEach-Object { $_.Value })
  $noAlt = @($images | Where-Object { $_ -notmatch ' alt=' }).Count
  $fields = @([regex]::Matches($flat, '<(input|select|textarea)[ >][^>]*>') | ForEach-Object { $_.Value } |
    Where-Object { $_ -notmatch 'type="(hidden|submit|button|reset|image)"' -and $_ -notmatch ' (id|aria-label|aria-labelledby|title)=' }).Count
  $headings = [regex]::Matches($flat, '<h1[ >]').Count
  $problems = @($logged | Where-Object { $_ -match 'CONSOLE' } | ForEach-Object { $_ -replace '^\[[^\]]*\] ', '' } |
    Where-Object { $_ -match '^"Uncaught|Failed to load resource|^"Refused to |blocked by CORS' } |
    ForEach-Object { if ($_.Length -gt 220) { $_.Substring(0, 220) } else { $_ } })
  $count = 0
  if ($title) { "Page: $title" } else { "Page: (no title)" }
  if ($words.Count -eq 0) {
    "Text: none. The page is blank: nothing was put on it."
    $count += 1
  } else {
    $start = ($words | Select-Object -First 14) -join ' '
    if ($start.Length -gt 120) { $start = $start.Substring(0, 120) }
    "Text: $($words.Count) words. Starts: $start"
  }
  if ($problems.Count -gt 0) {
    "Script errors and files that did not load:"
    $problems | Select-Object -First 6 | ForEach-Object { "  $_" }
    $count += $problems.Count
  } else {
    "Script errors: none"
  }
  "Worth a look:"
  $advice = @()
  if (-not $title) { $advice += "No <title>." }
  if ($noAlt -gt 0) { $advice += "$noAlt of $($images.Count) images have no alt text." }
  if ($fields -gt 0) { $advice += "$fields form fields have no id, aria-label or title, so they may have no label." }
  if ($flat -notmatch '<html[^>]* lang=') { $advice += "No lang on <html>." }
  if ($flat -notmatch '<meta[^>]*name="viewport"') { $advice += "No viewport meta tag, so the page will not fit a phone." }
  if ($headings -ne 1) { $advice += "$headings <h1> headings (a page has one)." }
  if ($advice.Count -eq 0) { "  nothing" } else { $advice | ForEach-Object { "  $_" } }
  if ($count -gt 0) {
    "RESULT: PROBLEMS ($count). Fix them and run page-check again."
    $code = 1
  } else {
    "RESULT: OK"
  }
} catch {
  "The browser could not check $target."
  $code = 2
} finally {
  # A helper program of the browser can hold the folder for a moment more; try for three seconds.
  for ($try = 0; $try -lt 12 -and (Test-Path -LiteralPath $work); $try++) {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue # its own temporary folder
    if (Test-Path -LiteralPath $work) { Start-Sleep -Milliseconds 250 }
  }
}
exit $code
