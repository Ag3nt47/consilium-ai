#!/usr/bin/env bash
# Installs the latest Consilium release on macOS or Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/Ag3nt47/consilium-ai/main/install.sh | bash
#   ... | bash -s -- --dock        (macOS: also add Consilium to the Dock)
#
# It downloads only from this repository's GitHub releases, installs for the current user where
# possible, and never asks for or stores any credentials. The new copy is made and checked beside
# the installed one and then takes its place, so stopping it at any point leaves a working app.
set -euo pipefail

REPO="Ag3nt47/consilium-ai"
DOCK=0
TMP=""
MNT=""   # the mounted disk image
NEW=""   # the new copy, beside the installed one
APP=""   # macOS: the installed app, and where it waits during the swap
OLD=""

say() { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31mError:\033[0m %s\n' "$*" >&2; exit 1; }

cleanup() {
  local status=$?
  trap - EXIT HUP INT TERM
  if [ -n "$OLD" ] && [ -d "$OLD" ]; then
    if [ -e "$APP" ]; then rm -rf "$OLD"; else mv "$OLD" "$APP"; fi
  fi
  if [ -n "$NEW" ]; then rm -rf "$NEW"; fi
  if [ -n "$MNT" ]; then hdiutil detach -quiet "$MNT" 2>/dev/null || true; fi
  if [ -n "$TMP" ]; then rm -rf "$TMP"; fi
  exit "$status"
}

# "address checksum" for each file of the release. The checksum is empty when GitHub gives none.
assets() {
  printf '%s' "$JSON" | tr ',{}' '\n\n\n' | awk -F'"' '
    $2 == "url" && $4 ~ /\/releases\/assets\// { sum = "" }
    $2 == "digest" && $4 ~ /^sha256:/ { sum = substr($4, 8) }
    $2 == "browser_download_url" { print $4, sum }
  '
}

# The first file of this repository's release whose name matches; nothing when there is none.
pick() { assets | grep "^https://github.com/$REPO/releases/download/" | grep -E "/$1 " | head -1 || true; }

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null; then shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# download "address checksum" file
download() {
  local url="${1%% *}" want="${1#* }" got
  curl -fL --progress-bar -o "$2" "$url" || die "the download failed. Nothing was changed; run this again to retry."
  if [ -z "$want" ]; then
    say "GitHub gives no checksum for this file, so it was not checked."
    return
  fi
  got="$(sha256 "$2")"
  if [ -z "$got" ]; then
    say "Neither sha256sum nor shasum is installed, so the download was not checked."
  elif [ "$got" != "$want" ]; then
    die "the download doesn't match its published checksum. Nothing was changed; run this again to retry."
  fi
}

# Refuses a download that is not Consilium, or that this computer can't run, before it replaces one that works.
check_program() {
  local version
  # An AppImage needs FUSE, or this setting to run without it.
  version="$("$1" --version 2>/dev/null </dev/null || APPIMAGE_EXTRACT_AND_RUN=1 "$1" --version 2>/dev/null </dev/null || true)"
  case "$version" in
    "consilium "*) ;;
    *) die "the downloaded program doesn't start as Consilium on this computer. Nothing was changed." ;;
  esac
}

# Removes what an earlier run that was killed left behind, but not what another run is making now.
clear_leftovers() {
  local left
  for left in "$1".*; do
    if [ -e "$left" ] && ! kill -0 "${left##*.}" 2>/dev/null; then rm -rf "$left"; fi
  done
}

