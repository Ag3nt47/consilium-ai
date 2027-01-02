#!/bin/bash
# Exercise the sandbox-run script emitted by a trusted installed Linux Consilium.
# Disposable hosted runner only; no image pull, no network probe, no personal data.
set -euo pipefail
umask 077
if [[ $# != 1 || "$1" != /* || ! -f "$1" || ! -x "$1" ]]; then
  echo 'Supply the absolute path to the installed executable.' >&2
  exit 2
fi
binary="$1"
[[ "$(uname -s)" == Linux && -S /var/run/docker.sock ]]
engine="$(realpath "$(command -v docker)")"
[[ -x "$engine" ]]
scratch="$(mktemp -d /tmp/consilium-sandbox-XXXXXXXX)"
profile="$scratch/profile"
project="$scratch/project"
rootfs="$scratch/rootfs"
tag="consilium-sandbox-fixture:$(basename "$scratch" | tr '[:upper:]' '[:lower:]')"
missing="$tag-absent"
owned_image=0
mkdir -p "$profile" "$project" "$rootfs/bin" "$scratch/home" "$scratch/bin" \
  "$scratch/runtime" "$scratch/config" "$scratch/data" "$scratch/cache" "$scratch/state"
ln -s "$engine" "$scratch/bin/docker"
clean_env() {
  env -i HOME="$scratch/home" USER=fixture LANG=C.UTF-8 \
    PATH="$scratch/bin:/usr/bin:/bin" \
    XDG_RUNTIME_DIR="$scratch/runtime" XDG_CONFIG_HOME="$scratch/config" \
    XDG_DATA_HOME="$scratch/data" XDG_CACHE_HOME="$scratch/cache" XDG_STATE_HOME="$scratch/state" \
    CONSILIUM_DATA="$profile" CONSILIUM_SKILLS_DIR="$profile/skills" \
    GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_ALLOW_PROTOCOL=none GIT_TERMINAL_PROMPT=0 \
    DOCKER_HOST=unix:///var/run/docker.sock "$@"
}
cleanup() {
  if [[ "$owned_image" == 1 ]]; then
    clean_env "$engine" image rm "$tag" >/dev/null || echo "Fixture image cleanup needs runner disposal." >&2
  fi
  rm -rf -- "$scratch"
}
trap cleanup EXIT
clean_env "$engine" info >/dev/null
if clean_env "$engine" image inspect "$tag" >/dev/null 2>&1 ||
   clean_env "$engine" image inspect "$missing" >/dev/null 2>&1; then
  echo 'Unexpected pre-existing fixture image.' >&2
  exit 1
fi

# Make a local scratch image with the host's real POSIX shell and its runtime
# libraries. docker import takes only the local archive; no registry is involved.
shell_path="$(realpath /bin/sh)"
cp -L -- "$shell_path" "$rootfs/bin/sh"
dependencies="$(ldd "$shell_path")"
[[ "$dependencies" != *"not found"* ]]
mapfile -t libs < <(printf '%s\n' "$dependencies" | awk '/=> \// {print $3} /^[[:space:]]*\/[^[:space:]]+/ {print $1}')
(( ${#libs[@]} > 0 ))
for library in "${libs[@]}"; do
  [[ "$library" == /* && -f "$library" ]]
  cp -L --parents -- "$library" "$rootfs"
done
tar --numeric-owner --owner=0 --group=0 -C "$rootfs" -cf "$scratch/rootfs.tar" .
clean_env "$engine" import "$scratch/rootfs.tar" "$tag" >/dev/null
owned_image=1
image_id="$(clean_env "$engine" image inspect --format '{{.Id}}' "$tag")"
[[ "$image_id" =~ ^sha256:[0-9a-f]{64}$ ]]

# The parent is private. The bind-mounted project is read/traverse-accessible
# and its single synthetic file is writable even after container UID 0 drops DAC caps.
chmod 755 "$project"
printf '{"auto_install_updates":false,"members":[]}\n' > "$profile/council.json"
(
  cd "$project"
  clean_env "$binary" new 'Sandbox acceptance fixture' >/dev/null
)
printf 'original\n' > "$project/fixture.txt"
chmod 666 "$project/fixture.txt"
printf 'outside synthetic sentinel\n' > "$scratch/outside.txt"
emitted="$profile/skills/tools/sandbox-run.sh"
[[ -f "$emitted" && ! -L "$emitted" ]]
version="$(clean_env "$binary" --version)"
printf 'Installed version: %s\n' "$version"
printf 'Docker server: %s\n' "$(clean_env "$engine" version --format '{{.Server.Version}}')"
printf 'Local image: %s\n' "$image_id"
printf 'Emitted sandbox-run SHA256: %s\n' "$(sha256sum "$emitted" | awk '{print $1}')"

# Run inside the actual container, using only shell builtins and procfs.
# Verify observable isolation, not just the outer command's success message.
probe="$(cat <<'SH'
set -eu
[ "$PWD" = /work ]
IFS= read -r before < fixture.txt
[ "$before" = original ]
[ ! -e /var/run/docker.sock ]
[ ! -e /outside.txt ]
[ ! -e /work/../outside.txt ]
[ ! -e "$outside_path" ]
cap= missing= bound= nnp=
while read -r field value rest; do
  case "$field" in
    CapEff:) cap="$value" ;;
    CapPrm:) missing="$value" ;;
    CapBnd:) bound="$value" ;;
    NoNewPrivs:) nnp="$value" ;;
  esac
done < /proc/self/status
[ "$cap" = 0000000000000000 ]
[ "$missing" = 0000000000000000 ]
[ "$bound" = 0000000000000000 ]
[ "$nnp" = 1 ]
interfaces=0
while IFS=: read -r iface data; do
  [ -n "$data" ] || continue
  set -- $iface
  [ "$#" = 1 ]
  [ "$1" = lo ]
  interfaces=$((interfaces + 1))
done < /proc/net/dev
[ "$interfaces" = 1 ]
{
  read -r header
  if read -r route; then exit 81; fi
} < /proc/net/route
printf 'updated from inside container\n' > fixture.txt
printf '%s\n' 'SANDBOX_PROOF workdir caps no-new-privileges loopback-only no-routes no-socket project-write'
exit 7
SH
)"
probe="outside_path='$scratch/outside.txt'
$probe"
(
  cd "$project"
  status=0
  output="$(clean_env timeout 60s /bin/bash "$emitted" --image "$tag" -- "$probe")" || status=$?
  printf '%s\n' "$output"
  [[ "$status" == 7 ]]
  grep -Fx 'SANDBOX_PROOF workdir caps no-new-privileges loopback-only no-routes no-socket project-write' <<< "$output"
  grep -Fx 'RESULT: exit 7 (in the sandbox).' <<< "$output"
  [[ "$(cat fixture.txt)" == 'updated from inside container' ]]
  [[ "$(cat "$scratch/outside.txt")" == 'outside synthetic sentinel' ]]
  printf 'original\n' > fixture.txt
  status=0
  output="$(clean_env timeout 30s /bin/bash "$emitted" --image "$missing" -- 'printf unexpected > fixture.txt')" || status=$?
  printf '%s\n' "$output"
  [[ "$status" == 3 && "$(cat fixture.txt)" == original ]]
  grep -F 'is not on this computer, so the command was not run.' <<< "$output"
  ! clean_env "$engine" image inspect "$missing" >/dev/null 2>&1
)
printf '%s\n' 'INSTALLED SANDBOX PASS: real Docker; local image; no registry pull; exit propagation; missing-image refusal.'
