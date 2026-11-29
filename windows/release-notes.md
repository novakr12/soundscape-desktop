Windows preview release (`0.0.2`). Linux builds remain on `0.16.2`; Windows runs as a pre-release line while Windows packaging and runtime polish mature.

- Fixed a startup flash where an un-maximized white/black rectangle appeared briefly while WebView2 initialized, by creating the window hidden and revealing it once the page loads (showing maximized windows atomically via `SW_SHOWMAXIMIZED`)
- Native Windows WebView2 app window with custom dark/light backdrop matching and app-wide theme sync
- Floating desktop mini player window with cover art, seek bar, visualizer, and playback controls
- Native audio playback engine powered by bundled GStreamer (equalizer, replay gain/normalization, crossfade, and spectrum visualizer)
- System tray integration with scrobble status, today's play summary, love/skip actions, and external player toggles
- Windows SMTC integration for external player scrobbling/controls and Soundscape hardware media key handling
- Windows Credential Manager storage for server tokens, HKCU login autostart support, and native toast notifications
- Background self-updater with SHA-256 verification for Inno Setup installations
