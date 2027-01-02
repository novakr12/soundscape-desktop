<p align="center">
  <img src="icons/icon.svg" width="96" alt="Soundscape Native logo">
</p>

<h1 align="center">Soundscape for Desktop</h1>

Desktop apps for [Soundscape](https://github.com/novakr12/soundscape) on Linux and Windows.

Both apps are **active, complementary clients** for your Soundscape server. Pick whichever fits your machine:

- **Soundscape Desktop** (GTK 4 + WebKitGTK 6.0 on Linux, WebView2 on Windows): the full Soundscape web UI (stats, recaps, friends, listening parties, server settings) with a floating mini player and MPRIS/SMTC scrobbling.
- **Soundscape Native** (Rust + [iced](https://iced.rs)): a lightweight, low-RAM native player with no embedded browser engine.

| App | Crates | Status | Description |
|---|---|---|---|
| **Soundscape Desktop** | `apps/desktop/` + `apps/desktop-window/` (`soundscape-desktop`) | **Active** | The full Soundscape web UI in its own window (GTK 4 + WebKitGTK 6.0 on Linux, WebView2 on Windows) with stats, recaps, friends, listening parties, server settings, a floating mini player, and MPRIS/SMTC scrobbling. |
| **Soundscape Native** | `apps/native/` (`soundscape-native`) | **Active** | A lightweight, low-RAM native Rust player built with [iced](https://iced.rs), with no embedded browser engine. |

Shared libraries live in `crates/core/` (`soundscape-core`) and `crates/protocol/` (`soundscape-protocol`).

![Soundscape Desktop showing a Soundscape server](screenshots/home.png)

## Features

Soundscape Desktop:

- **Full web UI**: the complete Soundscape web experience in its own window (stats, recaps, friends, listening parties, and server settings) with no feature lag behind the web app.
- **Tray & mini player**: live track info, stats, love/skip/fix actions, playlists, friends, and an always-on-top mini player in Soundscape Desktop (GNOME needs the AppIndicator extension).

Soundscape Native:

- **Soundscape Native**: standalone GPU-rendered player (falls back to CPU rendering with `tiny-skia`) with Theater view, clickable synced lyrics, quick fuzzy finder (`Ctrl+P` / `/`), dark/light theme sync, offline downloads and Local Files playback, optional smaller Opus streaming and downloads for slow internet, and a smaller memory footprint.

Shared by both apps:

- **Native background playback**: GStreamer player with gapless playback, ReplayGain, crossfade, 10-band equalizer, sleep timer, waveform seekbar, live FFT visualizer, queue drag-and-drop, per-user saved queues, radio, active transcoding readout in Now Playing, and saving queues as Navidrome playlists. Keeps playing after closing the window.
- **Scrobbling & media keys**: scrobbles from external players via MPRIS (Linux) and SMTC (Windows) with offline play queueing and shared pause state (browsers opt-in), plus system media key controls.
- **Desktop integration**: borderless fullscreen (`F11`), native notifications, GNOME/KDE search (Linux), accent-colored icons, in-app update checks, and optional Discord Rich Presence.
- **Remote sync**: live SSE control and playback handoff across all your Soundscape devices and listening parties.

Configure app options in Soundscape under **Settings → This app** (or Soundscape Native's **Settings**). Both apps share `~/.config/io.github.novakr12.SoundscapeDesktop/` on Linux (`%APPDATA%\io.github.novakr12.SoundscapeDesktop\` on Windows), and credentials go in the desktop keyring or Windows Credential Manager when available.

## Install

Download from [Releases](https://github.com/novakr12/soundscape-desktop/releases). Both apps are actively maintained and published: pick **Soundscape Desktop** for the full web UI in its own window, or **Soundscape Native** for the lightweight native player.

- **Linux (Flatpak)**: download the Flatpak for the client you want (`soundscape-desktop-<version>-x86_64.flatpak` or `soundscape-native-<version>-x86_64.flatpak`) and install it:

```bash
flatpak install --user soundscape-desktop-<version>-x86_64.flatpak
# or (Soundscape Native)
flatpak install --user soundscape-native-<version>-x86_64.flatpak
```

- **Debian / Ubuntu / Mint / Pop!_OS (APT)**:
  ```bash
  curl -fsSL https://novakr12.github.io/packages/pubkey.gpg | sudo gpg --dearmor -o /usr/share/keyrings/novakr12.gpg
  echo "deb [signed-by=/usr/share/keyrings/novakr12.gpg] https://novakr12.github.io/packages/apt stable main" | sudo tee /etc/apt/sources.list.d/novakr12.list
  sudo apt update && sudo apt install soundscape-desktop
  # or: sudo apt install soundscape-native
  ```
- **Arch / CachyOS / EndeavourOS / Manjaro (pacman)**:
  ```bash
  curl -fsSL https://novakr12.github.io/packages/pubkey.gpg | sudo pacman-key --add -
  sudo pacman-key --lsign-key "$(curl -fsSL https://novakr12.github.io/packages/pubkey.gpg | gpg --show-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')"
  printf '\n[novakr12]\nServer = https://novakr12.github.io/packages/arch/$arch\n' | sudo tee -a /etc/pacman.conf
  sudo pacman -Syu soundscape-desktop
  # or: sudo pacman -Syu soundscape-native
  ```
- **NixOS / Nix (Flake)**: `nix run github:novakr12/soundscape-desktop` (or `nix run github:novakr12/soundscape-desktop#soundscape-native`)
- **Fedora (COPR) & direct `.deb` downloads**: see [`packaging/README.md`](packaging/README.md) or [Releases](https://github.com/novakr12/soundscape-desktop/releases).
- **Windows**: run `soundscape-desktop-<version>-x86_64-setup.exe` or `soundscape-native-<version>-x86_64-setup.exe`, or extract the matching `*-x86_64-portable.zip` archive.

On first launch, enter your Soundscape server address, log in, and approve the connection. To match the Flatpak launcher icon to your accent color, download [`flatpak/icon-color.sh`](flatpak/icon-color.sh) and run `bash icon-color.sh <color|#rrggbb>` (`green` resets), or use [`flatpak/icon-color-native.sh`](flatpak/icon-color-native.sh) for Soundscape Native.

### NVIDIA high-refresh displays (Linux, Soundscape Desktop)

On Linux systems with an NVIDIA GPU on high-refresh-rate displays (120 Hz+), WebKitGTK may lock smooth scrolling and animations to ~60 Hz if the kernel driver does not expose VBlank events. If you experience 60 fps-capped scrolling in Soundscape Desktop, you can optionally enable the experimental NVIDIA DRM VBlank kernel parameter (at your own discretion; kernel updates apply cleanly with `grubby`):

```bash
sudo grubby --update-kernel=ALL --args="nvidia_drm.vblank=1"
```

Reboot for the kernel parameter to take effect.

## Shortcuts

Soundscape Native: `Ctrl+P` or `/` for the quick finder, `Space` for play/pause, `←` / `→` to seek 5s, `M` to mute, `T` / `F` for Theater, `L` for lyrics, `Q` for Queue, `S` for shuffle, `R` for repeat, and `Alt+←` / `Alt+→` / `Alt+Home` to navigate.

Soundscape Desktop:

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
make check                                                                               # fmt, clippy, and tests across all crates
make check-desktop                                                                       # clippy + tests for Soundscape Desktop
make check-native                                                                        # clippy + tests for Soundscape Native
cargo run -p soundscape-native --release                                                 # Soundscape Native (iced client)
cargo build -p soundscape-window --release && cargo run -p soundscape-desktop --release  # Soundscape Desktop
```

Build the Flatpaks locally (or run `bash flatpak/install-native-local.sh` to build and install Soundscape Native to `~/.local/bin`):

```bash
python3 flatpak/cargo-sources.py
flatpak-builder --user --install-deps-from=flathub --install --force-clean flatpak/build-native-dir flatpak/io.github.novakr12.SoundscapeNative.yml
flatpak-builder --user --install-deps-from=flathub --install --force-clean flatpak/build-dir flatpak/io.github.novakr12.SoundscapeDesktop.yml
```

## Releasing

- **Soundscape Native (`native-v<version>`)**: Bump `version` in `apps/native/Cargo.toml`, `packaging/rpm/soundscape-native.spec`, and `packaging/aur/soundscape-native/PKGBUILD` (`+ .SRCINFO`), update `AppVersion` in `windows/soundscape-native.iss` and the default in `.github/workflows/native-release.yml`, sync `Cargo.lock`, prepend a `<release>` entry in `flatpak/io.github.novakr12.SoundscapeNative.metainfo.xml`, and push a matching `native-v<version>` tag (publishes the Linux Flatpak, `.deb`, Windows installer/portable zip, and optional AUR/COPR updates).
- **Soundscape Desktop (`v<version>`)**: Bump `version` in `apps/desktop/Cargo.toml`, `apps/desktop-window/Cargo.toml`, `crates/core/Cargo.toml`, `crates/protocol/Cargo.toml`, `packaging/rpm/soundscape-desktop.spec`, `packaging/aur/soundscape-desktop-bin/PKGBUILD` (`+ .SRCINFO`), and `windows/soundscape-desktop.iss`, sync `Cargo.lock`, prepend a `<release>` entry in `flatpak/io.github.novakr12.SoundscapeDesktop.metainfo.xml`, and push a matching `v<version>` tag (publishes the Linux Flatpak, `.deb`, Linux tarball, Windows installer/portable zip, and optional AUR/COPR updates).
- Note for `iced` bumps: the workspace patches `iced_tiny_skia` with a vendored copy in [`vendor/iced_tiny_skia`](vendor/iced_tiny_skia); see [`vendor/iced_tiny_skia/PATCH.md`](vendor/iced_tiny_skia/PATCH.md) for the delta and the rebase steps.

## License

[AGPL-3.0-or-later](LICENSE)
