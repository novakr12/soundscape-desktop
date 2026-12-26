<p align="center">
  <img src="icons/icon.svg" width="96" alt="Soundscape Native logo">
</p>

<h1 align="center">Soundscape for Desktop</h1>

Desktop apps for [Soundscape](https://github.com/novakr12/soundscape) on Linux and Windows.

**Soundscape Native is the primary, flagship desktop client**: a lightweight, low-RAM native Rust player built with [iced](https://iced.rs) — no embedded browser engine.

> **Soundscape Desktop is Legacy / Maintenance-only.** The GTK 4 + WebKitGTK 6.0 (Linux) / WebView2 (Windows) wrapper in `window/` and the root `src/` crate only receives bug fixes and security fixes. New desktop features are developed exclusively in **Soundscape Native** (`native-ui/`).

| App | Crates | Status | Description |
|---|---|---|---|
| **Soundscape Native** | `native-ui/` (`soundscape-native`) | **Primary / flagship** | A lightweight, low-RAM native Rust player built with [iced](https://iced.rs) — no embedded browser engine. |
| **Soundscape Desktop** | root `src/` + `window/` (`soundscape-desktop`) | **Legacy / maintenance-only** | Your Soundscape server in its own window (GTK 4 + WebKitGTK 6.0 on Linux, WebView2 on Windows) with MPRIS/SMTC scrobbling and a floating mini player. Bug fixes and security fixes only. |

![Soundscape Desktop showing a Soundscape server](screenshots/home.png)

## Features

Soundscape Native (primary client):

- **Soundscape Native**: standalone GPU-rendered player (falls back to CPU rendering with `tiny-skia`) with Theater view, clickable synced lyrics, quick fuzzy finder (`Ctrl+P` / `/`), dark/light theme sync, optional smaller Opus streaming and downloads for slow internet, and a smaller memory footprint.

Shared by both apps:

- **Native background playback**: GStreamer player with gapless playback, ReplayGain, crossfade, 10-band equalizer, sleep timer, waveform seekbar, live FFT visualizer, queue drag-and-drop, radio, and saving queues as Navidrome playlists — keeps playing after closing the window.
- **Scrobbling & media keys**: scrobbles from external players via MPRIS (Linux) and SMTC (Windows) with offline play queueing (browsers opt-in), plus system media key controls.
- **Desktop integration**: borderless fullscreen (`F11`), native notifications, GNOME/KDE search (Linux), accent-colored icons, in-app update checks, and optional Discord Rich Presence.
- **Remote sync**: live SSE control and playback handoff across all your Soundscape devices and listening parties.

Soundscape Desktop (legacy):

- **Tray & mini player**: live track info, stats, love/skip/fix actions, playlists, friends, and an always-on-top mini player in Soundscape Desktop (GNOME needs the AppIndicator extension). Bug fixes and security fixes only.

Configure app options in Soundscape under **Settings → This app** (or Soundscape Native's **Settings**). Both apps share `~/.config/io.github.novakr12.SoundscapeDesktop/` on Linux (`%APPDATA%\io.github.novakr12.SoundscapeDesktop\` on Windows), and credentials go in the desktop keyring or Windows Credential Manager when available.

## Install

Download from [Releases](https://github.com/novakr12/soundscape-desktop/releases). Soundscape Native is the recommended client; Soundscape Desktop is still published for users who depend on the WebView shell.

- **Linux (Flatpak)**: download `soundscape-native-<version>-x86_64.flatpak` (recommended) or the legacy `soundscape-desktop-<version>-x86_64.flatpak` and install it:

```bash
flatpak install --user soundscape-native-<version>-x86_64.flatpak
# or (legacy Soundscape Desktop)
flatpak install --user soundscape-desktop-<version>-x86_64.flatpak
```

- **Ubuntu / Debian (`.deb`)**: download `soundscape-native_<version>_amd64.deb` or the legacy `soundscape-desktop_<version>_amd64.deb` and run `sudo apt install ./<file>.deb`.
- **Fedora (COPR) & Arch (AUR)**: see [`packaging/README.md`](packaging/README.md) for COPR and AUR (`soundscape-native`, `soundscape-desktop-bin`) setup and instructions.
- **Windows**: run `soundscape-native-<version>-x86_64-setup.exe` or the legacy `soundscape-desktop-<version>-x86_64-setup.exe`, or extract the matching `*-x86_64-portable.zip` archive.

On first launch, enter your Soundscape server address, log in, and approve the connection. To match the Flatpak launcher icon to your accent color, download [`flatpak/icon-color-native.sh`](flatpak/icon-color-native.sh) and run `bash icon-color-native.sh <color|#rrggbb>` (`green` resets) — or use [`flatpak/icon-color.sh`](flatpak/icon-color.sh) for the legacy Soundscape Desktop.

### NVIDIA high-refresh displays (Linux, legacy Soundscape Desktop)

On Linux systems with an NVIDIA GPU on high-refresh-rate displays (120 Hz+), WebKitGTK may lock smooth scrolling and animations to ~60 Hz if the kernel driver does not expose VBlank events. If you experience 60 fps-capped scrolling in Soundscape Desktop, you can optionally enable the experimental NVIDIA DRM VBlank kernel parameter (at your own discretion; kernel updates apply cleanly with `grubby`):

```bash
sudo grubby --update-kernel=ALL --args="nvidia_drm.vblank=1"
```

Reboot for the kernel parameter to take effect.

## Shortcuts

Soundscape Native: `Ctrl+P` or `/` for the quick finder, `Space` for play/pause, `←` / `→` to seek 5s, `M` to mute, `T` / `F` for Theater, `L` for lyrics, `Q` for Queue, `S` for shuffle, `R` for repeat, and `Alt+←` / `Alt+→` / `Alt+Home` to navigate.

Soundscape Desktop (legacy):

| Keys | Action |
|---|---|
| `F11` | Toggle fullscreen |
| `Ctrl+M` | Toggle mini player |
| `Ctrl+,` | Open settings |
| `Ctrl+R` / `F5` | Reload |
| `Alt+←` / `Alt+→` | Back / forward |
| `Alt+Home` | Home |

## Build from source

Install Rust, Python 3, a C compiler, and system development libraries. On Fedora:

```bash
sudo dnf install gcc pkgconf-pkg-config gtk4-devel webkitgtk6.0-devel glib2-devel wayland-devel libxkbcommon-devel libX11-devel fontconfig-devel gstreamer1-devel gstreamer1-plugins-base gstreamer1-plugins-good
```

See [`.github/workflows/ci.yml`](.github/workflows/ci.yml) for Ubuntu packages. Build and run:

```bash
cargo run -p soundscape-native --release   # Soundscape Native (primary client)
cargo run --release                        # legacy Soundscape Desktop (root crate)
cargo test --workspace --release
```

Build the Flatpaks locally (or run `bash flatpak/install-native-local.sh` to build and install Soundscape Native to `~/.local/bin`):

```bash
python3 flatpak/cargo-sources.py
flatpak-builder --user --install-deps-from=flathub --install --force-clean flatpak/build-native-dir flatpak/io.github.novakr12.SoundscapeNative.yml
flatpak-builder --user --install-deps-from=flathub --install --force-clean flatpak/build-dir flatpak/io.github.novakr12.SoundscapeDesktop.yml
```

## Releasing

- **Soundscape Native (`native-v<version>`)**: Bump `version` in `native-ui/Cargo.toml`, `packaging/rpm/soundscape-native.spec`, and `packaging/aur/soundscape-native/PKGBUILD` (`+ .SRCINFO`), update `AppVersion` in `windows/soundscape-native.iss` and the default in `.github/workflows/native-release.yml`, run `cargo update -w`, prepend a `<release>` entry in `flatpak/io.github.novakr12.SoundscapeNative.metainfo.xml`, and push a matching `native-v<version>` tag (publishes the Linux Flatpak, `.deb`, Windows installer/portable zip, and optional AUR/COPR updates).
- **Soundscape Desktop (`v<version>`, legacy)**: Bump `version` in `Cargo.toml`, `core/Cargo.toml`, `protocol/Cargo.toml`, `window/Cargo.toml`, `packaging/rpm/soundscape-desktop.spec`, and `packaging/aur/soundscape-desktop-bin/PKGBUILD` (`+ .SRCINFO`), run `cargo update -w`, prepend a `<release>` entry in `flatpak/io.github.novakr12.SoundscapeDesktop.metainfo.xml`, and push a matching `v<version>` tag (publishes the Linux Flatpak, `.deb`, Linux tarball, Windows installer/portable zip, and optional AUR/COPR updates).
- Note for `iced` bumps: the workspace patches `iced_tiny_skia` with a vendored copy in [`vendor/iced_tiny_skia`](vendor/iced_tiny_skia); see [`vendor/iced_tiny_skia/PATCH.md`](vendor/iced_tiny_skia/PATCH.md) for the delta and the rebase steps.

## License

[AGPL-3.0-or-later](LICENSE)
