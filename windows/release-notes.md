Windows preview release (`0.0.11`). Linux builds are on `0.17.6`; Windows runs as a pre-release line while Windows packaging and runtime polish mature.

- Fall back to Discord's local WebSocket RPC (`127.0.0.1:6463-6472`) when named-pipe IPC sockets are unavailable or restart
- Disconnect from Discord IPC when idle so Soundscape Desktop and Soundscape Native do not conflict in Discord Rich Presence, with faster 10s reconnect retries and `SOUNDSCAPE_DEBUG=1` diagnostics
- Dispatched `soundscape-native-ready` when the native bridge initializes so settings and player UI detect it reliably
- Added a "Check for updates" button and live update status in Settings → This app
- Fixed Discord Rich Presence by connecting to all active Discord IPC sockets simultaneously
- Separated Soundscape Native into its own standalone `native-v*` release pipeline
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
