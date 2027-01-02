%global debug_package %{nil}
%global _lto_cflags %{nil}

Name:           soundscape-native
Version:        0.1.34
Release:        1%{?dist}
Summary:        Low-RAM native desktop player for Soundscape

License:        AGPL-3.0-or-later
URL:            https://github.com/novakr12/soundscape-desktop
Source0:        %{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.zst

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  glib2-devel
BuildRequires:  gstreamer1-devel
BuildRequires:  desktop-file-utils
BuildRequires:  zstd

Requires:       gstreamer1
Requires:       gstreamer1-plugins-base
Requires:       gstreamer1-plugins-good
Requires:       hicolor-icon-theme
Requires:       libX11
Requires:       libX11-xcb
Requires:       libXcursor
Requires:       libXi
Requires:       libxkbcommon
Requires:       libxkbcommon-x11
Requires:       libwayland-client

Recommends:     gstreamer1-plugins-bad-free
Recommends:     gstreamer1-plugins-ugly-free
Recommends:     gstreamer1-plugin-libav

%description
Soundscape Native is a lightweight native Rust music player for your self-hosted
Soundscape and Navidrome library as well as local folders, rendered on the
GPU with iced without embedding a browser engine.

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
cargo build -p soundscape-native --release --locked --offline

%install
install -Dm755 target/release/soundscape-native \
  %{buildroot}%{_bindir}/soundscape-native
install -Dm644 flatpak/io.github.novakr12.SoundscapeNative.desktop \
  %{buildroot}%{_datadir}/applications/io.github.novakr12.SoundscapeNative.desktop
install -Dm644 flatpak/io.github.novakr12.SoundscapeNative.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/io.github.novakr12.SoundscapeNative.metainfo.xml
install -Dm644 icons/icon.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.novakr12.SoundscapeNative.svg
install -Dm644 icons/128x128.png \
  %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/io.github.novakr12.SoundscapeNative.png
install -Dm644 icons/128x128@2x.png \
  %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/io.github.novakr12.SoundscapeNative.png
install -Dm644 icons/icon.png \
  %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/io.github.novakr12.SoundscapeNative.png

%check
desktop-file-validate \
  %{buildroot}%{_datadir}/applications/io.github.novakr12.SoundscapeNative.desktop

%files
%license LICENSE
%doc README.md
%{_bindir}/soundscape-native
%{_datadir}/applications/io.github.novakr12.SoundscapeNative.desktop
%{_datadir}/metainfo/io.github.novakr12.SoundscapeNative.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.novakr12.SoundscapeNative.svg
%{_datadir}/icons/hicolor/128x128/apps/io.github.novakr12.SoundscapeNative.png
%{_datadir}/icons/hicolor/256x256/apps/io.github.novakr12.SoundscapeNative.png
%{_datadir}/icons/hicolor/512x512/apps/io.github.novakr12.SoundscapeNative.png

%changelog
* Sat Jan 02 2027 novakr12 <novakr12@users.noreply.github.com> - 0.1.34-1
- Fix per-user saved queues, shared scrobbling pauses, login-entry status, paused sleep timers, F11 in mini mode, and corrupt offline index recovery (0.1.34)

* Sat Jan 02 2027 novakr12 <novakr12@users.noreply.github.com> - 0.1.33-1
- Bug fixes and reliability improvements for playback handover, offline caching, media controls, and UI state (0.1.33)

* Sun Dec 27 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.32-1
- The now playing view shows what is transcoded, such as FLAC 1024 to Opus 160 kbps (0.1.32)

* Sat Dec 26 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.31-1
- Shuffle stays on when you play another album, playlist or list (0.1.31)

* Sat Dec 26 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.30-1
- The song, album, shuffle or radio you chose last is the one that plays, even when the server is slow (0.1.30)
- A download you remove while it finishes stays removed (0.1.30)
- Adding a song to a playlist no longer closes the list you opened for another song (0.1.30)
- Playing an album from search shows an error when the server fails (0.1.30)
- Your latest queue is always the one that comes back after a restart (0.1.30)
- Packages now list every window library the app needs, so it also starts on a minimal system (0.1.30)

* Fri Dec 25 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.28-1
- Switching songs fast no longer shows the wrong song or freezes the player (0.1.28)
- Seeking back at the end of a song stays in that song (0.1.28)

* Thu Dec 24 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.27-1
- The volume control stays visible at every window size (0.1.27)
- The player waits when the server is away and goes on at the same place (0.1.27)
- Removing songs from a playlist can no longer remove the wrong one (0.1.27)
- Local albums with guest artists stay together (0.1.27)
- Unfinished offline downloads can be finished with one click (0.1.27)
- Lists start at the top when you open another page (0.1.27)
- Dragging the waveform jumps once, when you let go (0.1.27)
- A locked keyring no longer signs you out (0.1.27)

* Thu Dec 24 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.26-1
- Scroll smoothly with a mouse wheel on 60 Hz screens (0.1.26)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.25-1
- Make the icon sharper by removing its blurry glow (0.1.25)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.24-1
- Fix a freeze when the sound server does not answer, and tidy up the now playing view and the icon (0.1.24)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.23-1
- Make the visualizer taller, keep unsent plays with their account, and fix playback, download and folder scan bugs (0.1.23)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.22-1
- Make the finder faster with many local songs, and save the queue only when it changed (0.1.22)

* Wed Dec 23 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.21-1
- Add smaller Opus streaming and downloads for slow internet, and stop a crash when setting up the equalizer (0.1.21)

* Tue Dec 22 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.20-1
- Add light animations, slide songs apart while dragging in the queue, and use less memory for covers and less CPU for the unfocused visualizer (0.1.20)

* Tue Dec 22 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.19-1
- Restart the last song after the queue ends, roll back failed hearts, recover the media relay, and stop resending listens (0.1.19)

* Mon Dec 21 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.18-1
- Pass track duration to /api/lyrics and re-fetch song page lyrics when Finder hydrates metadata (0.1.18)

* Sun Dec 20 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.17-1
- Sync .desktop launcher icon with Match album cover color, fix More by artist filtering, tighten artist matching across detail pages, and widen song Lyrics card (0.1.17)

* Sat Dec 19 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.16-1
- Add offline album/playlist caching, built-in and custom saved EQ presets, Save Queue as Playlist, tinted accent theme, album finder quick actions, live tray cover accent syncing, and flicker-free fast-skipping (0.1.16)

* Sat Dec 19 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.15-1
- Make album artist name clickable, prioritize albums in fuzzy finder, fix autostart toggle, mini-mode finder, fullscreen disconnect, Flatpak MPRIS talk-name, and SMTC deduplication (0.1.15)

* Tue Dec 15 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.14-1
- Add always-on-top Mini player mode, monochrome cover accent fallback, centered lyrics scroll & mid-song snap, album crossfade fix, and compact artist album cards (0.1.14)

* Tue Dec 15 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.13-1
- Deduplicate featured/multi-artist song variants and prefer Navidrome covers in Ctrl+P finder (0.1.13)

* Mon Dec 14 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.12-1
- Add "Match album cover color" option with smooth VSync crossfades (0.1.12)

* Sun Dec 13 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.11-1
- Add VSync animations, virtualize 5,000+ track lists, enlarge player bar UI, and prioritize matching artists in finder (0.1.11)

* Fri Dec 11 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.10-1
- Rank played, unplayed Navidrome library, and local tracks equally in fuzzy finder (0.1.10)

* Fri Dec 11 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.9-1
- Add automatic non-Flatpak launcher icon recoloring on accent change (0.1.9)

* Thu Dec 10 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.8-1
- Add Local Files playback, visualizer polish, and .deb/COPR/AUR packaging (0.1.8)

* Thu Dec 10 2026 novakr12 <novakr12@users.noreply.github.com> - 0.1.7-1
- Initial Fedora COPR package for Soundscape Native
