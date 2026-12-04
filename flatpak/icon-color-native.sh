#!/usr/bin/env bash
set -euo pipefail

app=io.github.novakr12.SoundscapeNative
data="${XDG_DATA_HOME:-$HOME/.local/share}"
icon_dir="$data/icons/soundscape-native"
launcher="$data/applications/$app.desktop"

usage() {
  echo "Usage: $(basename "$0") <color>|reset"
  echo "Colors: green teal blue navy purple pink red orange yellow, or any #rrggbb"
  exit 1
}

refresh() {
  if command -v update-desktop-database >/dev/null; then
    update-desktop-database "$data/applications" 2>/dev/null || true
  fi
  if command -v kbuildsycoca6 >/dev/null; then
    kbuildsycoca6 >/dev/null 2>&1 || true
  elif command -v kbuildsycoca5 >/dev/null; then
    kbuildsycoca5 >/dev/null 2>&1 || true
  fi
}

is_local_launcher() {
  [ -f "$launcher" ] && ! grep -q '^X-Flatpak=' "$launcher"
}

find_flatpak_export() {
  for root in "$data/flatpak/exports/share" /var/lib/flatpak/exports/share; do
    if [ -e "$root/$1" ]; then
      echo "$root/$1"
      return 0
    fi
  done
  return 1
}

find_source() {
  if find_flatpak_export "$1"; then
    return 0
  fi
  if [ -e "$data/$1" ]; then
    echo "$data/$1"
    return 0
  fi
  echo "Soundscape Native isn't installed here." >&2
  exit 1
}

[ $# -eq 1 ] || usage

if [ "${1,,}" = reset ] || [ "${1,,}" = green ]; then
  if is_local_launcher; then
    tmp=$(mktemp "$data/applications/.$app.XXXXXX")
    sed "s|^Icon=.*|Icon=$app|" "$launcher" >"$tmp"
    chmod 644 "$tmp"
    mv "$tmp" "$launcher"
  elif find_flatpak_export "applications/$app.desktop" >/dev/null; then
    rm -f "$launcher"
  elif [ -f "$launcher" ]; then
    tmp=$(mktemp "$data/applications/.$app.XXXXXX")
    sed "s|^Icon=.*|Icon=$app|" "$launcher" >"$tmp"
    chmod 644 "$tmp"
    mv "$tmp" "$launcher"
  fi
  rm -rf "$icon_dir"
  refresh
  echo "Soundscape Native's launcher icon is green again."
  exit 0
fi

case "${1,,}" in
  teal) color=14b8a6 ;;
  blue) color=3b82f6 ;;
  navy) color=1e3a8a ;;
  purple) color=8b5cf6 ;;
  pink) color=ec4899 ;;
  red) color=ef4444 ;;
  orange) color=f97316 ;;
  yellow) color=eab308 ;;
  *)
    color="${1#\#}"
    [[ "$color" =~ ^[0-9a-fA-F]{6}$ ]] || usage
    ;;
esac

svg=$(find_source "icons/hicolor/scalable/apps/$app.svg")
if is_local_launcher; then
  desktop="$launcher"
else
  desktop=$(find_source "applications/$app.desktop")
fi

shade() {
  local out="" at value
  for at in 0 2 4; do
    value=$((16#${color:at:2}))
    if [ "$1" = darker ]; then
      value=$(((value * 8 + 5) / 10))
    else
      value=$(((value * 7 + 255 * 3 + 5) / 10))
    fi
    out+=$(printf '%02x' "$value")
  done
  echo "#$out"
}

mkdir -p "$icon_dir" "$data/applications"
icon="$icon_dir/soundscape-native-${color,,}.svg"
rm -f "$icon_dir"/soundscape-native-*.svg
sed -e "s/#05B851/$(shade darker)/gI" -e "s/#00FF66/$(shade lighter)/gI" "$svg" >"$icon"
tmp=$(mktemp "$data/applications/.$app.XXXXXX")
sed "s|^Icon=.*|Icon=$icon|" "$desktop" >"$tmp"
chmod 644 "$tmp"
mv "$tmp" "$launcher"
refresh
echo "Soundscape Native's launcher icon is now #${color,,}."
echo "A pinned dock icon may only change after you log out and back in."
echo "Run '$(basename "$0") reset' to go back to green."
