#!/bin/bash
# Use a disposable Ubuntu runner with a user manager. See docs/INSTALLED_PODMAN.md.
set -euo pipefail
umask 077
[[ $EUID -ne 0 && $# == 0 ]]
root=$(mktemp -d /tmp/consilium-podman.XXXXXXXXXX)
project="$root/test project"
export HOME="$root/home" TMPDIR="$root/tmp" LANG=C.UTF-8
export CONSILIUM_DATA="$root/data" CONSILIUM_SKILLS_DIR="$root/data/skills"
USER=$(id -un)
export USER
image=
pending=
cleanup() {
  local failed=0
  if [[ -n "$pending" ]]; then
    touch "$project/release"
    wait "$pending" || true
  fi
  if [[ "$image" =~ ^[a-f0-9]{64}$ ]]; then
    podman image rm "$image" >/dev/null || failed=1
  fi
  rm -rf -- "$root"
  if [[ $failed != 0 ]]; then exit 1; fi
}
trap cleanup EXIT
trap 'echo "Podman acceptance failed on line $LINENO" >&2' ERR

mkdir "$HOME" "$TMPDIR" "$CONSILIUM_DATA" "$project" "$root/bin"
cd "$project"
printf '%s\n' '{"auto_install_updates":false,"members":[]}' > "$CONSILIUM_DATA/council.json"
timeout 30 /usr/bin/consilium new "Podman offline trial" >/dev/null
tool="$CONSILIUM_SKILLS_DIR/tools/sandbox-run.sh"
[[ -s "$tool" && -f "$tool" && ! -L "$tool" ]]
[[ "$(git hash-object "$tool")" == fad84f5194056a861f03a556ddc3690954297e8b ]]
sha256sum /usr/bin/consilium "$tool" /bin/busybox | sed 's|  .*/|  |'

# Point the rootless engine at a new, local store. Check its effective location before importing.
export XDG_RUNTIME_DIR="/run/user/$UID"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
[[ -S "$XDG_RUNTIME_DIR/bus" ]]
# Use the standard per-user configuration. With CONTAINERS_STORAGE_CONF set,
# rootless versions can treat the file as system defaults and ignore graphroot.
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
mkdir -p "$XDG_CONFIG_HOME/containers" "$XDG_DATA_HOME"
cat > "$XDG_CONFIG_HOME/containers/storage.conf" <<EOF
[storage]
driver = "vfs"
runroot = "$root/run"
graphroot = "$root/store"
EOF
podman --version
podman info --format json | jq --arg store "$root/store" '
  {rootless: .host.security.rootless, cgroups: .host.cgroupVersion,
   driver: .store.graphDriverName, privateStore: (.store.graphRoot == $store)}
' > "$root/engine.json"
cat "$root/engine.json"
jq -e '.rootless == true and .cgroups == "v2" and .driver == "vfs" and .privateStore' "$root/engine.json" >/dev/null
mkdir -p "$root/fs/bin"
install -m 755 /bin/busybox "$root/fs/bin/busybox"
ln -s busybox "$root/fs/bin/sh"
tar --owner=0 --group=0 -C "$root/fs" -cf "$root/image.tar" .
podman import --change 'ENV PATH=/bin' "$root/image.tar" localhost/consilium:trial >/dev/null
image=$(podman image inspect localhost/consilium:trial | jq -er '(.[0].Id // .[0].ID) | sub("^sha256:"; "")')
[[ "$image" =~ ^[a-f0-9]{64}$ ]]
echo "Imported a local BusyBox image into rootless Podman: $image"

# Keep all system helpers available to the real engine. Only Docker is absent
# from the test PATH. Do not move or replace anything on the host.
binaries=()
for binary in /usr/bin/*; do
  if [[ "$binary" != /usr/bin/docker && -f "$binary" && -x "$binary" ]]; then
    binaries+=("$binary")
  fi
done
ln -s -t "$root/bin" -- "${binaries[@]}"
[[ "$root/bin/podman" -ef /usr/bin/podman && ! -e "$root/bin/docker" ]]
# The tool suppresses engine startup errors. Exercise the identical PATH first.
timeout 30 env PATH="$root/bin" podman info >/dev/null
run_tool() {
  timeout 60 env PATH="$root/bin" /bin/bash "$tool" --image "$@"
}
code=0
run_tool localhost/consilium:missing 'echo unexpected > marker' > "$root/refusal" || code=$?
cat "$root/refusal"
[[ $code == 3 && ! -e marker ]]
grep -Fq 'is not on this computer' "$root/refusal"

# A fresh challenge and a sentinel outside the writable folder distinguish host and guest.
cat /proc/sys/kernel/random/uuid > challenge
echo protected > "$root/sibling"
cat > probe.sh <<'PROBE'
set -eux
test "$PWD" = /work
test ! -e "$1"
test ! -e /var/run/docker.sock
test ! -e /run/podman/podman.sock
set -- /sys/class/net/*
test "$#" = 1
test "$1" = /sys/class/net/lo
test "$(/bin/busybox wc -l < /proc/net/route)" -eq 1
for cap in CapEff CapPrm CapBnd; do
  /bin/busybox grep -Eq "^$cap:[[:space:]]+0+$" /proc/self/status
done
/bin/busybox grep -Eq '^NoNewPrivs:[[:space:]]+1$' /proc/self/status
read -r memory < /sys/fs/cgroup/memory.max
read -r pids < /sys/fs/cgroup/pids.max
test "$memory" = 4294967296
test "$pids" = 512
set +x
read -r nonce < challenge
printf 'verified %s\n' "$nonce" > receipt
attempts=30
until test -e release; do
  test "$attempts" -gt 0
  attempts=$((attempts - 1))
  /bin/busybox sleep 1
done
PROBE
run_tool "$image" "sh probe.sh $root/sibling" > "$root/result" &
pending=$!
for ((i=0; i<150; i++)); do
  if [[ -s receipt ]]; then break; fi
  kill -0 "$pending" 2>/dev/null || break
  sleep 0.2
done
if [[ ! -s receipt ]]; then
  cat "$root/result" >&2
  echo 'No guest receipt from the installed Podman tool.' >&2
  exit 1
fi
[[ "$(cat receipt)" == "verified $(cat challenge)" ]]
container=$(podman ps --quiet --no-trunc)
[[ "$container" =~ ^[a-f0-9]{64}$ ]]
podman container inspect "$container" | jq --arg source "$project" --arg image "$image" '
  .[0] | {running: .State.Running, image: ((.Image | sub("^sha256:"; "")) == $image),
  offline: (.HostConfig.NetworkMode == "none"), oneMount: ((.Mounts | length) == 1),
  project: (.Mounts[0] | .Type == "bind" and .Source == $source and .Destination == "/work" and .RW)}
' > "$root/inspection.json"
cat "$root/inspection.json"
jq -e 'all(.[]; . == true)' "$root/inspection.json" >/dev/null
touch release
wait "$pending"
pending=
grep -Fq "Running in $image with podman: no network" "$root/result"
grep -Fxq 'RESULT: exit 0 (in the sandbox).' "$root/result"
echo 'Verified the single project mount, challenge reply, loopback only, no IPv4 routes, 512 PIDs and 4 GiB.'
echo 'Verified zero effective, permitted and bounding capabilities and NoNewPrivs=1.'

code=0
run_tool "$image" 'exit 23' > "$root/failure" || code=$?
[[ $code == 23 && "$(cat "$root/sibling")" == protected ]]
grep -Fxq 'RESULT: exit 23 (in the sandbox).' "$root/failure"
remaining=$(podman ps --all --quiet)
[[ -z "$remaining" ]]
echo 'Verified missing-image refusal, exit codes 0 and 23, unchanged sibling and automatic container removal.'
