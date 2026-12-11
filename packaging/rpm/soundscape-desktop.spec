%global debug_package %{nil}
%global _lto_cflags %{nil}

Name:           soundscape-desktop
Version:        0.17.9
Release:        1%{?dist}
Summary:        Desktop app and scrobbler for your Soundscape server

License:        AGPL-3.0-or-later
URL:            https://github.com/novakr12/soundscape-desktop
Source0:        %{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.zst
Source2:        libmozjs-x86_64-unknown-linux-gnu.tar.gz

ExclusiveArch:  x86_64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  clang
BuildRequires:  cmake
BuildRequires:  m4
BuildRequires:  gperf
BuildRequires:  python3
BuildRequires:  pkgconf-pkg-config
BuildRequires:  dbus-devel
BuildRequires:  freetype-devel
BuildRequires:  fontconfig-devel
BuildRequires:  harfbuzz-devel
BuildRequires:  libunwind-devel
BuildRequires:  mesa-libEGL-devel
BuildRequires:  mesa-libGL-devel
BuildRequires:  mesa-libGLES-devel
BuildRequires:  wayland-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  libX11-devel
BuildRequires:  libxcb-devel
BuildRequires:  xz-devel
BuildRequires:  systemd-devel
BuildRequires:  gstreamer1-devel
BuildRequires:  gstreamer1-plugins-base-devel
BuildRequires:  gstreamer1-plugins-bad-free-devel
BuildRequires:  desktop-file-utils
BuildRequires:  zstd

Requires:       gstreamer1
Requires:       gstreamer1-plugins-base
Requires:       gstreamer1-plugins-good
Requires:       gstreamer1-plugins-bad-free
Requires:       hicolor-icon-theme
Requires:       fontconfig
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
export MOZJS_ARCHIVE=%{SOURCE2}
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
* Thu Dec 10 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.9-1
- Add .deb, COPR, AUR packaging support and core updates (0.17.9)

* Thu Dec 10 2026 novakr12 <novakr12@users.noreply.github.com> - 0.17.8-1
- Initial Fedora COPR package for Soundscape Desktop
