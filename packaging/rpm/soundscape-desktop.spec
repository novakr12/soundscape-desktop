%global debug_package %{nil}
%global _lto_cflags %{nil}

Name:           soundscape-desktop
Version:        0.17.27
Release:        1%{?dist}
Summary:        Desktop app and scrobbler for your Soundscape server

License:        AGPL-3.0-or-later
URL:            https://github.com/novakr12/soundscape-desktop
Source0:        %{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.zst

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  gtk4-devel
BuildRequires:  webkitgtk6.0-devel
BuildRequires:  glib2-devel
BuildRequires:  gstreamer1-devel
BuildRequires:  wayland-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  libX11-devel
BuildRequires:  fontconfig-devel
BuildRequires:  desktop-file-utils
BuildRequires:  zstd

Requires:       gtk4
Requires:       webkitgtk6.0
Requires:       gstreamer1
Requires:       gstreamer1-plugins-base
Requires:       gstreamer1-plugins-good
Requires:       hicolor-icon-theme
Requires:       libX11
Requires:       libX11-xcb

Recommends:     gstreamer1-plugins-ugly-free
Recommends:     gstreamer1-plugin-libav

%description
Soundscape Desktop displays your self-hosted Soundscape server in its own
window and scrobbles what you play from external desktop music players via
MPRIS.

%prep
%autosetup -n %{name}-%{version}
rm -rf ../cargo-vendor ../cargo-home
tar --zstd -xf %{SOURCE1} -C ..
mkdir -p ../cargo-home
cat > ../cargo-home/config.toml << EOF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "$(cd ../cargo-vendor && pwd)"
EOF

%build
unset CFLAGS CXXFLAGS LDFLAGS
export CARGO_HOME="$(cd ../cargo-home && pwd)"
export CARGO_NET_OFFLINE=true
export SOUNDSCAPE_VERSION=%{version}
cargo build -p soundscape-desktop -p soundscape-window --release --locked --offline

%install
install -Dm755 target/release/soundscape-desktop \
  %{buildroot}%{_bindir}/soundscape-desktop
install -Dm755 target/release/soundscape-window \
  %{buildroot}%{_bindir}/soundscape-window
install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.desktop \
  %{buildroot}%{_datadir}/applications/io.github.novakr12.SoundscapeDesktop.desktop
install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/io.github.novakr12.SoundscapeDesktop.metainfo.xml
install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.search-provider.ini \
  %{buildroot}%{_datadir}/gnome-shell/search-providers/io.github.novakr12.SoundscapeDesktop.search-provider.ini
install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.krunner.desktop \
  %{buildroot}%{_datadir}/krunner/dbusplugins/io.github.novakr12.SoundscapeDesktop.desktop
install -Dm644 icons/icon.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.novakr12.SoundscapeDesktop.svg
install -Dm644 icons/128x128.png \
  %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/io.github.novakr12.SoundscapeDesktop.png
install -Dm644 icons/128x128@2x.png \
  %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/io.github.novakr12.SoundscapeDesktop.png
install -Dm644 icons/icon.png \
  %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/io.github.novakr12.SoundscapeDesktop.png

%check
desktop-file-validate \
  %{buildroot}%{_datadir}/applications/io.github.novakr12.SoundscapeDesktop.desktop

%files
%license LICENSE
%doc README.md
%{_bindir}/soundscape-desktop
%{_bindir}/soundscape-window
%{_datadir}/applications/io.github.novakr12.SoundscapeDesktop.desktop
%{_datadir}/metainfo/io.github.novakr12.SoundscapeDesktop.metainfo.xml
%{_datadir}/gnome-shell/search-providers/io.github.novakr12.SoundscapeDesktop.search-provider.ini
%{_datadir}/krunner/dbusplugins/io.github.novakr12.SoundscapeDesktop.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.novakr12.SoundscapeDesktop.svg
%{_datadir}/icons/hicolor/128x128/apps/io.github.novakr12.SoundscapeDesktop.png
%{_datadir}/icons/hicolor/256x256/apps/io.github.novakr12.SoundscapeDesktop.png
%{_datadir}/icons/hicolor/512x512/apps/io.github.novakr12.SoundscapeDesktop.png

%changelog
* Sat Jan 02 2027 novakr12 <novakr12@users.noreply.github.com> - 0.17.27-1
- Fix per-user saved queues, Nix autostart paths, login-entry status, paused sleep timers, and DeaDBeeF scrobbling (0.17.27)

* Sat Jan 02 2027 novakr12 <novakr12@users.noreply.github.com> - 0.17.26-1
- Bug fixes and reliability improvements for window lifecycle, media controls, keyring sign-out, and updates (0.17.26)

* Sun Dec 27 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.25-1
- The now playing view shows what is transcoded, such as FLAC 1024 to Opus 160 kbps (0.17.25)

* Sat Dec 26 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.24-1
- The app opens on Ubuntu 24.04 and newer, where it used to close at startup (0.17.24)

* Fri Dec 25 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.23-1
- Switching songs fast no longer shows the wrong song or freezes the player (0.17.23)
- Seeking back at the end of a song stays in that song (0.17.23)
- The page shows the right song when the server is slow (0.17.23)

* Thu Dec 24 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.22-1
- The player waits when the server is away and goes on at the same place (0.17.22)
- Music keeps playing when you close the window (0.17.22)
- Plays that could not be sent yet are kept, also with both apps open (0.17.22)
- A locked keyring no longer signs you out (0.17.22)
- The page comes back by itself after a crash (0.17.22)
- Downloaded songs that were deleted are streamed again (0.17.22)

* Thu Dec 24 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.21-1
- Scroll smoothly with a touchpad, and with a mouse wheel on 60 Hz screens (0.17.21)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.20-1
- Make the icon sharper by removing its blurry glow (0.17.20)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.19-1
- Remove light specks from the corners of the icon (0.17.19)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.18-1
- Keep unsent plays with their account, and don't drop them after a server error (0.17.18)

* Tue Dec 22 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.17-1
- Recover the local media relay after a failed connection and stop resending listens when the scrobble queue can't be updated (0.17.17)

* Sun Dec 20 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.16-1
- Add debounced .desktop launcher icon syncing with Match album cover color and serialize launcher icon writes (0.17.16)

* Sat Dec 19 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.15-1
- Add live tray icon color syncing with Match album cover color, offline cache core module, saved EQ preset config, and shared dynamic accent handling (0.17.15)

* Sat Dec 19 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.14-1
- Unify Linux MPRIS & Windows SMTC media bridge in core, harden MP4 tag parsing, upgrade core to Rust 2024, and fix Windows clippy/stability audit issues (0.17.14)

* Tue Dec 15 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.13-1
- Fix crossfade triggering inside albums with featured/collab credits, shared album IDs, or local album folders (0.17.13)

* Sun Dec 13 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.12-1
- Hide window on close request, switch NVIDIA GSK_RENDERER to gl, and optimize large queues (0.17.12)

* Fri Dec 11 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.11-1
- Unlock high-refresh rendering, default NVIDIA GTK4 renderer to ngl, and refine smooth scrolling (0.17.11)

* Fri Dec 11 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.10-1
- Add Chromium-style smooth wheel scrolling, GTK 4.20 color scheme support, and automatic launcher icon sync (0.17.10)

* Thu Dec 10 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.9-1
- Switch Linux window backend to GTK 4 + WebKitGTK 6.0 and add packaging support (0.17.9)

* Thu Dec 10 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.8-1
- Initial Fedora COPR package for Soundscape Desktop
