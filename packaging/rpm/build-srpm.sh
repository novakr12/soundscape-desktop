#!/usr/bin/env bash
set -euo pipefail

# Build a Fedora SRPM with vendored crates for offline Mock/COPR builds.
# Usage: bash packaging/rpm/build-srpm.sh <spec-path> <outdir> [--skip-vendor]

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "Usage: $0 <spec-path> <outdir> [--skip-vendor]" >&2
  exit 2
fi

spec_path="$1"
outdir="$2"
skip_vendor="${3:-}"
if [ -n "$skip_vendor" ] && [ "$skip_vendor" != "--skip-vendor" ]; then
  echo "Unknown flag: $skip_vendor" >&2
  exit 2
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/../.." && pwd)"
spec_abs="$(cd "$(dirname "$spec_path")" && pwd)/$(basename "$spec_path")"

case "$(basename "$spec_abs")" in
  soundscape-native.spec)
    pkg_name="soundscape-native"
    manifest="$repo_root/native-ui/Cargo.toml"
    needs_mozjs=0
    ;;
  soundscape-desktop.spec)
    pkg_name="soundscape-desktop"
    manifest="$repo_root/Cargo.toml"
    needs_mozjs=1
    ;;
  *)
    echo "Unsupported spec: $spec_abs" >&2
    exit 2
    ;;
esac

version="$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["package"]["version"])' "$manifest")"
archive_base="${pkg_name}-${version}"

workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT
mkdir -p "$outdir"

# Stamp the spec Version in a temp copy so it always matches Cargo.toml.
spec_copy="$workdir/$(basename "$spec_abs")"
sed -E "s|^Version:.*|Version:        ${version}|" "$spec_abs" > "$spec_copy"

# Create Source0 cleanly without touching target/ or vendoring into vendor/.
if git -C "$repo_root" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  git -C "$repo_root" archive --format=tar --prefix="${archive_base}/" HEAD | gzip > "$workdir/${archive_base}.tar.gz"
else
  tar -C "$repo_root" \
    --exclude=.git \
    --exclude=target \
    --exclude=dist \
    --exclude=cargo-vendor \
    --exclude=flatpak/.flatpak-builder \
    --exclude=flatpak/build-dir \
    --exclude=flatpak/repo \
    --transform="s,^\.,${archive_base}," \
    -czf "$workdir/${archive_base}.tar.gz" .
fi

if [ "$skip_vendor" = "--skip-vendor" ]; then
  mkdir -p "$workdir/cargo-vendor"
  tar -C "$workdir" --zstd -cf "$workdir/${archive_base}-vendor.tar.zst" cargo-vendor
  if [ "$needs_mozjs" -eq 1 ]; then
    : > "$workdir/libmozjs-x86_64-unknown-linux-gnu.tar.gz"
  fi
else
  # Vendor into cargo-vendor/ so tracked vendor/iced_tiny_skia stays untouched.
  (
    cd "$repo_root"
    cargo vendor --locked "$workdir/cargo-vendor" >/dev/null
  )

  if [ "$needs_mozjs" -eq 1 ]; then
    mozjs_url="https://github.com/servo/mozjs/releases/download/mozjs-sys-v153.6.0-1/libmozjs-x86_64-unknown-linux-gnu.tar.gz"
    mozjs_sha="4b08d48e98839e058c6523ed103f7874874acfa57a1d54ef93cadc21e7168f37"
    mozjs_file="$workdir/libmozjs-x86_64-unknown-linux-gnu.tar.gz"
    curl -fSL "$mozjs_url" -o "$mozjs_file"
    echo "${mozjs_sha}  ${mozjs_file}" | sha256sum -c -

    # Fetch inner crates referenced by mozjs_* bundled Cargo.locks.
    python3 - "$repo_root" "$workdir/cargo-vendor" <<'PY'
import importlib.util
import io
import json
import sys
import tarfile
import tomllib
import urllib.request
from pathlib import Path

repo_root = Path(sys.argv[1])
vendor_dir = Path(sys.argv[2])

spec = importlib.util.spec_from_file_location("cargo_sources", repo_root / "flatpak" / "cargo-sources.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

with open(repo_root / "Cargo.lock", "rb") as f:
    lock = tomllib.load(f)

expanded = mod.with_bundled_locks(lock)
for pkg in expanded.get("package", []):
    if pkg.get("source") != mod.CRATES_IO:
        continue
    name, ver, cksum = pkg["name"], pkg["version"], pkg["checksum"]
    target = vendor_dir / name
    alt = vendor_dir / f"{name}-{ver}"
    if target.exists() or alt.exists():
        continue
    with urllib.request.urlopen(mod.crate_url(name, ver)) as resp:
        data = resp.read()
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tf:
        tf.extractall(vendor_dir)
    if alt.exists() and not target.exists():
        alt.rename(target)
        dest = target
    else:
        dest = alt if alt.exists() else target
    (dest / ".cargo-checksum.json").write_text(json.dumps({"package": cksum, "files": {}}))
PY
  fi

  tar -C "$workdir" --zstd -cf "$workdir/${archive_base}-vendor.tar.zst" cargo-vendor
fi

rpmbuild -bs \
  --define "_sourcedir $workdir" \
  --define "_srcrpmdir $outdir" \
  "$spec_copy"
