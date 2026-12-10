# Linux Distribution Packaging

Packaging definitions for **Soundscape Desktop** (`soundscape-desktop`) and **Soundscape Native** (`soundscape-native`):

- **Debian / Ubuntu (`.deb`)**: [`packaging/deb/build-deb.sh`](deb/build-deb.sh)
- **Linux Binary Tarball (`.tar.gz`)**: [`packaging/linux/build-tarball.sh`](linux/build-tarball.sh)
- **Fedora COPR (`.spec` + SRPM)**: [`packaging/rpm/`](rpm/) and [`.copr/Makefile`](../.copr/Makefile)
- **Arch AUR (`PKGBUILD` + `.SRCINFO`)**: [`packaging/aur/`](aur/)

---

## 1. Debian / Ubuntu (`.deb`)

Both release workflows automatically attach `soundscape-desktop_<version>_amd64.deb` and `soundscape-native_<version>_amd64.deb` to GitHub Releases.

Build locally after `cargo build --release`:

```bash
bash packaging/deb/build-deb.sh native 0.1.7 target/release dist/linux
bash packaging/deb/build-deb.sh desktop 0.17.8 target/release dist/linux
```

---

## 2. Fedora COPR

COPR builds directly from this repository using [`.copr/Makefile`](../.copr/Makefile) (`make_srpm`), which vendors Cargo dependencies cleanly into `cargo-vendor/` (leaving tracked `vendor/iced_tiny_skia` intact).

### One-time COPR setup

1. Create a project on <https://copr.fedorainfracloud.org> (for example `novakr12/soundscape`) targeting `fedora-rawhide-x86_64`, `fedora-42-x86_64`, `fedora-41-x86_64`, etc.
2. Add two packages in that COPR project with **Source Type: SCM**:
   - **Package 1 — `soundscape-native`**
     - Clone URL: `https://github.com/novakr12/soundscape-desktop`
     - Spec File: `packaging/rpm/soundscape-native.spec`
     - SRPM Build Method: **make_srpm**
     - (Optional in COPR package settings or `.copr/Makefile` default: already defaults to `packaging/rpm/soundscape-native.spec`)
   - **Package 2 — `soundscape-desktop`**
     - Clone URL: `https://github.com/novakr12/soundscape-desktop`
     - Spec File: `packaging/rpm/soundscape-desktop.spec`
     - SRPM Build Method: **make_srpm**
     - Custom make argument or copr SCM subdirectory: pass `spec=packaging/rpm/soundscape-desktop.spec` if COPR doesn't forward the spec filename automatically. *(Note: `soundscape-desktop` compiles Servo inside Mock so give COPR a longer timeout.)*
3. To auto-trigger COPR rebuilds from GitHub Actions on release tags:
   - Download your API token from <https://copr.fedorainfracloud.org/api/>.
   - Add GitHub repo secret `COPR_CONFIG` with the exact contents of `~/.config/copr`.
   - Add GitHub repo variable `COPR_PROJECT` = `<username>/soundscape` (for example `novakr12/soundscape`).

Users then install with:

```bash
sudo dnf copr enable novakr12/soundscape
sudo dnf install soundscape-native
```

### Local SRPM smoke test

```bash
mkdir -p /tmp/copr-srpms
bash packaging/rpm/build-srpm.sh packaging/rpm/soundscape-native.spec /tmp/copr-srpms
```

---

## 3. Arch Linux (AUR)

Two AUR packages live in [`packaging/aur/`](aur/):

- `soundscape-native` — builds from source tag `native-v<version>`
- `soundscape-desktop-bin` — installs the prebuilt `soundscape-desktop-<version>-x86_64-linux.tar.gz` asset attached to `v<version>` releases (avoids a long Servo source compile for users)

### One-time AUR setup

1. Add an SSH key on <https://aur.archlinux.org>.
2. Initialize each AUR repo once by cloning and pushing the generated files:

   ```bash
   git clone ssh://aur@aur.archlinux.org/soundscape-native.git /tmp/aur-native
   cp packaging/aur/soundscape-native/PKGBUILD packaging/aur/soundscape-native/.SRCINFO /tmp/aur-native/
   (cd /tmp/aur-native && git add PKGBUILD .SRCINFO && git commit -m "Initial import: soundscape-native 0.1.7" && git push)
   ```

   *(Same for `soundscape-desktop-bin` after publishing a release tarball so its real `sha256sums` can be computed.)*

3. To auto-push `PKGBUILD` and `.SRCINFO` updates on GitHub Releases:
   - Add GitHub repo secret `AUR_SSH_PRIVATE_KEY` with the matching SSH private key.
   - Add GitHub repo variable `AUR_PUBLISH` = `true`.

You can also bump locally without pushing:

```bash
bash packaging/aur/update-aur.sh native 0.1.7
bash packaging/aur/update-aur.sh desktop 0.17.8
```
