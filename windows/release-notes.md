Windows preview release (`0.0.7`). Linux builds are on `0.17.2`; Windows runs as a pre-release line while Windows packaging and runtime polish mature.

- Persisted native visualizer style, bounciness, bar count, and mute state across restarts, and sped up remote playback sync with live SSE updates
- Embedded the Soundscape icon in `soundscape-native.exe` and added Start Menu and Desktop shortcuts for Soundscape Native
- Bundled the lightweight native player (`soundscape-native.exe`) alongside the web window shell
- Added queue drag-and-drop reordering, Clear queue, whole-album queuing, and song/artist radio with optional autoplay
- Upgraded the native audio visualizer to 512 frequency bands with spectral contrast separation and transient punch for a bouncier response
- Fixed a white flash when closing or quitting by hiding the window before hiding or tearing down WebView2
- Restored WebView2 autoplay policy and Edge mini-menu suppression alongside hardware media key disabling
- Synced the mini player titlebar with the app's dark/light theme and preloaded fonts before showing it
- Native Windows WebView2 app window with custom dark/light backdrop matching and app-wide theme sync
- Floating desktop mini player window with cover art, seek bar, visualizer, and playback controls
- Native audio playback engine powered by bundled GStreamer (equalizer, replay gain/normalization, crossfade, and spectrum visualizer)
- System tray integration with scrobble status, today's play summary, love/skip actions, and external player toggles
- Windows SMTC integration for external player scrobbling/controls and Soundscape hardware media key handling
- Windows Credential Manager storage for server tokens, HKCU login autostart support, and native toast notifications
- Background self-updater with SHA-256 verification for Inno Setup installations
