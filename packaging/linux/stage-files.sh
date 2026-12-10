#!/usr/bin/env bash
set -euo pipefail

# Shared staging helper used by Debian (.deb) and Linux binary tarball builders.
# Usage: bash packaging/linux/stage-files.sh <native|desktop> <build-dir> <stage-root> [doc-pkg-name]

if [ "$#" -lt 3 ] || [ "$#" -gt 4 ]; then
  echo "Usage: $0 <native|desktop> <build-dir> <stage-root> [doc-pkg-name]" >&2
  exit 2
fi

target="$1"
build_dir="$2"
stage_root="$3"
doc_pkg="${4:-}"

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/../.." && pwd)"

install_common_icons() {
  local app_id="$1"
  install -Dm644 "$repo_root/icons/icon.svg" \
    "$stage_root/usr/share/icons/hicolor/scalable/apps/${app_id}.svg"
  install -Dm644 "$repo_root/icons/128x128.png" \
    "$stage_root/usr/share/icons/hicolor/128x128/apps/${app_id}.png"
  install -Dm644 "$repo_root/icons/128x128@2x.png" \
    "$stage_root/usr/share/icons/hicolor/256x256/apps/${app_id}.png"
  install -Dm644 "$repo_root/icons/icon.png" \
    "$stage_root/usr/share/icons/hicolor/512x512/apps/${app_id}.png"
}

write_copyright() {
  local pkg_name="$1"
  local doc_dir="$stage_root/usr/share/doc/${pkg_name}"
  install -d "$doc_dir"
  {
    printf 'Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n'
    printf 'Upstream-Name: %s\n' "$pkg_name"
    printf 'Source: https://github.com/novakr12/soundscape-desktop\n\n'
    printf 'Files: *\n'
    printf 'Copyright: novakr12\n'
    printf 'License: AGPL-3.0-or-later\n\n'
    cat "$repo_root/LICENSE"
  } > "$doc_dir/copyright"
  chmod 0644 "$doc_dir/copyright"
}

case "$target" in
  native)
    pkg_name="${doc_pkg:-soundscape-native}"
    bin="$build_dir/soundscape-native"
    [ -f "$bin" ] || { echo "Missing release binary: $bin" >&2; exit 1; }

    install -Dm755 "$bin" "$stage_root/usr/bin/soundscape-native"
    install -Dm644 "$repo_root/flatpak/io.github.novakr12.SoundscapeNative.desktop" \
      "$stage_root/usr/share/applications/io.github.novakr12.SoundscapeNative.desktop"
    install -Dm644 "$repo_root/flatpak/io.github.novakr12.SoundscapeNative.metainfo.xml" \
      "$stage_root/usr/share/metainfo/io.github.novakr12.SoundscapeNative.metainfo.xml"
    install_common_icons "io.github.novakr12.SoundscapeNative"
    write_copyright "$pkg_name"
    ;;
  desktop)
    pkg_name="${doc_pkg:-soundscape-desktop}"
    desktop_bin="$build_dir/soundscape-desktop"
    window_bin="$build_dir/soundscape-window"
    [ -f "$desktop_bin" ] || { echo "Missing release binary: $desktop_bin" >&2; exit 1; }
    [ -f "$window_bin" ] || { echo "Missing release binary: $window_bin" >&2; exit 1; }

    install -Dm755 "$desktop_bin" "$stage_root/usr/bin/soundscape-desktop"
    install -Dm755 "$window_bin" "$stage_root/usr/bin/soundscape-window"
    install -Dm644 "$repo_root/flatpak/io.github.novakr12.SoundscapeDesktop.desktop" \
      "$stage_root/usr/share/applications/io.github.novakr12.SoundscapeDesktop.desktop"
    install -Dm644 "$repo_root/flatpak/io.github.novakr12.SoundscapeDesktop.metainfo.xml" \
      "$stage_root/usr/share/metainfo/io.github.novakr12.SoundscapeDesktop.metainfo.xml"
    install -Dm644 "$repo_root/flatpak/io.github.novakr12.SoundscapeDesktop.search-provider.ini" \
      "$stage_root/usr/share/gnome-shell/search-providers/io.github.novakr12.SoundscapeDesktop.search-provider.ini"
    install -Dm644 "$repo_root/flatpak/io.github.novakr12.SoundscapeDesktop.krunner.desktop" \
      "$stage_root/usr/share/krunner/dbusplugins/io.github.novakr12.SoundscapeDesktop.desktop"
    install_common_icons "io.github.novakr12.SoundscapeDesktop"
    write_copyright "$pkg_name"
    ;;
  *)
    echo "Unknown target '$target'; expected native or desktop" >&2
    exit 2
    ;;
esac
