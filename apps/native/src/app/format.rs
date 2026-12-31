use crate::app::{SHUFFLE_NODE, Screen};
use soundscape_core::native::SleepSnapshot;
use soundscape_core::today::Today;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".into();
    }
    let total = seconds.round() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins}:{secs:02}")
}

pub fn format_total_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0 min".into();
    }
    let total_mins = (seconds / 60.0).round() as u64;
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    if hours > 0 && mins > 0 {
        format!("{hours} h {mins} min")
    } else if hours > 0 {
        format!("{hours} h")
    } else {
        format!("{mins} min")
    }
}

pub fn grid_columns(window_width: f32) -> usize {
    let available = (window_width - 260.0).max(360.0);
    ((available / 184.0).floor() as usize).clamp(2, 6)
}

pub fn format_sleep_badge(sleep: &SleepSnapshot) -> String {
    match sleep {
        SleepSnapshot::AfterSong => "Sleep: end of song".into(),
        SleepSnapshot::Remaining(secs) => format!("Sleep: {}", format_time(*secs)),
    }
}

pub fn push_history(
    back: &mut Vec<Screen>,
    forward: &mut Vec<Screen>,
    current: &mut Screen,
    next: Screen,
) {
    if *current == next {
        return;
    }
    back.push(current.clone());
    if back.len() > 32 {
        back.remove(0);
    }
    forward.clear();
    *current = next;
}

pub fn pop_back(
    back: &mut Vec<Screen>,
    forward: &mut Vec<Screen>,
    current: &mut Screen,
) -> Option<Screen> {
    let target = back.pop()?;
    forward.push(current.clone());
    *current = target.clone();
    Some(target)
}

pub fn pop_forward(
    back: &mut Vec<Screen>,
    forward: &mut Vec<Screen>,
    current: &mut Screen,
) -> Option<Screen> {
    let target = forward.pop()?;
    back.push(current.clone());
    *current = target.clone();
    Some(target)
}

pub fn screen_title(screen: &Screen, page_title: Option<&str>) -> String {
    match screen {
        Screen::Library(node) => page_title
            .filter(|title| !title.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| match node.as_str() {
                "albums:added" => "Recent".into(),
                "albums" => "Albums".into(),
                "artists" => "Artists".into(),
                "playlists" => "Playlists".into(),
                "radio" => "Radio".into(),
                SHUFFLE_NODE => "Shuffle".into(),
                _ => "Library".into(),
            }),
        Screen::Artist { name } => name.clone(),
        Screen::Album { title, .. } => title.clone(),
        Screen::Song { title, .. } => title.clone(),
        Screen::Theater => "Now Playing".into(),
        Screen::Queue => "Queue".into(),
        Screen::LocalFiles => "Local Files".into(),
        Screen::Offline => "Offline".into(),
        Screen::Devices => "Devices".into(),
        Screen::Settings => "Settings".into(),
    }
}

pub fn format_listening_ms(ms: u64) -> String {
    let minutes = (ms + 30_000) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn format_today_card(today: &Today) -> (String, Option<String>) {
    let summary = match today.plays {
        0 => "Today · no plays yet".to_string(),
        1 => format!(
            "Today · 1 play · {}",
            format_listening_ms(today.listening_ms)
        ),
        n => format!(
            "Today · {n} plays · {}",
            format_listening_ms(today.listening_ms)
        ),
    };
    let streak = match (today.streak, today.played_today) {
        (0, _) => None,
        (days, true) => Some(format!("{days}-day streak")),
        (days, false) => Some(format!("{days}-day streak · play today")),
    };
    (summary, streak)
}

pub fn scrobble_waiting_label(waiting: usize) -> Option<String> {
    match waiting {
        0 => None,
        1 => Some("1 play waiting to send".into()),
        n => Some(format!("{n} plays waiting to send")),
    }
}

pub(super) fn now_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0x5eed, |d| d.as_nanos() as u64);
    let pid = u64::from(std::process::id());
    nanos ^ (pid << 16) ^ 0x9e37_79b9_7f4a_7c15
}

#[cfg(test)]
mod tests {
    use super::{
        format_sleep_badge, format_time, format_today_card, format_total_duration, grid_columns,
        pop_back, pop_forward, push_history, screen_title, scrobble_waiting_label,
    };
    use crate::app::Screen;
    use crate::app::lyrics::lyrics_scroll_offset;
    use soundscape_core::native::SleepSnapshot;
    use soundscape_core::today::Today;

