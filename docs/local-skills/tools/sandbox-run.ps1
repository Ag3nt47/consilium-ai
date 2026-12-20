# sandbox-run: runs one command in a container that sees only this project folder and has no network.
# Usage: & "...\sandbox-run.ps1" [--image NAME] [--net] COMMAND...     (--net lets it reach the network, for installing packages)
# It needs docker or podman and an image that is already on this computer; it never downloads one. Exit 3 when it cannot run.
$image = ""
$net = @("--network", "none")
$rest = @($args)
while ($rest.Count -gt 0) {
  if ($rest[0] -eq "--image" -and $rest.Count -gt 1) { $image = "$($rest[1])"; $rest = @($rest | Select-Object -Skip 2) }
  elseif ($rest[0] -eq "--net") { $net = @(); $rest = @($rest | Select-Object -Skip 1) }
  elseif ($rest[0] -eq "--") { $rest = @($rest | Select-Object -Skip 1); break }
  else { break }
}
if ($rest.Count -eq 0) { "Usage: sandbox-run [--image NAME] [--net] COMMAND..."; exit 2 }
$engine = ""
foreach ($candidate in "docker", "podman") {
  if (Get-Command $candidate -ErrorAction SilentlyContinue) { $engine = $candidate; break }
}
if (-not $engine) {
  "No container program (docker or podman) is installed, so the command was not run."
  "Ask the human to install one, or to run the command themselves if they trust it."
  exit 3
}
& $engine info 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { "$engine is installed but not running, so the command was not run. Ask the human to start it."; exit 3 }
if (-not $image) {
  if (Test-Path Cargo.toml) { $image = "rust:1-slim" }
  elseif (Test-Path package.json) { $image = "node:22-slim" }
  elseif ((Test-Path pyproject.toml) -or (Test-Path requirements.txt)) { $image = "python:3.12-slim" }
  elseif (Test-Path go.mod) { $image = "golang:1.23" }
  else { $image = "debian:stable-slim" }
}
& $engine image inspect $image 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) {
  "The image $image is not on this computer, so the command was not run."
  "The human can fetch it once with: $engine pull $image"
  "Images that are here:"
  & $engine image ls --format '  {{.Repository}}:{{.Tag}}' 2>$null | Select-Object -First 10
  exit 3
}
$quiet = ""
if ($net.Count -gt 0) { $quiet = "no network, " }
"Running in $image with ${engine}: ${quiet}only this folder is visible."
$folder = (Get-Location).Path
& $engine run --rm @net --cap-drop ALL --security-opt no-new-privileges --pids-limit 512 --memory 4g -v "${folder}:/work" -w /work $image sh -c ($rest -join " ")
$code = $LASTEXITCODE
"RESULT: exit $code (in the sandbox)."
exit $code
