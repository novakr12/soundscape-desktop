use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct DiscordState {
    pub(super) enabled: bool,
    pub(super) app_id: Option<String>,
    pub(super) server: Option<Url>,
    pub(super) token: Option<String>,
    pub(super) playing: Option<DiscordPlaying>,
}

pub(super) fn spawn_discord_worker(discord: Arc<Mutex<DiscordState>>) {
    let wanted_state = discord.clone();
    let creds_state = discord.clone();
    soundscape_core::host::async_runtime::spawn(async move {
        soundscape_core::discord::run_with(
            move || {
                let guard = wanted_state.locked();
                guard
                    .app_id
                    .clone()
                    .filter(|id| guard.enabled && soundscape_core::discord::valid_app_id(id))
            },
            move || {
                let guard = creds_state.locked();
                Some((guard.server.clone()?, guard.token.clone()?))
            },
            move || discord.locked().playing.clone(),
        )
        .await;
    });
}

pub(super) fn to_discord_playing(preview: Option<&Preview>) -> Option<DiscordPlaying> {
    let preview = preview.filter(|p| p.playing && !p.loading)?;
    Some(DiscordPlaying {
        song: DiscordSong {
            title: preview.title.clone(),
            artist: preview.artist.clone(),
            album: preview.album.clone(),
        },
        position: Some(preview.position),
        length: preview.length,
        art: preview.cover.clone(),
    })
}