    #[test]
    fn formats_track_durations() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(5.4), "0:05");
        assert_eq!(format_time(125.0), "2:05");
        assert_eq!(format_time(-3.0), "0:00");
        assert_eq!(format_time(f64::NAN), "0:00");
    }

    #[test]
    fn formats_album_total_duration_and_grid_columns() {
        assert_eq!(format_total_duration(2700.0), "45 min");
        assert_eq!(format_total_duration(3600.0), "1 h");
        assert_eq!(format_total_duration(5100.0), "1 h 25 min");

        assert_eq!(grid_columns(760.0), 2);
        assert_eq!(grid_columns(1100.0), 4);
        assert_eq!(grid_columns(1920.0), 6);
    }

    #[test]
    fn formats_sleep_and_computes_lyrics_scroll() {
        assert_eq!(
            format_sleep_badge(&SleepSnapshot::AfterSong),
            "Sleep: end of song"
        );
        assert_eq!(
            format_sleep_badge(&SleepSnapshot::Remaining(125.0)),
            "Sleep: 2:05"
        );

        assert_eq!(lyrics_scroll_offset(0, 20), 0.0);
        assert_eq!(lyrics_scroll_offset(2, 20), 0.0);
        assert!(lyrics_scroll_offset(10, 20) > 0.3);
        assert_eq!(lyrics_scroll_offset(25, 20), 1.0);
    }

    #[test]
    fn maintains_back_and_forward_navigation_history() {
        let mut back = Vec::new();
        let mut forward = Vec::new();
        let mut current = Screen::Library("albums:added".into());

        push_history(
            &mut back,
            &mut forward,
            &mut current,
            Screen::Library("albums:added".into()),
        );
        assert!(back.is_empty());

        push_history(
            &mut back,
            &mut forward,
            &mut current,
            Screen::Library("albums:played".into()),
        );
        push_history(&mut back, &mut forward, &mut current, Screen::Settings);
        assert_eq!(back.len(), 2);

        let went_back = pop_back(&mut back, &mut forward, &mut current);
        assert_eq!(went_back, Some(Screen::Library("albums:played".into())));
        assert_eq!(current, Screen::Library("albums:played".into()));
        assert_eq!(forward, vec![Screen::Settings]);

        let went_forward = pop_forward(&mut back, &mut forward, &mut current);
        assert_eq!(went_forward, Some(Screen::Settings));
        assert!(forward.is_empty());

        assert_eq!(
            pop_back(&mut back, &mut forward, &mut current),
            Some(Screen::Library("albums:played".into()))
        );
        assert!(!forward.is_empty());
        push_history(&mut back, &mut forward, &mut current, Screen::Queue);
        assert!(forward.is_empty());

        for idx in 0..40 {
            push_history(
                &mut back,
                &mut forward,
                &mut current,
                Screen::Library(format!("n:{idx}")),
            );
        }
        assert_eq!(back.len(), 32);
    }

    #[test]
    fn formats_screen_titles_and_scrobble_waiting_labels() {
        assert_eq!(
            screen_title(&Screen::Library("albums:added".into()), None),
            "Recent"
        );
        assert_eq!(
            screen_title(&Screen::Library("album:42".into()), Some("Discovery")),
            "Discovery"
        );
        assert_eq!(screen_title(&Screen::Theater, None), "Now Playing");
        assert_eq!(scrobble_waiting_label(0), None);
        assert_eq!(
            scrobble_waiting_label(1).as_deref(),
            Some("1 play waiting to send")
        );
        assert_eq!(
            scrobble_waiting_label(3).as_deref(),
            Some("3 plays waiting to send")
        );
    }

    #[test]
    fn formats_today_card_without_emoji_gaps() {
        let zero = Today {
            plays: 0,
            listening_ms: 0,
            streak: 0,
            played_today: false,
        };
        assert_eq!(
            format_today_card(&zero),
            ("Today · no plays yet".into(), None)
        );

        let streak_done = Today {
            plays: 3,
            listening_ms: 9 * 60_000,
            streak: 5,
            played_today: true,
        };
        assert_eq!(
            format_today_card(&streak_done),
            (
                "Today · 3 plays · 9 min".into(),
                Some("5-day streak".into())
            )
        );

        let keep_going = Today {
            plays: 1,
            listening_ms: 65 * 60_000,
            streak: 4,
            played_today: false,
        };
        assert_eq!(
            format_today_card(&keep_going),
            (
                "Today · 1 play · 1 h 5 min".into(),
                Some("4-day streak · play today".into())
            )
        );
    }
}
