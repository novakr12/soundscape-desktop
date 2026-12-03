mod client;
#[cfg(test)]
mod tests;
mod types;

pub use client::{
    fetch_album_by_name, fetch_cover_rgba, fetch_devices, fetch_finder, fetch_library, fetch_loved,
    fetch_lyrics, fetch_radio, fetch_waveform, leave_device, report_device, search_library,
    send_device_command, set_loved, take_device_commands, validate_connection,
};
pub use types::{
    ApiError, ApiTrack, FinderLibrarySong, FinderResponse, FinderSong, HandedTrack, LibraryItem,
    LibraryPage, LyricsState, RadioSeed, RemoteCommand, RemoteDevice, active_lyric_index,
    connect_page_url, navidrome_album_id_from_href, sort_album_api_tracks, sort_album_items,
};
#[cfg(test)]
pub use types::{DeviceSleep, DeviceState, FinderArtist};
