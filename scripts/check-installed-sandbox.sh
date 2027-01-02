#!/bin/bash
# Run with env -i PATH=/usr/bin:/bin on a disposable Linux host with a local Docker daemon.
set -euo pipefail
umask 077
if [[ $# == 0 ]]; then
  echo 'Checking the installed script emitted by the published DEB.'
  source_tool=
elif [[ $# == 1 && "$1" == --source ]]; then
  echo 'Checking the source checkout only. This is a separate run from the installed script.'
  source_tool="$PWD/docs/local-skills/tools/sandbox-run.sh"
else
  echo 'Usage: bash scripts/check-installed-sandbox.sh [--source]' >&2
  exit 2
fi
root=$(mktemp -d /tmp/consilium-sandbox.XXXXXXXXXX)
project="$root/test project"
export HOME="$root/home" TMPDIR="$root/tmp" LANG=C.UTF-8 USER=fixture
export CONSILIUM_DATA="$root/data" CONSILIUM_SKILLS_DIR="$root/data/skills"
export DOCKER_HOST=unix:///var/run/docker.sock DOCKER_CONFIG="$root/docker"
image=
cleanup() {
  local cleanup_failed=0
  if [[ "$image" =~ ^sha256:[a-f0-9]{64}$ ]]; then
    # Allow a pending probe to return even if an assertion failed during inspection.
    touch "$project/release"
    if [[ -n "${pending:-}" ]]; then wait "$pending" || true; fi
    docker image rm "$image" >/dev/null || cleanup_failed=1
  fi
  rm -rf -- "$root"
  if [[ "$cleanup_failed" != 0 ]]; then exit 1; fi
}
trap cleanup EXIT
trap 'echo "Sandbox check failed on line $LINENO" >&2' ERR

mkdir "$HOME" "$TMPDIR" "$CONSILIUM_DATA" "$DOCKER_CONFIG" "$project"
cd "$project"
if [[ -n "$source_tool" ]]; then
  tool=$source_tool
  [[ -s "$tool" && -f "$tool" && ! -L "$tool" ]]
  sha256sum "$tool" /bin/busybox | sed 's|  .*/|  |'
else
  printf '%s\n' '{"auto_install_updates":false,"members":[]}' > "$CONSILIUM_DATA/council.json"
  timeout 30 /usr/bin/consilium new "Offline sandbox fixture" >/dev/null
  tool="$CONSILIUM_SKILLS_DIR/tools/sandbox-run.sh"
  [[ -s "$tool" && -f "$tool" && ! -L "$tool" ]]
  # Match the Bash tool embedded at the pinned release. Never run a checkout substitute.
  [[ "$(git hash-object "$tool")" == fad84f5194056a861f03a556ddc3690954297e8b ]]
  sha256sum /usr/bin/consilium "$tool" /bin/busybox | sed 's|  .*/|  |'
fi

# Build a scratch image from one local executable, with a user that owns just our fixture.
mkdir -p "$root/fs/bin"
install -m 755 /bin/busybox "$root/fs/bin/busybox"
ln -s busybox "$root/fs/bin/sh"
chmod 755 "$root/fs" "$root/fs/bin"
image=$(tar -C "$root/fs" -cf - . | docker image import \
  --change 'ENV PATH=/bin' --change "USER $(id -u):$(id -g)" -)
[[ "$image" =~ ^sha256:[a-f0-9]{64}$ ]]
echo "Local Docker image $image"
docker version --format 'Docker server {{.Server.Version}}'

# A missing image must refuse before running any project command.
code=0
timeout 30 bash "$tool" --image "consilium-missing:${root##*.}" 'echo unexpected > marker' > "$root/refusal" || code=$?
[[ "$code" == 3 && ! -e marker ]]
grep -Fq 'is not on this computer' "$root/refusal"

# Check the view inside Linux, then hold the container while the host checks its mounts.
cat /proc/sys/kernel/random/uuid > challenge
cat > probe.sh <<'PROBE'
set -eu
test "$PWD" = /work
test ! -e /var/run/docker.sock
set -- /sys/class/net/*
test "$#" = 1
test "$1" = /sys/class/net/lo
while read -r field value rest; do
  case "$field" in
    CapEff:) effective=$value ;;
    CapPrm:) permitted=$value ;;
    CapBnd:) bounding=$value ;;
    NoNewPrivs:) restricted=$value ;;
  esac
done < /proc/self/status
test "$effective" = 0000000000000000
test "$permitted" = 0000000000000000
test "$bounding" = 0000000000000000
test "$restricted" = 1
{
  read -r header
  if read -r route; then exit 1; fi
} < /proc/net/route
read -r nonce < challenge
printf 'verified %s\n' "$nonce" > receipt
attempts=30
until test -e release; do
  test "$attempts" -gt 0
  attempts=$((attempts - 1))
  /bin/busybox sleep 1
done
PROBE

timeout 60 bash "$tool" --image "$image" sh probe.sh > "$root/result" &
pending=$!
for ((i=0; i<150; i++)); do
  if [[ -s receipt ]]; then break; fi
  kill -0 "$pending" 2>/dev/null || break
  sleep 0.2
done
[[ -s receipt && "$(cat receipt)" == "verified $(cat challenge)" ]]
container=$(docker ps --quiet --no-trunc --filter "ancestor=$image")
[[ "$container" =~ ^[a-f0-9]{64}$ ]]
docker container inspect "$container" | jq -e --arg source "$project" --arg image "$image" '
  .[0] | .State.Running and .Image == $image and .HostConfig.AutoRemove and
  .HostConfig.NetworkMode == "none" and .HostConfig.PidsLimit == 512 and
  .HostConfig.Memory == 4294967296 and (.Mounts | length) == 1 and
  (.Mounts[0] | .Type == "bind" and .Source == $source and .Destination == "/work" and .RW)
' >/dev/null
touch release
wait "$pending"
pending=
grep -Fxq 'RESULT: exit 0 (in the sandbox).' "$root/result"
echo 'Docker confirmed one writable project mount, no network, 512 PIDs and 4 GiB.'
echo 'The guest returned the challenge with loopback only, no IPv4 routes, zero effective, permitted and bounding capabilities and NoNewPrivs=1.'

code=0
timeout 30 bash "$tool" --image "$image" 'exit 23' > "$root/failure" || code=$?
[[ "$code" == 23 ]]
grep -Fxq 'RESULT: exit 23 (in the sandbox).' "$root/failure"
remaining=$(docker ps --all --quiet --filter "ancestor=$image")
[[ -z "$remaining" ]]
echo 'Confirmed missing-image refusal, exit codes 0 and 23 and automatic container removal.'
