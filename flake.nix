{
  description = "Soundscape Desktop & Native — desktop apps and MPRIS scrobbler for Soundscape";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f {
            pkgs = import nixpkgs { inherit system; };
          }
        );
      desktopCargo = builtins.fromTOML (builtins.readFile ./apps/desktop/Cargo.toml);
      nativeCargo = builtins.fromTOML (builtins.readFile ./apps/native/Cargo.toml);
    in
    {
      packages = forAllSystems (
        { pkgs }:
        let
          gstPlugins = with pkgs.gst_all_1; [
            gstreamer
            gst-plugins-base
            gst-plugins-good
            gst-plugins-bad
            gst-plugins-ugly
            gst-libav
          ];
          guiRuntimeLibs = with pkgs; [
            wayland
            libxkbcommon
            xorg.libX11
            xorg.libXcursor
            xorg.libXi
            xorg.libXrandr
            vulkan-loader
            libGL
            fontconfig
            glib
          ];
          gstPluginPath = pkgs.lib.makeSearchPathOutput "lib" "lib/gstreamer-1.0" gstPlugins;

          soundscape-desktop = pkgs.rustPlatform.buildRustPackage {
            pname = "soundscape-desktop";
            version = desktopCargo.package.version;
            src = self;

            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [
              "-p"
              "soundscape-desktop"
              "-p"
              "soundscape-window"
            ];
            doCheck = false;

            SOUNDSCAPE_VERSION = desktopCargo.package.version;

            nativeBuildInputs = with pkgs; [
              makeWrapper
              pkg-config
              wrapGAppsHook4
            ];

            buildInputs =
              with pkgs;
              [
                gtk4
                webkitgtk_6_0
                glib
              ]
              ++ guiRuntimeLibs
              ++ gstPlugins;

            dontWrapGApps = true;

            postInstall = ''
              install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.desktop \
                "$out/share/applications/io.github.novakr12.SoundscapeDesktop.desktop"
              install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.metainfo.xml \
                "$out/share/metainfo/io.github.novakr12.SoundscapeDesktop.metainfo.xml"
              install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.search-provider.ini \
                "$out/share/gnome-shell/search-providers/io.github.novakr12.SoundscapeDesktop.search-provider.ini"
              install -Dm644 flatpak/io.github.novakr12.SoundscapeDesktop.krunner.desktop \
                "$out/share/krunner/dbusplugins/io.github.novakr12.SoundscapeDesktop.desktop"
              install -Dm644 icons/icon.svg \
                "$out/share/icons/hicolor/scalable/apps/io.github.novakr12.SoundscapeDesktop.svg"
              install -Dm644 icons/128x128.png \
                "$out/share/icons/hicolor/128x128/apps/io.github.novakr12.SoundscapeDesktop.png"
              install -Dm644 icons/128x128@2x.png \
                "$out/share/icons/hicolor/256x256/apps/io.github.novakr12.SoundscapeDesktop.png"
              install -Dm644 icons/icon.png \
                "$out/share/icons/hicolor/512x512/apps/io.github.novakr12.SoundscapeDesktop.png"
              install -Dm644 LICENSE "$out/share/licenses/soundscape-desktop/LICENSE"
            '';

            postFixup = ''
              wrapProgram "$out/bin/soundscape-desktop" \
                "''${gappsWrapperArgs[@]}" \
                --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath guiRuntimeLibs}" \
                --prefix GST_PLUGIN_SYSTEM_PATH_1_0 : "${gstPluginPath}"
              wrapProgram "$out/bin/soundscape-window" \
                "''${gappsWrapperArgs[@]}" \
                --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath guiRuntimeLibs}" \
                --prefix GST_PLUGIN_SYSTEM_PATH_1_0 : "${gstPluginPath}"
            '';

            meta = with pkgs.lib; {
              description = "Desktop app and MPRIS scrobbler for your Soundscape server";
              homepage = "https://github.com/novakr12/soundscape-desktop";
              license = licenses.agpl3Plus;
              platforms = platforms.linux;
              mainProgram = "soundscape-desktop";
            };
          };

          soundscape-native = pkgs.rustPlatform.buildRustPackage {
            pname = "soundscape-native";
            version = nativeCargo.package.version;
            src = self;

            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [
              "-p"
              "soundscape-native"
            ];
            doCheck = false;

            SOUNDSCAPE_VERSION = nativeCargo.package.version;

            nativeBuildInputs = with pkgs; [
              makeWrapper
              pkg-config
            ];

            buildInputs = guiRuntimeLibs ++ gstPlugins;

            postInstall = ''
              install -Dm644 flatpak/io.github.novakr12.SoundscapeNative.desktop \
                "$out/share/applications/io.github.novakr12.SoundscapeNative.desktop"
              install -Dm644 flatpak/io.github.novakr12.SoundscapeNative.metainfo.xml \
                "$out/share/metainfo/io.github.novakr12.SoundscapeNative.metainfo.xml"
              install -Dm644 icons/icon.svg \
                "$out/share/icons/hicolor/scalable/apps/io.github.novakr12.SoundscapeNative.svg"
              install -Dm644 icons/128x128.png \
                "$out/share/icons/hicolor/128x128/apps/io.github.novakr12.SoundscapeNative.png"
              install -Dm644 icons/128x128@2x.png \
                "$out/share/icons/hicolor/256x256/apps/io.github.novakr12.SoundscapeNative.png"
              install -Dm644 icons/icon.png \
                "$out/share/icons/hicolor/512x512/apps/io.github.novakr12.SoundscapeNative.png"
              install -Dm644 LICENSE "$out/share/licenses/soundscape-native/LICENSE"
            '';

            postFixup = ''
              wrapProgram "$out/bin/soundscape-native" \
                --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath guiRuntimeLibs}" \
                --prefix GST_PLUGIN_SYSTEM_PATH_1_0 : "${gstPluginPath}"
            '';

            meta = with pkgs.lib; {
              description = "Low-RAM native desktop player for Soundscape";
              homepage = "https://github.com/novakr12/soundscape-desktop";
              license = licenses.agpl3Plus;
              platforms = platforms.linux;
              mainProgram = "soundscape-native";
            };
          };
        in
        {
          inherit soundscape-desktop soundscape-native;
          default = soundscape-desktop;
        }
      );

      apps = forAllSystems (
        { pkgs }:
        {
          default = {
            type = "app";
            program = "${self.packages.${pkgs.stdenv.hostPlatform.system}.soundscape-desktop}/bin/soundscape-desktop";
          };
          soundscape-native = {
            type = "app";
            program = "${self.packages.${pkgs.stdenv.hostPlatform.system}.soundscape-native}/bin/soundscape-native";
          };
        }
      );

      devShells = forAllSystems (
        { pkgs }:
        {
          default = pkgs.mkShell {
            inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.soundscape-desktop ];
            packages = with pkgs; [
              cargo
              rustc
              rustfmt
              clippy
            ];
          };
        }
      );
    };
}
