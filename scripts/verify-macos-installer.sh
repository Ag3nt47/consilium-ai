#!/usr/bin/env bash
# Verify the DMG itself, then launch its installed app on the requested native architecture.
# Usage: bash scripts/verify-macos-installer.sh image.dmg arm64|x86_64 expected-sha256
set -euo pipefail
dmg="${1:?missing DMG}"
arch="${2:?missing native architecture}"
expected_digest="${3:?missing DMG SHA-256}"
if [[ ( "$arch" != arm64 && "$arch" != x86_64 ) || "$(uname -s)" != Darwin || "$(uname -m)" != "$arch" ||
      "$(sysctl -in sysctl.proc_translated)" == 1 ]]; then
  echo "::error::This check requires a native $arch Mac."
  exit 1
fi
if [[ ! -f "$dmg" || ! -s "$dmg" || -L "$dmg" || ! "$expected_digest" =~ ^[0-9a-f]{64}$ ]]; then
  echo "::error::Missing disk image or invalid SHA-256."
  exit 1
fi
digest="$(shasum -a 256 < "$dmg")"
if [[ "${digest%% *}" != "$expected_digest" ]]; then
  echo "::error::Disk image does not match the macOS build."
  exit 1
fi

staging="$(mktemp -d)"
mount="$staging/mount"
app=""
mounted=false
cleanup() {
  if [[ -n "$app" ]]; then
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
  fi
  if [[ "$mounted" == true ]]; then hdiutil detach "$mount" || return 1; fi
  rm -rf "$staging"
}
trap cleanup EXIT
mkdir "$mount"
hdiutil attach "$dmg" -readonly -nobrowse -mountpoint "$mount"
mounted=true
ditto "$mount/Consilium.app" "$staging/Consilium.app"
executable="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$staging/Consilium.app/Contents/Info.plist")"
[[ -n "$executable" && "$executable" != */* ]] || { echo "::error::Invalid bundle executable."; exit 1; }
binary="$staging/Consilium.app/Contents/MacOS/$executable"
lipo "$binary" -verify_arch arm64 x86_64
expected="$(node -p 'require("./package.json").version')"
actual="$("$binary" --version)"
if [[ "$actual" != "consilium $expected" ]]; then
  echo "::error::Expected Consilium $expected, found $actual."
  exit 1
fi
echo "Verified universal installer for Consilium $expected on $arch."
export CONSILIUM_DATA="$staging/profile"
mkdir -p "$CONSILIUM_DATA"
printf '%s\n' '{"auto_install_updates":false,"members":[]}' > "$CONSILIUM_DATA/council.json"
cat > "$staging/window.swift" <<'SWIFT'
import CoreGraphics
import Darwin
import Foundation

guard CommandLine.arguments.count == 2,
      let pid = Int(CommandLine.arguments[1]) else { exit(2) }
for _ in 0..<60 {
    guard kill(pid_t(pid), 0) == 0 else { exit(1) }
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
        as? [[String: Any]] ?? []
    if windows.contains(where: {
        ($0[kCGWindowOwnerPID as String] as? Int) == pid &&
        ($0[kCGWindowLayer as String] as? Int) == 0
    }) { exit(0) }
    Thread.sleep(forTimeInterval: 0.5)
}
exit(1)
SWIFT
swiftc "$staging/window.swift" -o "$staging/check-window"
"$binary" > "$staging/desktop.log" 2>&1 &
app=$!
if ! "$staging/check-window" "$app"; then
  cat "$staging/desktop.log"
  echo "::error::The staged Consilium bundle did not open an onscreen window within 30 seconds."
  exit 1
fi
echo "Verified the staged Consilium bundle opened an onscreen macOS window on $arch."
