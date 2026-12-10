#!/usr/bin/env bash
set -euo pipefail

# Package prebuilt Linux binaries and desktop assets into a release .tar.gz.
# Usage: bash packaging/linux/build-tarball.sh <native|desktop> <version> [build-dir] [out-dir]

if [ "$#" -lt 2 ] || [ "$#" -gt 4 ]; then
  echo "Usage: $0 <native|desktop> <version> [build-dir] [out-dir]" >&2
  exit 2
fi

target="$1"
version="${2#native-v}"
version="${version#v}"

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/../.." && pwd)"

build_dir="${3:-$repo_root/target/release}"
out_dir="${4:-$repo_root/dist/linux}"
arch="$(uname -m)"

case "$target" in
  native) pkg_name="soundscape-native" ;;
  desktop) pkg_name="soundscape-desktop" ;;
  *)
    echo "Unknown target '$target'; expected native or desktop" >&2
    exit 2
    ;;
esac

bundle_name="${pkg_name}-${version}-${arch}-linux"
workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT

stage_dir="$workdir/$bundle_name"
mkdir -p "$stage_dir"
bash "$repo_root/packaging/linux/stage-files.sh" "$target" "$build_dir" "$stage_dir" "$pkg_name"
install -Dm644 "$repo_root/LICENSE" "$stage_dir/LICENSE"

mkdir -p "$out_dir"
out_file="$out_dir/${bundle_name}.tar.gz"
tar -C "$workdir" -czf "$out_file" "$bundle_name"
echo "Built $out_file"
