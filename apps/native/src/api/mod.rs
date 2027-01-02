mod client;
#[cfg(test)]
mod tests;
mod types;

#[cfg(test)]
pub use client::track_waveform;
pub use client::{
    QueuePlaylistSaved, add_song_to_playlist, create_playlist, create_playlist_with_song,
    fetch_album_by_name, fetch_artist_by_name, fetch_cover_rgba, fetch_devices, fetch_finder,
    fetch_library, fetch_loved, fetch_lyrics, fetch_playlist_summaries, fetch_radio,
    fetch_track_waveform, leave_device, load_local_cover_rgba, parse_lrc_lyrics,
    remove_song_from_playlist, report_device, save_queue_playlist, search_library,
    send_device_command, set_loved, take_device_commands, validate_connection,
};
pub use types::{
    ApiError, ApiTrack, FinderArtist, FinderLibrarySong, FinderResponse, FinderSong, HandedTrack,
    LibraryItem, LibraryPage, LyricLine, Lyrics, LyricsState, PlaylistSummary, RadioSeed,
    RemoteCommand, RemoteDevice, active_lyric_index, connect_page_url,
    navidrome_album_id_from_href, sort_album_api_tracks, sort_album_items,
};
#[cfg(test)]
pub use types::{DeviceSleep, DeviceState, FinderAlbum};
