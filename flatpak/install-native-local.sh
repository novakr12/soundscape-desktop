#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor"

cd "$ROOT"
echo "Building soundscape-native release binary..."
cargo build -p soundscape-native --release --locked

install -Dm755 "target/release/soundscape-native" "${BIN_DIR}/soundscape-native"
install -Dm644 "icons/icon.svg" "${ICON_DIR}/scalable/apps/io.github.novakr12.SoundscapeNative.svg"
install -Dm644 "icons/128x128.png" "${ICON_DIR}/128x128/apps/io.github.novakr12.SoundscapeNative.png"
install -Dm644 "icons/128x128@2x.png" "${ICON_DIR}/256x256/apps/io.github.novakr12.SoundscapeNative.png"
install -Dm644 "icons/icon.png" "${ICON_DIR}/512x512/apps/io.github.novakr12.SoundscapeNative.png"

mkdir -p "$APP_DIR"
sed "s|^Exec=.*|Exec=${BIN_DIR}/soundscape-native|" \
  "flatpak/io.github.novakr12.SoundscapeNative.desktop" \
  > "${APP_DIR}/io.github.novakr12.SoundscapeNative.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$ICON_DIR" >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
  kbuildsycoca6 >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
  kbuildsycoca5 >/dev/null 2>&1 || true
fi

echo "Installed soundscape-native to ${BIN_DIR}/soundscape-native and desktop launcher to ${APP_DIR}."
