use soundscape_core::native::Track;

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
    strip_normalized(&normalize_finder_text(text))
}

fn strip_normalized(normalized: &str) -> String {
    let mut out = String::with_capacity(normalized.len());
    let mut last_space = true;
    for ch in normalized.chars() {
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

fn tokens(normalized: &str) -> impl Iterator<Item = &str> {
    normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
}

fn joined_equals(first: &str, second: &str, wanted: &str) -> bool {
    if first.is_empty() || second.is_empty() {
        return wanted == first || wanted == second;
    }
    wanted
        .strip_prefix(first)
        .and_then(|rest| rest.strip_prefix(' '))
        == Some(second)
}

fn squash_fuzzy(score: Option<f32>) -> f32 {
    match score {
        Some(s) if s > 0.0 => (10.0 * s) / (s + 20.0),
        _ => 0.0,
    }
}

fn length_penalty(normalized: &str) -> f32 {
    ((normalized.chars().count() as f32) * 0.04).min(5.0)
}

pub(super) struct Query {
    pub(super) lower: String,
    letters: Vec<char>,
    norm: String,
    strip: String,
    tokens: Vec<String>,
}

impl Query {
    pub(super) fn new(text: &str) -> Self {
        let lower = text.to_lowercase();
        let norm = normalize_finder_text(text);
        Self {
            letters: lower.chars().filter(|c| !c.is_whitespace()).collect(),
            strip: strip_normalized(&norm),
            tokens: tokens(&norm).map(str::to_string).collect(),
            lower,
            norm,
        }
    }

    pub(super) fn fuzzy_score(&self, text: &str) -> Option<f32> {
        self.fuzzy_score_lower(text.to_lowercase().chars())
    }

    fn fuzzy_score_lower(&self, text: impl Iterator<Item = char>) -> Option<f32> {
        let mut score = 0.0_f32;
        let mut matched = 0_usize;
        let mut streak = 0_usize;
        let mut first = 0_usize;
        let mut len = 0_usize;
        let mut previous = ' ';
        let mut previous_matched = false;
        for ch in text {
            let matches = self.letters.get(matched) == Some(&ch);
            if matches {
                if matched == 0 {
                    first = len;
                }
                streak = if previous_matched { streak + 1 } else { 0 };
                let starts_word = matches!(
                    previous,
                    ' ' | '-' | '–' | '—' | '·' | '/' | '&' | ',' | '.' | '(' | ')'
                );
                score += 1.0 + (streak as f32) * 2.0 + if starts_word { 3.0 } else { 0.0 };
                matched += 1;
            }
            previous = ch;
            previous_matched = matches;
            len += 1;
        }
        let extra_len = len.saturating_sub(self.letters.len()) as f32;
        (matched == self.letters.len()).then_some(score - first as f32 * 0.25 - extra_len * 0.02)
    }

    pub(super) fn matches_track(&self, track: &Track) -> bool {
        let title = track.title.to_lowercase();
        let artist = track.artist.to_lowercase();
        let album = track.album.as_deref().unwrap_or_default().to_lowercase();
        let mut wanted = self.letters.iter().peekable();
        for ch in title.chars().chain(artist.chars()).chain(album.chars()) {
            wanted.next_if(|letter| **letter == ch);
        }
        wanted.peek().is_none()
    }

    fn compare(&self, norm: &str, strip: &str, test: impl Fn(&str, &str) -> bool) -> bool {
        test(norm, &self.norm) || (!self.strip.is_empty() && test(strip, &self.strip))
    }

    fn token_tier(&self, target: &[&str], exact: f32, prefix: f32) -> Option<f32> {
        let all = |test: fn(&str, &str) -> bool| {
            !self.tokens.is_empty()
                && self
                    .tokens
                    .iter()
                    .all(|wanted| target.iter().any(|token| test(token, wanted)))
        };
        if all(|token, wanted| token == wanted) {
            Some(exact)
        } else if all(|token, wanted| token.starts_with(wanted)) {
            Some(prefix)
        } else {
            None
        }
    }

    pub(super) fn score_track(&self, title: &str, artist: &str) -> f32 {
        let title = Name::new(title);
        let artist = Name::new(artist);
        if title.norm.is_empty() {
            return 0.0;
        }
        let tier = if title.norm == self.norm {
            1000.0
        } else {
            self.title_tier(&title, &artist, |text, wanted| text.contains(wanted))
                .or_else(|| self.title_and_artist_tier(&title, &artist))
                .unwrap_or(0.0)
        };
        tier + squash_fuzzy(self.fuzzy_score_lower(title.lower.chars()))
            + self.artist_boost(&title, &artist)
            - length_penalty(&title.norm)
    }

    pub(super) fn score_album(&self, title: &str, artist: &str) -> f32 {
        let base = Name::new(album_base_title(title));
        let title = Name::new(title);
        let artist = Name::new(artist);
        if title.norm.is_empty() {
            return 0.0;
        }
        let starts_later_word = |text: &str, wanted: &str| {
            text.contains(wanted) && text.contains(&format!(" {wanted}"))
        };
        let title_has_a_token =
            || tokens(&title.norm).any(|token| self.tokens.iter().any(|t| token.starts_with(t)));
        let tier = if title.norm == self.norm {
            1000.0
        } else if self.compare(&base.norm, &base.strip, |text, wanted| text == wanted) {
            990.0
        } else if let Some(tier) = self.title_tier(&title, &artist, starts_later_word) {
            tier
        } else if let Some(tier) = title_has_a_token()
            .then(|| self.title_and_artist_tier(&title, &artist))
            .flatten()
        {
            tier
        } else if self.fuzzy_score_lower(title.lower.chars()).is_some() {
            50.0
        } else {
            return 0.0;
        };
        let boost = if tier < 800.0 {
            self.artist_boost(&title, &artist)
        } else {
            0.0
        };
        tier + squash_fuzzy(self.fuzzy_score_lower(title.lower.chars())) + boost
            - length_penalty(&title.norm)
    }

    pub(super) fn score_artist(&self, name: &str) -> f32 {
        let name = Name::new(name);
        if name.norm.is_empty() {
            return 0.0;
        }
        let fuzzy = self.fuzzy_score_lower(name.lower.chars());
        let tier = if name.norm == self.norm {
            1000.0
        } else if self.compare(&name.norm, &name.strip, |text, wanted| text == wanted) {
            800.0
        } else if self.compare(&name.norm, &name.strip, |text, wanted| {
            text.starts_with(wanted)
        }) {
            500.0
        } else if self.compare(&name.norm, &name.strip, |text, wanted| {
            text.contains(wanted)
        }) {
            350.0
        } else if let Some(tier) = self.token_tier(&name.tokens(), 300.0, 200.0) {
            tier
        } else if fuzzy.is_some() {
            100.0
        } else {
            return 0.0;
        };
        tier + squash_fuzzy(fuzzy) - length_penalty(&name.norm)
    }

    fn title_tier(
        &self,
        title: &Name,
        artist: &Name,
        contains: impl Fn(&str, &str) -> bool,
    ) -> Option<f32> {
        let title_is = |test: fn(&str, &str) -> bool| self.compare(&title.norm, &title.strip, test);
        if title_is(|text, wanted| text == wanted) {
            Some(800.0)
        } else if self.is_title_with_artist(title, artist) {
            Some(700.0)
        } else if title_is(|text, wanted| text.starts_with(wanted)) {
            Some(500.0)
        } else if self.compare(&title.norm, &title.strip, contains) {
            Some(350.0)
        } else {
            self.token_tier(&title.tokens(), 300.0, 200.0)
        }
    }

    fn is_title_with_artist(&self, title: &Name, artist: &Name) -> bool {
        let either_order = |title: &str, artist: &str, wanted: &str| {
            joined_equals(artist, title, wanted) || joined_equals(title, artist, wanted)
        };
        either_order(&title.norm, &artist.norm, &self.norm)
            || (!self.strip.is_empty() && either_order(&title.strip, &artist.strip, &self.strip))
    }

    fn title_and_artist_tier(&self, title: &Name, artist: &Name) -> Option<f32> {
        let mut both = title.tokens();
        both.extend(tokens(&artist.norm));
        self.token_tier(&both, 180.0, 120.0)
    }

    fn artist_boost(&self, title: &Name, artist: &Name) -> f32 {
        let both = artist.lower.chars().chain([' ']).chain(title.lower.chars());
        0.25 * squash_fuzzy(self.fuzzy_score_lower(both))
    }
}

struct Name {
    lower: String,
    norm: String,
    strip: String,
}

impl Name {
    fn new(text: &str) -> Self {
        let norm = normalize_finder_text(text);
        Self {
            lower: text.to_lowercase(),
            strip: strip_normalized(&norm),
            norm,
        }
    }

    fn tokens(&self) -> Vec<&str> {
        tokens(&self.norm).collect()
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

    let bytes = without_brackets.as_bytes();
    let mut cut_at = None;
    for i in 1..bytes.len() {
        if !matches!(bytes[i - 1], b' ' | b'\t' | b',' | b';' | b':' | b'-') {
            continue;
        }
        let Some(tail) = without_brackets.get(i..) else {
            continue;
        };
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
        .any(|kw| {
            tail.len() >= kw.len()
                && tail.is_char_boundary(kw.len())
                && tail[..kw.len()].eq_ignore_ascii_case(kw)
        });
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

pub(in crate::app) fn primary_artist_key(artist: &str) -> String {
    let clean = strip_credit_markers(artist);
    let bytes = clean.as_bytes();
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

pub(super) fn is_primary_artist_only(artist: &str) -> bool {
    strip_finder_punct(artist) == primary_artist_key(artist)
}

pub(super) fn canonical_track_key(artist: &str, title: &str) -> Option<(String, String)> {
    let primary = primary_artist_key(artist);
    let title = clean_title_key(title);
    (!primary.is_empty() && !title.is_empty()).then_some((primary, title))
}

fn album_base_title(title: &str) -> &str {
    let trimmed = title.trim();
    let without_brackets = if trimmed.ends_with(')') {
        trimmed
            .rfind('(')
            .map_or(trimmed, |idx| trimmed[..idx].trim_end())
    } else if trimmed.ends_with(']') {
        trimmed
            .rfind('[')
            .map_or(trimmed, |idx| trimmed[..idx].trim_end())
    } else {
        trimmed
    };
    without_brackets
        .split_once(" : ")
        .map_or(without_brackets, |(head, _)| head.trim_end())
}

#[cfg(test)]
mod tests {
    #[test]
    fn unicode_case_expansion_never_panics_in_finder_keys() {
        assert_eq!(super::strip_credit_markers("İntro feat. Guest"), "İntro");
        assert_eq!(super::strip_credit_markers("Kelvin FT. Other"), "Kelvin");
        assert_eq!(super::strip_credit_markers("ſong (feat. B)"), "ſong");
        assert_eq!(super::clean_title_key("İntro feat. Guest"), "intro");
        assert_eq!(super::primary_artist_key("İstanbul & Ankara"), "istanbul");
        assert_eq!(super::primary_artist_key("Kelvin x Artist"), "kelvin");
        assert_eq!(super::primary_artist_key("ſong feat. Guest"), "ſong");
    }
}
