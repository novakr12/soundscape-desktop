#!/usr/bin/env bash
set -euo pipefail

# Build a Debian/Ubuntu .deb package for soundscape-native or soundscape-desktop.
# Usage: bash packaging/deb/build-deb.sh <native|desktop> <version> [build-dir] [out-dir] [--stage-dir <dir>]

if [ "$#" -lt 2 ]; then
  echo "Usage: $0 <native|desktop> <version> [build-dir] [out-dir] [--stage-dir <dir>]" >&2
  exit 2
fi

target="$1"
version="${2#native-v}"
version="${version#v}"
shift 2

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/../.." && pwd)"

build_dir="$repo_root/target/release"
out_dir="$repo_root/dist/linux"
stage_only_dir=""

positional=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    --stage-dir)
      [ "$#" -ge 2 ] || { echo "--stage-dir requires an argument" >&2; exit 2; }
      stage_only_dir="$2"
      shift 2
      ;;
    *)
      positional+=("$1")
      shift
      ;;
  esac
done

if [ "${#positional[@]}" -ge 1 ]; then
  build_dir="${positional[0]}"
fi
if [ "${#positional[@]}" -ge 2 ]; then
  out_dir="${positional[1]}"
fi

deb_arch() {
  if command -v dpkg >/dev/null 2>&1; then
    dpkg --print-architecture
    return
  fi
  case "$(uname -m)" in
    x86_64) echo "amd64" ;;
    aarch64) echo "arm64" ;;
    *) uname -m ;;
  esac
}

arch="$(deb_arch)"

case "$target" in
  native)
    pkg_name="soundscape-native"
    depends="libc6, libglib2.0-0t64 | libglib2.0-0, libgstreamer1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, hicolor-icon-theme"
    recommends="gstreamer1.0-plugins-bad, gstreamer1.0-plugins-ugly, gstreamer1.0-libav, gstreamer1.0-pulseaudio | gstreamer1.0-pipewire"
    short_desc="Low-RAM native desktop player for Soundscape"
    long_desc=$' Lightweight native Rust music player for your Soundscape and Navidrome library,\n rendered on the GPU with iced without embedding a browser.'
    ;;
  desktop)
    pkg_name="soundscape-desktop"
    depends="libc6, libgcc-s1, libx11-6, libx11-xcb1, libglib2.0-0t64 | libglib2.0-0, libgtk-4-1, libwebkitgtk-6.0-4, libjavascriptcoregtk-6.0-1, libgstreamer1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, hicolor-icon-theme"
    recommends="gstreamer1.0-plugins-bad, gstreamer1.0-plugins-ugly, gstreamer1.0-libav, gstreamer1.0-pulseaudio | gstreamer1.0-pipewire"
    short_desc="Desktop app and scrobbler for your Soundscape server"
    long_desc=$' Shows your self-hosted Soundscape server in its own window and scrobbles\n playback from external desktop players via MPRIS.'
    ;;
  *)
    echo "Unknown target '$target'; expected native or desktop" >&2
    exit 2
    ;;
esac

if [ -n "$stage_only_dir" ]; then
  stage_dir="$stage_only_dir"
  rm -rf "$stage_dir"
  mkdir -p "$stage_dir"
else
  stage_dir="$(mktemp -d)"
  trap 'rm -rf "$stage_dir"' EXIT
fi

bash "$repo_root/packaging/linux/stage-files.sh" "$target" "$build_dir" "$stage_dir" "$pkg_name"

install -d "$stage_dir/DEBIAN"
if [ "$target" = desktop ]; then
  install -Dm644 "$script_dir/soundscape-window.apparmor" "$stage_dir/etc/apparmor.d/soundscape-window"
  echo /etc/apparmor.d/soundscape-window > "$stage_dir/DEBIAN/conffiles"
fi
installed_size="$(du -sk "$stage_dir" | awk '{print $1}')"

cat > "$stage_dir/DEBIAN/control" <<EOF
Package: ${pkg_name}
Version: ${version}
Section: sound
Priority: optional
Architecture: ${arch}
Maintainer: novakr12 <novakr12@users.noreply.github.com>
Homepage: https://github.com/novakr12/soundscape-desktop
Installed-Size: ${installed_size}
Depends: ${depends}
Recommends: ${recommends}
Description: ${short_desc}
${long_desc}
EOF
chmod 0644 "$stage_dir/DEBIAN/control"

for hook in postinst postrm; do
  cat > "$stage_dir/DEBIAN/$hook" <<'EOF'
#!/bin/sh
set -e
profile=/etc/apparmor.d/soundscape-window
if [ "$1" = configure ] && [ -f "$profile" ] && [ -f /etc/apparmor.d/abi/4.0 ]; then
  apparmor_parser -r "$profile" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0
EOF
  chmod 0755 "$stage_dir/DEBIAN/$hook"
done

if [ -n "$stage_only_dir" ]; then
  echo "Staged .deb tree at $stage_dir"
  exit 0
fi

command -v dpkg-deb >/dev/null 2>&1 || {
  echo "dpkg-deb not found; pass --stage-dir <dir> to inspect staging without packing" >&2
  exit 1
}

mkdir -p "$out_dir"
out_file="$out_dir/${pkg_name}_${version}_${arch}.deb"
dpkg-deb --root-owner-group --build "$stage_dir" "$out_file"
echo "Built $out_file"
