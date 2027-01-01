# edit-file: replace one exact piece of text in a file. It changes the file only when the text
# is found exactly once, so it can never change the wrong place.
# Usage:
#   @'
#   the text to find, copied exactly from the file
#   ---- replace with ----
#   the new text
#   '@ | & "...\edit-file.ps1" FILE
# Nothing after the middle line deletes the text. The closing '@ must start its line.
$sep = "---- replace with ----"
$file = $args[0]
$expected = $args[1]
$ErrorActionPreference = "Stop"
# Generated EDIT boxes also carry the SHA-256 of the original file. Recheck the path
# and contents after the wait for approval and before writing.
function Confirm-EditTarget {
  if (-not $expected) { return }
  if ([IO.Path]::IsPathRooted($file) -or $file.Contains(':')) { throw "Expected a project-relative file." }
  $part = (Get-Location).Path
  foreach ($name in ($file -split '[/\\]')) {
    if (-not $name -or $name -eq '..' -or $name -eq '.') { throw "Invalid project path." }
    $part = Join-Path $part $name
    if ((Get-Item -LiteralPath $part -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
      throw "A link replaced the project path. Nothing was changed."
    }
  }
  # Windows PowerShell can run without the utility module that provides Get-FileHash.
  # Hash the raw bytes, including any BOM and original line endings, on both checks.
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try {
    $stream = [System.IO.File]::OpenRead($part)
    try {
      $actual = [System.BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
    } finally {
      $stream.Dispose()
    }
  } finally {
    $sha.Dispose()
  }
  if ($actual -ne $expected) {
    throw "Could not verify the original $file. Read it again. Nothing was changed."
  }
}
if (-not $file) { "Usage: the old text, the line '$sep' and the new text, piped to edit-file.ps1 FILE."; exit 2 }
Confirm-EditTarget
if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { "No such file: $file"; exit 1 }
$path = (Resolve-Path -LiteralPath $file).Path
$text = (@($input) -join "`n") -replace "`r", ""
$lf = "`n"
$at = $text.IndexOf("$lf$sep$lf", [StringComparison]::Ordinal)
if ($at -ge 0) {
  $old = $text.Substring(0, $at)
  $new = $text.Substring($at + $sep.Length + 2)
} elseif ($text.EndsWith("$lf$sep", [StringComparison]::Ordinal)) {
  $old = $text.Substring(0, $text.Length - $sep.Length - 1)
  $new = ""
} else {
  "The line '$sep' is missing between the old text and the new text. Nothing was changed."; exit 2
}
if ($new.EndsWith($lf)) { $new = $new.Substring(0, $new.Length - 1) }
if (-not $old) { "There is no text to find above the line '$sep'. Nothing was changed."; exit 2 }
$bytes = [IO.File]::ReadAllBytes($path)
if ($bytes.Length -ge 2 -and (($bytes[0] -eq 0xFF -and $bytes[1] -eq 0xFE) -or ($bytes[0] -eq 0xFE -and $bytes[1] -eq 0xFF))) {
  "$file is not a UTF-8 text file, so it was left alone."; exit 1
}
$bom = $bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF
$utf8 = New-Object System.Text.UTF8Encoding($false)
$start = 0; if ($bom) { $start = 3 }
$content = $utf8.GetString($bytes, $start, $bytes.Length - $start)
$nl = $lf
if ($content.Contains("`r`n")) { $nl = "`r`n"; $old = $old.Replace($lf, $nl); $new = $new.Replace($lf, $nl) }
$count = 0; $from = 0; $first = -1
while ($true) {
  $hit = $content.IndexOf($old, $from, [StringComparison]::Ordinal)
  if ($hit -lt 0) { break }
  if ($first -lt 0) { $first = $hit }
  $count++; $from = $hit + $old.Length
}
if ($count -eq 0) {
  "Not found in $file, so nothing was changed. The text must match exactly, spaces included."
  $line = @($old -split "`r?`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ })[0]
  if ($line) {
    $near = @(Select-String -LiteralPath $path -SimpleMatch -Pattern $line | Select-Object -First 3)
    if ($near.Count -gt 0) {
      "Its first line is in the file here; copy the lines again from there:"
      $near | ForEach-Object { "$($_.LineNumber):$($_.Line)" }
    }
  }
  exit 1
}
if ($count -gt 1) {
  "Found $count times in $file, so nothing was changed. Add a line before or after to the old text so it is found once."; exit 1
}
$before = $content.Substring(0, $first)
$after = $content.Substring($first + $old.Length)
# Deleting whole lines takes their line end too.
if (-not $new -and $after.StartsWith($nl)) { $after = $after.Substring($nl.Length) }
Confirm-EditTarget
[IO.File]::WriteAllText($path, $before + $new + $after, (New-Object System.Text.UTF8Encoding($bom)))
$number = ($before.Split("`n").Count)
"Changed $file at line $number. Check it: git diff -- $file"
exit 0
