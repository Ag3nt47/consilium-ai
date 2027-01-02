#!/bin/bash
# sandbox-run: runs one command in a container that sees only this project folder and has no network.
# Usage: bash sandbox-run.sh [--image NAME] [--net] [--] COMMAND...     (--net lets it reach the network, for installing packages)
# It needs docker or podman and an image that is already on this computer; it never downloads one. Exit 3 when it cannot run.
usage() {
  echo "Usage: sandbox-run [--image NAME] [--net] [--] COMMAND..."
  exit 2
}

image=""
net="--network none"
while [ $# -gt 0 ]; do
  case "$1" in
    --image)
      # A failed shift would leave --image at the head of the loop.
      if [[ $# -lt 2 || -z "$2" || "$2" == -* || "$2" == *[[:space:]]* || "$2" == *'"'* ]]; then
        usage
      fi
      image=$2
      shift 2
      ;;
    --net) net=""; shift ;;
    --) shift; break ;;
    *) break ;;
  esac
done
if [ $# -eq 0 ]; then usage; fi
engine=""
for candidate in docker podman; do
  if command -v "$candidate" >/dev/null 2>&1; then engine=$candidate; break; fi
done
if [ -z "$engine" ]; then
  echo "No container program (docker or podman) is installed, so the command was not run."
  echo "Ask the human to install one, or to run the command themselves if they trust it."
  exit 3
fi
if ! "$engine" info >/dev/null 2>&1; then
  echo "$engine is installed but not running, so the command was not run. Ask the human to start it."
  exit 3
fi
if [ -z "$image" ]; then
  if [ -f Cargo.toml ]; then image=rust:1-slim
  elif [ -f package.json ]; then image=node:22-slim
  elif [ -f pyproject.toml ] || [ -f requirements.txt ]; then image=python:3.12-slim
  elif [ -f go.mod ]; then image=golang:1.23
  else image=debian:stable-slim
  fi
fi
if ! "$engine" image inspect "$image" >/dev/null 2>&1; then
  echo "The image $image is not on this computer, so the command was not run."
  echo "The human can fetch it once with: $engine pull $image"
  echo "Images that are here:"
  "$engine" image ls --format '  {{.Repository}}:{{.Tag}}' 2>/dev/null | head -10
  exit 3
fi
echo "Running in $image with $engine: ${net:+no network, }only this folder is visible."
# An image can disappear after inspection. Forbid pulling even with --net.
# shellcheck disable=SC2086
"$engine" run --rm $net --cap-drop ALL --security-opt no-new-privileges --pids-limit 512 --memory 4g --pull=never -v "$PWD":/work -w /work "$image" sh -c "$*"
code=$?
echo "RESULT: exit $code (in the sandbox)."
exit $code