install_macos() {
  local asset dest
  asset="$(pick '[^/ ]*\.dmg')"
  [ -n "$asset" ] || die "this release has no macOS installer."
  say "Downloading Consilium $TAG for macOS…"
  download "$asset" "$TMP/Consilium.dmg"
  mkdir "$TMP/image"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$TMP/image" "$TMP/Consilium.dmg" || die "couldn't open the disk image."
  MNT="$TMP/image"
  [ -d "$MNT/Consilium.app" ] || die "the disk image doesn't contain Consilium.app."
  dest="/Applications"
  [ -w "$dest" ] || dest="$HOME/Applications"
  mkdir -p "$dest"
  APP="$dest/Consilium.app"
  OLD="$dest/.Consilium.previous"
  # A run that was killed during the swap left the app under the other name.
  if [ -d "$OLD" ] && [ ! -e "$APP" ]; then mv "$OLD" "$APP"; fi
  rm -rf "$OLD"
  clear_leftovers "$dest/.Consilium.new"
  NEW="$dest/.Consilium.new.$$"
  cp -R "$MNT/Consilium.app" "$NEW" || die "couldn't copy Consilium to $dest."
  # The app isn't notarized yet; remove the download quarantine for this app only.
  xattr -dr com.apple.quarantine "$NEW" 2>/dev/null || true
  check_program "$NEW/Contents/MacOS/consilium"
  if [ -e "$APP" ]; then mv "$APP" "$OLD"; fi
  mv "$NEW" "$APP"
  say "Installed to $APP"
  "$APP/Contents/MacOS/consilium" install-cli || say "Couldn't set up the consilium terminal command; use Settings → Terminal in the app."
  if [ "$DOCK" = 1 ]; then
    if defaults read com.apple.dock persistent-apps 2>/dev/null | grep "Consilium.app" >/dev/null; then
      say "Consilium is already in the Dock."
    else
      defaults write com.apple.dock persistent-apps -array-add \
        "<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>file://$APP/</string><key>_CFURLStringType</key><integer>15</integer></dict></dict></dict>"
      killall Dock
      say "Added to the Dock."
    fi
  fi
  open "$APP"
}

install_linux() {
  local arch names asset bin share target
  arch="$(uname -m)"
  case "$arch" in x86_64|amd64) names='(amd64|x86_64)' ;; aarch64|arm64) names='(arm64|aarch64)' ;; *) die "unsupported CPU: $arch" ;; esac
  # The build's own file first: the fixed-name copy of 0.4.0 holds another program.
  asset="$(pick "Consilium_[^/ ]*$names[^/ ]*\\.AppImage")"
  [ -n "$asset" ] || asset="$(pick "[^/ ]*$names[^/ ]*\\.AppImage")"
  [ -n "$asset" ] || die "this release has no AppImage for $arch."
  say "Downloading Consilium $TAG for Linux ($arch)…"
  bin="$HOME/.local/bin"
  share="$HOME/.local/share"
  target="$bin/consilium.AppImage"
  mkdir -p "$bin" "$share/applications" "$share/icons/hicolor/256x256/apps"
  clear_leftovers "$bin/.consilium.AppImage.new"
  NEW="$bin/.consilium.AppImage.new.$$"
  download "$asset" "$NEW"
  chmod 755 "$NEW"
  check_program "$NEW"
  mv -f "$NEW" "$target"
  if curl -fsSL -o "$TMP/consilium.png" "https://raw.githubusercontent.com/$REPO/$TAG/src-tauri/icons/128x128@2x.png"; then
    mv -f "$TMP/consilium.png" "$share/icons/hicolor/256x256/apps/consilium.png"
  else
    say "Couldn't download the icon; Consilium works without it."
  fi
  cat > "$share/applications/consilium.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Consilium
Comment=A council of minds
Exec=$target
Icon=consilium
Categories=Office;Utility;
Terminal=false
DESKTOP
  say "Installed. Find Consilium in your applications menu, or run ~/.local/bin/consilium.AppImage"
  APPIMAGE="$target" "$target" install-cli || say "Couldn't set up the consilium terminal command; use Settings → Terminal in the app."
  say "To uninstall: rm ~/.local/bin/consilium.AppImage ~/.local/share/applications/consilium.desktop"
}

main() {
  local arg
  for arg in "$@"; do
    case "$arg" in
      --dock) DOCK=1 ;;
      -h|--help) sed -n '2,9p' "$0"; exit 0 ;;
    esac
  done
  command -v curl >/dev/null || die "curl is required."
  trap cleanup EXIT
  trap 'exit 129' HUP
  trap 'exit 130' INT
  trap 'exit 143' TERM
  TMP="$(mktemp -d)" || die "couldn't make a temporary folder."

  say "Finding the latest Consilium release…"
  JSON="$(curl -fsSL -H 'Accept: application/vnd.github+json' "https://api.github.com/repos/$REPO/releases/latest")" ||
    die "couldn't reach GitHub, or there is no release yet."
  TAG="$(printf '%s' "$JSON" | tr ',{}' '\n\n\n' | awk -F'"' '$2 == "tag_name" && !seen { print $4; seen = 1 }')"
  [ -n "$TAG" ] || die "couldn't read the release information."

  case "$(uname -s)" in
    Darwin) install_macos ;;
    Linux) install_linux ;;
    *) die "unsupported system; on Windows use install.ps1." ;;
  esac
  say "Next: open Consilium and press \"Set up AIs\" if ChatGPT or Claude isn't ready yet."
}

# Last, so that a script cut short on its way through `curl | bash` does nothing at all.
main "$@"
