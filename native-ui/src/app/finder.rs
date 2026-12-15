use crate::api::{self, ApiError, FinderResponse, LibraryItem, LibraryPage};
use crate::app::{App, FinderAction, Message, SHUFFLE_NODE, Screen};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{
    Column, button, column, container, opaque, row, scrollable, space, stack, text, text_input,
};
use iced::{Alignment, Element, Fill, Padding, Task};
use soundscape_core::native::Track;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const FINDER_DEBOUNCE_MS: u64 = 100;
const MAX_FINDER_LIBRARY_ITEMS: usize = 12;

#[derive(Debug, Clone)]
pub enum FinderEntryKind {
    Page {
        target: Screen,
        icon: Icon,
    },
    Song(Track),
    Artist {
        name: String,
        cover: Option<String>,
    },
    Album {
        artist: String,
        title: String,
        cover: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct FinderEntry {
    pub title: String,
    pub detail: String,
    pub kind_label: &'static str,
    pub cover: Option<String>,
    pub kind: FinderEntryKind,
}

impl App {
    pub(super) fn rebuild_finder_items(&mut self) {
        self.finder.items = build_finder_items(
            &self.finder.query,
            &self.finder.results,
            &self.finder.library,
            &self.nav.sidebar_playlists,
            &self.local.tracks,
        );
    }

    pub(super) fn on_finder_input_changed(&mut self, value: String) -> Task<Message> {
        self.finder.query = value.clone();
        self.finder.open = true;
        self.finder.active = 0;
        self.finder.debounce_task = None;
        self.finder.search_task = None;
        let trimmed = value.trim().to_string();
        if trimmed.chars().count() < 2 {
            self.finder.loading = false;
            self.finder.error = None;
            self.finder.results = FinderResponse::default();
            self.finder.library.clear();
            self.rebuild_finder_items();
            return Task::none();
        }
        self.finder.loading = true;
        self.finder.error = None;
        self.rebuild_finder_items();
        let delayed = trimmed.clone();
        let (task, handle) = Task::perform(
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(FINDER_DEBOUNCE_MS)).await;
                delayed
            },
            Message::FinderSearchRun,
        )
        .abortable();
        self.finder.debounce_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn on_finder_search_run(&mut self, query: String) -> Task<Message> {
        if self.finder.query.trim() != query {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.finder.loading = true;
        let core_server = server_url.clone();
        let core_tok = tok.clone();
        let core_query = query.clone();
        let core_msg_query = query.clone();
        let core_task = Task::perform(
            async move { api::fetch_finder(&core_server, &core_tok, &core_query).await },
            move |res| Message::FinderLoaded(core_msg_query.clone(), res),
        );

        let lib_query = query.clone();
        let lib_task = Task::perform(
            async move { api::search_library(&server_url, &tok, &lib_query).await },
            move |res| Message::FinderLibraryLoaded(query.clone(), res),
        );

        let (task, handle) = Task::batch([core_task, lib_task]).abortable();
        self.finder.search_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn on_finder_loaded(
        &mut self,
        query: String,
        result: Result<FinderResponse, ApiError>,
    ) -> Task<Message> {
        if self.finder.query.trim() != query {
            return Task::none();
        }
        self.finder.loading = false;
        match result {
            Ok(finder) => {
                self.signed_out = false;
                self.finder.error = None;
                self.finder.active = 0;
                self.finder.results = finder;
                self.rebuild_finder_items();
                return self.fetch_missing_finder_covers();
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.finder.error = Some(err.message().to_string());
            }
        }
        Task::none()
    }

    pub(super) fn on_finder_library_loaded(
        &mut self,
        query: String,
        result: Result<LibraryPage, ApiError>,
    ) -> Task<Message> {
        if self.finder.query.trim() != query {
            return Task::none();
        }
        if let Ok(lib) = result {
            self.finder.library = lib
                .items
                .into_iter()
                .filter_map(|item| match item {
                    LibraryItem::Song { track } => Some(track.into_native()),
                    LibraryItem::Folder { .. } => None,
                })
                .take(MAX_FINDER_LIBRARY_ITEMS)
                .collect();
            self.rebuild_finder_items();
            if self.finder.items.is_empty() {
                self.finder.active = 0;
            } else {
                self.finder.active = self.finder.active.min(self.finder.items.len() - 1);
            }
            return self.fetch_missing_finder_covers();
        }
        Task::none()
    }

    pub(super) fn reset_finder(&mut self) {
        self.finder.open = false;
        self.finder.query.clear();
        self.finder.loading = false;
        self.finder.error = None;
        self.finder.results = FinderResponse::default();
        self.finder.library.clear();
        self.finder.items.clear();
        self.finder.active = 0;
        self.finder.debounce_task = None;
        self.finder.search_task = None;
    }

    pub(super) fn activate_finder_entry(
        &mut self,
        index: usize,
        action: FinderAction,
    ) -> Task<Message> {
        let Some(entry) = self.finder.items.get(index).cloned() else {
            return Task::none();
        };
        match entry.kind {
            FinderEntryKind::Page {
                target: Screen::Library(node),
                ..
            } => self.update(Message::LoadNode(node)),
            FinderEntryKind::Page { target, .. } => {
                self.reset_finder();
                self.navigate_to(target, true)
            }
            FinderEntryKind::Artist { name, cover } => {
                self.reset_finder();
                self.update(Message::OpenArtist { name, cover })
            }
            FinderEntryKind::Album {
                artist,
                title,
                cover,
            } => {
                self.reset_finder();
                self.update(Message::OpenAlbum {
                    artist,
                    title,
                    cover,
                })
            }
            FinderEntryKind::Song(track) => {
                self.reset_finder();
                match action {
                    FinderAction::Play => self.update(Message::PlayTracks(Arc::from([track]), 0)),
                    FinderAction::PlayNext => self.update(Message::EnqueueTrack(track, true)),
                    FinderAction::QueueAdd => self.update(Message::EnqueueTrack(track, false)),
                    FinderAction::Open => self.update(Message::OpenSong(track)),
                }
            }
        }
    }

    pub(super) fn view_finder_modal(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let fg = theme.palette().text;
        let dialog_width = (self.window.width - 32.0).clamp(320.0, 608.0);
        let results_max_h = (self.window.height - 210.0).clamp(180.0, 400.0);
        let top_pad = (self.window.height * 0.10).clamp(32.0, 88.0);

        let head = row![
            icons::icon(Icon::Search, 15.0, muted),
            text_input("Find songs, artists, albums, or pages…", &self.finder.query)
                .id(Self::finder_input_id())
                .on_input(Message::FinderInputChanged)
                .style(theme::finder_input)
                .size(15)
                .padding([6, 4])
                .width(Fill),
            button(icons::icon(Icon::Close, 15.0, muted))
                .style(theme::icon_button)
                .padding([5, 6])
                .on_press(Message::CloseFinder),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let head_box = container(head).padding([10, 14]).width(Fill);
        let head_rule = container(space().height(1))
            .width(Fill)
            .style(theme::hairline);

        let items = &self.finder.items;
        let active_idx = if items.is_empty() {
            0
        } else {
            self.finder.active.min(items.len() - 1)
        };

        let mut list = Column::new().spacing(2);
        if self.finder.loading {
            list = list.push(container(text("Searching…").size(13).color(muted)).padding([10, 12]));
        }
        if let Some(error) = &self.finder.error {
            let mut err_row = row![
                text(error)
                    .size(13)
                    .color(theme.palette().danger)
                    .width(Fill)
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if self.signed_out {
                err_row = err_row.push(
                    button(text("Sign in again").size(12))
                        .padding([6, 12])
                        .on_press(Message::SignInAgain),
                );
            }
            list = list.push(container(err_row).padding([10, 12]));
        }

        if items.is_empty() && !self.finder.loading && self.finder.error.is_none() {
            list = list.push(
                container(
                    text("No matching songs, artists, albums, or pages.")
                        .size(13)
                        .color(muted),
                )
                .padding([16, 12]),
            );
        } else {
            for (index, item) in items.iter().enumerate() {
                let is_active = index == active_idx;
                let leading: Element<'_, Message> = match &item.kind {
                    FinderEntryKind::Page { icon, .. } => container(icons::icon(
                        *icon,
                        16.0,
                        if is_active { accent } else { muted },
                    ))
                    .width(40)
                    .height(40)
                    .center_x(40)
                    .center_y(40)
                    .style(theme::finder_page_badge)
                    .into(),
                    _ => self.cover_thumb(item.cover.as_deref(), 40.0),
                };

                let mut text_col = column![
                    one_line(item.title.clone())
                        .size(14)
                        .font(theme::BOLD_FONT)
                        .color(fg),
                ]
                .spacing(2)
                .width(Fill);
                if !item.detail.is_empty() {
                    text_col = text_col.push(one_line(item.detail.clone()).size(12).color(muted));
                }

                let main_row = row![
                    leading,
                    text_col,
                    text(item.kind_label)
                        .size(11)
                        .color(if is_active { accent } else { muted }),
                ]
                .spacing(12)
                .align_y(Alignment::Center);

                let main_btn = button(main_row)
                    .width(Fill)
                    .padding([7, 8])
                    .style(theme::finder_row_button(is_active))
                    .on_press(Message::FinderRowAction {
                        index,
                        action: FinderAction::Open,
                    });

                let row_elem: Element<'_, Message> =
                    if matches!(item.kind, FinderEntryKind::Song(_)) {
                        row![
                            main_btn,
                            button(icons::icon(Icon::Play, 13.0, fg))
                                .style(theme::icon_button)
                                .padding([6, 7])
                                .on_press(Message::FinderRowAction {
                                    index,
                                    action: FinderAction::Play,
                                }),
                            button(icons::icon(Icon::PlayNext, 15.0, muted))
                                .style(theme::icon_button)
                                .padding([6, 7])
                                .on_press(Message::FinderRowAction {
                                    index,
                                    action: FinderAction::PlayNext,
                                }),
                            button(icons::icon(Icon::QueueAdd, 15.0, muted))
                                .style(theme::icon_button)
                                .padding([6, 7])
                                .on_press(Message::FinderRowAction {
                                    index,
                                    action: FinderAction::QueueAdd,
                                }),
                        ]
                        .spacing(2)
                        .align_y(Alignment::Center)
                        .into()
                    } else {
                        main_btn.into()
                    };

                list = list.push(row_elem);
            }
        }

        let results = container(smooth_scroll(
            scrollable(list)
                .id(Self::finder_scroll_id())
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::default().spacing(6),
                ))
                .height(iced::Length::Shrink),
        ))
        .width(Fill)
        .max_height(results_max_h)
        .padding([6, 6]);

        let help_rule = container(space().height(1))
            .width(Fill)
            .style(theme::hairline);
        let help = container(
            text("↑↓ navigate · Enter open · Shift+Enter play · Alt+Enter next · Esc close")
                .size(11)
                .color(muted),
        )
        .padding([8, 14])
        .width(Fill);

        let dialog = opaque(
            container(column![head_box, head_rule, results, help_rule, help].width(Fill))
                .width(dialog_width)
                .style(theme::finder_dialog),
        );

        let backdrop = button(space().width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .padding(0)
            .style(theme::finder_backdrop)
            .on_press(Message::CloseFinder);

        let dialog_layer = container(dialog)
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .padding(Padding {
                top: top_pad,
                right: 16.0,
                bottom: 24.0,
                left: 16.0,
            });

        stack![backdrop, dialog_layer]
            .width(Fill)
            .height(Fill)
            .into()
    }
}

const FINDER_PAGES: [(&str, &str, &str, Icon); 10] = [
    ("Recent", "library albums added", "albums:added", Icon::Home),
    (
        "Most played",
        "library albums top",
        "albums:played",
        Icon::Home,
    ),
    (
        "All albums",
        "library albums browse",
        "albums:album",
        Icon::Home,
    ),
    ("Playlists", "library", "playlists", Icon::Queue),
    ("Shuffle", "library random", SHUFFLE_NODE, Icon::Shuffle),
    (
        "Now Playing",
        "theater lyrics player",
        "@theater",
        Icon::Expand,
    ),
    ("Queue", "up next songs", "@queue", Icon::Queue),
    (
        "Local Files",
        "local folders files offline music",
        "@local",
        Icon::Queue,
    ),
    (
        "Devices",
        "connect transfer remote",
        "@devices",
        Icon::Devices,
    ),
    (
        "Settings",
        "preferences equalizer visualizer theme",
        "@settings",
        Icon::Search,
    ),
];

pub(super) fn page_screen_for_key(key: &str) -> Screen {
    match key {
        "@theater" => Screen::Theater,
        "@queue" => Screen::Queue,
        "@local" => Screen::LocalFiles,
        "@devices" => Screen::Devices,
        "@settings" => Screen::Settings,
        node => Screen::Library(node.to_string()),
    }
}

pub fn fuzzy_score(query: &str, text: &str) -> Option<f32> {
    let wanted: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let target: Vec<char> = text.to_lowercase().chars().collect();
    if wanted.is_empty() {
        return Some(0.0);
    }
    let mut score = 0.0_f32;
    let mut from = 0_usize;
    let mut streak = 0_usize;
    let mut first: Option<usize> = None;

    for ch in &wanted {
        let rel = target[from..].iter().position(|c| c == ch)?;
        let found = from + rel;
        if first.is_none() {
            first = Some(found);
        }
        streak = if found == from && from > 0 {
            streak + 1
        } else {
            0
        };
        let starts_word = found == 0
            || matches!(
                target[found - 1],
                ' ' | '-' | '–' | '—' | '·' | '/' | '&' | ',' | '.' | '(' | ')'
            );
        score += 1.0 + (streak as f32) * 2.0 + if starts_word { 3.0 } else { 0.0 };
        from = found + 1;
    }

    let first_idx = first.unwrap_or(0) as f32;
    let extra_len = target.len().saturating_sub(wanted.len()) as f32;
    Some(score - first_idx * 0.25 - extra_len * 0.02)
}

pub(in crate::app) fn normalize_finder_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in text.to_lowercase().chars() {
        let mapped = match ch {
            '‘' | '’' | '`' => '\'',
            '‐' | '‑' | '–' | '—' => '-',
            _ => ch,
        };
        if mapped.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(mapped);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub(in crate::app) fn strip_finder_punct(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in normalize_finder_text(text).chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            last_space = false;
        } else if ch.is_whitespace() && !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn tokenize_finder(text: &str) -> Vec<String> {
    normalize_finder_text(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn all_tokens_match(query_tokens: &[String], target_tokens: &[String]) -> (bool, bool) {
    if query_tokens.is_empty() {
        return (false, false);
    }
    let exact = query_tokens
        .iter()
        .all(|qt| target_tokens.iter().any(|tt| tt == qt));
    if exact {
        return (true, true);
    }
    let prefix = query_tokens
        .iter()
        .all(|qt| target_tokens.iter().any(|tt| tt.starts_with(qt)));
    (false, prefix)
}

fn squash_fuzzy(score: Option<f32>) -> f32 {
    match score {
        Some(s) if s > 0.0 => (10.0 * s) / (s + 20.0),
        _ => 0.0,
    }
}

fn is_credit_label(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    [
        "feat.",
        "feat ",
        "ft.",
        "ft ",
        "featuring ",
        "with ",
        "prod.",
        "produced by ",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn is_same_recording_label(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    if lower == "edit" {
        return true;
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let is_year = |w: &str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit());
    let mut slice = words.as_slice();
    if let Some(first) = slice.first()
        && is_year(first)
    {
        slice = &slice[1..];
    }
    if let Some(first) = slice.first()
        && matches!(*first, "digital" | "digitally")
    {
        slice = &slice[1..];
    }
    if let Some(first) = slice.first()
        && matches!(*first, "remaster" | "remastered")
    {
        let mut rest = &slice[1..];
        if let Some(next) = rest.first()
            && is_year(next)
        {
            rest = &rest[1..];
        }
        return rest.is_empty() || rest == ["version"];
    }
    match words.as_slice() {
        [kind] => matches!(
            *kind,
            "radio"
                | "single"
                | "album"
                | "original"
                | "short"
                | "clean"
                | "explicit"
                | "dirty"
                | "mono"
                | "stereo"
        ),
        [kind, suffix] => {
            matches!(
                *kind,
                "radio"
                    | "single"
                    | "album"
                    | "original"
                    | "short"
                    | "clean"
                    | "explicit"
                    | "dirty"
                    | "mono"
                    | "stereo"
            ) && matches!(*suffix, "edit" | "version" | "mix")
        }
        _ => false,
    }
}

fn strip_credit_markers(text: &str) -> String {
    let mut without_brackets = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open_idx) = rest.find(['(', '[']) {
        let close_char = if rest.as_bytes()[open_idx] == b'(' {
            ')'
        } else {
            ']'
        };
        let after_open = &rest[open_idx + 1..];
        if let Some(close_rel) = after_open.find(close_char) {
            let inner = &after_open[..close_rel];
            if is_credit_label(inner) {
                without_brackets.push_str(rest[..open_idx].trim_end());
                rest = &after_open[close_rel + 1..];
                if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                    without_brackets.push(' ');
                }
                continue;
            }
        }
        without_brackets.push_str(&rest[..open_idx + 1]);
        rest = after_open;
    }
    without_brackets.push_str(rest);

    let lower = without_brackets.to_lowercase();
    let bytes = lower.as_bytes();
    let mut cut_at = None;
    for i in 1..bytes.len() {
        if !matches!(bytes[i - 1], b' ' | b'\t' | b',' | b';' | b':' | b'-') {
            continue;
        }
        let tail = &lower[i..];
        let matched_kw = [
            "feat.",
            "feat ",
            "ft.",
            "ft ",
            "featuring ",
            "prod.",
            "produced by ",
        ]
        .iter()
        .any(|kw| tail.starts_with(kw));
        if matched_kw {
            let mut start = i;
            while start > 0 && matches!(bytes[start - 1], b' ' | b'\t' | b',' | b';' | b':' | b'-')
            {
                start -= 1;
            }
            cut_at = Some(start);
            break;
        }
    }
    let result = match cut_at {
        Some(idx) if idx > 0 => without_brackets[..idx].trim(),
        _ => without_brackets.trim(),
    };
    if result.is_empty() {
        text.trim().to_string()
    } else {
        result.to_string()
    }
}

fn without_trailing_labels(title: &str) -> String {
    let mut current = title.to_string();
    loop {
        let trimmed = current.trim_end();
        let next = if trimmed.ends_with(')') || trimmed.ends_with(']') {
            let open = if trimmed.ends_with(')') { '(' } else { '[' };
            trimmed.rfind(open).and_then(|start| {
                let inner = &trimmed[start + 1..trimmed.len() - 1];
                (is_same_recording_label(inner) || is_credit_label(inner))
                    .then(|| trimmed[..start].to_string())
            })
        } else {
            trimmed.rfind(" - ").and_then(|dash| {
                let label = &trimmed[dash + 3..];
                (!label.contains('-') && (is_same_recording_label(label) || is_credit_label(label)))
                    .then(|| trimmed[..dash].to_string())
            })
        };
        let Some(updated) = next else {
            return current;
        };
        current = updated;
    }
}

fn clean_title_key(title: &str) -> String {
    let trimmed = title.trim();
    let step1 = without_trailing_labels(trimmed);
    let step2 = strip_credit_markers(&step1);
    let step3 = without_trailing_labels(&step2);
    let cleaned = step3.trim();
    let effective = if cleaned.is_empty() { trimmed } else { cleaned };
    strip_finder_punct(effective)
}

fn primary_artist_key(artist: &str) -> String {
    let clean = strip_credit_markers(artist);
    let lower = clean.to_lowercase();
    let bytes = lower.as_bytes();
    let mut split_at = clean.len();
    for (idx, ch) in clean.char_indices() {
        if matches!(ch, ',' | '&' | ';' | '/' | '•' | '·' | '×') {
            split_at = idx;
            break;
        }
        if (ch == 'x' || ch == 'X') && idx > 0 {
            let prev_space = bytes[idx - 1].is_ascii_whitespace();
            let next_space = bytes
                .get(idx + ch.len_utf8())
                .is_some_and(u8::is_ascii_whitespace);
            if prev_space && next_space {
                split_at = idx;
                break;
            }
        }
    }
    let primary = clean[..split_at].trim();
    let effective = if primary.is_empty() {
        artist.trim()
    } else {
        primary
    };
    strip_finder_punct(effective)
}

fn is_primary_artist_only(artist: &str) -> bool {
    strip_finder_punct(artist) == primary_artist_key(artist)
}

fn canonical_track_key(artist: &str, title: &str) -> Option<(String, String)> {
    let primary = primary_artist_key(artist);
    let title = clean_title_key(title);
    (!primary.is_empty() && !title.is_empty()).then_some((primary, title))
}

fn is_local_cover(cover: Option<&str>) -> bool {
    cover.is_some_and(|c| c.starts_with("/api/"))
}

fn pick_preferred_cover(primary: Option<String>, secondary: Option<String>) -> Option<String> {
    if is_local_cover(primary.as_deref()) {
        primary
    } else if is_local_cover(secondary.as_deref()) {
        secondary
    } else {
        primary.or(secondary)
    }
}

pub fn score_finder_track(query: &str, title: &str, artist: &str) -> f32 {
    let q_norm = normalize_finder_text(query);
    if q_norm.is_empty() {
        return 0.0;
    }
    let q_strip = strip_finder_punct(query);
    let q_tokens = tokenize_finder(query);

    let title_norm = normalize_finder_text(title);
    let title_strip = strip_finder_punct(title);
    let artist_title_raw = format!("{artist} {title}");
    let title_artist_raw = format!("{title} {artist}");
    let artist_title_norm = normalize_finder_text(&artist_title_raw);
    let title_artist_norm = normalize_finder_text(&title_artist_raw);
    let artist_title_strip = strip_finder_punct(&artist_title_raw);
    let title_artist_strip = strip_finder_punct(&title_artist_raw);

    let tier = if title_norm == q_norm {
        1000.0
    } else if !q_strip.is_empty() && title_strip == q_strip {
        800.0
    } else if artist_title_norm == q_norm
        || title_artist_norm == q_norm
        || (!q_strip.is_empty() && (artist_title_strip == q_strip || title_artist_strip == q_strip))
    {
        700.0
    } else if title_norm.starts_with(&q_norm)
        || (!q_strip.is_empty() && title_strip.starts_with(&q_strip))
    {
        500.0
    } else if title_norm.contains(&q_norm)
        || (!q_strip.is_empty() && title_strip.contains(&q_strip))
    {
        350.0
    } else {
        let title_tokens = tokenize_finder(title);
        let (title_exact, title_prefix) = all_tokens_match(&q_tokens, &title_tokens);
        if title_exact {
            300.0
        } else if title_prefix {
            200.0
        } else {
            let mut combined_tokens = title_tokens;
            combined_tokens.extend(tokenize_finder(artist));
            let (both_exact, both_prefix) = all_tokens_match(&q_tokens, &combined_tokens);
            if both_exact {
                180.0
            } else if both_prefix {
                120.0
            } else {
                0.0
            }
        }
    };

    let length_penalty = ((title_norm.chars().count() as f32) * 0.04).min(5.0);
    tier + squash_fuzzy(fuzzy_score(query, title))
        + 0.25 * squash_fuzzy(fuzzy_score(query, &artist_title_raw))
        - length_penalty
}

pub fn score_finder_artist(query: &str, name: &str) -> f32 {
    let q_norm = normalize_finder_text(query);
    let name_norm = normalize_finder_text(name);
    if q_norm.is_empty() || name_norm.is_empty() {
        return 0.0;
    }
    let q_strip = strip_finder_punct(query);
    let name_strip = strip_finder_punct(name);
    let q_tokens = tokenize_finder(query);

    let tier = if name_norm == q_norm {
        1000.0
    } else if !q_strip.is_empty() && name_strip == q_strip {
        800.0
    } else if name_norm.starts_with(&q_norm)
        || (!q_strip.is_empty() && name_strip.starts_with(&q_strip))
    {
        500.0
    } else if name_norm.contains(&q_norm) || (!q_strip.is_empty() && name_strip.contains(&q_strip))
    {
        350.0
    } else {
        let name_tokens = tokenize_finder(name);
        let (exact, prefix) = all_tokens_match(&q_tokens, &name_tokens);
        if exact {
            300.0
        } else if prefix {
            200.0
        } else if fuzzy_score(query, name).is_some() {
            100.0
        } else {
            0.0
        }
    };

    if tier == 0.0 {
        return 0.0;
    }
    let length_penalty = ((name_norm.chars().count() as f32) * 0.04).min(5.0);
    tier + squash_fuzzy(fuzzy_score(query, name)) - length_penalty
}

pub fn build_finder_items(
    query: &str,
    results: &FinderResponse,
    library: &[Track],
    playlists: &[(String, String)],
    local_tracks: &[soundscape_core::native::LocalTrack],
) -> Vec<FinderEntry> {
    const PAGES_SHOWN: usize = 4;
    const KEYWORD_FROM: usize = 3;

    let wanted = query.trim();
    if wanted.is_empty() {
        return FINDER_PAGES
            .into_iter()
            .map(|(label, _, target_key, icon)| FinderEntry {
                title: label.to_string(),
                detail: String::new(),
                kind_label: "Page",
                cover: None,
                kind: FinderEntryKind::Page {
                    target: page_screen_for_key(target_key),
                    icon,
                },
            })
            .collect();
    }

    let wanted_lower = wanted.to_lowercase();
    let mut scored_pages: Vec<(f32, FinderEntry)> = Vec::new();
    let mut matched_keys: HashSet<String> = HashSet::new();

    for (label, _, target_key, icon) in FINDER_PAGES {
        if let Some(score) = fuzzy_score(wanted, label) {
            matched_keys.insert(target_key.to_string());
            scored_pages.push((
                score,
                FinderEntry {
                    title: label.to_string(),
                    detail: String::new(),
                    kind_label: "Page",
                    cover: None,
                    kind: FinderEntryKind::Page {
                        target: page_screen_for_key(target_key),
                        icon,
                    },
                },
            ));
        }
    }

    for (node, name) in playlists {
        if let Some(score) = fuzzy_score(wanted, name) {
            matched_keys.insert(node.clone());
            scored_pages.push((
                score,
                FinderEntry {
                    title: name.clone(),
                    detail: "Playlist".into(),
                    kind_label: "Page",
                    cover: None,
                    kind: FinderEntryKind::Page {
                        target: Screen::Library(node.clone()),
                        icon: Icon::Queue,
                    },
                },
            ));
        }
    }

    scored_pages.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let mut page_items: Vec<FinderEntry> = scored_pages.into_iter().map(|(_, e)| e).collect();

    if wanted.chars().count() >= KEYWORD_FROM {
        for (label, keywords, target_key, icon) in FINDER_PAGES {
            if !matched_keys.contains(target_key) && keywords.to_lowercase().contains(&wanted_lower)
            {
                matched_keys.insert(target_key.to_string());
                page_items.push(FinderEntry {
                    title: label.to_string(),
                    detail: String::new(),
                    kind_label: "Page",
                    cover: None,
                    kind: FinderEntryKind::Page {
                        target: page_screen_for_key(target_key),
                        icon,
                    },
                });
            }
        }
    }
    page_items.truncate(PAGES_SHOWN);
    let any_page_starts = page_items
        .iter()
        .any(|p| p.title.to_lowercase().starts_with(&wanted_lower));

    struct TrackCandidate {
        kind_label: &'static str,
        track: Track,
        detail: String,
    }

    let mut candidates: Vec<TrackCandidate> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut by_meta: HashMap<(String, String), usize> = HashMap::new();
    let mut by_canon: HashMap<(String, String), usize> = HashMap::new();

    for song in &results.songs {
        let track = song.to_native();
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon_key = canonical_track_key(&track.artist, &track.title);
        let existing_idx = by_id
            .get(&id_key)
            .or_else(|| by_meta.get(&meta_key))
            .or_else(|| canon_key.as_ref().and_then(|k| by_canon.get(k)))
            .copied();
        if let Some(existing_idx) = existing_idx {
            let existing = &mut candidates[existing_idx];
            if !is_primary_artist_only(&existing.track.artist)
                && is_primary_artist_only(&track.artist)
            {
                let mut preferred = track;
                preferred.cover =
                    pick_preferred_cover(preferred.cover, existing.track.cover.take());
                existing.detail = preferred.artist.clone();
                existing.track = preferred;
            } else {
                existing.track.cover =
                    pick_preferred_cover(existing.track.cover.take(), track.cover);
            }
            by_id.entry(id_key).or_insert(existing_idx);
            by_meta.entry(meta_key).or_insert(existing_idx);
            if let Some(ck) = canon_key {
                by_canon.entry(ck).or_insert(existing_idx);
            }
            continue;
        }
        let idx = candidates.len();
        by_id.insert(id_key, idx);
        by_meta.insert(meta_key, idx);
        if let Some(ck) = canon_key {
            by_canon.insert(ck, idx);
        }
        let detail = track.artist.clone();
        candidates.push(TrackCandidate {
            kind_label: "Song",
            track,
            detail,
        });
    }

    let secondary_lib: Vec<Track> = results
        .library
        .iter()
        .map(api::FinderLibrarySong::to_native)
        .collect();
    for track in merge_finder_tracks(library, &secondary_lib) {
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon_key = canonical_track_key(&track.artist, &track.title);
        let existing_idx = by_id
            .get(&id_key)
            .or_else(|| by_meta.get(&meta_key))
            .or_else(|| canon_key.as_ref().and_then(|k| by_canon.get(k)))
            .copied();
        if let Some(existing_idx) = existing_idx {
            let existing = &mut candidates[existing_idx];
            if existing.track.song_id.is_none() {
                existing.track.song_id = track.song_id;
            }
            if existing.track.album.is_none() {
                existing.track.album = track.album;
            }
            if existing.track.duration.is_none() {
                existing.track.duration = track.duration;
            }
            if track.cover.is_some() {
                existing.track.cover = track.cover;
            }
            if existing.track.local_path.is_none() {
                existing.track.local_path = track.local_path;
            }
            existing.detail = match &existing.track.album {
                Some(album) if !album.is_empty() => {
                    format!("{} · {}", existing.track.artist, album)
                }
                _ => existing.track.artist.clone(),
            };
            by_id.entry(id_key).or_insert(existing_idx);
            by_meta.entry(meta_key).or_insert(existing_idx);
            if let Some(ck) = canon_key {
                by_canon.entry(ck).or_insert(existing_idx);
            }
            continue;
        }
        let idx = candidates.len();
        by_id.insert(id_key, idx);
        by_meta.insert(meta_key, idx);
        if let Some(ck) = canon_key {
            by_canon.insert(ck, idx);
        }
        let detail = match &track.album {
            Some(album) if !album.is_empty() => format!("{} · {}", track.artist, album),
            _ => track.artist.clone(),
        };
        candidates.push(TrackCandidate {
            kind_label: "Library",
            track,
            detail,
        });
    }

    for entry in local_tracks {
        let haystack = match &entry.track.album {
            Some(album) if !album.is_empty() => {
                format!("{} {} {}", entry.track.title, entry.track.artist, album)
            }
            _ => format!("{} {}", entry.track.title, entry.track.artist),
        };
        if fuzzy_score(wanted, &haystack).is_none() {
            continue;
        }
        let track = entry.track.clone();
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon_key = canonical_track_key(&track.artist, &track.title);
        let existing_idx = by_id
            .get(&id_key)
            .or_else(|| by_meta.get(&meta_key))
            .or_else(|| canon_key.as_ref().and_then(|k| by_canon.get(k)))
            .copied();
        if let Some(existing_idx) = existing_idx {
            let existing = &mut candidates[existing_idx];
            if existing.track.local_path.is_none() {
                existing.track.local_path = track.local_path;
            }
            if existing.track.album.is_none() {
                existing.track.album = track.album;
            }
            if existing.track.duration.is_none() {
                existing.track.duration = track.duration;
            }
            if existing.track.cover.is_none() {
                existing.track.cover = track.cover;
            }
            existing.detail = match &existing.track.album {
                Some(album) if !album.is_empty() => {
                    format!("{} · {}", existing.track.artist, album)
                }
                _ => existing.track.artist.clone(),
            };
            continue;
        }
        let idx = candidates.len();
        by_id.insert(id_key, idx);
        by_meta.insert(meta_key, idx);
        if let Some(ck) = canon_key {
            by_canon.insert(ck, idx);
        }
        let detail = match &track.album {
            Some(album) if !album.is_empty() => format!("{} · {}", track.artist, album),
            _ => track.artist.clone(),
        };
        candidates.push(TrackCandidate {
            kind_label: "Local",
            track,
            detail,
        });
    }

    let mut scored_tracks: Vec<(f32, TrackCandidate)> = candidates
        .into_iter()
        .map(|candidate| {
            let score = score_finder_track(wanted, &candidate.track.title, &candidate.track.artist);
            (score, candidate)
        })
        .collect();
    scored_tracks.sort_by(|(score_a, a), (score_b, b)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| {
                a.track
                    .title
                    .to_lowercase()
                    .cmp(&b.track.title.to_lowercase())
            })
            .then_with(|| {
                a.track
                    .artist
                    .to_lowercase()
                    .cmp(&b.track.artist.to_lowercase())
            })
            .then_with(|| {
                a.track
                    .track_id
                    .to_lowercase()
                    .cmp(&b.track.track_id.to_lowercase())
            })
    });

    const ARTIST_TIE_BONUS: f32 = 20.0;

    struct ArtistCandidate {
        name: String,
        cover: Option<String>,
        plays: u64,
        listeners: u64,
        score: f32,
    }

    let mut artist_candidates: Vec<ArtistCandidate> = Vec::new();
    let mut artist_by_key: HashMap<String, usize> = HashMap::new();
    for artist in &results.artists {
        let key = normalize_finder_text(&artist.name);
        if key.is_empty() || artist_by_key.contains_key(&key) {
            continue;
        }
        let idx = artist_candidates.len();
        artist_by_key.insert(key, idx);
        artist_candidates.push(ArtistCandidate {
            name: artist.name.clone(),
            cover: artist.cover.clone(),
            plays: artist.plays,
            listeners: artist.listeners,
            score: score_finder_artist(wanted, &artist.name),
        });
    }
    for track in library.iter().chain(secondary_lib.iter()) {
        let key = normalize_finder_text(&track.artist);
        if key.is_empty() {
            continue;
        }
        if let Some(&existing_idx) = artist_by_key.get(&key) {
            if artist_candidates[existing_idx].cover.is_none() && track.cover.is_some() {
                artist_candidates[existing_idx].cover = track.cover.clone();
            }
            continue;
        }
        let score = score_finder_artist(wanted, &track.artist);
        if score > 0.0 {
            let idx = artist_candidates.len();
            artist_by_key.insert(key, idx);
            artist_candidates.push(ArtistCandidate {
                name: track.artist.clone(),
                cover: track.cover.clone(),
                plays: 0,
                listeners: 0,
                score,
            });
        }
    }

    artist_candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let top_song_score = scored_tracks
        .first()
        .map(|(score, _)| *score)
        .unwrap_or(0.0);
    let mut promoted_artists = Vec::new();
    let mut other_artists = Vec::new();
    for artist in artist_candidates {
        if artist.score > 0.0 && artist.score + ARTIST_TIE_BONUS >= top_song_score {
            promoted_artists.push(artist);
        } else {
            other_artists.push(artist);
        }
    }

    let artist_to_entry = |artist: ArtistCandidate| {
        let detail = if artist.plays > 0 {
            format!("{} plays · {} listeners", artist.plays, artist.listeners)
        } else {
            String::new()
        };
        FinderEntry {
            title: artist.name.clone(),
            detail,
            kind_label: "Artist",
            cover: artist.cover.clone(),
            kind: FinderEntryKind::Artist {
                name: artist.name,
                cover: artist.cover,
            },
        }
    };

    let mut music_items = Vec::new();
    for artist in promoted_artists {
        music_items.push(artist_to_entry(artist));
    }
    for (_, candidate) in scored_tracks.into_iter().take(MAX_FINDER_LIBRARY_ITEMS) {
        music_items.push(FinderEntry {
            title: candidate.track.title.clone(),
            detail: candidate.detail,
            kind_label: candidate.kind_label,
            cover: candidate.track.cover.clone(),
            kind: FinderEntryKind::Song(candidate.track),
        });
    }

    for artist in other_artists {
        music_items.push(artist_to_entry(artist));
    }

    for album in &results.albums {
        let detail = if album.plays > 0 {
            format!("{} · {} plays", album.artist, album.plays)
        } else {
            album.artist.clone()
        };
        music_items.push(FinderEntry {
            title: album.title.clone(),
            detail,
            kind_label: "Album",
            cover: album.cover.clone(),
            kind: FinderEntryKind::Album {
                artist: album.artist.clone(),
                title: album.title.clone(),
                cover: album.cover.clone(),
            },
        });
    }

    if any_page_starts {
        page_items.extend(music_items);
        page_items
    } else {
        music_items.extend(page_items);
        music_items
    }
}

pub fn merge_finder_tracks(primary: &[Track], secondary: &[Track]) -> Vec<Track> {
    let mut merged = Vec::with_capacity(primary.len() + secondary.len());
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_keys: HashSet<(String, String)> = HashSet::new();
    for track in primary.iter().chain(secondary.iter()) {
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        if seen_ids.contains(&id_key) || seen_keys.contains(&meta_key) {
            continue;
        }
        seen_ids.insert(id_key);
        seen_keys.insert(meta_key);
        merged.push(track.clone());
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::{FINDER_PAGES, build_finder_items, fuzzy_score, merge_finder_tracks};
    use crate::api::{self, FinderResponse};
    use soundscape_core::native::Track;

    #[test]
    fn merges_finder_tracks_without_dropping_library_matches() {
        let lib = vec![
            Track {
                track_id: "1".into(),
                song_id: Some("s1".into()),
                title: "Image".into(),
                artist: "Magdalena Bay".into(),
                album: Some("Imaginal Disk".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
            Track {
                track_id: "2".into(),
                song_id: Some("s2".into()),
                title: "Tunnel Vision".into(),
                artist: "Magdalena Bay".into(),
                album: Some("Imaginal Disk".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
        ];
        let secondary = vec![
            Track {
                track_id: "dup".into(),
                song_id: Some("s1".into()),
                title: "Image".into(),
                artist: "Magdalena Bay".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
            Track {
                track_id: "3".into(),
                song_id: Some("s3".into()),
                title: "EXO".into(),
                artist: "Magdalena Bay".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
        ];
        let merged = merge_finder_tracks(&lib, &secondary);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].title, "Image");
        assert_eq!(merged[1].title, "Tunnel Vision");
        assert_eq!(merged[2].title, "EXO");
    }

    #[test]
    fn builds_web_style_finder_items_with_fuzzy_pages_and_full_library() {
        let playlists = vec![("playlist:1".into(), "Late Night Drive".into())];
        let empty = build_finder_items("", &FinderResponse::default(), &[], &playlists, &[]);
        assert_eq!(empty.len(), FINDER_PAGES.len());
        assert_eq!(empty[0].kind_label, "Page");

        assert!(fuzzy_score("npl", "Now Playing").is_some());

        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "t1".into(),
            title: "Settings Song".into(),
            artist: "Various".into(),
            cover: None,
            plays: 4,
        });
        resp.artists.push(api::FinderArtist {
            artist_id: "a1".into(),
            name: "Magdalena Bay".into(),
            cover: None,
            plays: 20,
            listeners: 2,
        });
        let lib = vec![Track {
            track_id: "lib1".into(),
            song_id: Some("s-lib".into()),
            title: "Death & Romance".into(),
            artist: "Magdalena Bay".into(),
            album: Some("Imaginal Disk".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        }];

        let page_first = build_finder_items("set", &resp, &lib, &playlists, &[]);
        assert_eq!(page_first[0].title, "Settings");
        assert_eq!(page_first[0].kind_label, "Page");

        let music_first = build_finder_items("mag", &resp, &lib, &playlists, &[]);
        assert_eq!(music_first[0].kind_label, "Artist");
        assert_eq!(music_first[0].title, "Magdalena Bay");
        assert_eq!(music_first[1].kind_label, "Library");
        assert_eq!(music_first[1].title, "Death & Romance");
        assert!(
            music_first
                .iter()
                .any(|e| e.title == "Settings Song" && e.kind_label == "Song")
        );
    }

    #[test]
    fn promotes_matching_artist_first_without_promoting_unrelated_or_weak_artists() {
        let mut resp = FinderResponse::default();
        resp.artists.push(api::FinderArtist {
            artist_id: "machine-girl".into(),
            name: "Machine Girl".into(),
            cover: None,
            plays: 40,
            listeners: 2,
        });
        resp.songs.push(api::FinderSong {
            track_id: "conway-intro".into(),
            title: "Conway Intro".into(),
            artist: "Conway the Machine".into(),
            cover: None,
            plays: 8,
        });
        let lib = vec![Track {
            track_id: "lib-conway".into(),
            song_id: Some("nav-conway".into()),
            title: "Scatter Brain".into(),
            artist: "Conway the Machine".into(),
            album: None,
            album_id: None,
            cover: Some("/covers/conway.jpg".into()),
            gain: None,
            duration: None,
            local_path: None,
        }];

        let conway_full = build_finder_items("conway the machine", &resp, &lib, &[], &[]);
        assert_eq!(conway_full[0].kind_label, "Artist");
        assert_eq!(conway_full[0].title, "Conway the Machine");
        assert_eq!(conway_full[0].cover.as_deref(), Some("/covers/conway.jpg"));

        let conway_prefix = build_finder_items("conway", &resp, &lib, &[], &[]);
        assert_eq!(conway_prefix[0].kind_label, "Artist");
        assert_eq!(conway_prefix[0].title, "Conway the Machine");
        assert_eq!(conway_prefix[1].title, "Conway Intro");

        let mut war_resp = FinderResponse::default();
        war_resp.songs.push(api::FinderSong {
            track_id: "war-song".into(),
            title: "War".into(),
            artist: "IDLES".into(),
            cover: None,
            plays: 5,
        });
        war_resp.artists.push(api::FinderArtist {
            artist_id: "warlock".into(),
            name: "Warlock".into(),
            cover: None,
            plays: 25,
            listeners: 2,
        });
        let war_prefix_artist = build_finder_items("war", &war_resp, &[], &[], &[]);
        assert_eq!(war_prefix_artist[0].kind_label, "Song");
        assert_eq!(war_prefix_artist[0].title, "War");
        assert_eq!(war_prefix_artist[1].kind_label, "Artist");
        assert_eq!(war_prefix_artist[1].title, "Warlock");

        war_resp.artists.push(api::FinderArtist {
            artist_id: "war".into(),
            name: "War".into(),
            cover: None,
            plays: 10,
            listeners: 1,
        });
        let war_exact_artist = build_finder_items("war", &war_resp, &[], &[], &[]);
        assert_eq!(war_exact_artist[0].kind_label, "Artist");
        assert_eq!(war_exact_artist[0].title, "War");
    }

    #[test]
    fn ranks_played_unplayed_and_local_tracks_equally() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "played-1".into(),
            title: "Eternal War".into(),
            artist: "Bolt Thrower".into(),
            cover: None,
            plays: 99,
        });
        resp.songs.push(api::FinderSong {
            track_id: "played-tie".into(),
            title: "Alpha".into(),
            artist: "Artist B".into(),
            cover: None,
            plays: 50,
        });

        let lib = vec![Track {
            track_id: "lib-war".into(),
            song_id: Some("nav-war".into()),
            title: "War".into(),
            artist: "Heaven Pierce Her".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        }];

        let local = vec![soundscape_core::native::LocalTrack {
            folder: "/music".into(),
            file_name: "alpha.flac".into(),
            track_number: None,
            disc_number: None,
            track: Track {
                track_id: "local:alpha".into(),
                song_id: None,
                title: "Alpha".into(),
                artist: "Artist A".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: Some("/music/alpha.flac".into()),
            },
        }];

        let war_items = build_finder_items("war", &resp, &lib, &[], &local);
        assert_eq!(war_items[0].title, "War");
        assert_eq!(war_items[0].kind_label, "Library");
        assert_eq!(war_items[1].title, "Eternal War");
        assert_eq!(war_items[1].kind_label, "Song");

        let alpha_items = build_finder_items("alpha", &resp, &lib, &[], &local);
        assert_eq!(alpha_items[0].kind_label, "Local");
        assert_eq!(alpha_items[0].detail, "Artist A");
        assert_eq!(alpha_items[1].kind_label, "Song");
        assert_eq!(alpha_items[1].detail, "Artist B");
    }

    #[test]
    fn collapses_featured_and_multi_artist_song_variants_while_keeping_remixes() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-in-flames-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum • In Flames".into(),
            cover: None,
            plays: 2,
        });
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum".into(),
            cover: None,
            plays: 5,
        });
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-self-vs-self-remix".into(),
            title: "Self vs. Self (Remix)".into(),
            artist: "Pendulum".into(),
            cover: None,
            plays: 1,
        });
        let lib = vec![Track {
            track_id: "pendulum-in-flames-self-vs-self".into(),
            song_id: Some("nav-self".into()),
            title: "Self vs. Self (feat. In Flames)".into(),
            artist: "Pendulum • In Flames".into(),
            album: Some("Immersion".into()),
            album_id: None,
            cover: Some("/covers/immersion.jpg".into()),
            gain: None,
            duration: Some(285.0),
            local_path: None,
        }];
        let local = vec![soundscape_core::native::LocalTrack {
            folder: "/music".into(),
            file_name: "self.flac".into(),
            track_number: None,
            disc_number: None,
            track: Track {
                track_id: "local:self".into(),
                song_id: None,
                title: "Self vs. Self".into(),
                artist: "Pendulum feat. In Flames".into(),
                album: Some("Immersion".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: Some(285.0),
                local_path: Some("/music/self.flac".into()),
            },
        }];

        let items = build_finder_items("self vs self", &resp, &lib, &[], &local);
        let song_items: Vec<_> = items
            .iter()
            .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
            .collect();
        assert_eq!(song_items.len(), 2);
        assert_eq!(song_items[0].title, "Self vs. Self");
        assert_eq!(song_items[0].detail, "Pendulum · Immersion");
        if let super::FinderEntryKind::Song(track) = &song_items[0].kind {
            assert_eq!(track.song_id.as_deref(), Some("nav-self"));
            assert_eq!(track.local_path.as_deref(), Some("/music/self.flac"));
        } else {
            panic!("expected song entry");
        }
        assert_eq!(song_items[1].title, "Self vs. Self (Remix)");
    }

    #[test]
    fn prefers_navidrome_and_local_covers_over_stale_external_cover() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum".into(),
            cover: Some("https://cdn.example/rock-defiance.jpg".into()),
            plays: 2,
        });
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-in-flames-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum • In Flames".into(),
            cover: Some("/api/cover/pendulum-in-flames-self-vs-self".into()),
            plays: 7,
        });

        let song_only_items = build_finder_items("self vs self", &resp, &[], &[], &[]);
        let song_only: Vec<_> = song_only_items
            .iter()
            .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
            .collect();
        assert_eq!(song_only.len(), 1);
        assert_eq!(song_only[0].detail, "Pendulum");
        assert_eq!(
            song_only[0].cover.as_deref(),
            Some("/api/cover/pendulum-in-flames-self-vs-self")
        );

        let lib = vec![Track {
            track_id: "pendulum-self-vs-self".into(),
            song_id: Some("nav-self".into()),
            title: "Self vs. Self".into(),
            artist: "Pendulum".into(),
            album: Some("Immersion".into()),
            album_id: None,
            cover: Some("/api/music/cover/immersion".into()),
            gain: None,
            duration: Some(285.0),
            local_path: None,
        }];
        let with_lib_items = build_finder_items("self vs self", &resp, &lib, &[], &[]);
        let with_lib: Vec<_> = with_lib_items
            .iter()
            .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
            .collect();
        assert_eq!(with_lib.len(), 1);
        assert_eq!(with_lib[0].detail, "Pendulum · Immersion");
        assert_eq!(
            with_lib[0].cover.as_deref(),
            Some("/api/music/cover/immersion")
        );
    }
}
